//! Discovery and ownership of the desktop's private Native child. Remote sockets bypass this module.
use super::{runtime_home, RUNTIME_PROTOCOL};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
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
                Probe::Native => {
                    let result = verify(&self.home, addr).await?;
                    state.endpoint = Some(addr);
                    return Ok(result);
                }
                Probe::Occupied if addr == configured => port = 0,
                _ => {}
            }
        }
        state.endpoint = None;
        let (child, stdout) = self.launch(port)?;
        let result = timeout(startup, self.ready(stdout))
            .await
            .unwrap_or_else(|_| {
                Err("Bridge Native startup timed out. Check runtime.toml and retry.".into())
            });
        match result {
            Ok((addr, connection, owned)) => {
                state.endpoint = Some(addr);
                if owned {
                    state.owned = Some(child);
                } else {
                    child.shutdown().await;
                }
                Ok(connection)
            }
            Err(e) => {
                child.shutdown().await;
                Err(e)
            }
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

    async fn ready(
        &self,
        stdout: tokio::process::ChildStdout,
    ) -> Result<(SocketAddr, (Url, String), bool), String> {
        let error = "Bridge Native failed to start. Check runtime.toml and Native home permissions, then retry.";
        let line = read_readiness(stdout).await.map_err(|_| error)?;
        let owned = line != "BUSY\n";
        let addr = if owned {
            let addr = loopback(line.strip_prefix("READY ").ok_or(error)?)?;
            if addr.ip() != std::net::Ipv4Addr::LOCALHOST || probe(addr).await != Probe::Native {
                return Err(error.into());
            }
            addr
        } else {
            loop {
                if let Some(addr) = self.discovered() {
                    if probe(addr).await == Probe::Native {
                        break addr;
                    }
                }
                sleep(Duration::from_millis(100)).await;
            }
        };
        Ok((addr, verify(&self.home, addr).await?, owned))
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
        let endpoint = manager.discovered().unwrap();
        let lock = fs::OpenOptions::new()
            .write(true)
            .open(dir.path().join("service.lock"))
            .unwrap();
        assert!(matches!(
            lock.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        parent.kill().await.unwrap();
        timeout(Duration::from_secs(5), async {
            while TcpStream::connect(endpoint).await.is_ok() {
                sleep(Duration::from_millis(50)).await;
            }
            // The listener can close before the watchdog releases the home lock.
            // Verify both parts of shutdown before starting the next owner.
            loop {
                match lock.try_lock() {
                    Ok(()) => break,
                    Err(std::fs::TryLockError::WouldBlock) => {
                        sleep(Duration::from_millis(20)).await
                    }
                    Err(e) => panic!("checking Native service lock: {e}"),
                }
            }
        })
        .await
        .expect("orphaned runtime retained its listener or service lock");
        drop(lock);
        manager.connect().await.unwrap();
        manager.shutdown().await;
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
