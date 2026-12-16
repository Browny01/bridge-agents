//! Discovery and ownership of the desktop's private Native child. Remote sockets bypass this module.
use super::{runtime_home, RUNTIME_PROTOCOL};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    process::Command,
    sync::{oneshot, Mutex},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};
use url::Url;

const START: Duration = Duration::from_secs(20);
// The sidecar watchdog hard-exits 2s after its desktop disappears.
const RELEASE: Duration = Duration::from_secs(6);
const TIMED_OUT: &str = "Bridge Native startup timed out. Check runtime.toml and retry.";
const DYING: &str = "The previous Bridge Native is still shutting down. Retry in a moment.";
const AUTH: &str = "Bridge Native refused authentication. Check the token in your Native home and restart the service.";
const MANUAL: &str = "Start Bridge Native with `bridge serve` on this computer, then retry.";

pub struct Manager {
    home: PathBuf,
    binary: Option<PathBuf>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    endpoint: Option<SocketAddr>,
    owned: Option<Owned>,
    closing: bool,
}

struct Owned {
    #[cfg(all(test, unix))]
    pid: i32,
    stop: oneshot::Sender<()>,
    monitor: tokio::task::JoinHandle<()>,
}

impl Owned {
    async fn shutdown(self) {
        let _ = self.stop.send(());
        let _ = self.monitor.await;
    }
}

impl Default for Manager {
    fn default() -> Self {
        let binary = if cfg!(all(desktop, any(target_os = "linux", target_os = "macos"))) {
            std::env::current_exe()
                .ok()
                .map(|p| p.with_file_name("bridge-runtime"))
                .filter(|p| p.is_file())
                .or_else(dev_native)
        } else {
            None
        };
        Self {
            home: runtime_home(),
            binary,
            state: Mutex::default(),
        }
    }
}

/// `tauri dev` has no bundled sidecar: use the `native/` build in this checkout instead
/// (`cargo build` in `native/`). Release builds never look here.
fn dev_native() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../native/target");
    ["debug", "release"]
        .iter()
        .map(|profile| target.join(profile).join("bridge"))
        .find(|p| p.is_file())
}

#[tauri::command]
pub async fn prepare_local_runtime(
    manager: tauri::State<'_, Manager>,
    start: bool,
) -> Result<Value, String> {
    let bundled = manager.binary.is_some();
    if start && bundled {
        manager.connect().await?;
        return Ok(json!({"bundled":true,"ready":true}));
    }
    Ok(json!({"bundled":bundled,"ready":false}))
}

fn loopback(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    let addr: SocketAddr = text
        .strip_prefix("localhost:")
        .map(|port| format!("127.0.0.1:{port}"))
        .unwrap_or_else(|| text.to_owned())
        .parse()
        .map_err(|_| "Invalid Bridge Native listen address")?;
    if !addr.ip().is_loopback() {
        return Err("Local Bridge Native must listen on a loopback address".into());
    }
    Ok(addr)
}

