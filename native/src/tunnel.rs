//! A free Cloudflare quick tunnel for Agent Link, started and stopped from the Bridge app.
//!
//! Grok Bot and Muse run in the cloud, so they can only reach Agent Link over public HTTPS. When
//! `cloudflared` is installed, Bridge can start `cloudflared tunnel --url http://127.0.0.1:<port>`
//! (no account, no payment) and read the `https://….trycloudflare.com` address it prints. The tunnel
//! forwards to the loopback Agent Link listener only; every request there still needs a link token.
//!
//! Bridge never installs anything and never starts a tunnel on its own: the owner asks for it, and
//! it ends when they stop it, turn Agent Link off, or Bridge Native exits. A quick tunnel gets a new
//! address each time it starts, which the app says.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::task::JoinHandle;

/// How long to wait for the tunnel to print its address.
const START_TIMEOUT: Duration = Duration::from_secs(40);

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TunnelState {
    /// `stopped`, `starting`, `running` or `failed`.
    pub status: &'static str,
    pub url: Option<String>,
    pub error: Option<String>,
}
impl TunnelState {
    fn stopped() -> Self {
        Self {
            status: "stopped",
            url: None,
            error: None,
        }
    }
}

pub struct Tunnel {
    state: Arc<Mutex<TunnelState>>,
    task: Mutex<Option<JoinHandle<()>>>,
}
impl Default for Tunnel {
    fn default() -> Self {
        Self::new()
    }
}

/// The quick-tunnel address in one line of `cloudflared` output, if it has one.
pub fn parse_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '/')))
        .unwrap_or(rest.len());
    let url = rest[..end].trim_end_matches('/');
    let host = url.strip_prefix("https://")?;
    let name = host.strip_suffix(".trycloudflare.com")?;
    (!name.is_empty() && !name.contains('/') && !name.starts_with("api.")).then(|| url.to_string())
}

/// The environment a tunnel program gets: enough to reach the network, none of Bridge's secrets.
fn tunnel_env() -> Vec<(String, std::ffi::OsString)> {
    [
        "HOME",
        "USER",
        "TMPDIR",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
        "SystemRoot",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
    ]
    .iter()
    .filter_map(|k| std::env::var_os(k).map(|v| (k.to_string(), v)))
    .collect()
}

/// Whether a free tunnel program is installed, by tool id.
pub fn installed(tool: &str) -> bool {
    program(tool).is_some()
}
pub fn program(tool: &str) -> Option<PathBuf> {
    match tool {
        "cloudflared" => crate::providers::cli::find_binary("cloudflared"),
        _ => None,
    }
}

