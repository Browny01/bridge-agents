//! Browser use: a managed Chromium per agent, driven over CDP.
//!
//! - **Profiles.** Each agent has its own profile (`<home>/browser/<agent>/profile`), so
//!   sign-ins persist across restarts and agents never share logins.
//! - **Observation.** An injected script (`browser.js`) builds a compact snapshot: interactive
//!   elements with stable refs (`[e12] button "Sign in"`), headings and short text. After an
//!   action the model gets the *diff* against the previous snapshot, not the page again.
//! - **Actions.** Real input events at the element's centre, after waiting until it is
//!   attached, visible, enabled, stable and not covered. A stale ref is re-found by role and
//!   name; transient failures retry a bounded number of times; every batch can check an
//!   expected state.
//! - **The gate.** Requests that change state (POST, PUT, DELETE…) started by an agent action
//!   are paused at the network layer and decided by the same policy, taint and approvals as
//!   everything else. Top-level navigations are checked against the policy's fetch rules.
//! - **Recording.** Every action is journaled as a `browser.step` with a target description,
//!   so trajectories can be replayed later without the model.

use crate::cdp::{Cdp, Event};
use crate::host::Gatekeeper;
use crate::policy::{Decision, Effect, Policy};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const SCRIPT: &str = include_str!("browser.js");
/// Most actions retry this many times on transient failures (not ready, covered, stale).
const RETRIES: usize = 3;
/// How long an action waits for its element to become actionable.
const ACTIONABLE: Duration = Duration::from_secs(8);

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct SelectorConfig {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct BrowserConfig {
    /// Chromium, Chrome, Brave or Edge; found automatically when unset.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default = "yes")]
    pub headless: bool,
    /// Close an agent's browser after this long unused (its profile keeps sign-ins).
    #[serde(default = "idle")]
    pub idle_minutes: u64,
    /// External action selectors (for example a specialised decision model).
    #[serde(default)]
    pub selectors: Vec<SelectorConfig>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        BrowserConfig {
            path: None,
            headless: true,
            idle_minutes: idle(),
            selectors: vec![],
        }
    }
}

fn yes() -> bool {
    true
}
fn idle() -> u64 {
    15
}

pub fn find_chromium(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("BRIDGE_BROWSER").map(PathBuf::from))
    {
        return p.exists().then_some(p);
    }
    // Snap-packaged browsers can't use profiles outside their sandbox, so skip them.
    let names = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "brave",
        "brave-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
    ];
    if let Some(paths) = std::env::var_os("PATH") {
        for n in names {
            for dir in std::env::split_paths(&paths) {
                let p = dir.join(n);
                let real = p.canonicalize().unwrap_or(p.clone());
                if p.is_file()
                    && !real.starts_with("/snap")
                    && !real.to_string_lossy().contains("/snap/")
                {
                    return Some(p);
                }
            }
        }
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.exists())
}

/// A state-changing request paused for the gate.
#[derive(Debug, Clone)]
struct Paused {
    session: String,
    id: String,
    method: String,
    url: String,
    kind: String,
    body: String,
    /// `Fetch` for opening a private-network page, `Send` for state-changing requests.
    effect: Effect,
}

#[derive(Default, Debug)]
struct Tab {
    id: u32,
    target: String,
    session: String,
    url: String,
    title: String,
    next_ref: u64,
    /// The last snapshot, for diffs.
    lines: Vec<String>,
    /// role + name of every ref in the last snapshot, for stale-ref recovery.
    names: HashMap<String, (String, String)>,
    loading: bool,
    inflight: HashMap<String, Instant>,
    dialog: Option<Value>,
    /// The last screenshot: (scale, viewport x, viewport y), to map image points to the page.
    shot: Option<(f64, f64, f64)>,
}

#[derive(Default)]
struct Shared {
    tabs: Vec<Tab>,
    current: u32,
    next_tab: u32,
    /// Set while an agent action runs: state-changing requests go here for a decision.
    gate: Option<mpsc::UnboundedSender<Paused>>,
    downloads: Vec<Value>,
    /// Requests that carried a user gesture (from the action), by network id.
    gestures: HashSet<String>,
}

pub struct AgentBrowser {
    pub agent: String,
    pub headed: bool,
    cdp: Arc<Cdp>,
    child: Mutex<Option<tokio::process::Child>>,
    shared: Arc<Mutex<Shared>>,
    last_used: AtomicI64,
    pub downloads_dir: PathBuf,
    /// One action batch at a time per browser.
    op: tokio::sync::Mutex<()>,
    home: PathBuf,
}

pub struct Browsers {
    home: PathBuf,
    pub config: BrowserConfig,
    agents: tokio::sync::Mutex<HashMap<String, Arc<AgentBrowser>>>,
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_default()
}

pub fn origin_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .map(|u| u.origin().ascii_serialization())
        .unwrap_or_else(|_| url.to_string())
}

impl Browsers {
    pub fn new(home: &Path, config: BrowserConfig) -> Arc<Browsers> {
        Arc::new(Browsers {
            home: home.to_path_buf(),
            config,
            agents: tokio::sync::Mutex::new(HashMap::new()),
        })
    }

    pub fn profile_dir(&self, agent: &str) -> PathBuf {
        self.home.join("browser").join(agent).join("profile")
    }

    /// The agent's browser, started if needed (or restarted if it died).
    pub async fn get(&self, agent: &str, workspace: &Path) -> Result<Arc<AgentBrowser>> {
        let mut map = self.agents.lock().await;
        if let Some(b) = map.get(agent)
            && b.cdp.alive()
        {
            b.touch();
            return Ok(b.clone());
        }
        let b = self
            .launch(agent, workspace, !self.config.headless, &[])
            .await?;
        map.insert(agent.to_string(), b.clone());
        Ok(b)
    }