fn configured(home: &Path) -> Result<SocketAddr, String> {
    #[derive(serde::Deserialize)]
    struct Listener {
        listen: Option<String>,
    }
    let config = match std::fs::read_to_string(home.join("runtime.toml")) {
        Ok(text) => {
            toml::from_str::<Listener>(&text)
                .map_err(|_| "Check the syntax of runtime.toml")?
                .listen
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err("Cannot read runtime.toml. Check its permissions.".into()),
    };
    loopback(config.as_deref().unwrap_or("127.0.0.1:9150"))
}

/// A sidecar records the desktop that launched it in the home lock. Once that desktop is
/// gone, the service is shutting down even if it still answers, so it must not be reused.
/// `serve` and a released lock leave no live owner to compare against.
fn orphaned(home: &Path) -> bool {
    #[cfg(unix)]
    if let Ok(text) = std::fs::read_to_string(home.join("service.lock")) {
        if let Ok(pid) = text.trim().parse::<i32>() {
            return pid > 0
                && unsafe { libc::kill(pid, 0) } == -1
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    false
}

/// Whether no process holds the per-home service lock any more.
fn released(home: &Path) -> bool {
    let Ok(file) = std::fs::File::open(home.join("service.lock")) else {
        return true;
    };
    !matches!(
        file.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}

enum Started {
    Owned(SocketAddr, (Url, String)),
    Busy,
}

enum Holder {
    Serving(SocketAddr),
    Released,
}

#[derive(PartialEq)]
enum Probe {
    Free,
    Native,
    Occupied,
}

// Read the bounded rejection through EOF: a WebSocket library may return just the HTTP
// headers if the error body arrives in a separate TCP segment.
async fn probe(addr: SocketAddr) -> Probe {
    probe_with_timeout(addr, Duration::from_secs(1)).await
}

async fn probe_with_timeout(addr: SocketAddr, limit: Duration) -> Probe {
    timeout(limit, async {
        let Ok(mut stream) = TcpStream::connect(addr).await else { return Probe::Free };
        let req = format!("GET / HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n");
        let mut reply=Vec::new();
        if stream.write_all(req.as_bytes()).await.is_ok()
            && stream.take(4096).read_to_end(&mut reply).await.is_ok()
            && reply.starts_with(b"HTTP/1.1 401 ") && reply.ends_with(b"\r\n\r\nmissing or wrong token") {
            Probe::Native
        } else {Probe::Occupied}
    }).await.unwrap_or(Probe::Occupied)
}

async fn verify(home: &Path, addr: SocketAddr) -> Result<(Url, String), String> {
    let token = std::fs::read_to_string(home.join("token"))
        .map_err(|_| AUTH)?
        .trim()
        .to_owned();
    if token.is_empty() || !token.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(AUTH.into());
    }
    let url = Url::parse(&format!("ws://{addr}/")).map_err(|_| "Invalid local address")?;
    let mut req = url.as_str().into_client_request().map_err(|_| AUTH)?;
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("{RUNTIME_PROTOCOL}, bridge-native.token.{token}")
            .parse()
            .map_err(|_| AUTH)?,
    );
    timeout(Duration::from_secs(4), async {
        let (mut ws, response) = connect_async(req).await.map_err(|_| AUTH)?;
        if response
            .headers()
            .get("Sec-WebSocket-Protocol")
            .and_then(|v| v.to_str().ok())
            != Some(RUNTIME_PROTOCOL)
        {
            return Err(AUTH);
        }
        ws.send(Message::text(
            r#"{"jsonrpc":"2.0","id":1,"method":"runtime.describe","params":{}}"#,
        ))
        .await
        .map_err(|_| AUTH)?;
        let Some(Ok(Message::Text(text))) = ws.next().await else {
            return Err(AUTH);
        };
        let v: Value = serde_json::from_str(&text).map_err(|_| AUTH)?;
        if v["id"] != 1
            || v["result"]["protocol"] != RUNTIME_PROTOCOL
            || v["result"]["name"] != "Bridge Native"
        {
            return Err("Incompatible Bridge Native service. Update the runtime and retry.");
        }
        let _ = ws.close(None).await;
        Ok(())
    })
    .await
    .map_err(|_| "Bridge Native did not respond. Restart the service and retry.")??;
    Ok((url, token))
}

async fn read_readiness(
    mut stdout: impl tokio::io::AsyncRead + Unpin + Send + 'static,
) -> std::io::Result<String> {
    let mut line = String::new();
    BufReader::new((&mut stdout).take(96))
        .read_line(&mut line)
        .await?;
    // Only interpret the first line. Keep draining so later writes cannot block or break the runtime.
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await;
    });
    Ok(line)
}

impl Manager {
    pub async fn shutdown(&self) {
        let mut state = self.state.lock().await;
        state.closing = true;
        if let Some(child) = state.owned.take() {
            child.shutdown().await;
        }
    }

    pub async fn connect(&self) -> Result<(Url, String), String> {
        self.connect_with_timeout(START).await
    }