impl Tunnel {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(TunnelState::stopped())),
            task: Mutex::new(None),
        }
    }
    pub fn state(&self) -> TunnelState {
        self.state.lock().unwrap().clone()
    }

    /// Starts `program tunnel --url http://127.0.0.1:<port>` and returns at once; the state moves
    /// from `starting` to `running` (with the address) or `failed`. Must run inside Tokio.
    pub fn start(&self, program: &Path, config: &Path, port: u16) -> Result<()> {
        let mut task = self.task.lock().unwrap();
        {
            let mut state = self.state.lock().unwrap();
            if matches!(state.status, "starting" | "running") {
                bail!("The tunnel is already running");
            }
            *state = TunnelState {
                status: "starting",
                url: None,
                error: None,
            };
        }
        let mut cmd = tokio::process::Command::new(program);
        // Our own small config file keeps a named-tunnel setup in ~/.cloudflared from taking over.
        cmd.arg("tunnel")
            .arg("--config")
            .arg(config)
            .arg("--no-autoupdate")
            .arg("--url")
            .arg(format!("http://127.0.0.1:{port}"))
            .env_clear()
            .envs(tunnel_env())
            .env("PATH", crate::providers::cli::search_path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(target_os = "linux")]
        // SAFETY: only async-signal-safe prctl runs between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                *self.state.lock().unwrap() = TunnelState {
                    status: "failed",
                    url: None,
                    error: Some("The tunnel program could not be started".into()),
                };
                return Err(e).context("start the tunnel program");
            }
        };
        let stderr = child.stderr.take().context("tunnel output")?;
        let state = self.state.clone();
        *task = Some(tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut tail: Vec<String> = Vec::new();
            let found = tokio::time::timeout(START_TIMEOUT, async {
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(url) = parse_url(&line) {
                        return Some(url);
                    }
                    let line = line.trim();
                    if !line.is_empty() {
                        tail.push(line.chars().take(200).collect());
                        if tail.len() > 3 {
                            tail.remove(0);
                        }
                    }
                }
                None
            })
            .await;
            match found {
                Ok(Some(url)) => {
                    *state.lock().unwrap() = TunnelState {
                        status: "running",
                        url: Some(url),
                        error: None,
                    };
                    // Keep draining so the program never blocks on a full pipe.
                    while let Ok(Some(_)) = lines.next_line().await {}
                    let mut state = state.lock().unwrap();
                    *state = TunnelState {
                        status: "stopped",
                        url: None,
                        error: Some("The tunnel stopped. Start it again for a new address.".into()),
                    };
                }
                other => {
                    let why = if other.is_err() {
                        "The tunnel did not come up in time. Check your internet connection."
                            .to_string()
                    } else if tail.is_empty() {
                        "The tunnel program exited before it gave an address.".to_string()
                    } else {
                        format!("The tunnel program stopped: {}", tail.join(" · "))
                    };
                    *state.lock().unwrap() = TunnelState {
                        status: "failed",
                        url: None,
                        error: Some(why),
                    };
                }
            }
            // Dropping the child stops the program (kill_on_drop).
            drop(child);
        }));
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
        *self.state.lock().unwrap() = TunnelState::stopped();
    }
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_quick_tunnel_address_out_of_cloudflared_output() {
        let line = "2026-12-20T01:00:00Z INF |  https://brave-lamp-river-tide.trycloudflare.com                                    |";
        assert_eq!(
            parse_url(line).as_deref(),
            Some("https://brave-lamp-river-tide.trycloudflare.com")
        );
        // Documentation links and the API host are not the tunnel.
        assert_eq!(
            parse_url("INF Requesting new quick Tunnel on trycloudflare.com..."),
            None
        );
        assert_eq!(
            parse_url("see https://api.trycloudflare.com/tunnel for more"),
            None
        );
        assert_eq!(parse_url("https://evil.example/x.trycloudflare.com"), None);
        assert_eq!(parse_url("nothing here"), None);
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-cloudflared");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
    async fn until(tunnel: &Tunnel, status: &str) -> TunnelState {
        for _ in 0..100 {
            let s = tunnel.state();
            if s.status == status {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("tunnel never became {status}: {:?}", tunnel.state());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_stops_and_reports_failures() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("quick.yml");
        std::fs::write(&config, "").unwrap();
        // Prints its address on stderr, then stays up until stopped.
        let up = script(
            dir.path(),
            "echo 'INF |  https://fake-name.trycloudflare.com  |' >&2\nexec sleep 30",
        );
        // SAFETY: this test is the only one that touches this variable.
        unsafe { std::env::set_var("BRIDGE_TEST_SECRET", "hunter2") };
        let tunnel = Tunnel::new();
        tunnel.start(&up, &config, 9151).unwrap();
        assert_eq!(tunnel.state().status, "starting");
        assert!(
            tunnel.start(&up, &config, 9151).is_err(),
            "one tunnel at a time"
        );
        let running = until(&tunnel, "running").await;
        assert_eq!(
            running.url.as_deref(),
            Some("https://fake-name.trycloudflare.com")
        );
        tunnel.stop();
        assert_eq!(tunnel.state(), TunnelState::stopped());

        // A program that exits without an address fails with what it said. It also shows that
        // Bridge's own environment (secrets) does not reach it.
        let bad = script(
            dir.path(),
            "echo \"ERR no network secret=[$BRIDGE_TEST_SECRET] args=$*\" >&2\nexit 1",
        );
        tunnel.start(&bad, &config, 9151).unwrap();
        let failed = until(&tunnel, "failed").await;
        let why = failed.error.unwrap();
        assert!(why.contains("no network"), "{why}");
        assert!(
            why.contains("secret=[]") && !why.contains("hunter2"),
            "{why}"
        );
        assert!(why.contains("--url http://127.0.0.1:9151"), "{why}");
        assert!(failed.url.is_none());
        // A missing program is an error, not a hang.
        assert!(
            tunnel
                .start(&dir.path().join("nope"), &config, 9151)
                .is_err()
        );
        assert_eq!(tunnel.state().status, "failed");
    }
}
