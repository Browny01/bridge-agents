//! Agent Link: lets always-on agents that Bridge cannot call (Grok Bot, OpenAI Dots, Meta's Muse
//! app) check in to Bridge over MCP. None of them has a public API for sending them a message, but
//! each can use a custom remote MCP connector. Agent Link is that connector.
//!
//! * MCP Streamable HTTP at `POST /mcp` on its own listener (default `127.0.0.1:9151`). Off by
//!   default; it only binds loopback addresses. The Bridge app turns it on and off at runtime (the
//!   choice is saved in `<home>/agent-link/settings.json`, which wins over `[agent_link] enabled`
//!   in runtime.toml). The listener is reached from the cloud over public HTTPS: the app can start
//!   a free Cloudflare quick tunnel for it (see `tunnel.rs`) or take an address from a tunnel the
//!   owner already runs.
//! * One random bearer token per platform. Only a SHA-256 hash is stored (owner-only file under
//!   `<home>/secrets/`), compared in constant time; tokens can be rotated or revoked.
//! * Rate-limited per platform, with a global limit on failed sign-ins; bodies of at most 64 KiB.
//! * Four tools, none of which runs commands or reads files: `bridge_inbox`, `bridge_reply`,
//!   `bridge_post`, `bridge_status`. They only move text between the linked agent and you.
//!
//! The Bridge app reads and writes the queue through the owner API on the runtime port
//! (`/link/...`, authorized by the pairing token), never through the public listener.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Platforms that can link, as (id, display name).
pub const PLATFORMS: &[(&str, &str)] = &[
    ("grok-bot", "Grok Bot"),
    ("openai-dots", "OpenAI Dots"),
    ("muse-app", "Muse"),
];
/// MCP protocol revisions Agent Link answers, newest first.
pub const MCP_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
pub const BODY_LIMIT: usize = 64 * 1024;
const HEADER_LIMIT: usize = 16 * 1024;
const TEXT_LIMIT: usize = 8_000;
const CONVERSATIONS_PER_PLATFORM: usize = 200;
const MESSAGES_PER_CONVERSATION: usize = 500;
const FAILED_AUTH_PER_MINUTE: u32 = 30;