    async fn launch(
        &self,
        agent: &str,
        workspace: &Path,
        headed: bool,
        urls: &[String],
    ) -> Result<Arc<AgentBrowser>> {
        let bin = find_chromium(self.config.path.as_deref()).context(
            "no Chromium-based browser found; install Chromium or Chrome, or set [browser] path in runtime.toml",
        )?;
        let profile = self.profile_dir(agent);
        std::fs::create_dir_all(&profile)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                profile.parent().unwrap(),
                std::fs::Permissions::from_mode(0o700),
            );
        }
        let downloads = workspace.join("downloads");
        std::fs::create_dir_all(&downloads)?;
        let port_file = profile.join("DevToolsActivePort");
        let _ = std::fs::remove_file(&port_file);
        let mut cmd = tokio::process::Command::new(&bin);
        cmd.arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-features=Translate,MediaRouter,OptimizationHints",
                "--disable-sync",
                "--window-size=1280,900",
                "--password-store=basic",
                // Tabs the agent isn't looking at must not slow down (timers, rendering).
                "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding",
                "--disable-backgrounding-occluded-windows",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        if headed {
            cmd.arg("--ozone-platform-hint=auto");
        } else {
            cmd.arg("--headless=new");
        }
        cmd.arg("about:blank");
        // The browser goes when the runtime goes (no orphans holding the profile lock).
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        // Spawn from a runtime worker: the death signal follows the thread that forked, and
        // worker threads live as long as the runtime (blocking threads retire when idle).
        let child = tokio::spawn(async move { cmd.spawn() })
            .await?
            .with_context(|| format!("start {}", bin.display()))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        let ws = loop {
            if let Ok(text) = std::fs::read_to_string(&port_file) {
                let mut lines = text.lines();
                if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                    break format!("ws://127.0.0.1:{port}{path}");
                }
            }
            if Instant::now() > deadline {
                bail!("the browser didn't start (is another copy using this agent's profile?)");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let cdp = Cdp::connect(&ws).await?;
        let b = Arc::new(AgentBrowser {
            agent: agent.to_string(),
            headed,
            cdp: cdp.clone(),
            child: Mutex::new(Some(child)),
            shared: Arc::default(),
            last_used: AtomicI64::new(crate::journal::now()),
            downloads_dir: downloads.clone(),
            op: tokio::sync::Mutex::new(()),
            home: self.home.clone(),
        });
        b.clone().dispatch();
        cdp.call(
            None,
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads, "eventsEnabled": true}),
        )
        .await?;
        cdp.call(None, "Target.setDiscoverTargets", json!({"discover": true}))
            .await?;
        // Wait for the first tab.
        let deadline = Instant::now() + Duration::from_secs(10);
        while b
            .shared
            .lock()
            .unwrap()
            .tabs
            .iter()
            .all(|t| t.session.is_empty())
        {
            if Instant::now() > deadline {
                bail!("the browser started without a tab");
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        for (i, url) in urls.iter().enumerate() {
            if i > 0 {
                b.new_tab().await?;
            }
            let session = b.session(None)?;
            {
                let mut s = b.shared.lock().unwrap();
                if let Some(t) = s.tabs.iter_mut().find(|t| t.session == session) {
                    t.url = url.clone();
                    t.loading = true;
                }
            }
            let _ = cdp
                .call(Some(&session), "Page.navigate", json!({"url": url}))
                .await;
        }
        // Pages restored after a restart load before anyone uses them.
        let deadline = Instant::now() + Duration::from_secs(15);
        while !urls.is_empty()
            && b.shared.lock().unwrap().tabs.iter().any(|t| t.loading)
            && Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(b)
    }

    /// Restarts an agent's browser with or without a window, keeping its tabs' pages.
    pub async fn relaunch(
        &self,
        agent: &str,
        workspace: &Path,
        headed: bool,
    ) -> Result<Arc<AgentBrowser>> {
        // Tests (and machines without a screen) keep the takeover browser headless.
        let headed = headed && std::env::var_os("BRIDGE_NATIVE_HEADLESS").is_none();
        let mut map = self.agents.lock().await;
        let urls: Vec<String> = match map.remove(agent) {
            Some(b) => {
                let urls = b
                    .shared
                    .lock()
                    .unwrap()
                    .tabs
                    .iter()
                    .map(|t| t.url.clone())
                    .filter(|u| u.starts_with("http"))
                    .collect();
                b.shutdown().await;
                urls
            }
            None => vec![],
        };
        let b = self.launch(agent, workspace, headed, &urls).await?;
        map.insert(agent.to_string(), b.clone());
        Ok(b)
    }

    pub async fn close(&self, agent: &str) -> bool {
        match self.agents.lock().await.remove(agent) {
            Some(b) => {
                b.shutdown().await;
                true
            }
            None => false,
        }
    }

    pub async fn status(&self) -> Vec<Value> {
        let map = self.agents.lock().await;
        map.values()
            .map(|b| json!({ "agent": b.agent, "headed": b.headed, "tabs": b.tabs(), "alive": b.cdp.alive() }))
            .collect()
    }

    /// Closes browsers nobody has used for a while; profiles keep their sign-ins.
    pub fn spawn_reaper(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let idle_ms = me.config.idle_minutes as i64 * 60_000;
                let stale: Vec<String> = me
                    .agents
                    .lock()
                    .await
                    .iter()
                    .filter(|(_, b)| {
                        !b.headed
                            && crate::journal::now() - b.last_used.load(Ordering::SeqCst) > idle_ms
                    })
                    .map(|(a, _)| a.clone())
                    .collect();
                for a in stale {
                    me.close(&a).await;
                }
            }
        });
    }
}