    async fn connect_with_timeout(&self, startup: Duration) -> Result<(Url, String), String> {
        let mut state = self.state.lock().await;
        if state.closing {
            return Err("Bridge is exiting".into());
        }
        if let Some(child) = &state.owned {
            // A busy runtime can miss a probe while a turn is in flight. Only replace
            // an owned runtime after its monitor has actually observed exit.
            if !child.monitor.is_finished() {
                let addr = state.endpoint.ok_or("Missing managed runtime address")?;
                if probe(addr).await == Probe::Native
                    || probe_with_timeout(addr, Duration::from_secs(5)).await == Probe::Native
                {
                    return verify(&self.home, addr).await;
                }
                if !child.monitor.is_finished() {
                    return Err(
                        "Bridge Native is still running but did not respond. Retry in a moment."
                            .into(),
                    );
                }
            }
            state.owned = None;
            state.endpoint = None;
        }
        let configured = configured(&self.home)?;
        let mut port = configured.port();
        let mut checked = Vec::new();
        for addr in [state.endpoint, self.discovered(), Some(configured)]
            .into_iter()
            .flatten()
        {
            if checked.contains(&addr) {
                continue;
            }
            checked.push(addr);
            match probe(addr).await {
                Probe::Native if !orphaned(&self.home) => {
                    let result = verify(&self.home, addr).await?;
                    state.endpoint = Some(addr);
                    return Ok(result);
                }
                Probe::Occupied if addr == configured => port = 0,
                _ => {}
            }
        }
        state.endpoint = None;
        let deadline = Instant::now() + startup;
        loop {
            let (child, stdout) = self.launch(port)?;
            let left = deadline.saturating_duration_since(Instant::now());
            let started = timeout(left, self.ready(stdout))
                .await
                .unwrap_or_else(|_| Err(TIMED_OUT.into()));
            let holder = match started {
                Ok(Started::Owned(addr, connection)) => {
                    state.endpoint = Some(addr);
                    state.owned = Some(child);
                    return Ok(connection);
                }
                Ok(Started::Busy) => {
                    // The losing child exits on its own after reporting BUSY.
                    child.shutdown().await;
                    let left = deadline.saturating_duration_since(Instant::now());
                    timeout(left, self.holder())
                        .await
                        .unwrap_or_else(|_| Err(TIMED_OUT.into()))?
                }
                Err(e) => {
                    child.shutdown().await;
                    return Err(e);
                }
            };
            match holder {
                Holder::Serving(addr) => {
                    let connection = verify(&self.home, addr).await?;
                    state.endpoint = Some(addr);
                    return Ok(connection);
                }
                // A service in its shutdown window has exited. Start a fresh one.
                Holder::Released => {}
            }
        }
    }