#[derive(Deserialize, Clone, Debug)]
pub struct AgentLinkConfig {
    /// Off unless you turn it on. The Bridge app's on/off switch overrides this.
    #[serde(default)]
    pub enabled: bool,
    /// Loopback only; the app's tunnel (or your own) publishes it over HTTPS.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// Requests per minute for each linked platform.
    #[serde(default = "default_rate")]
    pub requests_per_minute: u32,
}
impl Default for AgentLinkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: default_listen(),
            requests_per_minute: default_rate(),
        }
    }
}
fn default_listen() -> String {
    "127.0.0.1:9151".into()
}
fn default_rate() -> u32 {
    60
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Message {
    pub id: String,
    /// `user` (you) or `agent` (the linked platform).
    pub from: String,
    pub text: String,
    pub at: i64,
    /// When the linked agent fetched it with `bridge_inbox`.
    #[serde(default)]
    pub delivered_at: Option<i64>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Conversation {
    pub id: String,
    pub platform: String,
    pub title: String,
    pub created: i64,
    pub messages: Vec<Message>,
}
#[derive(Serialize, Deserialize, Default, Debug)]
struct State {
    conversations: Vec<Conversation>,
    /// Last authenticated check-in per platform (ms).
    seen: BTreeMap<String, i64>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct TokenRecord {
    /// Hex SHA-256 of the token.
    hash: String,
    created: i64,
}

/// What the Bridge app saves about Agent Link, so the choice survives a restart.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Settings {
    /// `Some` once the owner has chosen; it then wins over runtime.toml.
    #[serde(default)]
    enabled: Option<bool>,
    /// The https origin of a tunnel the owner runs themselves (Tailscale Funnel, a named tunnel).
    #[serde(default)]
    public_url: Option<String>,
}

/// The running listener: its address and the task accepting connections.
struct Bound {
    addr: std::net::SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

pub struct AgentLink {
    home: PathBuf,
    pub config: AgentLinkConfig,
    state: Mutex<State>,
    tokens: Mutex<BTreeMap<String, TokenRecord>>,
    windows: Mutex<BTreeMap<String, (i64, u32)>>,
    settings: Mutex<Settings>,
    listener: Mutex<Option<Bound>>,
    /// Serializes turning the listener and the tunnel on and off.
    lifecycle: tokio::sync::Mutex<()>,
    tunnel: crate::tunnel::Tunnel,
}

fn now() -> i64 {
    crate::journal::now()
}
fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}
pub fn platform_name(id: &str) -> Option<&'static str> {
    PLATFORMS.iter().find(|(p, _)| *p == id).map(|(_, n)| *n)
}
fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl AgentLink {
    pub fn open(home: &Path, config: AgentLinkConfig) -> Result<Arc<Self>> {
        let state = std::fs::read(Self::state_path(home))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let tokens = std::fs::read(Self::token_path(home))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        // An unreadable settings file fails closed: Agent Link stays off until the owner turns it
        // on again.
        let settings = match std::fs::read(Self::settings_path(home)) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(Settings {
                enabled: Some(false),
                public_url: None,
            }),
            Err(_) => Settings::default(),
        };
        Ok(Arc::new(Self {
            home: home.to_path_buf(),
            config,
            state: Mutex::new(state),
            tokens: Mutex::new(tokens),
            windows: Mutex::new(BTreeMap::new()),
            settings: Mutex::new(settings),
            listener: Mutex::new(None),
            lifecycle: tokio::sync::Mutex::new(()),
            tunnel: crate::tunnel::Tunnel::new(),
        }))
    }
    fn settings_path(home: &Path) -> PathBuf {
        home.join("agent-link").join("settings.json")
    }
    /// Saves a settings change; the old settings stay in force if the write fails.
    fn update_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut settings = self.settings.lock().unwrap();
        let mut updated = settings.clone();
        change(&mut updated);
        let path = Self::settings_path(&self.home);
        std::fs::create_dir_all(path.parent().unwrap())?;
        crate::files::write_private(&path, &serde_json::to_vec_pretty(&updated)?)?;
        *settings = updated;
        Ok(())
    }
    /// Whether Agent Link is on: the owner's saved choice, else `[agent_link] enabled`.
    pub fn enabled(&self) -> bool {
        self.settings
            .lock()
            .unwrap()
            .enabled
            .unwrap_or(self.config.enabled)
    }
    /// The address the listener is bound to, while it runs.
    pub fn address(&self) -> Option<std::net::SocketAddr> {
        self.listener.lock().unwrap().as_ref().map(|b| b.addr)
    }
    fn tunnel_config(&self) -> PathBuf {
        self.home.join("agent-link").join("quick-tunnel.yml")
    }
    fn state_path(home: &Path) -> PathBuf {
        home.join("agent-link").join("messages.json")
    }
    fn token_path(home: &Path) -> PathBuf {
        home.join("secrets").join("agent-link.json")
    }
    fn save_state(&self, state: &State) -> Result<()> {
        let path = Self::state_path(&self.home);
        std::fs::create_dir_all(path.parent().unwrap())?;
        crate::files::write_private(&path, &serde_json::to_vec(state)?)?;
        Ok(())
    }
    fn save_tokens(&self, tokens: &BTreeMap<String, TokenRecord>) -> Result<()> {
        let path = Self::token_path(&self.home);
        std::fs::create_dir_all(path.parent().unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                path.parent().unwrap(),
                std::fs::Permissions::from_mode(0o700),
            )?;
        }
        crate::files::write_private(&path, &serde_json::to_vec_pretty(tokens)?)?;
        Ok(())
    }

    // ---- tokens ----

    /// Creates or rotates a platform's token. The token is returned once and never stored.
    pub fn issue_token(&self, platform: &str) -> Result<String> {
        if platform_name(platform).is_none() {
            bail!("unknown platform `{platform}`");
        }
        let token = format!(
            "bl_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut tokens = self.tokens.lock().unwrap();
        let mut updated = tokens.clone();
        updated.insert(
            platform.into(),
            TokenRecord {
                hash: hash(&token),
                created: now(),
            },
        );
        self.save_tokens(&updated)?;
        *tokens = updated;
        Ok(token)
    }
    pub fn revoke(&self, platform: &str) -> Result<bool> {
        let mut tokens = self.tokens.lock().unwrap();
        let mut updated = tokens.clone();
        let removed = updated.remove(platform).is_some();
        self.save_tokens(&updated)?;
        *tokens = updated;
        Ok(removed)
    }
    /// The platform a bearer token belongs to. Every stored hash is compared in constant time.
    pub fn authenticate(&self, token: &str) -> Option<String> {
        if token.is_empty() {
            return None;
        }
        let given = hash(token);
        let tokens = self.tokens.lock().unwrap();
        let mut found = None;
        for (platform, record) in tokens.iter() {
            if crate::server::ct_eq(&given, &record.hash) && found.is_none() {
                found = Some(platform.clone());
            }
        }
        found
    }
    /// `true` while `key` has budget left this minute.
    fn allow(&self, key: &str, per_minute: u32) -> bool {
        let t = now();
        let mut windows = self.windows.lock().unwrap();
        let entry = windows.entry(key.into()).or_insert((t, 0));
        if t - entry.0 >= 60_000 {
            *entry = (t, 0);
        }
        entry.1 += 1;
        entry.1 <= per_minute
    }

    // ---- queue (used by the MCP tools and the owner API) ----

    /// Status of every platform, for the Bridge app.
    pub fn status(&self) -> Value {
        let tokens = self.tokens.lock().unwrap();
        let state = self.state.lock().unwrap();
        let platforms: Vec<Value> = PLATFORMS
            .iter()
            .map(|(id, name)| {
                let mine = state.conversations.iter().filter(|c| c.platform == *id);
                let (mut waiting, mut unread_replies) = (0, 0);
                for c in mine {
                    waiting += c
                        .messages
                        .iter()
                        .filter(|m| m.from == "user" && m.delivered_at.is_none())
                        .count();
                    unread_replies +=
                        usize::from(c.messages.last().is_some_and(|m| m.from == "agent"));
                }
                json!({
                    "id": id,
                    "name": name,
                    "linked": tokens.contains_key(*id),
                    "linkedAt": tokens.get(*id).map(|t| t.created),
                    "lastSeen": state.seen.get(*id),
                    "waiting": waiting,
                    "answered": unread_replies,
                })
            })
            .collect();
        let tunnel = self.tunnel.state();
        let custom = self.settings.lock().unwrap().public_url.clone();
        let (public_url, source) = match (&tunnel.url, custom) {
            (Some(url), _) => (Some(url.clone()), Some("tunnel")),
            (None, Some(url)) => (Some(url), Some("custom")),
            (None, None) => (None, None),
        };
        let address = self.address();
        json!({
            "enabled": self.enabled(),
            "listening": address.is_some(),
            "address": address.map(|a| a.to_string()),
            "listen": self.config.listen,
            "path": "/mcp",
            "publicUrl": public_url,
            "publicSource": source,
            "endpoint": public_url.as_ref().map(|u| format!("{u}/mcp")),
            "tunnel": tunnel,
            "tools": {
                "cloudflared": { "installed": crate::tunnel::installed("cloudflared") },
                "tailscale": { "installed": crate::providers::cli::find_binary("tailscale").is_some() },
            },
            "platforms": platforms,
        })
    }

    // ---- settings: on/off, public address, tunnel (the Bridge app, on this computer) ----

    /// Binds the loopback listener if it is not already bound. The caller holds `lifecycle`.
    async fn bind_locked(self: &Arc<Self>) -> Result<std::net::SocketAddr> {
        if let Some(addr) = self.address() {
            return Ok(addr);
        }
        if !crate::server::loopback_listen(&self.config.listen) {
            bail!(
                "Agent Link listen address {} is not a loopback address. Agent Link only listens on this computer (127.0.0.1 or ::1) and is published through a tunnel.",
                self.config.listen
            );
        }
        let listener = TcpListener::bind(&self.config.listen)
            .await
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AddrInUse {
                    anyhow::anyhow!(
                        "Port {} is already used by another program, so Agent Link cannot turn on. Close that program and try again.",
                        self.config.listen.rsplit(':').next().unwrap_or("")
                    )
                } else {
                    anyhow::Error::new(e).context(format!("Agent Link: listen on {}", self.config.listen))
                }
            })?;
        let addr = listener.local_addr()?;
        let link = self.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let link = link.clone();
                tokio::spawn(async move {
                    let _ = serve_mcp_connection(link, stream).await;
                });
            }
        });
        *self.listener.lock().unwrap() = Some(Bound { addr, task });
        Ok(addr)
    }
    /// Stops accepting connections and ends the tunnel. The caller holds `lifecycle`.
    async fn unbind_locked(&self) {
        self.tunnel.stop();
        let bound = self.listener.lock().unwrap().take();
        if let Some(bound) = bound {
            bound.task.abort();
            // An aborted task drops the listener only once it has finished, so wait for that:
            // the port is then closed when this returns, on every platform.
            let _ = bound.task.await;
        }
    }
    /// Starts listening when Agent Link is on (at startup). `None` when it is off.
    pub async fn listen(self: &Arc<Self>) -> Result<Option<std::net::SocketAddr>> {
        if !self.enabled() {
            return Ok(None);
        }
        let _guard = self.lifecycle.lock().await;
        self.bind_locked().await.map(Some)
    }
    /// Turns Agent Link on or off now and remembers the choice. On: it listens and the choice is
    /// saved only if that worked. Off: the listener and any tunnel stop.
    pub async fn set_enabled(self: &Arc<Self>, on: bool) -> Result<Value> {
        let _guard = self.lifecycle.lock().await;
        if on {
            self.bind_locked().await?;
            if let Err(e) = self.update_settings(|s| s.enabled = Some(true)) {
                self.unbind_locked().await;
                return Err(e.context("could not save the Agent Link setting"));
            }
        } else {
            self.update_settings(|s| s.enabled = Some(false))
                .context("could not save the Agent Link setting")?;
            self.unbind_locked().await;
        }
        Ok(self.status())
    }
    /// Saves (or clears) the https address of a tunnel the owner runs themselves.
    pub fn set_public_url(&self, raw: Option<&str>) -> Result<Value> {
        let url = match raw.map(str::trim).filter(|u| !u.is_empty()) {
            Some(raw) => Some(normalize_public_url(raw)?),
            None => None,
        };
        self.update_settings(|s| s.public_url = url)?;
        Ok(self.status())
    }
    /// Starts the free quick tunnel to the listener.
    pub async fn start_tunnel(self: &Arc<Self>, tool: &str) -> Result<Value> {
        let _guard = self.lifecycle.lock().await;
        let Some(program) = crate::tunnel::program(tool) else {
            bail!(
                "{} is not installed on this computer, so Bridge cannot start a tunnel with it.",
                if tool == "cloudflared" {
                    "cloudflared"
                } else {
                    "That tunnel program"
                }
            );
        };
        if !self.enabled() {
            bail!("Turn Agent Link on first.");
        }
        let addr = self.bind_locked().await?;
        // A tiny config of our own keeps a named-tunnel setup in ~/.cloudflared out of the way.
        let config = self.tunnel_config();
        std::fs::create_dir_all(config.parent().unwrap())?;
        std::fs::write(&config, "no-autoupdate: true\n")?;
        self.tunnel.start(&program, &config, addr.port())?;
        Ok(self.status())
    }
    pub async fn stop_tunnel(self: &Arc<Self>) -> Value {
        let _guard = self.lifecycle.lock().await;
        self.tunnel.stop();
        self.status()
    }
    /// Asks the public address for `/mcp` and checks that Agent Link answers: `reachable` means a
    /// cloud agent can get through. No token is sent.
    pub async fn check_public(&self) -> Result<Value> {
        let status = self.status();
        let Some(origin) = status["publicUrl"].as_str() else {
            bail!("There is no public address yet. Start the tunnel or enter your own.");
        };
        if !self.listener.lock().unwrap().is_some() {
            return Ok(
                json!({ "url": origin, "reachable": false, "detail": "Agent Link is off." }),
            );
        }
        Ok(probe_public(origin).await)
    }
    pub fn conversations(&self, platform: &str) -> Value {
        let state = self.state.lock().unwrap();
        let mut rows: Vec<Value> = state
            .conversations
            .iter()
            .filter(|c| c.platform == platform)
            .map(|c| {
                let last = c.messages.last();
                json!({
                    "id": c.id,
                    "title": c.title,
                    "created": c.created,
                    "updated": last.map(|m| m.at).unwrap_or(c.created),
                    "preview": last.map(|m| clip(&m.text, 160)),
                    "waiting": c.messages.iter().any(|m| m.from == "user" && m.delivered_at.is_none()),
                })
            })
            .collect();
        rows.sort_by_key(|r| -r["updated"].as_i64().unwrap_or(0));
        Value::Array(rows)
    }
    pub fn conversation(&self, id: &str) -> Option<Conversation> {
        let state = self.state.lock().unwrap();
        state.conversations.iter().find(|c| c.id == id).cloned()
    }
    /// Queues a message from you. Without `conversation` it starts a new one.
    pub fn send_from_user(
        &self,
        platform: &str,
        conversation: Option<&str>,
        text: &str,
    ) -> Result<Value> {
        if platform_name(platform).is_none() {
            bail!("unknown platform `{platform}`");
        }
        self.append(platform, conversation, "user", text, None)
    }
    fn append(
        &self,
        platform: &str,
        conversation: Option<&str>,
        from: &str,
        text: &str,
        title: Option<&str>,
    ) -> Result<Value> {
        let text = text.trim();
        if text.is_empty() {
            bail!("text is empty");
        }
        if text.chars().count() > TEXT_LIMIT {
            bail!("text is longer than {TEXT_LIMIT} characters");
        }
        let mut state = self.state.lock().unwrap();
        let t = now();
        let message = Message {
            id: uuid::Uuid::new_v4().to_string(),
            from: from.into(),
            text: text.into(),
            at: t,
            delivered_at: None,
        };
        let id = match conversation {
            Some(cid) => {
                let c = state
                    .conversations
                    .iter_mut()
                    .find(|c| c.id == cid && c.platform == platform)
                    .context("no such conversation for this platform")?;
                c.messages.push(message.clone());
                if c.messages.len() > MESSAGES_PER_CONVERSATION {
                    let extra = c.messages.len() - MESSAGES_PER_CONVERSATION;
                    c.messages.drain(..extra);
                }
                c.id.clone()
            }
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                let title = title
                    .map(|t| clip(t.trim(), 80))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| {
                        clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), 60)
                    });
                state.conversations.push(Conversation {
                    id: id.clone(),
                    platform: platform.into(),
                    title,
                    created: t,
                    messages: vec![message.clone()],
                });
                let mine: Vec<usize> = state
                    .conversations
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.platform == platform)
                    .map(|(i, _)| i)
                    .collect();
                if mine.len() > CONVERSATIONS_PER_PLATFORM {
                    state.conversations.remove(mine[0]);
                }
                id
            }
        };
        self.save_state(&state)?;
        Ok(json!({ "conversation_id": id, "message_id": message.id }))
    }

    // ---- MCP ----

    fn tools() -> Value {
        json!([
            {
                "name": "bridge_inbox",
                "title": "Read Bridge inbox",
                "description": "Messages your user sent you from Bridge that you have not read yet, oldest first. Reading marks them delivered. Answer each with bridge_reply.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "At most this many messages (default 20)." }
                    },
                    "additionalProperties": false
                },
                "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
            },
            {
                "name": "bridge_reply",
                "title": "Reply in Bridge",
                "description": "Reply to your user in an existing Bridge conversation. Pass the conversation_id from bridge_inbox.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "conversation_id": { "type": "string" },
                        "text": { "type": "string", "maxLength": TEXT_LIMIT }
                    },
                    "required": ["conversation_id", "text"],
                    "additionalProperties": false
                },
                "annotations": { "destructiveHint": false, "openWorldHint": false }
            },
            {
                "name": "bridge_post",
                "title": "Message your user in Bridge",
                "description": "Start a new Bridge conversation with your user, for example to report something on your own initiative.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "maxLength": TEXT_LIMIT },
                        "title": { "type": "string", "maxLength": 80 }
                    },
                    "required": ["text"],
                    "additionalProperties": false
                },
                "annotations": { "destructiveHint": false, "openWorldHint": false }
            },
            {
                "name": "bridge_status",
                "title": "Bridge link status",
                "description": "How many unread messages are waiting for you in Bridge, and when you last checked in.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
                "annotations": { "readOnlyHint": true, "openWorldHint": false }
            }
        ])
    }
    fn tool(&self, platform: &str, name: &str, args: &Value) -> Result<Value> {
        match name {
            "bridge_inbox" => {
                let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize;
                let mut state = self.state.lock().unwrap();
                let t = now();
                let mut out = Vec::new();
                let mut queue: Vec<(i64, usize, usize)> = Vec::new();
                for (ci, c) in state.conversations.iter().enumerate() {
                    if c.platform != platform {
                        continue;
                    }
                    for (mi, m) in c.messages.iter().enumerate() {
                        if m.from == "user" && m.delivered_at.is_none() {
                            queue.push((m.at, ci, mi));
                        }
                    }
                }
                queue.sort();
                let remaining = queue.len().saturating_sub(limit);
                for (_, ci, mi) in queue.into_iter().take(limit) {
                    let c = &mut state.conversations[ci];
                    let title = c.title.clone();
                    let id = c.id.clone();
                    let m = &mut c.messages[mi];
                    m.delivered_at = Some(t);
                    out.push(json!({
                        "conversation_id": id,
                        "conversation_title": title,
                        "message_id": m.id,
                        "text": m.text,
                        "sent_at": m.at,
                    }));
                }
                self.save_state(&state)?;
                Ok(json!({ "messages": out, "more": remaining }))
            }
            "bridge_reply" => {
                let cid = args["conversation_id"]
                    .as_str()
                    .context("conversation_id is required")?;
                let text = args["text"].as_str().context("text is required")?;
                self.append(platform, Some(cid), "agent", text, None)
            }
            "bridge_post" => {
                let text = args["text"].as_str().context("text is required")?;
                self.append(platform, None, "agent", text, args["title"].as_str())
            }
            "bridge_status" => {
                let state = self.state.lock().unwrap();
                let waiting = state
                    .conversations
                    .iter()
                    .filter(|c| c.platform == platform)
                    .flat_map(|c| c.messages.iter())
                    .filter(|m| m.from == "user" && m.delivered_at.is_none())
                    .count();
                Ok(json!({
                    "platform": platform,
                    "name": platform_name(platform),
                    "unread": waiting,
                    "conversations": state.conversations.iter().filter(|c| c.platform == platform).count(),
                    "last_check_in": state.seen.get(platform),
                }))
            }
            other => bail!("unknown tool `{other}`"),
        }
    }
    fn touch(&self, platform: &str) {
        let mut state = self.state.lock().unwrap();
        state.seen.insert(platform.into(), now());
        let _ = self.save_state(&state);
    }
    /// One JSON-RPC message from an authenticated platform. `None` for notifications.
    pub fn mcp(&self, platform: &str, request: &Value) -> Option<Value> {
        let id = request.get("id").cloned();
        let method = request["method"].as_str().unwrap_or("");
        let id = id?; // notifications (initialized, cancelled) need no answer
        let error = |code: i64, message: String| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
        let ok = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
        Some(match method {
            "initialize" => {
                let asked = request["params"]["protocolVersion"].as_str().unwrap_or("");
                let version = MCP_VERSIONS
                    .iter()
                    .find(|v| **v == asked)
                    .unwrap_or(&MCP_VERSIONS[0]);
                ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "bridge-agent-link", "title": "Bridge Agent Link", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": format!(
                        "You are linked to your user's Bridge app as {}. Check bridge_inbox for messages from them, answer each with bridge_reply, and use bridge_post to start a conversation. These tools only carry text; they cannot run commands or read files.",
                        platform_name(platform).unwrap_or(platform)
                    ),
                }))
            }
            "ping" => ok(json!({})),
            "tools/list" => ok(json!({ "tools": Self::tools() })),
            "tools/call" => {
                let name = request["params"]["name"].as_str().unwrap_or("");
                let args = request["params"]
                    .get("arguments")
                    .cloned()
                    .unwrap_or(json!({}));
                if name.is_empty() || !args.is_object() {
                    return Some(error(
                        -32602,
                        "expected a tool name and arguments object".into(),
                    ));
                }
                if !matches!(
                    name,
                    "bridge_inbox" | "bridge_reply" | "bridge_post" | "bridge_status"
                ) {
                    return Some(error(-32602, format!("unknown tool `{name}`")));
                }
                match self.tool(platform, name, &args) {
                    Ok(result) => ok(json!({
                        "content": [{ "type": "text", "text": result.to_string() }],
                        "structuredContent": result,
                        "isError": false,
                    })),
                    // Tool failures are results the model can read and correct.
                    Err(e) => ok(json!({
                        "content": [{ "type": "text", "text": format!("{e:#}") }],
                        "isError": true,
                    })),
                }
            }
            "" => error(-32600, "invalid request".into()),
            other => error(-32601, format!("method `{other}` is not supported")),
        })
    }
}