/// Lines added and removed between two snapshots, keeping page order.
pub fn diff(old: &[String], new: &[String], limit: usize) -> (Vec<String>, usize) {
    let mut before: HashMap<&str, usize> = HashMap::new();
    for l in old {
        *before.entry(l.trim()).or_default() += 1;
    }
    let mut after: HashMap<&str, usize> = HashMap::new();
    for l in new {
        *after.entry(l.trim()).or_default() += 1;
    }
    let mut out = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for l in new {
        let t = l.trim();
        let n = seen.entry(t).or_default();
        *n += 1;
        if *n > *before.get(t).unwrap_or(&0) {
            out.push(format!("+ {t}"));
        }
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for l in old {
        let t = l.trim();
        let n = seen.entry(t).or_default();
        *n += 1;
        if *n > *after.get(t).unwrap_or(&0) {
            out.push(format!("- {t}"));
        }
    }
    let total = out.len();
    out.truncate(limit);
    (out, total)
}

/// Virtual key codes for keys agents press.
fn key_info(key: &str) -> (String, String, i64, Option<String>) {
    let k = key.to_string();
    let (code, vk, text): (&str, i64, Option<&str>) = match key {
        "Enter" => ("Enter", 13, Some("\r")),
        "Tab" => ("Tab", 9, None),
        "Escape" | "Esc" => ("Escape", 27, None),
        "Backspace" => ("Backspace", 8, None),
        "Delete" => ("Delete", 46, None),
        "ArrowUp" => ("ArrowUp", 38, None),
        "ArrowDown" => ("ArrowDown", 40, None),
        "ArrowLeft" => ("ArrowLeft", 37, None),
        "ArrowRight" => ("ArrowRight", 39, None),
        "Home" => ("Home", 36, None),
        "End" => ("End", 35, None),
        "PageUp" => ("PageUp", 33, None),
        "PageDown" => ("PageDown", 34, None),
        " " | "Space" => ("Space", 32, Some(" ")),
        _ => {
            let c = key.chars().next().unwrap_or(' ');
            let upper = c.to_ascii_uppercase();
            return (
                k.clone(),
                if c.is_ascii_alphabetic() {
                    format!("Key{upper}")
                } else {
                    format!("Digit{c}")
                },
                upper as i64,
                Some(k),
            );
        }
    };
    (
        if key == "Esc" {
            "Escape".into()
        } else if key == "Space" {
            " ".into()
        } else {
            k
        },
        code.into(),
        vk,
        text.map(String::from),
    )
}

impl AgentBrowser {
    fn touch(&self) {
        self.last_used
            .store(crate::journal::now(), Ordering::SeqCst);
    }

    async fn shutdown(&self) {
        let _ = self
            .cdp
            .call_timeout(None, "Browser.close", json!({}), Duration::from_secs(3))
            .await;
        let child = self.child.lock().unwrap().take();
        if let Some(mut c) = child {
            let _ = tokio::time::timeout(Duration::from_secs(3), c.wait()).await;
            let _ = c.kill().await;
        }
    }

    pub fn tabs(&self) -> Vec<Value> {
        let s = self.shared.lock().unwrap();
        s.tabs
            .iter()
            .filter(|t| !t.session.is_empty())
            .map(|t| json!({ "tab": t.id, "url": t.url, "title": t.title, "current": t.id == s.current }))
            .collect()
    }

    /// Session id of a tab (the current one by default).
    fn session(&self, tab: Option<u32>) -> Result<String> {
        let s = self.shared.lock().unwrap();
        let id = tab.unwrap_or(s.current);
        s.tabs
            .iter()
            .find(|t| t.id == id && !t.session.is_empty())
            .map(|t| t.session.clone())
            .ok_or_else(|| anyhow!("no tab {id}; browser.tabs() lists them"))
    }

    fn tab_id(&self, tab: Option<u32>) -> u32 {
        // Never call this while holding `shared`: the lock isn't re-entrant.
        tab.unwrap_or_else(|| self.shared.lock().unwrap().current)
    }

    pub fn switch(&self, tab: u32) -> Result<()> {
        let session = self.session(Some(tab))?;
        self.shared.lock().unwrap().current = tab;
        self.cdp
            .send(Some(&session), "Page.bringToFront", json!({}));
        Ok(())
    }

    pub async fn new_tab(&self) -> Result<u32> {
        let r = self
            .cdp
            .call(None, "Target.createTarget", json!({"url": "about:blank"}))
            .await?;
        let target = r["targetId"].as_str().unwrap_or("").to_string();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let found = {
                let s = self.shared.lock().unwrap();
                s.tabs
                    .iter()
                    .find(|t| t.target == target && !t.session.is_empty())
                    .map(|t| t.id)
            };
            if let Some(id) = found {
                self.shared.lock().unwrap().current = id;
                return Ok(id);
            }
            if Instant::now() > deadline {
                bail!("the new tab didn't open");
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn close_tab(&self, tab: u32) -> Result<()> {
        let target = {
            let s = self.shared.lock().unwrap();
            s.tabs
                .iter()
                .find(|t| t.id == tab)
                .map(|t| t.target.clone())
                .ok_or_else(|| anyhow!("no tab {tab}"))?
        };
        self.cdp
            .call(None, "Target.closeTarget", json!({"targetId": target}))
            .await?;
        Ok(())
    }

    /// Reads browser events: tabs, navigation, network activity, dialogs, downloads, the gate.
    fn dispatch(self: Arc<Self>) {
        let mut rx = self.cdp.subscribe();
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let e = match rx.recv().await {
                    Ok(e) => e,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                };
                me.on_event(e).await;
            }
        });
    }

    async fn on_event(self: &Arc<Self>, e: Event) {
        let p = &e.params;
        match e.method.as_str() {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let info = &p["targetInfo"];
                if info["type"] != "page" {
                    return;
                }
                let target = info["targetId"].as_str().unwrap_or("").to_string();
                let attach = {
                    let mut s = self.shared.lock().unwrap();
                    match s.tabs.iter_mut().find(|t| t.target == target) {
                        Some(t) => {
                            t.url = info["url"].as_str().unwrap_or("").to_string();
                            t.title = info["title"].as_str().unwrap_or("").to_string();
                            false
                        }
                        None => {
                            s.next_tab += 1;
                            let id = s.next_tab;
                            s.tabs.push(Tab {
                                id,
                                target: target.clone(),
                                url: info["url"].as_str().unwrap_or("").into(),
                                ..Default::default()
                            });
                            if s.tabs.len() == 1 {
                                s.current = id;
                            }
                            true
                        }
                    }
                };
                if attach {
                    let me = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = me.attach(&target).await {
                            eprintln!("browser: attach failed: {e:#}");
                        }
                    });
                }
            }
            "Target.targetDestroyed" => {
                let target = p["targetId"].as_str().unwrap_or("");
                let mut s = self.shared.lock().unwrap();
                s.tabs.retain(|t| t.target != target);
                if !s.tabs.iter().any(|t| t.id == s.current)
                    && let Some(t) = s.tabs.last()
                {
                    s.current = t.id;
                }
            }
            "Page.frameStartedLoading"
            | "Page.frameStoppedLoading"
            | "Page.loadEventFired"
            | "Page.frameNavigated" => {
                let Some(session) = &e.session else { return };
                let mut s = self.shared.lock().unwrap();
                let Some(t) = s.tabs.iter_mut().find(|t| &t.session == session) else {
                    return;
                };
                let main = p["frameId"].as_str().is_some_and(|f| f == t.target)
                    || p["frame"]["id"].as_str().is_some_and(|f| f == t.target);
                match e.method.as_str() {
                    "Page.frameStartedLoading" if main => t.loading = true,
                    "Page.frameStoppedLoading" if main => t.loading = false,
                    "Page.loadEventFired" => t.loading = false,
                    "Page.frameNavigated" if p["frame"]["parentId"].is_null() => {
                        t.url = p["frame"]["url"].as_str().unwrap_or("").to_string();
                    }
                    _ => {}
                }
            }
            "Network.requestWillBeSent" => {
                let Some(session) = &e.session else { return };
                let id = p["requestId"].as_str().unwrap_or("").to_string();
                let kind = p["type"].as_str().unwrap_or("");
                let mut s = self.shared.lock().unwrap();
                if p["hasUserGesture"].as_bool() == Some(true) {
                    s.gestures.insert(id.clone());
                }
                if matches!(kind, "Document" | "XHR" | "Fetch")
                    && let Some(t) = s.tabs.iter_mut().find(|t| &t.session == session)
                {
                    t.inflight.insert(id, Instant::now());
                }
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let Some(session) = &e.session else { return };
                let id = p["requestId"].as_str().unwrap_or("");
                let mut s = self.shared.lock().unwrap();
                if let Some(t) = s.tabs.iter_mut().find(|t| &t.session == session) {
                    t.inflight.remove(id);
                }
            }
            "Page.javascriptDialogOpening" => {
                let Some(session) = &e.session else { return };
                let kind = p["type"].as_str().unwrap_or("alert").to_string();
                if kind == "alert" || kind == "beforeunload" {
                    // Nothing to decide: accept, and report the message.
                    self.cdp.send(
                        Some(session),
                        "Page.handleJavaScriptDialog",
                        json!({"accept": true}),
                    );
                }
                let mut s = self.shared.lock().unwrap();
                if let Some(t) = s.tabs.iter_mut().find(|t| &t.session == session) {
                    t.dialog = Some(
                        json!({ "type": kind, "message": p["message"], "open": kind != "alert" && kind != "beforeunload" }),
                    );
                }
            }
            "Page.javascriptDialogClosed" => {
                let Some(session) = &e.session else { return };
                let mut s = self.shared.lock().unwrap();
                if let Some(t) = s.tabs.iter_mut().find(|t| &t.session == session)
                    && let Some(d) = t.dialog.as_mut()
                {
                    d["open"] = json!(false);
                }
            }
            "Browser.downloadWillBegin" => {
                let mut s = self.shared.lock().unwrap();
                s.downloads.push(json!({ "guid": p["guid"], "url": p["url"], "file": p["suggestedFilename"], "state": "inProgress" }));
            }
            "Browser.downloadProgress" => {
                let state = p["state"].as_str().unwrap_or("");
                if state == "completed" || state == "canceled" {
                    let mut s = self.shared.lock().unwrap();
                    if let Some(d) = s.downloads.iter_mut().find(|d| d["guid"] == p["guid"]) {
                        d["state"] = json!(state);
                    }
                }
            }
            "Fetch.requestPaused" => self.on_paused(e).await,
            _ => {}
        }
    }

    /// The network-level gate. GETs always continue (after the policy's fetch rules for
    /// top-level pages). State-changing requests started during an agent action go to the
    /// action for a decision; background requests continue.
    async fn on_paused(self: &Arc<Self>, e: Event) {
        let Some(session) = e.session.clone() else {
            return;
        };
        let p = &e.params;
        let id = p["requestId"].as_str().unwrap_or("").to_string();
        let method = p["request"]["method"].as_str().unwrap_or("GET").to_string();
        let url = p["request"]["url"].as_str().unwrap_or("").to_string();
        let kind = p["resourceType"].as_str().unwrap_or("Other").to_string();
        let network_id = p["networkId"].as_str().unwrap_or("").to_string();
        let blocked = |reason: &str| json!({"requestId": id, "errorReason": reason});
        // Only http(s) and the browser's own pages; file:, javascript: and others never load.
        if kind == "Document"
            && !(url.starts_with("http://") || url.starts_with("https://") || url == "about:blank")
        {
            self.cdp
                .send(Some(&session), "Fetch.failRequest", blocked("AccessDenied"));
            return;
        }
        if let Ok(u) = reqwest::Url::parse(&url)
            && crate::gate::runtime_address(&u)
        {
            self.cdp
                .send(Some(&session), "Fetch.failRequest", blocked("AccessDenied"));
            return;
        }
        if kind == "Document" {
            // A broken policy.toml blocks page loads (only reads are allowed until it is fixed)
            // instead of letting them through unchecked.
            let Ok(policy) = Policy::load(&self.home) else {
                self.cdp.send(
                    Some(&session),
                    "Fetch.failRequest",
                    blocked("BlockedByClient"),
                );
                return;
            };
            match policy.decide(&self.agent, Effect::Fetch, &url) {
                Decision::Deny => {
                    self.cdp.send(
                        Some(&session),
                        "Fetch.failRequest",
                        blocked("BlockedByClient"),
                    );
                    return;
                }
                // A page on this computer or network: ask, if an agent action led there.
                Decision::Ask => {
                    let gate = self.shared.lock().unwrap().gate.clone();
                    match gate {
                        Some(tx) => {
                            let _ = tx.send(Paused {
                                session,
                                id,
                                method,
                                url,
                                kind,
                                body: String::new(),
                                effect: Effect::Fetch,
                            });
                        }
                        None => self.cdp.send(
                            Some(&session),
                            "Fetch.failRequest",
                            blocked("BlockedByClient"),
                        ),
                    }
                    return;
                }
                _ => {}
            }
        }
        let state_changing = !matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS");
        if !state_changing {
            self.cdp.send(
                Some(&session),
                "Fetch.continueRequest",
                json!({"requestId": id}),
            );
            return;
        }
        // Did the agent's action start it? Form submissions always count; scripts count when
        // they ran from the action's input (a user gesture) or talk to the page's own site.
        let mut gesture = self.shared.lock().unwrap().gestures.contains(&network_id);
        if !gesture && kind != "Document" {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                if self.shared.lock().unwrap().gestures.contains(&network_id) {
                    gesture = true;
                    break;
                }
            }
        }
        let same_site = p["request"]["isSameSite"].as_bool().unwrap_or(false);
        let gate = self.shared.lock().unwrap().gate.clone();
        let action_caused = kind == "Document" || gesture || same_site;
        match gate {
            Some(tx) if action_caused => {
                let body: String = p["request"]["postData"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(300)
                    .collect();
                let _ = tx.send(Paused {
                    session,
                    id,
                    method,
                    url,
                    kind,
                    body,
                    effect: Effect::Send,
                });
            }
            _ => self.cdp.send(
                Some(&session),
                "Fetch.continueRequest",
                json!({"requestId": id}),
            ),
        }
    }

    async fn attach(self: &Arc<Self>, target: &str) -> Result<()> {
        let r = self
            .cdp
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
            )
            .await?;
        let session = r["sessionId"].as_str().context("no session")?.to_string();
        let patterns: Vec<Value> = ["Document", "XHR", "Fetch", "Ping", "Other", "EventSource"]
            .iter()
            .map(|k| json!({"urlPattern": "*", "resourceType": k, "requestStage": "Request"}))
            .collect();
        for (m, params) in [
            ("Page.enable", json!({})),
            ("Network.enable", json!({})),
            ("Fetch.enable", json!({ "patterns": patterns })),
        ] {
            self.cdp.call(Some(&session), m, params).await?;
        }
        let _ = self
            .cdp
            .call(Some(&session), "Runtime.runIfWaitingForDebugger", json!({}))
            .await;
        let mut s = self.shared.lock().unwrap();
        if let Some(t) = s.tabs.iter_mut().find(|t| t.target == target) {
            t.session = session;
        }
        Ok(())
    }

    /// Runs page JavaScript with the helper installed. `expr` uses `B` for window.__bn.
    async fn js(&self, tab: Option<u32>, expr: &str) -> Result<Value> {
        let session = self.session(tab)?;
        let start = {
            let s = self.shared.lock().unwrap();
            let id = tab.unwrap_or(s.current);
            s.tabs
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.next_ref)
                .unwrap_or(0)
        };
        // The file is one function expression (formatters may add a trailing semicolon).
        let script = SCRIPT.trim_end().trim_end_matches(';');
        let code =
            format!("(async () => {{ const B = ({script})({start}); return await ({expr}); }})()");
        if self.dialog_open(&session) {
            bail!(
                "a dialog is open; answer it with {{dialog: \"accept\"}} or {{dialog: \"dismiss\"}}"
            );
        }
        let r = self
            .guarded(
                &session,
                "Runtime.evaluate",
                json!({"expression": code, "awaitPromise": true, "returnByValue": true, "userGesture": false}),
                Duration::from_secs(20),
            )
            .await?;
        if r["dialog"] == true {
            bail!(
                "a dialog opened; answer it with {{dialog: \"accept\"}} or {{dialog: \"dismiss\"}}"
            );
        }
        if let Some(ex) = r.get("exceptionDetails") {
            bail!(
                "page script failed: {}",
                ex["exception"]["description"]
                    .as_str()
                    .or(ex["text"].as_str())
                    .unwrap_or("error")
            );
        }
        Ok(r["result"]["value"].clone())
    }

    /// A fresh snapshot; remembers it for the next diff.
    pub async fn snapshot(&self, tab: Option<u32>, full: bool) -> Result<Snapshot> {
        self.touch();
        if let Some(d) = self.open_dialog(tab) {
            return Ok(Snapshot {
                url: String::new(),
                title: String::new(),
                lines: vec![format!(
                    "dialog ({}): {} — answer with {{dialog: \"accept\"}} or {{dialog: \"dismiss\"}}",
                    d["type"].as_str().unwrap_or(""),
                    d["message"].as_str().unwrap_or("")
                )],
                scroll: Value::Null,
            });
        }
        let v = self
            .js(
                tab,
                &format!(
                    "B.snapshot({{max: {}, full: {full}}})",
                    if full { 3000 } else { 400 }
                ),
            )
            .await?;
        let lines: Vec<String> = v["lines"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|l| l.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let id = self.tab_id(tab);
        let mut s = self.shared.lock().unwrap();
        if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
            t.next_ref = v["seq"].as_u64().unwrap_or(t.next_ref);
            t.url = v["url"].as_str().unwrap_or("").to_string();
            t.title = v["title"].as_str().unwrap_or("").to_string();
            // Refs are never reused in a tab, so names stay valid for stale-ref recovery.
            if t.names.len() > 20_000 {
                t.names.clear();
            }
            let re = regex::Regex::new(r#"^\s*\[(e\d+)\] (\S+) "((?:[^"\\]|\\.)*)""#).unwrap();
            for l in &lines {
                if let Some(c) = re.captures(l) {
                    t.names
                        .insert(c[1].to_string(), (c[2].to_string(), c[3].to_string()));
                }
            }
            t.lines = lines.clone();
        }
        Ok(Snapshot {
            url: v["url"].as_str().unwrap_or("").into(),
            title: v["title"].as_str().unwrap_or("").into(),
            lines,
            scroll: v["scroll"].clone(),
        })
    }

    fn open_dialog(&self, tab: Option<u32>) -> Option<Value> {
        let s = self.shared.lock().unwrap();
        let id = tab.unwrap_or(s.current);
        s.tabs
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.dialog.clone())
            .filter(|d| d["open"] == true)
    }

    pub fn current_url(&self, tab: Option<u32>) -> String {
        let s = self.shared.lock().unwrap();
        let id = tab.unwrap_or(s.current);
        s.tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.url.clone())
            .unwrap_or_default()
    }

    /// Waits for the page to settle: navigation done, no page or API requests in flight for a
    /// moment, and the DOM quiet. Decides gated requests as they arrive.
    async fn settle(&self, tab: Option<u32>, gate: &mut GateCtx<'_>) -> Result<()> {
        let id = self.tab_id(tab);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut idle_since: Option<Instant> = None;
        loop {
            while let Ok(p) = gate.rx.try_recv() {
                self.decide(p, gate).await;
            }
            if self.open_dialog(tab).is_some() {
                return Ok(());
            }
            let busy = {
                let s = self.shared.lock().unwrap();
                s.tabs.iter().find(|t| t.id == id).map(|t| {
                    // Long-polling requests don't count after a few seconds.
                    t.loading
                        || t.inflight
                            .values()
                            .any(|at| at.elapsed() < Duration::from_secs(3))
                })
            };
            match busy {
                None => return Ok(()), // the tab closed
                Some(true) => idle_since = None,
                Some(false) => {
                    let since = *idle_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_millis(250) {
                        // DOM quiet, while still deciding gated requests.
                        let quiet = self.js(tab, "B.quiet(150, 1500)");
                        tokio::pin!(quiet);
                        loop {
                            tokio::select! {
                                _ = &mut quiet => break,
                                Some(p) = gate.rx.recv() => self.decide(p, gate).await,
                            }
                        }
                        let still_idle = {
                            let s = self.shared.lock().unwrap();
                            s.tabs.iter().find(|t| t.id == id).is_some_and(|t| {
                                !t.loading
                                    && t.inflight
                                        .values()
                                        .all(|at| at.elapsed() >= Duration::from_secs(3))
                            })
                        };
                        if still_idle {
                            return Ok(());
                        }
                        idle_since = None;
                    }
                }
            }
            if Instant::now() > deadline {
                return Ok(()); // a busy page; report what's there
            }
            tokio::select! {
                Some(p) = gate.rx.recv() => self.decide(p, gate).await,
                _ = tokio::time::sleep(Duration::from_millis(40)) => {}
            }
        }
    }

    /// Asks the gate about one state-changing request, then lets it go or blocks it.
    async fn decide(&self, p: Paused, gate: &mut GateCtx<'_>) {
        let origin = origin_of(&p.url);
        let (effect, target, title) = if p.effect == Effect::Fetch {
            (
                Effect::Fetch,
                p.url.clone(),
                format!("Open {origin} (a service on this computer or network)"),
            )
        } else {
            (
                Effect::Send,
                origin.clone(),
                format!(
                    "Let the agent submit data to {} ({} {})",
                    host_of(&p.url),
                    p.method,
                    p.kind.to_lowercase()
                ),
            )
        };
        let gk = gate.gk.clone();
        let decision =
            tokio::task::spawn_blocking(move || gk.authorize(effect, &target, &title)).await;
        let allowed = matches!(decision, Ok(Ok(_)));
        if allowed {
            self.cdp.send(
                Some(&p.session),
                "Fetch.continueRequest",
                json!({"requestId": p.id}),
            );
            gate.sent.push(format!("{} {}", p.method, p.url));
        } else {
            self.cdp.send(
                Some(&p.session),
                "Fetch.failRequest",
                json!({"requestId": p.id, "errorReason": "BlockedByClient"}),
            );
            let why = match decision {
                Ok(Err(e)) => format!("{e:#}"),
                _ => "refused".into(),
            };
            gate.blocked
                .push(format!("{} {} blocked: {why}", p.method, origin));
        }
        let _ = p.body;
    }

    /// Navigates the tab, inside the gate.
    pub async fn goto(&self, tab: Option<u32>, url: &str, gk: &Gatekeeper) -> Result<ActResult> {
        self.act(tab, &[json!({"goto": url})], &Value::Null, gk)
            .await
    }

    /// Runs actions in order, each with waiting, retries and recovery; then checks `expect`.
    pub async fn act(
        &self,
        tab: Option<u32>,
        actions: &[Value],
        expect: &Value,
        gk: &Gatekeeper,
    ) -> Result<ActResult> {
        let _op = self.op.lock().await;
        self.touch();
        if let Some(t) = tab {
            self.switch(t)?;
        }
        let tab = Some(self.tab_id(tab));
        // A baseline for the diff, if this tab has none yet.
        if self
            .shared
            .lock()
            .unwrap()
            .tabs
            .iter()
            .find(|t| Some(t.id) == tab)
            .is_none_or(|t| t.lines.is_empty())
        {
            let _ = self.snapshot(tab, false).await;
        }
        let (before_lines, before_url, tabs_before) = {
            let s = self.shared.lock().unwrap();
            let t = s.tabs.iter().find(|t| Some(t.id) == tab);
            (
                t.map(|t| t.lines.clone()).unwrap_or_default(),
                t.map(|t| t.url.clone()).unwrap_or_default(),
                s.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            )
        };
        let downloads_before = self.shared.lock().unwrap().downloads.len();
        let (tx, rx) = mpsc::unbounded_channel();
        self.shared.lock().unwrap().gate = Some(tx);
        let mut gate = GateCtx {
            gk,
            rx,
            sent: vec![],
            blocked: vec![],
        };
        let mut done = Vec::new();
        let mut failed: Option<Value> = None;
        for (i, action) in actions.iter().enumerate() {
            let started = Instant::now();
            let url_before = self.current_url(tab);
            let mut outcome = self.one(tab, action, &mut gate).await;
            if outcome.is_ok()
                && let Err(e) = self.settle(tab, &mut gate).await
            {
                outcome = Err(e);
            }
            let step = json!({
                "agent": self.agent,
                "tab": tab,
                "url": url_before,
                "action": outcome.as_ref().map(|d| d.clone()).unwrap_or_else(|_| action.clone()),
                "ok": outcome.is_ok(),
                "error": outcome.as_ref().err().map(|e| format!("{e:#}")),
                "urlAfter": self.current_url(tab),
                "ms": started.elapsed().as_millis() as u64,
            });
            gk.journal.append(&gk.session, "browser.step", step)?;
            match outcome {
                Ok(d) => done.push(d),
                Err(e) => {
                    failed =
                        Some(json!({ "index": i, "action": action, "error": format!("{e:#}") }));
                    break;
                }
            }
        }
        self.shared.lock().unwrap().gate = None;
        // Anything still waiting for a decision is decided before we return.
        while let Ok(p) = gate.rx.try_recv() {
            self.decide(p, &mut gate).await;
        }
        // With a dialog open the page can't be read; report the dialog and leave the page as is.
        let snap = if self.open_dialog(tab).is_some() {
            Snapshot {
                url: self.current_url(tab),
                title: String::new(),
                lines: before_lines.clone(),
                scroll: Value::Null,
            }
        } else {
            self.snapshot(tab, false).await?
        };
        let mut checks = Vec::new();
        if failed.is_none() && !expect.is_null() {
            checks = self.verify(tab, expect, &snap).await?;
        }
        let navigated = snap.url != before_url && !snap.url.is_empty();
        let (changes, total) = diff(&before_lines, &snap.lines, 80);
        let full = navigated || total > (snap.lines.len().max(before_lines.len()) * 6 / 10).max(40);
        let new_tabs: Vec<Value> = self
            .tabs()
            .into_iter()
            .filter(|t| !tabs_before.contains(&(t["tab"].as_u64().unwrap_or(0) as u32)))
            .collect();
        let downloads: Vec<Value> = {
            let s = self.shared.lock().unwrap();
            s.downloads[downloads_before..].to_vec()
        };
        let dialog = self
            .shared
            .lock()
            .unwrap()
            .tabs
            .iter()
            .find(|t| Some(t.id) == tab)
            .and_then(|t| t.dialog.clone());
        if let Some(d) = &dialog
            && d["open"] == false
        {
            // Reported once.
            let mut s = self.shared.lock().unwrap();
            if let Some(t) = s.tabs.iter_mut().find(|t| Some(t.id) == tab) {
                t.dialog = None;
            }
        }
        let ok =
            failed.is_none() && checks.iter().all(|c| c["ok"] == true) && gate.blocked.is_empty();
        Ok(ActResult {
            ok,
            done,
            failed,
            checks,
            url: snap.url,
            title: snap.title,
            navigated,
            full,
            changes,
            total,
            snapshot: snap.lines,
            new_tabs,
            downloads,
            dialog,
            sent: gate.sent,
            blocked: gate.blocked,
        })
    }

    /// Verifies an expected state after actions: url, title, text present or gone, a ref visible.
    async fn verify(
        &self,
        tab: Option<u32>,
        expect: &Value,
        snap: &Snapshot,
    ) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let body = self
            .js(tab, "B.text()")
            .await?
            .as_str()
            .unwrap_or("")
            .to_lowercase();
        let check = |what: String, ok: bool| json!({ "check": what, "ok": ok });
        if let Some(u) = expect["url"].as_str() {
            let ok = snap.url.contains(u) || crate::policy::glob(u, &snap.url);
            out.push(check(format!("url ~ {u} (is {})", snap.url), ok));
        }
        if let Some(t) = expect["title"].as_str() {
            out.push(check(
                format!("title ~ {t}"),
                snap.title.to_lowercase().contains(&t.to_lowercase()),
            ));
        }
        for t in expect["text"]
            .as_str()
            .map(|s| vec![s.to_string()])
            .or_else(|| {
                expect["text"].as_array().map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
            })
            .unwrap_or_default()
        {
            out.push(check(
                format!("text \"{t}\" present"),
                body.contains(&t.to_lowercase()),
            ));
        }
        if let Some(t) = expect["gone"].as_str() {
            let gone = if t.starts_with('e') && t[1..].chars().all(|c| c.is_ascii_digit()) {
                !snap.lines.iter().any(|l| l.contains(&format!("[{t}]")))
            } else {
                !body.contains(&t.to_lowercase())
            };
            out.push(check(format!("\"{t}\" gone"), gone));
        }
        if let Some(r) = expect["visible"].as_str() {
            out.push(check(
                format!("{r} visible"),
                snap.lines.iter().any(|l| l.contains(&format!("[{r}]"))),
            ));
        }
        Ok(out)
    }

    /// Resolves a target to a live ref: a ref, recovered if stale; or a description.
    async fn resolve(&self, tab: Option<u32>, target: &Value) -> Result<String> {
        if let Some(r) = target.as_str() {
            let alive = self
                .js(tab, &format!("!!B.el({})", json!(r)))
                .await?
                .as_bool()
                == Some(true);
            if alive {
                return Ok(r.to_string());
            }
            // Stale: the page re-rendered. Find the element with the same role and name.
            let id = self.tab_id(tab);
            let known = {
                let s = self.shared.lock().unwrap();
                s.tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.names.get(r).cloned())
            };
            if let Some((role, name)) = known {
                let found = self
                    .js(
                        tab,
                        &format!("B.find({})", json!({"role": role, "name": name})),
                    )
                    .await?;
                if let Some(new) = found.as_str() {
                    let mut s = self.shared.lock().unwrap();
                    if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                        t.names.insert(new.to_string(), (role, name));
                    }
                    return Ok(new.to_string());
                }
            }
            bail!("{r} is no longer on the page; take a new snapshot");
        }
        // By text or description: wait for it to appear, like a ref waits to be ready.
        let deadline = Instant::now() + ACTIONABLE;
        if let Some(text) = target.get("text").and_then(|t| t.as_str()) {
            loop {
                let found = self
                    .js(tab, &format!("B.findText({})", json!(text)))
                    .await?;
                if let Some(r) = found["ref"].as_str() {
                    return Ok(r.to_string());
                }
                if Instant::now() > deadline {
                    bail!("nothing on the page matches \"{text}\"");
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        if target.is_object() {
            loop {
                let found = self.js(tab, &format!("B.find({target})")).await?;
                if let Some(r) = found.as_str() {
                    return Ok(r.to_string());
                }
                if Instant::now() > deadline {
                    bail!(
                        "couldn't find {} \"{}\" on the page",
                        target["role"].as_str().unwrap_or("element"),
                        target["name"].as_str().unwrap_or("")
                    );
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        bail!("say which element: a ref such as \"e12\", or {{text: \"Sign in\"}}")
    }

    /// Waits until a ref can be acted on and returns where to click. If the page replaces the
    /// element meanwhile (a re-render), it follows the replacement by role and name.
    async fn actionable(&self, tab: Option<u32>, r: &str) -> Result<Value> {
        let deadline = Instant::now() + ACTIONABLE;
        let mut prev: Option<(f64, f64)> = None;
        let mut r = r.to_string();
        loop {
            let b = self.js(tab, &format!("B.box({})", json!(r))).await?;
            if b["stale"] == true {
                r = match self.resolve(tab, &json!(r)).await {
                    Ok(next) => next,
                    Err(_) if Instant::now() < deadline => {
                        tokio::time::sleep(Duration::from_millis(40)).await;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                continue;
            }
            let at = (
                b["x"].as_f64().unwrap_or(0.0),
                b["y"].as_f64().unwrap_or(0.0),
            );
            let stable = prev.is_some_and(|p| (p.0 - at.0).abs() < 1.0 && (p.1 - at.1).abs() < 1.0);
            if b["visible"] == true && b["enabled"] == true && b["covered"] == false && stable {
                return Ok(b);
            }
            prev = Some(at);
            let last = b;
            if Instant::now() > deadline {
                let why = if last["visible"] != true {
                    "isn't visible".to_string()
                } else if last["enabled"] != true {
                    "is disabled".to_string()
                } else if last["covered"] == true {
                    format!(
                        "is covered by \"{}\"",
                        last["cover"].as_str().unwrap_or("something")
                    )
                } else {
                    "keeps moving".to_string()
                };
                bail!("{r} {why}");
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    /// Whether a dialog (confirm, prompt) is open in this session's tab.
    fn dialog_open(&self, session: &str) -> bool {
        let s = self.shared.lock().unwrap();
        s.tabs
            .iter()
            .any(|t| t.session == session && t.dialog.as_ref().is_some_and(|d| d["open"] == true))
    }

    /// Runs a command that a page dialog could block (input events, page scripts): if a dialog
    /// opens meanwhile, stop waiting; the dialog is reported to the agent instead.
    async fn guarded(
        &self,
        session: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let call = self
            .cdp
            .call_timeout(Some(session), method, params, timeout);
        tokio::pin!(call);
        loop {
            tokio::select! {
                r = &mut call => return r,
                _ = tokio::time::sleep(Duration::from_millis(25)) => {
                    if self.dialog_open(session) {
                        return Ok(json!({"dialog": true}));
                    }
                }
            }
        }
    }

    async fn mouse(
        &self,
        session: &str,
        kind: &str,
        x: f64,
        y: f64,
        button: &str,
        clicks: i64,
    ) -> Result<()> {
        self.guarded(
            session,
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": clicks}),
            Duration::from_secs(30),
        )
        .await?;
        Ok(())
    }

    async fn click_at(&self, session: &str, x: f64, y: f64, clicks: i64) -> Result<()> {
        self.mouse(session, "mouseMoved", x, y, "none", 0).await?;
        self.mouse(session, "mousePressed", x, y, "left", clicks)
            .await?;
        if self.dialog_open(session) {
            return Ok(());
        }
        self.mouse(session, "mouseReleased", x, y, "left", clicks)
            .await
    }

    async fn press(&self, session: &str, combo: &str) -> Result<()> {
        let parts: Vec<&str> = combo.split('+').collect();
        let (mods, key) = parts.split_at(parts.len() - 1);
        let mut modifiers = 0;
        for m in mods {
            modifiers |= match m.to_lowercase().as_str() {
                "alt" => 1,
                "control" | "ctrl" => 2,
                "meta" | "cmd" | "command" => 4,
                "shift" => 8,
                _ => 0,
            };
        }
        let (key, code, vk, text) = key_info(key[0]);
        let mut down = json!({"type": if text.is_some() && modifiers & 6 == 0 { "keyDown" } else { "rawKeyDown" }, "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers});
        if let Some(t) = &text
            && modifiers & 6 == 0
        {
            down["text"] = json!(t);
        }
        self.guarded(
            session,
            "Input.dispatchKeyEvent",
            down,
            Duration::from_secs(30),
        )
        .await?;
        if !self.dialog_open(session) {
            self.guarded(session, "Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers}), Duration::from_secs(30)).await?;
        }
        Ok(())
    }

    /// One action with bounded retries. Returns the action as recorded (with its target
    /// described, so a replay can find the element again).
    async fn one(&self, tab: Option<u32>, action: &Value, gate: &mut GateCtx<'_>) -> Result<Value> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            match self.one_try(tab, action, gate).await {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let msg = format!("{e:#}");
                    let transient = msg.contains("stale")
                        || msg.contains("covered")
                        || msg.contains("keeps moving")
                        || msg.contains("isn't visible")
                        || msg.contains("Cannot find context");
                    if !transient || attempt >= RETRIES {
                        return Err(e);
                    }
                    let _ = self.settle(tab, gate).await;
                    tokio::time::sleep(Duration::from_millis(150 * attempt as u64)).await;
                }
            }
        }
    }

    async fn one_try(&self, tab: Option<u32>, a: &Value, gate: &mut GateCtx<'_>) -> Result<Value> {
        let session = self.session(tab)?;
        let target_of = |k: &str| a.get(k).cloned();
        if let Some(url) = a["goto"].as_str() {
            let r = self
                .cdp
                .call(Some(&session), "Page.navigate", json!({"url": url}))
                .await?;
            if let Some(err) = r["errorText"].as_str() {
                if err.contains("BLOCKED_BY_CLIENT") {
                    bail!("{url} is blocked by policy.toml");
                }
                bail!("couldn't open {url}: {err}");
            }
            {
                let mut s = self.shared.lock().unwrap();
                if let Some(t) = s.tabs.iter_mut().find(|t| t.session == session) {
                    t.loading = true;
                }
            }
            return Ok(json!({"goto": url}));
        }
        if a.get("back").is_some() || a.get("forward").is_some() {
            let dir = if a.get("back").is_some() { -1 } else { 1 };
            self.js(tab, &format!("history.go({dir})")).await?;
            return Ok(a.clone());
        }
        if let Some(key) = a["press"].as_str() {
            self.press(&session, key).await?;
            return Ok(a.clone());
        }
        if let Some(ms) = a["wait"].as_u64() {
            tokio::time::sleep(Duration::from_millis(ms.min(30_000))).await;
            return Ok(a.clone());
        }
        if let Some(text) = a["waitFor"].as_str() {
            let deadline =
                Instant::now() + Duration::from_secs(a["timeout"].as_u64().unwrap_or(15));
            loop {
                let body = self
                    .js(tab, "B.text()")
                    .await?
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase();
                if body.contains(&text.to_lowercase()) {
                    return Ok(a.clone());
                }
                if Instant::now() > deadline {
                    bail!("\"{text}\" didn't appear");
                }
                while let Ok(p) = gate.rx.try_recv() {
                    self.decide(p, gate).await;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
        if let Some(choice) = a["dialog"].as_str() {
            let mut params = json!({"accept": choice == "accept"});
            if let Some(t) = a["text"].as_str() {
                params["promptText"] = json!(t);
            }
            self.cdp
                .call(Some(&session), "Page.handleJavaScriptDialog", params)
                .await?;
            return Ok(a.clone());
        }
        if let Some(pt) = a["clickAt"].as_array() {
            // Points from the last screenshot, mapped back to the page.
            let (x, y) = (
                pt.first().and_then(|v| v.as_f64()).unwrap_or(0.0),
                pt.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0),
            );
            let shot = {
                let s = self.shared.lock().unwrap();
                s.tabs
                    .iter()
                    .find(|t| t.session == session)
                    .and_then(|t| t.shot)
            };
            let (scale, ox, oy) = shot.unwrap_or((1.0, 0.0, 0.0));
            self.click_at(&session, ox + x / scale, oy + y / scale, 1)
                .await?;
            return Ok(a.clone());
        }
        if let Some(dir) = a["scroll"].as_str()
            && matches!(dir, "up" | "down" | "top" | "bottom")
        {
            let js = match dir {
                "up" => "scrollBy(0, -innerHeight * 0.8)",
                "down" => "scrollBy(0, innerHeight * 0.8)",
                "top" => "scrollTo(0, 0)",
                _ => "scrollTo(0, document.documentElement.scrollHeight)",
            };
            self.js(tab, js).await?;
            return Ok(a.clone());
        }
        // Element actions.
        let (verb, target) = [
            "click", "dblclick", "hover", "type", "fill", "select", "check", "uncheck", "upload",
            "scroll", "focus",
        ]
        .iter()
        .find_map(|v| target_of(v).map(|t| (*v, t)))
        .ok_or_else(|| anyhow!("unknown action {a}; see help(\"browser\")"))?;
        // `type: ["e4", "text"]` or `{type: "e4", text: "…"}`.
        let (target, value) = match &target {
            Value::Array(parts) if parts.len() >= 2 => (parts[0].clone(), parts[1].clone()),
            t => (
                t.clone(),
                a.get("text")
                    .or(a.get("value"))
                    .or(a.get("files"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
        };
        let r = match self.resolve(tab, &target).await {
            Ok(r) => r,
            Err(e) => bail!("{e:#}"),
        };
        let desc = self.js(tab, &format!("B.describe({})", json!(r))).await?;
        let recorded = |extra: Value| {
            let mut v = serde_json::Map::new();
            v.insert(verb.to_string(), json!(r));
            v.insert("target".into(), desc.clone());
            if !extra.is_null() {
                v.insert("value".into(), extra);
            }
            for flag in ["submit", "enter", "append"] {
                if a[flag] == true {
                    v.insert(flag.into(), json!(true));
                }
            }
            Value::Object(v)
        };
        match verb {
            "scroll" | "focus" => {
                self.js(tab, &format!("B.box({})", json!(r))).await?;
                if verb == "focus" {
                    self.js(tab, &format!("B.el({}).focus()", json!(r))).await?;
                }
                Ok(recorded(Value::Null))
            }
            "click" | "dblclick" | "hover" => {
                let b = self.actionable(tab, &r).await.map_err(|e| {
                    if e.to_string() == "stale" {
                        anyhow!("stale: {r}")
                    } else {
                        e
                    }
                })?;
                let (x, y) = (
                    b["x"].as_f64().unwrap_or(0.0),
                    b["y"].as_f64().unwrap_or(0.0),
                );
                match verb {
                    "hover" => self.mouse(&session, "mouseMoved", x, y, "none", 0).await?,
                    "dblclick" => {
                        self.click_at(&session, x, y, 1).await?;
                        self.click_at(&session, x, y, 2).await?
                    }
                    _ => self.click_at(&session, x, y, 1).await?,
                }
                Ok(recorded(Value::Null))
            }
            "check" | "uncheck" => {
                let want = verb == "check";
                let is = self.js(tab, &format!("(() => {{ const e = B.el({}); return e.checked ?? e.getAttribute('aria-checked') === 'true'; }})()", json!(r))).await?;
                if is.as_bool() != Some(want) {
                    let b = self.actionable(tab, &r).await?;
                    self.click_at(
                        &session,
                        b["x"].as_f64().unwrap_or(0.0),
                        b["y"].as_f64().unwrap_or(0.0),
                        1,
                    )
                    .await?;
                }
                Ok(recorded(Value::Null))
            }
            "type" | "fill" => {
                let text = value
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| value.to_string());
                let b = self.actionable(tab, &r).await?;
                if b["editable"] != true {
                    bail!("{r} isn't a text field");
                }
                self.click_at(
                    &session,
                    b["x"].as_f64().unwrap_or(0.0),
                    b["y"].as_f64().unwrap_or(0.0),
                    1,
                )
                .await?;
                let clear = a["append"] != true;
                self.js(tab, &format!("B.prepareType({}, {clear})", json!(r)))
                    .await?;
                if clear {
                    self.press(&session, "Delete").await?;
                }
                self.cdp
                    .call(Some(&session), "Input.insertText", json!({"text": text}))
                    .await?;
                if a["submit"] == true || a["enter"] == true {
                    self.press(&session, "Enter").await?;
                }
                // Secrets and passwords are recorded as placeholders only.
                let shown = if b["type"] == "password" || a["secret"] == true {
                    json!("•••")
                } else {
                    json!(a["recordAs"].as_str().unwrap_or(&text))
                };
                Ok(recorded(shown))
            }
            "select" => {
                let res = self
                    .js(tab, &format!("B.select({}, {})", json!(r), value))
                    .await?;
                if let Some(e) = res["error"].as_str() {
                    bail!("{e}");
                }
                if res["stale"] == true {
                    bail!("stale: {r}");
                }
                Ok(recorded(value))
            }
            "upload" => {
                let files: Vec<String> = match &value {
                    Value::String(s) => vec![s.clone()],
                    Value::Array(a) => a
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect(),
                    _ => bail!("upload needs file paths"),
                };
                let obj = self
                    .cdp
                    .call(Some(&session), "Runtime.evaluate", json!({"expression": format!("window.__bn && window.__bn.el({})", json!(r))}))
                    .await?;
                let object = obj["result"]["objectId"]
                    .as_str()
                    .ok_or_else(|| anyhow!("{r} is gone"))?;
                self.cdp
                    .call(
                        Some(&session),
                        "DOM.setFileInputFiles",
                        json!({"files": files, "objectId": object}),
                    )
                    .await?;
                Ok(recorded(json!(
                    files
                        .iter()
                        .map(|f| Path::new(f)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default())
                        .collect::<Vec<_>>()
                )))
            }
            _ => unreachable!(),
        }
    }

    /// A screenshot of the viewport (with ref labels drawn on elements) or of one element.
    pub async fn screenshot(
        &self,
        tab: Option<u32>,
        r: Option<&str>,
        marks: bool,
    ) -> Result<(Vec<u8>, u32, u32, f64)> {
        self.touch();
        let session = self.session(tab)?;
        let geo = self
            .js(
                tab,
                "({x: scrollX, y: scrollY, w: innerWidth, h: innerHeight})",
            )
            .await?;
        let (sx, sy) = (
            geo["x"].as_f64().unwrap_or(0.0),
            geo["y"].as_f64().unwrap_or(0.0),
        );
        let (mut cx, mut cy, mut cw, mut ch) = (
            0.0,
            0.0,
            geo["w"].as_f64().unwrap_or(1280.0),
            geo["h"].as_f64().unwrap_or(900.0),
        );
        if let Some(r) = r {
            let b = self.js(tab, &format!("B.box({})", json!(r))).await?;
            if b["stale"] == true {
                bail!("{r} is no longer on the page");
            }
            let pad = 24.0;
            cx = (b["x"].as_f64().unwrap_or(0.0) - b["w"].as_f64().unwrap_or(0.0) / 2.0 - pad)
                .max(0.0);
            cy = (b["y"].as_f64().unwrap_or(0.0) - b["h"].as_f64().unwrap_or(0.0) / 2.0 - pad)
                .max(0.0);
            cw = (b["w"].as_f64().unwrap_or(0.0) + 2.0 * pad).min(cw);
            ch = (b["h"].as_f64().unwrap_or(0.0) + 2.0 * pad).min(ch);
        }
        if marks && r.is_none() {
            self.js(tab, MARKS_ON).await?;
        }
        // Keep images small: at most 1024 pixels wide.
        let scale = (1024.0 / cw).min(1.0);
        let shot = self
            .cdp
            .call(Some(&session), "Page.captureScreenshot", json!({"format": "jpeg", "quality": 60, "clip": {"x": cx + sx, "y": cy + sy, "width": cw, "height": ch, "scale": scale}}))
            .await;
        if marks && r.is_none() {
            let _ = self
                .js(
                    tab,
                    "document.querySelectorAll('[data-bn-mark]').forEach(e => e.remove())",
                )
                .await;
        }
        let data = shot?["data"].as_str().unwrap_or("").to_string();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
        {
            let mut s = self.shared.lock().unwrap();
            if let Some(t) = s.tabs.iter_mut().find(|t| t.session == session) {
                t.shot = Some((scale, cx, cy));
            }
        }
        Ok((bytes, (cw * scale) as u32, (ch * scale) as u32, scale))
    }

    pub async fn extract(&self, tab: Option<u32>, what: &Value) -> Result<Value> {
        self.touch();
        match what {
            Value::String(s) if s == "table" || s == "tables" => self.js(tab, "B.tables()").await,
            Value::String(s) if s == "links" => self.js(tab, "B.links()").await,
            Value::String(s) if s == "text" => self.js(tab, "B.text()").await,
            Value::String(r) if r.starts_with('e') => {
                self.js(tab, &format!("B.text({})", json!(r))).await
            }
            Value::String(sel) => {
                self.js(tab, &format!("B.query({}, null)", json!(sel)))
                    .await
            }
            Value::Object(o) => {
                let sel = o
                    .get("selector")
                    .and_then(|s| s.as_str())
                    .context("extract needs {selector, fields?}")?;
                self.js(
                    tab,
                    &format!(
                        "B.query({}, {})",
                        json!(sel),
                        o.get("fields").cloned().unwrap_or(Value::Null)
                    ),
                )
                .await
            }
            _ => bail!(
                "extract \"table\", \"links\", \"text\", a ref, a CSS selector, or {{selector, fields}}"
            ),
        }
    }

    pub async fn find(&self, tab: Option<u32>, text: &str) -> Result<Value> {
        let found = self
            .js(tab, &format!("B.findText({})", json!(text)))
            .await?;
        // Remember what it is, so the ref can be found again if the page re-renders.
        if let (Some(r), Some(role), Some(name)) = (
            found["ref"].as_str(),
            found["role"].as_str(),
            found["name"].as_str(),
        ) {
            let id = self.tab_id(tab);
            let mut s = self.shared.lock().unwrap();
            if let Some(t) = s.tabs.iter_mut().find(|t| t.id == id) {
                t.names
                    .insert(r.to_string(), (role.to_string(), name.to_string()));
            }
        }
        Ok(found)
    }

    pub fn downloads(&self) -> Vec<Value> {
        self.shared.lock().unwrap().downloads.clone()
    }
}

const MARKS_ON: &str = r#"(() => {
  const s = B.snapshot({max: 3000});
  for (const line of s.lines) {
    const m = line.match(/\[(e\d+)\]/);
    if (!m) continue;
    const el = B.el(m[1]);
    if (!el) continue;
    const r = el.getBoundingClientRect();
    if (r.bottom < 0 || r.top > innerHeight || r.width === 0) continue;
    const tag = document.createElement('div');
    tag.setAttribute('data-bn-mark', '');
    tag.textContent = m[1];
    tag.style.cssText = `position:fixed;left:${r.left}px;top:${Math.max(0, r.top - 14)}px;z-index:2147483647;font:bold 11px monospace;background:#ffd400;color:#000;padding:0 2px;border:1px solid #000;pointer-events:none`;
    document.documentElement.appendChild(tag);
    const box = document.createElement('div');
    box.setAttribute('data-bn-mark', '');
    box.style.cssText = `position:fixed;left:${r.left}px;top:${r.top}px;width:${r.width}px;height:${r.height}px;outline:2px solid #ffd400;z-index:2147483646;pointer-events:none`;
    document.documentElement.appendChild(box);
  }
  return true;
})()"#;

pub struct Snapshot {
    pub url: String,
    pub title: String,
    pub lines: Vec<String>,
    pub scroll: Value,
}

impl Snapshot {
    /// What the model reads: the page in a few hundred tokens.
    pub fn view(&self, tab: u32, tabs: usize) -> String {
        let mut s = format!("page: {} — {}", self.title, self.url);
        if tabs > 1 {
            s.push_str(&format!("  [tab {tab} of {tabs}]"));
        }
        if let (Some(y), Some(h), Some(v)) = (
            self.scroll["y"].as_f64(),
            self.scroll["height"].as_f64(),
            self.scroll["viewport"].as_f64(),
        ) && h > v * 1.5
        {
            s.push_str(&format!(
                "  (scrolled {}%)",
                ((y + v) / h * 100.0).min(100.0) as u32
            ));
        }
        for l in &self.lines {
            s.push('\n');
            s.push_str(l);
        }
        s
    }
}

pub struct GateCtx<'a> {
    pub gk: &'a Gatekeeper,
    rx: mpsc::UnboundedReceiver<Paused>,
    pub sent: Vec<String>,
    pub blocked: Vec<String>,
}

pub struct ActResult {
    pub ok: bool,
    pub done: Vec<Value>,
    pub failed: Option<Value>,
    pub checks: Vec<Value>,
    pub url: String,
    pub title: String,
    pub navigated: bool,
    /// Too much changed for a diff to help: the view is a fresh snapshot.
    pub full: bool,
    pub changes: Vec<String>,
    pub total: usize,
    pub snapshot: Vec<String>,
    pub new_tabs: Vec<Value>,
    pub downloads: Vec<Value>,
    pub dialog: Option<Value>,
    pub sent: Vec<String>,
    pub blocked: Vec<String>,
}

impl ActResult {
    /// The compact text the model reads after acting: what happened and what changed.
    pub fn view(&self) -> String {
        let mut s = String::new();
        s.push_str(if self.ok { "✓ " } else { "✗ " });
        s.push_str(&format!(
            "{} action{}",
            self.done.len(),
            if self.done.len() == 1 { "" } else { "s" }
        ));
        if let Some(f) = &self.failed {
            s.push_str(&format!(
                "; step {} failed: {}",
                f["index"].as_u64().unwrap_or(0) + 1,
                f["error"].as_str().unwrap_or("")
            ));
        }
        for c in &self.checks {
            s.push_str(&format!(
                "\n{} expect {}",
                if c["ok"] == true { "✓" } else { "✗" },
                c["check"].as_str().unwrap_or("")
            ));
        }
        for b in &self.blocked {
            s.push_str(&format!("\n✗ {b}"));
        }
        if let Some(d) = &self.dialog {
            s.push_str(&format!(
                "\ndialog ({}): {}{}",
                d["type"].as_str().unwrap_or(""),
                d["message"].as_str().unwrap_or(""),
                if d["open"] == true {
                    " — answer with {dialog: \"accept\"} or {dialog: \"dismiss\"}"
                } else {
                    " (accepted)"
                }
            ));
        }
        for t in &self.new_tabs {
            s.push_str(&format!(
                "\nnew tab {}: {}",
                t["tab"],
                t["url"].as_str().unwrap_or("")
            ));
        }
        for d in &self.downloads {
            s.push_str(&format!(
                "\ndownload: {} ({})",
                d["file"].as_str().unwrap_or(""),
                d["state"].as_str().unwrap_or("")
            ));
        }
        if self.full {
            s.push_str(&format!("\npage: {} — {}", self.title, self.url));
            for l in &self.snapshot {
                s.push('\n');
                s.push_str(l);
            }
        } else if self.changes.is_empty() {
            s.push_str("\n(no visible change)");
        } else {
            s.push_str(&format!("\nchanges on {}:", self.url));
            for l in &self.changes {
                s.push('\n');
                s.push_str(l);
            }
            if self.total > self.changes.len() {
                s.push_str(&format!(
                    "\n… {} more changes (browser.snapshot())",
                    self.total - self.changes.len()
                ));
            }
        }
        s
    }

    pub fn json(&self) -> Value {
        json!({
            "ok": self.ok,
            "url": self.url,
            "title": self.title,
            "view": self.view(),
            "failed": self.failed,
            "checks": self.checks,
            "downloads": self.downloads,
            "newTabs": self.new_tabs,
            "blocked": self.blocked,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_keep_order_and_count_duplicates() {
        let a: Vec<String> = ["# Cart", "[e1] button \"Add\"", "text: Total 0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let b: Vec<String> = [
            "# Cart",
            "[e1] button \"Add\"",
            "text: Total 1",
            "[e9] button \"Checkout\"",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (d, n) = diff(&a, &b, 10);
        assert_eq!(n, 3);
        assert_eq!(
            d,
            vec![
                "+ text: Total 1",
                "+ [e9] button \"Checkout\"",
                "- text: Total 0"
            ]
        );
    }

    #[test]
    fn keys_and_origins() {
        assert_eq!(key_info("Enter").2, 13);
        assert_eq!(key_info("a").1, "KeyA");
        assert_eq!(
            origin_of("https://shop.example.com/cart?x=1"),
            "https://shop.example.com"
        );
    }
}