    /// Another process holds the home lock. Reuse it once it serves and its desktop is
    /// alive. A service whose desktop exited is shutting down: wait (bounded) for its lock.
    async fn holder(&self) -> Result<Holder, String> {
        let mut dying_since = None;
        loop {
            if released(&self.home) {
                return Ok(Holder::Released);
            }
            if orphaned(&self.home) {
                if dying_since.get_or_insert_with(Instant::now).elapsed() > RELEASE {
                    return Err(DYING.into());
                }
            } else if let Some(addr) = self.discovered() {
                if probe(addr).await == Probe::Native && !orphaned(&self.home) {
                    return Ok(Holder::Serving(addr));
                }
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    fn discovered(&self) -> Option<SocketAddr> {
        let value = std::fs::read_to_string(self.home.join("service.addr")).ok()?;
        loopback(&value).ok()
    }

    fn launch(&self, port: u16) -> Result<(Owned, tokio::process::ChildStdout), String> {
        let mut cmd = Command::new(self.binary.as_ref().ok_or(MANUAL)?);
        cmd.arg("--home")
            .arg(&self.home)
            .arg("__sidecar")
            .arg(port.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().map_err(|_| {
            "Cannot launch bridge-runtime. Check executable permissions or reinstall Bridge."
        })?;
        let stdout = child.stdout.take().unwrap();
        let pipe = child.stdin.take();
        let (stop, rx) = oneshot::channel();
        #[cfg(all(test, unix))]
        let pid = child.id().unwrap() as i32;
        let monitor = tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => return,
                _ = rx => drop(pipe),
            }
            if timeout(Duration::from_secs(3), child.wait()).await.is_err() {
                // Signal the group only while the unreaped leader reserves its PID.
                #[cfg(unix)]
                if let Some(pid) = child.id() {
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGKILL);
                    }
                }
                let _ = child.kill().await;
            }
        });
        Ok((
            Owned {
                #[cfg(all(test, unix))]
                pid,
                stop,
                monitor,
            },
            stdout,
        ))
    }

    async fn ready(&self, stdout: tokio::process::ChildStdout) -> Result<Started, String> {
        let error = "Bridge Native failed to start. Check runtime.toml and Native home permissions, then retry.";
        let line = read_readiness(stdout).await.map_err(|_| error)?;
        if line == "BUSY\n" {
            return Ok(Started::Busy);
        }
        let addr = loopback(line.strip_prefix("READY ").ok_or(error)?)?;
        if addr.ip() != std::net::Ipv4Addr::LOCALHOST || probe(addr).await != Probe::Native {
            return Err(error.into());
        }
        Ok(Started::Owned(addr, verify(&self.home, addr).await?))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(home: &Path) -> Option<Manager> {
        let binary = std::env::var_os("BRIDGE_TEST_RUNTIME")?;
        Some(Manager {
            home: home.into(),
            binary: Some(binary.into()),
            state: Mutex::default(),
        })
    }

    #[test]
    fn only_top_level_loopback_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtime.toml");
        fs::write(&path, "[agent_link]\nlisten='127.0.0.1:9151'").unwrap();
        assert_eq!(configured(dir.path()).unwrap().port(), 9150);
        fs::write(&path, "listen='0.0.0.0:8765'").unwrap();
        assert!(configured(dir.path()).is_err());
    }

    #[tokio::test]
    async fn collision_concurrent_connect_and_reuse() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        let dummy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = dummy.local_addr().unwrap();
        fs::write(dir.path().join("runtime.toml"), format!("listen='{addr}'")).unwrap();
        let secret = "a".repeat(64);
        fs::write(dir.path().join("token"), &secret).unwrap();
        let capture = tokio::spawn(async move {
            let (mut stream, _) = dummy.accept().await.unwrap();
            let mut buf = [0; 2048];
            let n = stream.read(&mut buf).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\nother")
                .await
                .unwrap();
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        let (a, b) = tokio::join!(manager.connect(), manager.connect());
        let url = a.unwrap().0;
        assert_eq!(url, b.unwrap().0);
        assert_ne!(url.port(), Some(addr.port()));
        let request = capture.await.unwrap();
        assert!(!request.contains(&secret) && !request.contains("bridge-native.token"));
        let other = fixture(dir.path()).unwrap();
        assert_eq!(other.connect().await.unwrap().0, url);
        assert!(other.state.lock().await.owned.is_none());
        other.shutdown().await;
        let endpoint = manager.discovered().unwrap();
        assert!(probe(endpoint).await == Probe::Native);
        fs::write(dir.path().join("token"), "b".repeat(64)).unwrap();
        assert_eq!(manager.connect().await.unwrap_err(), AUTH);
        assert!(probe(endpoint).await == Probe::Native);
        manager.shutdown().await;
        assert!(TcpStream::connect(endpoint).await.is_err());
    }

    #[tokio::test]
    async fn standalone_survives_desktop_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        fs::write(dir.path().join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        let mut manual = Command::new(manager.binary.as_ref().unwrap())
            .arg("--home")
            .arg(dir.path())
            .arg("serve")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        timeout(START, async {
            loop {
                if let Some(addr) = manager.discovered() {
                    if probe(addr).await == Probe::Native {
                        break;
                    }
                }
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        manager.connect().await.unwrap();
        manager.shutdown().await;
        assert!(probe(manager.discovered().unwrap()).await == Probe::Native);
        manual.kill().await.unwrap();
    }

    #[tokio::test]
    async fn parent_kill_closes_the_watchdog_pipe() {
        if let Some(home) = std::env::var_os("BRIDGE_TEST_PARENT_HOME") {
            let manager = fixture(Path::new(&home)).unwrap();
            manager.connect().await.unwrap();
            fs::write(manager.home.join("connected"), "ok").unwrap();
            sleep(Duration::from_secs(60)).await;
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        fs::write(dir.path().join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .arg("runtime::tests::parent_kill_closes_the_watchdog_pipe")
            .env("BRIDGE_TEST_PARENT_HOME", dir.path())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        timeout(START, async {
            while !dir.path().join("connected").exists() {
                assert!(parent.try_wait().unwrap().is_none());
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(dir.path().join("service.lock"))
            .unwrap();
        assert!(matches!(
            lock.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(lock);
        parent.kill().await.unwrap();
        // Relaunch at once, while the orphan may still hold its lock and listener.
        manager.connect().await.unwrap();
        // Owning a child means it took the exclusive lock, so the orphan has exited.
        assert!(manager.state.lock().await.owned.is_some());
        manager.shutdown().await;
    }

    /// Holds the home lock like a sidecar whose desktop has exited, with a listener that
    /// still answers like Native.
    async fn dying_owner(home: &Path) -> (fs::File, SocketAddr) {
        use std::io::Write;
        fs::write(home.join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let lock = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("service.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        writeln!(&lock, "{pid}").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0; 2048];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 401 Unauthorized\r\n\r\nmissing or wrong token")
                    .await;
            }
        });
        fs::write(home.join("service.addr"), addr.to_string()).unwrap();
        assert!(probe(addr).await == Probe::Native);
        (lock, addr)
    }

    #[tokio::test]
    async fn dying_owner_is_awaited_then_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        let (lock, stale) = dying_owner(dir.path()).await;
        let (connected, ()) = tokio::join!(manager.connect(), async {
            sleep(Duration::from_millis(700)).await;
            drop(lock);
        });
        assert_ne!(connected.unwrap().0.port(), Some(stale.port()));
        assert!(manager.state.lock().await.owned.is_some());
        manager.shutdown().await;
    }

    #[tokio::test]
    async fn dying_owner_wait_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        let (_lock, _) = dying_owner(dir.path()).await;
        let started = Instant::now();
        assert_eq!(manager.connect().await.unwrap_err(), DYING);
        assert!(started.elapsed() < START);
        assert!(manager.state.lock().await.owned.is_none());
    }

    #[tokio::test]
    async fn timeout_reaps_unresponsive_child() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bridge-runtime");
        fs::write(dir.path().join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        fs::write(&bin, "#!/bin/sh\necho $$ > \"$2/pid\"\ncat >/dev/null\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let manager = Manager {
            home: dir.path().into(),
            binary: Some(bin),
            state: Mutex::default(),
        };
        assert!(manager
            .connect_with_timeout(Duration::from_millis(500))
            .await
            .unwrap_err()
            .contains("timed out"));
        let pid = fs::read_to_string(dir.path().join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    }

    #[tokio::test]
    async fn slow_probe_keeps_the_same_child() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        fs::write(dir.path().join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        let url = manager.connect().await.unwrap().0;
        let pid = manager.state.lock().await.owned.as_ref().unwrap().pid;
        assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
        let (reconnected, resumed) = tokio::join!(manager.connect(), async {
            sleep(Duration::from_millis(1500)).await;
            unsafe { libc::kill(pid, libc::SIGCONT) }
        });
        assert_eq!(resumed, 0);
        assert_eq!(reconnected.unwrap().0, url);
        assert_eq!(manager.state.lock().await.owned.as_ref().unwrap().pid, pid);
        manager.shutdown().await;
    }

    #[tokio::test]
    async fn output_after_readiness_is_drained() {
        let (mut writer, reader) = tokio::io::duplex(64);
        let ready = "READY 127.0.0.1:1234\n";
        writer.write_all(ready.as_bytes()).await.unwrap();
        assert_eq!(read_readiness(reader).await.unwrap(), ready);
        timeout(Duration::from_secs(2), writer.write_all(&[0; 8192]))
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn crash_waits_for_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let Some(manager) = fixture(dir.path()) else {
            return;
        };
        fs::write(dir.path().join("runtime.toml"), "listen='127.0.0.1:0'").unwrap();
        let token = manager.connect().await.unwrap().1;
        let pid = manager.state.lock().await.owned.as_ref().unwrap().pid;
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
        timeout(Duration::from_secs(5), async {
            while !manager
                .state
                .lock()
                .await
                .owned
                .as_ref()
                .unwrap()
                .monitor
                .is_finished()
            {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(TcpStream::connect(manager.discovered().unwrap())
            .await
            .is_err());
        assert_eq!(manager.connect().await.unwrap().1, token);
        assert_ne!(pid, manager.state.lock().await.owned.as_ref().unwrap().pid);
        manager.shutdown().await;
    }
}