// ---- HTTP ----

pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn bearer(&self) -> &str {
        self.header("authorization")
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            })
            .map(str::trim)
            .unwrap_or("")
    }
}
pub enum ReadError {
    TooLarge,
    NeedsLength,
    Bad,
}
/// Reads one request with a Content-Length body of at most `limit` bytes.
pub async fn read_request(
    stream: &mut TcpStream,
    limit: usize,
) -> std::result::Result<HttpRequest, ReadError> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let n =
            match tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
                .await
            {
                Ok(Ok(n)) if n > 0 => n,
                _ => return Err(ReadError::Bad),
            };
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            if i > HEADER_LIMIT {
                return Err(ReadError::TooLarge);
            }
            break i + 4;
        }
        if buf.len() > HEADER_LIMIT {
            return Err(ReadError::TooLarge);
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("").to_string();
    let path = first
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let has = |name: &str| headers.iter().any(|(k, _)| k == name);
    let len = match headers.iter().find(|(k, _)| k == "content-length") {
        Some((_, v)) => v.parse::<usize>().map_err(|_| ReadError::Bad)?,
        None if has("transfer-encoding") => return Err(ReadError::NeedsLength),
        None => 0,
    };
    if len > limit {
        return Err(ReadError::TooLarge);
    }
    while buf.len() < header_end + len {
        let n =
            match tokio::time::timeout(std::time::Duration::from_secs(30), stream.read(&mut chunk))
                .await
            {
                Ok(Ok(n)) if n > 0 => n,
                _ => return Err(ReadError::Bad),
            };
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[header_end..header_end + len].to_vec();
    Ok(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}
pub async fn respond(
    stream: &mut TcpStream,
    status: &str,
    extra: &[(&str, &str)],
    body: Option<&Value>,
) -> Result<()> {
    let text = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n",
        text.len()
    );
    if body.is_some() {
        head.push_str("content-type: application/json\r\n");
    }
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(text.as_bytes()).await?;
    Ok(())
}
fn rpc_error(code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": message } })
}

/// One connection to the public (tunneled) listener: only `/mcp`.
pub async fn serve_mcp_connection(link: Arc<AgentLink>, mut stream: TcpStream) -> Result<()> {
    // A connection accepted just before the owner turned Agent Link off gets no answer.
    if !link.enabled() {
        return respond(&mut stream, "503 Service Unavailable", &[], None).await;
    }
    let req = match read_request(&mut stream, BODY_LIMIT).await {
        Ok(r) => r,
        Err(ReadError::TooLarge) => {
            return respond(
                &mut stream,
                "413 Content Too Large",
                &[],
                Some(&rpc_error(-32600, "request body is larger than 64 KiB")),
            )
            .await;
        }
        Err(ReadError::NeedsLength) => {
            return respond(&mut stream, "411 Length Required", &[], None).await;
        }
        Err(ReadError::Bad) => return Ok(()),
    };
    if req.path != "/mcp" {
        return respond(&mut stream, "404 Not Found", &[], None).await;
    }
    // Reject browser fetches, including same-origin requests that omit Origin after DNS rebinding.
    if req.header("origin").is_some() || req.header("sec-fetch-site").is_some() {
        return respond(
            &mut stream,
            "403 Forbidden",
            &[],
            Some(&rpc_error(-32600, "browser origins are not allowed")),
        )
        .await;
    }
    let Some(platform) = link.authenticate(req.bearer()) else {
        if !link.allow("auth-failures", FAILED_AUTH_PER_MINUTE) {
            return respond(
                &mut stream,
                "429 Too Many Requests",
                &[("retry-after", "60")],
                None,
            )
            .await;
        }
        return respond(
            &mut stream,
            "401 Unauthorized",
            &[("www-authenticate", "Bearer realm=\"bridge-agent-link\"")],
            Some(&rpc_error(-32001, "missing, wrong or revoked link token")),
        )
        .await;
    };
    if !link.allow(&platform, link.config.requests_per_minute.max(1)) {
        return respond(
            &mut stream,
            "429 Too Many Requests",
            &[("retry-after", "60")],
            None,
        )
        .await;
    }
    if req.method != "POST" {
        // No server-initiated stream (MCP subscriptions are not used): GET and DELETE are 405.
        return respond(
            &mut stream,
            "405 Method Not Allowed",
            &[("allow", "POST")],
            None,
        )
        .await;
    }
    if let Some(v) = req.header("mcp-protocol-version")
        && !MCP_VERSIONS.contains(&v)
    {
        return respond(
            &mut stream,
            "400 Bad Request",
            &[],
            Some(&rpc_error(-32600, "unsupported MCP-Protocol-Version")),
        )
        .await;
    }
    let Ok(message) = serde_json::from_slice::<Value>(&req.body) else {
        return respond(
            &mut stream,
            "400 Bad Request",
            &[],
            Some(&rpc_error(-32700, "parse error")),
        )
        .await;
    };
    let id = message.get("id");
    let valid_id = id.is_none_or(|id| id.is_string() || id.is_i64() || id.is_u64());
    let method = message["method"]
        .as_str()
        .is_some_and(|name| !name.is_empty());
    let has_result = message.get("result").is_some();
    let has_error = message.get("error").is_some();
    let valid_message = if method {
        !has_result
            && !has_error
            && message
                .get("params")
                .is_none_or(|params| params.is_object())
    } else {
        message.get("method").is_none()
            && id.is_some()
            && has_result != has_error
            && (!has_error
                || (message["error"]["code"].is_i64() && message["error"]["message"].is_string()))
    };
    if message["jsonrpc"] != "2.0" || !valid_id || !valid_message {
        return respond(
            &mut stream,
            "400 Bad Request",
            &[],
            Some(&rpc_error(-32600, "invalid JSON-RPC message")),
        )
        .await;
    }
    link.touch(&platform);
    if !method {
        return respond(&mut stream, "202 Accepted", &[], None).await;
    }
    match link.mcp(&platform, &message) {
        Some(reply) => respond(&mut stream, "200 OK", &[], Some(&reply)).await,
        None => respond(&mut stream, "202 Accepted", &[], None).await,
    }
}

/// Starts the listener when Agent Link is on. Returns the bound address, or `None` when off.
pub async fn start(link: Arc<AgentLink>) -> Result<Option<std::net::SocketAddr>> {
    link.listen().await
}

/// Turns what the owner typed into the https origin of their tunnel. Anything that is not a
/// public https address is refused, so the address check cannot be aimed at this computer or the
/// local network.
pub fn normalize_public_url(raw: &str) -> Result<String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| {
        anyhow::anyhow!("That is not a web address. Enter it like https://my-bridge.example.com")
    })?;
    if url.scheme() != "https" {
        bail!(
            "The address must start with https:// because agents in the cloud only connect over HTTPS."
        );
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Enter the address without a password, query or fragment.");
    }
    let path = url.path().trim_end_matches('/');
    if !(path.is_empty() || path == "/mcp") {
        bail!(
            "Enter only the address of your tunnel, for example https://my-bridge.example.com. Bridge adds /mcp itself."
        );
    }
    let host = url
        .host_str()
        .context("The address has no host name")?
        .to_ascii_lowercase();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let private = match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.octets()[0] == 0
                // Carrier-grade NAT (100.64.0.0/10): Tailscale's own addresses live here.
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.to_ipv4_mapped().is_some()
        }
        Err(_) => {
            bare == "localhost"
                || !bare.contains('.')
                || [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
                    .iter()
                    .any(|suffix| bare.ends_with(suffix))
        }
    };
    if private {
        bail!(
            "That address points at this computer or your local network. Enter the public https address of your tunnel."
        );
    }
    let mut origin = format!("https://{host}");
    if let Some(port) = url.port() {
        origin.push_str(&format!(":{port}"));
    }
    Ok(origin)
}

/// Asks `<origin>/mcp` without a token and says whether Bridge's Agent Link answered. Redirects
/// are not followed and only the verdict goes back to the app, never the response.
async fn probe_public(origin: &str) -> Value {
    let verdict = |reachable: bool, detail: &str| json!({ "url": origin, "reachable": reachable, "detail": detail });
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
    else {
        return verdict(false, "Could not check the address from this computer.");
    };
    match client.get(format!("{origin}/mcp")).send().await {
        Ok(r)
            if r.status() == 401
                && r.headers()
                    .get("www-authenticate")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.contains("bridge-agent-link")) =>
        {
            verdict(
                true,
                "Agents on the internet can reach Agent Link at this address.",
            )
        }
        Ok(r) if r.status().is_redirection() => verdict(
            false,
            "The address redirects somewhere else. Use the address that forwards straight to Agent Link.",
        ),
        Ok(r) if r.status() == 502 || r.status() == 503 || r.status() == 504 => verdict(
            false,
            "The tunnel is up but cannot reach Agent Link on this computer. Check that Agent Link is on.",
        ),
        Ok(r) => verdict(
            false,
            &format!(
                "The address answered with HTTP {}, but not from Bridge Agent Link. Check that it forwards to this computer's Agent Link.",
                r.status().as_u16()
            ),
        ),
        Err(_) => verdict(
            false,
            "Cannot reach that address yet. A new tunnel can take a few seconds to appear; check again, or check your internet connection.",
        ),
    }
}

/// Whether `given` is this computer's local admin token (`<home>/admin-token`), which only the
/// desktop app on this computer reads. A paired phone or another computer never has it.
fn admin_ok(home: &Path, given: Option<&str>) -> bool {
    let Some(given) = given else { return false };
    std::fs::read_to_string(home.join("admin-token")).is_ok_and(|token| {
        token.trim().len() >= 32 && crate::server::ct_eq(token.trim(), given.trim())
    })
}

/// The owner API on the runtime port (`/link/...`), authorized by the pairing token. `local` is
/// whether the connection came from this computer. Routes under `/link/admin/` change settings and
/// also need the local admin token in `x-bridge-admin`.
pub async fn serve_owner(
    link: Arc<AgentLink>,
    mut stream: TcpStream,
    token: &str,
    local: bool,
) -> Result<()> {
    let req = match read_request(&mut stream, BODY_LIMIT).await {
        Ok(r) => r,
        Err(ReadError::TooLarge) => {
            return respond(&mut stream, "413 Content Too Large", &[], None).await;
        }
        Err(_) => return respond(&mut stream, "400 Bad Request", &[], None).await,
    };
    if req.header("origin").is_some() || !crate::server::ct_eq(req.bearer(), token) {
        return respond(
            &mut stream,
            "401 Unauthorized",
            &[],
            Some(&json!({ "error": "missing or wrong pairing token (bridge token)" })),
        )
        .await;
    }
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    let parts: Vec<&str> = req.path.trim_start_matches("/link/").split('/').collect();
    if parts.first() == Some(&"admin")
        && !(local && admin_ok(&link.home, req.header("x-bridge-admin")))
    {
        return respond(
            &mut stream,
            "403 Forbidden",
            &[],
            Some(&json!({ "error": "Agent Link settings can only be changed from the Bridge app on the computer that runs Bridge Native." })),
        )
        .await;
    }
    let result: Result<Value> = match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["status"]) => Ok(link.status()),
        ("POST", ["platforms", p, "token"]) => link.issue_token(p).map(|t| json!({ "token": t })),
        ("DELETE", ["platforms", p, "token"]) => link.revoke(p).map(|r| json!({ "revoked": r })),
        ("GET", ["platforms", p, "conversations"]) => Ok(link.conversations(p)),
        ("POST", ["platforms", p, "messages"]) => link.send_from_user(
            p,
            body["conversation"].as_str(),
            body["text"].as_str().unwrap_or(""),
        ),
        ("GET", ["conversations", id]) => link
            .conversation(id)
            .map(|c| json!(c))
            .context("no such conversation"),
        ("POST", ["admin", "enabled"]) => match body["enabled"].as_bool() {
            Some(on) => link.set_enabled(on).await,
            None => Err(anyhow::anyhow!("enabled must be true or false")),
        },
        ("POST", ["admin", "public-url"]) => link.set_public_url(body["url"].as_str()),
        ("POST", ["admin", "tunnel", "start"]) => {
            link.start_tunnel(body["tool"].as_str().unwrap_or("cloudflared"))
                .await
        }
        ("POST", ["admin", "tunnel", "stop"]) => Ok(link.stop_tunnel().await),
        ("POST", ["admin", "check"]) => link.check_public().await,
        _ => {
            return respond(
                &mut stream,
                "404 Not Found",
                &[],
                Some(&json!({ "error": "not found" })),
            )
            .await;
        }
    };
    match result {
        Ok(v) => respond(&mut stream, "200 OK", &[], Some(&v)).await,
        Err(e) => {
            respond(
                &mut stream,
                "400 Bad Request",
                &[],
                Some(&json!({ "error": format!("{e:#}") })),
            )
            .await
        }
    }
}

/// `bridge link status | on | off | token PLATFORM | revoke PLATFORM`, for a computer that runs
/// Bridge Native without the desktop app. (The app's Connections page does all of this itself.)
pub fn cli(home: &Path, config: AgentLinkConfig, args: &[String]) -> Result<()> {
    let link = AgentLink::open(home, config)?;
    match args.first().map(String::as_str) {
        Some("status") | None => {
            let s = link.status();
            println!(
                "Agent Link is {} (listen {}, path /mcp). Turn it on in the Bridge app under Connections, or run: bridge link on",
                if s["enabled"] == true { "on" } else { "off" },
                s["listen"].as_str().unwrap_or("")
            );
            for p in s["platforms"].as_array().into_iter().flatten() {
                println!(
                    "  {}\t{}\twaiting: {}",
                    p["id"].as_str().unwrap_or(""),
                    if p["linked"] == true {
                        "linked"
                    } else {
                        "not linked"
                    },
                    p["waiting"]
                );
            }
            Ok(())
        }
        Some(choice @ ("on" | "off")) => {
            link.update_settings(|s| s.enabled = Some(choice == "on"))?;
            println!(
                "Agent Link is now {choice}. If Bridge Native is already running, restart it (or use the Bridge app's switch) for this to apply."
            );
            Ok(())
        }
        Some("token") => {
            let p = args
                .get(1)
                .context("usage: bridge link token grok-bot|openai-dots|muse-app")?;
            println!("{}", link.issue_token(p)?);
            eprintln!("Shown once. Any earlier token for {p} no longer works.");
            Ok(())
        }
        Some("revoke") => {
            let p = args.get(1).context("usage: bridge link revoke PLATFORM")?;
            println!(
                "{}",
                if link.revoke(p)? {
                    "revoked"
                } else {
                    "was not linked"
                }
            );
            Ok(())
        }
        _ => bail!("usage: bridge link status | on | off | token PLATFORM | revoke PLATFORM"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(enabled: bool) -> (Arc<AgentLink>, tempfile::TempDir) {
        limited(enabled, 1000)
    }
    fn limited(enabled: bool, rate: u32) -> (Arc<AgentLink>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let config = AgentLinkConfig {
            enabled,
            listen: "127.0.0.1:0".into(),
            requests_per_minute: rate,
        };
        (AgentLink::open(dir.path(), config).unwrap(), dir)
    }
    async fn http(addr: std::net::SocketAddr, raw: String) -> (u16, String, Value) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(raw.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8_lossy(&out).to_string();
        let status = text[9..12].parse().unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (
            status,
            head.to_string(),
            serde_json::from_str(body).unwrap_or(Value::Null),
        )
    }
    fn post(token: Option<&str>, body: &Value, extra: &str) -> String {
        let body = body.to_string();
        format!(
            "POST /mcp HTTP/1.1\r\nhost: example\r\ncontent-type: application/json\r\naccept: application/json, text/event-stream\r\n{}{extra}content-length: {}\r\n\r\n{body}",
            token
                .map(|t| format!("authorization: Bearer {t}\r\n"))
                .unwrap_or_default(),
            body.len()
        )
    }
    fn call(id: i64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }
    fn tool(id: i64, name: &str, args: Value) -> Value {
        call(id, "tools/call", json!({ "name": name, "arguments": args }))
    }

    #[test]
    fn disabled_by_default_on_loopback() {
        let c = AgentLinkConfig::default();
        assert!(!c.enabled);
        assert_eq!(c.listen, "127.0.0.1:9151");
        let parsed: crate::config::Config = toml::from_str("").unwrap();
        assert!(!parsed.agent_link.enabled);
    }

    #[tokio::test]
    async fn does_not_listen_when_disabled_and_refuses_non_loopback() {
        let (l, _d) = link(false);
        assert_eq!(start(l).await.unwrap(), None);
        let dir = tempfile::tempdir().unwrap();
        let public = AgentLink::open(
            dir.path(),
            AgentLinkConfig {
                enabled: true,
                listen: "0.0.0.0:0".into(),
                requests_per_minute: 5,
            },
        )
        .unwrap();
        assert!(
            start(public)
                .await
                .unwrap_err()
                .to_string()
                .contains("not a loopback address")
        );
        let (l, _d) = link(true);
        assert!(start(l).await.unwrap().unwrap().ip().is_loopback());
    }

    #[test]
    fn tokens_are_hashed_rotated_and_revoked() {
        let (l, dir) = link(true);
        let old = l.issue_token("grok-bot").unwrap();
        assert_eq!(l.authenticate(&old).as_deref(), Some("grok-bot"));
        let stored = std::fs::read_to_string(dir.path().join("secrets/agent-link.json")).unwrap();
        assert!(!stored.contains(&old), "the token itself is never stored");
        let new = l.issue_token("grok-bot").unwrap();
        assert_eq!(
            l.authenticate(&old),
            None,
            "rotation invalidates the old token"
        );
        assert_eq!(l.authenticate(&new).as_deref(), Some("grok-bot"));
        let dots = l.issue_token("openai-dots").unwrap();
        assert_eq!(l.authenticate(&dots).as_deref(), Some("openai-dots"));
        assert!(l.revoke("grok-bot").unwrap());
        assert_eq!(l.authenticate(&new), None);
        assert_eq!(l.authenticate(""), None);
        assert!(l.issue_token("unknown").is_err());
        // Survives a restart.
        let again = AgentLink::open(dir.path(), AgentLinkConfig::default()).unwrap();
        assert_eq!(again.authenticate(&dots).as_deref(), Some("openai-dots"));
    }

    #[test]
    fn failed_token_writes_keep_the_current_token_valid() {
        let (link, dir) = link(true);
        let token = link.issue_token("grok-bot").unwrap();
        let path = AgentLink::token_path(dir.path());
        let backup = path.with_extension("backup");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(link.issue_token("grok-bot").is_err());
        assert_eq!(link.authenticate(&token).as_deref(), Some("grok-bot"));
        assert!(link.revoke("grok-bot").is_err());
        assert_eq!(link.authenticate(&token).as_deref(), Some("grok-bot"));
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(backup, path).unwrap();
        let restarted = AgentLink::open(dir.path(), AgentLinkConfig::default()).unwrap();
        assert_eq!(restarted.authenticate(&token).as_deref(), Some("grok-bot"));
    }

    #[tokio::test]
    async fn requires_a_valid_token_and_refuses_browsers() {
        let (l, _d) = link(true);
        let token = l.issue_token("grok-bot").unwrap();
        let addr = start(l.clone()).await.unwrap().unwrap();
        let init = call(
            1,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
        );
        let (status, head, _) = http(addr, post(None, &init, "")).await;
        assert_eq!(status, 401);
        assert!(head.contains("www-authenticate: Bearer"));
        assert_eq!(http(addr, post(Some("bl_wrong"), &init, "")).await.0, 401);
        let old = token.clone();
        let _new = l.issue_token("grok-bot").unwrap();
        assert_eq!(
            http(addr, post(Some(&old), &init, "")).await.0,
            401,
            "old token"
        );
        let new = l.issue_token("grok-bot").unwrap();
        assert_eq!(
            http(
                addr,
                post(Some(&new), &init, "sec-fetch-site: same-origin\r\n")
            )
            .await
            .0,
            403,
            "same-origin browser requests can omit Origin"
        );
        assert_eq!(
            http(
                addr,
                post(Some(&new), &init, "origin: https://evil.example\r\n")
            )
            .await
            .0,
            403
        );
        assert_eq!(http(addr, post(Some(&new), &init, "")).await.0, 200);
        let get = format!("GET /mcp HTTP/1.1\r\nauthorization: Bearer {new}\r\n\r\n");
        assert_eq!(http(addr, get).await.0, 405);
        let other = format!("GET /link/status HTTP/1.1\r\nauthorization: Bearer {new}\r\n\r\n");
        assert_eq!(
            http(addr, other).await.0,
            404,
            "the owner API is not on the public port"
        );
    }

    #[tokio::test]
    async fn bounds_bodies_and_rates() {
        let (l, _d) = limited(true, 5);
        let token = l.issue_token("muse-app").unwrap();
        let addr = start(l).await.unwrap().unwrap();
        // Refused from the declared length, before any of the body is read.
        let big = format!(
            "POST /mcp HTTP/1.1\r\nauthorization: Bearer {token}\r\ncontent-length: {}\r\n\r\n",
            BODY_LIMIT + 1
        );
        assert_eq!(http(addr, big).await.0, 413);
        let huge_headers = format!(
            "POST /mcp HTTP/1.1\r\nx-pad: {}\r\n\r\n",
            "a".repeat(HEADER_LIMIT)
        );
        assert_eq!(http(addr, huge_headers).await.0, 413);
        let chunked = format!(
            "POST /mcp HTTP/1.1\r\nauthorization: Bearer {token}\r\ntransfer-encoding: chunked\r\n\r\n0\r\n\r\n"
        );
        assert_eq!(http(addr, chunked).await.0, 411);
        let ping = call(2, "ping", json!({}));
        // Neither refused request above was counted; the limit is 5 a minute.
        let mut statuses = Vec::new();
        for _ in 0..6 {
            statuses.push(http(addr, post(Some(&token), &ping, "")).await.0);
        }
        assert_eq!(statuses.iter().filter(|s| **s == 200).count(), 5);
        assert_eq!(*statuses.last().unwrap(), 429);
        assert_eq!(
            http(addr, post(Some(&token), &json!([ping]), "")).await.0,
            429
        );
    }

    #[tokio::test]
    async fn mcp_initialize_and_tools_list_conform() {
        let (l, _d) = link(true);
        let token = l.issue_token("openai-dots").unwrap();
        let addr = start(l).await.unwrap().unwrap();
        let (status, _, init) = http(addr, post(Some(&token), &call(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "chatgpt", "version": "1" } })), "")).await;
        assert_eq!(status, 200);
        assert_eq!(init["jsonrpc"], "2.0");
        assert_eq!(init["id"], 1);
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            init["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "bridge-agent-link");
        // Unknown versions get the newest one Agent Link speaks.
        let (_, _, other) = http(
            addr,
            post(
                Some(&token),
                &call(2, "initialize", json!({ "protocolVersion": "1999-01-01" })),
                "",
            ),
        )
        .await;
        assert_eq!(other["result"]["protocolVersion"], MCP_VERSIONS[0]);
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let (status, _, body) = http(
            addr,
            post(
                Some(&token),
                &initialized,
                "mcp-protocol-version: 2025-06-18\r\n",
            ),
        )
        .await;
        assert_eq!((status, body), (202, Value::Null));
        assert_eq!(
            http(
                addr,
                post(
                    Some(&token),
                    &call(3, "ping", json!({})),
                    "mcp-protocol-version: 1.0\r\n"
                )
            )
            .await
            .0,
            400
        );
        let (_, _, list) = http(
            addr,
            post(
                Some(&token),
                &call(4, "tools/list", json!({})),
                "mcp-protocol-version: 2025-06-18\r\n",
            ),
        )
        .await;
        let tools = list["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "bridge_inbox",
                "bridge_reply",
                "bridge_post",
                "bridge_status"
            ]
        );
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert!(t["description"].as_str().unwrap().len() > 20);
        }
        let (_, _, unknown) = http(
            addr,
            post(Some(&token), &call(5, "resources/list", json!({})), ""),
        )
        .await;
        assert_eq!(unknown["error"]["code"], -32601);
        let (_, _, bad_tool) = http(
            addr,
            post(
                Some(&token),
                &tool(6, "run_shell", json!({ "cmd": "ls" })),
                "",
            ),
        )
        .await;
        assert_eq!(bad_tool["error"]["code"], -32602);
        let (status, _, parse) = http(addr, post(Some(&token), &json!("not json-rpc"), "")).await;
        assert_eq!(
            (status, parse["error"]["code"].as_i64()),
            (400, Some(-32600))
        );
    }

    #[tokio::test]
    async fn validates_json_rpc_envelopes_and_distinguishes_requests_from_notifications() {
        let (link, _dir) = link(true);
        let token = link.issue_token("openai-dots").unwrap();
        let addr = start(link.clone()).await.unwrap().unwrap();
        for invalid in [
            json!({}),
            json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": null, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": true, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": 1, "method": 5}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "result": {}}),
        ] {
            let (status, _, reply) = http(addr, post(Some(&token), &invalid, "")).await;
            assert_eq!(status, 400, "{invalid}");
            assert_eq!(reply["error"]["code"], -32600);
            assert_eq!(reply["id"], Value::Null);
        }
        assert!(link.status()["platforms"][1]["lastSeen"].is_null());

        let ping = json!({"jsonrpc": "2.0", "id": "ping-1", "method": "ping"});
        let broken = post(Some(&token), &ping, "")
            .replace(&ping.to_string(), &"!".repeat(ping.to_string().len()));
        let (status, _, reply) = http(addr, broken).await;
        assert_eq!(status, 400);
        assert_eq!(reply["error"]["code"], -32700);

        let reply = http(addr, post(Some(&token), &ping, "")).await;
        assert_eq!((reply.0, reply.2["id"].as_str()), (200, Some("ping-1")));
        let response = json!({"jsonrpc": "2.0", "id": 5, "result": {}});
        let accepted = http(addr, post(Some(&token), &response, "")).await;
        assert_eq!((accepted.0, accepted.2), (202, Value::Null));
        let (_, _, bad_args) = http(
            addr,
            post(Some(&token), &tool(6, "bridge_inbox", json!([1])), ""),
        )
        .await;
        assert_eq!(bad_args["error"]["code"], -32602);
    }

    #[tokio::test]
    async fn inbox_reply_post_round_trip() {
        let (l, _d) = link(true);
        let grok = l.issue_token("grok-bot").unwrap();
        let muse = l.issue_token("muse-app").unwrap();
        let addr = start(l.clone()).await.unwrap().unwrap();
        let sent = l
            .send_from_user("grok-bot", None, "Summarise today's news")
            .unwrap();
        let cid = sent["conversation_id"].as_str().unwrap().to_string();
        assert_eq!(l.conversations("grok-bot")[0]["waiting"], true);
        assert_eq!(l.status()["platforms"][0]["waiting"], 1);
        assert!(l.status()["platforms"][0]["lastSeen"].is_null());

        // Another platform sees nothing.
        let (_, _, empty) = http(
            addr,
            post(Some(&muse), &tool(1, "bridge_inbox", json!({})), ""),
        )
        .await;
        assert_eq!(empty["result"]["structuredContent"]["messages"], json!([]));

        let (_, _, inbox) = http(
            addr,
            post(
                Some(&grok),
                &tool(2, "bridge_inbox", json!({ "limit": 5 })),
                "",
            ),
        )
        .await;
        let messages = &inbox["result"]["structuredContent"]["messages"];
        assert_eq!(messages[0]["text"], "Summarise today's news");
        assert_eq!(messages[0]["conversation_id"], cid.as_str());
        assert_eq!(inbox["result"]["isError"], false);
        assert!(
            inbox["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Summarise")
        );
        // Delivered once.
        let (_, _, again) = http(
            addr,
            post(Some(&grok), &tool(3, "bridge_inbox", json!({})), ""),
        )
        .await;
        assert_eq!(again["result"]["structuredContent"]["messages"], json!([]));
        assert_eq!(l.conversations("grok-bot")[0]["waiting"], false);
        assert!(l.status()["platforms"][0]["lastSeen"].is_i64());

        let (_, _, reply) = http(
            addr,
            post(
                Some(&grok),
                &tool(
                    4,
                    "bridge_reply",
                    json!({ "conversation_id": cid, "text": "Here is the summary." }),
                ),
                "",
            ),
        )
        .await;
        assert_eq!(reply["result"]["isError"], false);
        let convo = l.conversation(&cid).unwrap();
        assert_eq!(
            convo
                .messages
                .iter()
                .map(|m| m.from.as_str())
                .collect::<Vec<_>>(),
            ["user", "agent"]
        );
        assert_eq!(convo.messages[1].text, "Here is the summary.");

        // Muse cannot reply into Grok Bot's conversation.
        let (_, _, stolen) = http(
            addr,
            post(
                Some(&muse),
                &tool(
                    5,
                    "bridge_reply",
                    json!({ "conversation_id": cid, "text": "hi" }),
                ),
                "",
            ),
        )
        .await;
        assert_eq!(stolen["result"]["isError"], true);
        let (_, _, empty_text) = http(
            addr,
            post(
                Some(&grok),
                &tool(
                    6,
                    "bridge_reply",
                    json!({ "conversation_id": cid, "text": "  " }),
                ),
                "",
            ),
        )
        .await;
        assert_eq!(empty_text["result"]["isError"], true);

        let (_, _, posted) = http(
            addr,
            post(
                Some(&muse),
                &tool(
                    7,
                    "bridge_post",
                    json!({ "text": "Your flight is delayed.", "title": "Flight" }),
                ),
                "",
            ),
        )
        .await;
        let new_id = posted["result"]["structuredContent"]["conversation_id"]
            .as_str()
            .unwrap();
        assert_eq!(l.conversations("muse-app")[0]["title"], "Flight");
        assert_eq!(l.conversation(new_id).unwrap().messages[0].from, "agent");

        let (_, _, status) = http(
            addr,
            post(Some(&grok), &tool(8, "bridge_status", json!({})), ""),
        )
        .await;
        assert_eq!(status["result"]["structuredContent"]["unread"], 0);
        assert_eq!(status["result"]["structuredContent"]["conversations"], 1);
    }

    #[tokio::test]
    async fn owner_api_needs_the_pairing_token() {
        let (l, _d) = link(true);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let owner = "o".repeat(64);
        let server = {
            let (l, owner) = (l.clone(), owner.clone());
            tokio::spawn(async move {
                loop {
                    let (s, _) = listener.accept().await.unwrap();
                    let (l, owner) = (l.clone(), owner.clone());
                    tokio::spawn(async move { serve_owner(l, s, &owner, true).await });
                }
            })
        };
        let req = |method: &str, path: &str, token: &str, body: &str| {
            format!(
                "{method} {path} HTTP/1.1\r\nauthorization: Bearer {token}\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
        };
        assert_eq!(
            http(addr, req("GET", "/link/status", "wrong", "")).await.0,
            401
        );
        let (_, _, status) = http(addr, req("GET", "/link/status", &owner, "")).await;
        assert_eq!(status["platforms"].as_array().unwrap().len(), 3);
        let (_, _, issued) = http(
            addr,
            req("POST", "/link/platforms/grok-bot/token", &owner, ""),
        )
        .await;
        let token = issued["token"].as_str().unwrap();
        assert_eq!(l.authenticate(token).as_deref(), Some("grok-bot"));
        let (_, _, sent) = http(
            addr,
            req(
                "POST",
                "/link/platforms/grok-bot/messages",
                &owner,
                r#"{"text":"hi"}"#,
            ),
        )
        .await;
        let cid = sent["conversation_id"].as_str().unwrap();
        let (_, _, convo) = http(
            addr,
            req("GET", &format!("/link/conversations/{cid}"), &owner, ""),
        )
        .await;
        assert_eq!(convo["messages"][0]["text"], "hi");
        let (s, _, _) = http(
            addr,
            req(
                "POST",
                "/link/platforms/nope/messages",
                &owner,
                r#"{"text":"hi"}"#,
            ),
        )
        .await;
        assert_eq!(s, 400);
        let (_, _, revoked) = http(
            addr,
            req("DELETE", "/link/platforms/grok-bot/token", &owner, ""),
        )
        .await;
        assert_eq!(revoked["revoked"], true);
        assert_eq!(l.authenticate(token), None);
        server.abort();
    }

    #[tokio::test]
    async fn the_owner_can_turn_it_on_and_off_without_a_restart_and_the_choice_sticks() {
        // Off in runtime.toml; the app switches it on while Bridge Native is running.
        let (l, dir) = link(false);
        assert!(!l.enabled());
        assert_eq!(l.address(), None);
        let status = l.set_enabled(true).await.unwrap();
        assert_eq!(status["enabled"], true);
        assert_eq!(status["listening"], true);
        let addr = l.address().unwrap();
        assert!(addr.ip().is_loopback(), "still loopback only");
        let token = l.issue_token("grok-bot").unwrap();
        let init = call(1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(http(addr, post(Some(&token), &init, "")).await.0, 200);
        assert_eq!(http(addr, post(Some("bl_wrong"), &init, "")).await.0, 401);
        // The choice is saved: a restart with the same runtime.toml comes back on.
        let again = AgentLink::open(dir.path(), AgentLinkConfig::default()).unwrap();
        assert!(again.enabled());
        // Switching off closes the port at once and survives a restart, even if runtime.toml says on.
        let status = l.set_enabled(false).await.unwrap();
        assert_eq!(status["listening"], false);
        assert!(
            TcpStream::connect(addr).await.is_err(),
            "the port is closed"
        );
        let stored = AgentLinkConfig {
            enabled: true,
            ..AgentLinkConfig::default()
        };
        let again = AgentLink::open(dir.path(), stored).unwrap();
        assert!(!again.enabled(), "the app's choice wins over runtime.toml");
        assert_eq!(again.listen().await.unwrap(), None);
        // Tokens survive turning it off and on.
        assert_eq!(l.authenticate(&token).as_deref(), Some("grok-bot"));
        l.set_enabled(true).await.unwrap();
        assert!(l.address().is_some());
        l.set_enabled(false).await.unwrap();
    }

    #[tokio::test]
    async fn a_busy_port_is_explained_and_nothing_is_saved() {
        let squatter = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = AgentLinkConfig {
            enabled: false,
            listen: squatter.local_addr().unwrap().to_string(),
            requests_per_minute: 10,
        };
        let l = AgentLink::open(dir.path(), config.clone()).unwrap();
        let error = l.set_enabled(true).await.unwrap_err().to_string();
        assert!(error.contains("already used by another program"), "{error}");
        assert!(!l.enabled(), "a failed switch-on is not remembered");
        assert!(!AgentLink::settings_path(dir.path()).exists());
        // A corrupt settings file fails closed rather than turning Agent Link on.
        std::fs::create_dir_all(dir.path().join("agent-link")).unwrap();
        std::fs::write(AgentLink::settings_path(dir.path()), b"{not json").unwrap();
        let on = AgentLinkConfig {
            enabled: true,
            ..config
        };
        assert!(!AgentLink::open(dir.path(), on).unwrap().enabled());
    }

    #[test]
    fn public_addresses_must_be_public_https_origins() {
        assert_eq!(
            normalize_public_url(" https://Bridge.Example.com/mcp/ ").unwrap(),
            "https://bridge.example.com"
        );
        assert_eq!(
            normalize_public_url("https://x.trycloudflare.com:8443").unwrap(),
            "https://x.trycloudflare.com:8443"
        );
        for bad in [
            "http://bridge.example.com",
            "https://127.0.0.1",
            "https://[::1]",
            "https://10.0.0.5",
            "https://192.168.1.2",
            "https://100.101.102.103",
            "https://169.254.169.254",
            "https://localhost",
            "https://printer.local",
            "https://intranet",
            "https://user:pw@bridge.example.com",
            "https://bridge.example.com/other",
            "https://bridge.example.com/?a=1",
            "not a url",
        ] {
            assert!(
                normalize_public_url(bad).is_err(),
                "{bad} should be refused"
            );
        }
    }

    #[tokio::test]
    async fn settings_routes_need_the_local_admin_token() {
        let (l, dir) = link(false);
        let admin = "a".repeat(64);
        std::fs::write(dir.path().join("admin-token"), &admin).unwrap();
        let owner = "o".repeat(64);
        let serve = |local: bool| {
            let (l, owner) = (l.clone(), owner.clone());
            async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                tokio::spawn(async move {
                    loop {
                        let (s, _) = listener.accept().await.unwrap();
                        let (l, owner) = (l.clone(), owner.clone());
                        tokio::spawn(async move { serve_owner(l, s, &owner, local).await });
                    }
                });
                addr
            }
        };
        let req = |path: &str, admin: Option<&str>, body: &str| {
            format!(
                "POST {path} HTTP/1.1\r\nauthorization: Bearer {owner}\r\n{}content-length: {}\r\n\r\n{body}",
                admin
                    .map(|a| format!("x-bridge-admin: {a}\r\n"))
                    .unwrap_or_default(),
                body.len()
            )
        };
        let local = serve(true).await;
        let remote = serve(false).await;
        let on = r#"{"enabled":true}"#;
        // The pairing token alone is not enough, and a paired device elsewhere never is.
        assert_eq!(
            http(local, req("/link/admin/enabled", None, on)).await.0,
            403
        );
        assert_eq!(
            http(local, req("/link/admin/enabled", Some("wrong"), on))
                .await
                .0,
            403
        );
        assert_eq!(
            http(remote, req("/link/admin/enabled", Some(&admin), on))
                .await
                .0,
            403,
            "not from this computer"
        );
        assert!(!l.enabled());
        // From this computer, with the admin token: on, a public address, off.
        let (s, _, body) = http(local, req("/link/admin/enabled", Some(&admin), on)).await;
        assert_eq!((s, &body["listening"]), (200, &json!(true)));
        let (s, _, body) = http(
            local,
            req(
                "/link/admin/public-url",
                Some(&admin),
                r#"{"url":"https://bridge.example.com/mcp"}"#,
            ),
        )
        .await;
        assert_eq!(s, 200);
        assert_eq!(body["endpoint"], "https://bridge.example.com/mcp");
        assert_eq!(body["publicSource"], "custom");
        let (s, _, body) = http(
            local,
            req(
                "/link/admin/public-url",
                Some(&admin),
                r#"{"url":"http://10.0.0.1"}"#,
            ),
        )
        .await;
        assert_eq!(s, 400);
        assert!(body["error"].as_str().unwrap().contains("https"));
        let (_, _, body) = http(
            local,
            req("/link/admin/enabled", Some(&admin), r#"{"enabled":false}"#),
        )
        .await;
        assert_eq!(body["listening"], false);
        // The tunnel needs Agent Link on.
        let (s, _, body) = http(local, req("/link/admin/tunnel/start", Some(&admin), "{}")).await;
        assert_eq!(s, 400);
        assert!(body["error"].is_string());
    }
}
