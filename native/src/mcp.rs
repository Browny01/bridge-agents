//! MCP client: servers become lazy namespaces inside cells.
//!
//! The prompt names the configured servers and nothing else. A cell lists a server's tools
//! with `mcp.tools("name")` (compact signatures) and calls one with `use("name").tool({...})`.
//! Connections start on first use and stay open. Both stdio servers and Streamable HTTP
//! servers (JSON or SSE responses, `Mcp-Session-Id`) are supported, with bearer headers or
//! OAuth (`bridge-native mcp login NAME`).
//!
//! Configuration lives in `<home>/mcp.toml` (owner-only, unreadable from cells) and is re-read
//! on every use, so edits apply without a restart.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROTOCOL: &str = "2025-06-18";

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
pub struct Server {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// `oauth` to sign in with `bridge-native mcp login NAME`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Results from trusted servers don't mark the conversation as having read untrusted content.
    #[serde(default)]
    pub trusted: bool,
    /// Only these tools are offered (all when empty).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    /// Fixed loopback port for the OAuth redirect, for servers that need a known one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_port: Option<u16>,
    /// Seconds to wait for one response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct McpConfig {
    #[serde(default)]
    pub servers: BTreeMap<String, Server>,
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join("mcp.toml")
}

pub fn load(home: &Path) -> Result<McpConfig> {
    match std::fs::read_to_string(config_path(home)) {
        Ok(text) => toml::from_str(&text).context("mcp.toml is invalid"),
        Err(_) => Ok(McpConfig::default()),
    }
}

pub fn save(home: &Path, config: &McpConfig) -> Result<()> {
    let path = config_path(home);
    let text = format!(
        "# MCP servers for Bridge Native. Edits apply on next use.\n# Keys: command/args/env (stdio) or url/headers/auth = \"oauth\" (HTTP), enabled, trusted, tools, timeout.\n\n{}",
        toml::to_string(config)?
    );
    std::fs::write(&path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[derive(Serialize, Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// Compact TypeScript-style parameter list, such as `{query: string, limit?: number}`.
    pub params: String,
}

enum Transport {
    Stdio {
        child: Child,
        stdin: ChildStdin,
        rx: Receiver<Value>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
        oauth: bool,
        session: Option<String>,
        http: reqwest::blocking::Client,
    },
}

pub struct Client {
    name: String,
    home: PathBuf,
    transport: Transport,
    next: u64,
    timeout: Duration,
    tools: Option<Vec<Value>>,
    pub instructions: String,
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Transport::Stdio { child, .. } = &mut self.transport {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Parses one JSON-RPC message out of an SSE body.
fn sse_messages(body: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut data = String::new();
    for line in body.lines().chain(std::iter::once("")) {
        if let Some(d) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(d.trim_start());
        } else if line.is_empty() && !data.is_empty() {
            if let Ok(v) = serde_json::from_str(&data) {
                out.push(v);
            }
            data.clear();
        }
    }
    out
}

impl Client {
    pub fn connect(home: &Path, name: &str, s: &Server) -> Result<Client> {
        let timeout = Duration::from_secs(s.timeout.unwrap_or(60));
        let transport = if let Some(cmd) = &s.command {
            let mut c = Command::new(cmd);
            c.args(&s.args)
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            for k in crate::sandbox::KEEP_ENV {
                if let Some(v) = std::env::var_os(k) {
                    c.env(k, v);
                }
            }
            c.envs(&s.env);
            let mut child = c
                .spawn()
                .with_context(|| format!("start MCP server `{name}` ({cmd})"))?;
            let stdin = child.stdin.take().context("no stdin")?;
            let stdout = child.stdout.take().context("no stdout")?;
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(v) = serde_json::from_str::<Value>(&line)
                        && tx.send(v).is_err()
                    {
                        break;
                    }
                }
            });
            Transport::Stdio { child, stdin, rx }
        } else if let Some(url) = &s.url {
            Transport::Http {
                url: url.clone(),
                headers: s.headers.clone(),
                oauth: s.auth.as_deref() == Some("oauth"),
                session: None,
                http: reqwest::blocking::Client::builder()
                    .user_agent(concat!("BridgeNative/", env!("CARGO_PKG_VERSION")))
                    .timeout(timeout)
                    .build()?,
            }
        } else {
            bail!("MCP server `{name}` needs a command or a url in mcp.toml");
        };
        let mut client = Client {
            name: name.to_string(),
            home: home.to_path_buf(),
            transport,
            next: 0,
            timeout,
            tools: None,
            instructions: String::new(),
        };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": { "name": "bridge-native", "version": env!("CARGO_PKG_VERSION") }
            }),
        )?;
        client.instructions = init["instructions"].as_str().unwrap_or("").to_string();
        client.notify("notifications/initialized")?;
        Ok(client)
    }

    fn notify(&mut self, method: &str) -> Result<()> {
        let msg = json!({ "jsonrpc": "2.0", "method": method });
        match &mut self.transport {
            Transport::Stdio { stdin, .. } => {
                writeln!(stdin, "{msg}")?;
                stdin.flush()?;
            }
            Transport::Http { .. } => {
                let _ = self.post(&msg);
            }
        }
        Ok(())
    }

    fn post(&mut self, msg: &Value) -> Result<reqwest::blocking::Response> {
        let (name, home) = (self.name.clone(), self.home.clone());
        let Transport::Http {
            url,
            headers,
            oauth,
            session,
            http,
        } = &mut self.transport
        else {
            unreachable!()
        };
        let mut req = http
            .post(url.as_str())
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL)
            .body(msg.to_string());
        for (k, v) in headers.iter() {
            req = req.header(k, v);
        }
        if *oauth {
            let token = crate::mcp_auth::token(&home, &name, url)?;
            req = req.bearer_auth(token);
        }
        if let Some(s) = session {
            req = req.header("mcp-session-id", s.as_str());
        }
        let resp = req.send()?;
        if let Some(s) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *session = Some(s.to_string());
        }
        if resp.status() == 401 || resp.status() == 403 {
            bail!(
                "MCP server `{name}` refused the request ({}). {}",
                resp.status(),
                if *oauth {
                    format!("Sign in again with `bridge-native mcp login {name}`.")
                } else {
                    "Check its token in Bridge (Settings → MCP servers) or mcp.toml.".into()
                }
            );
        }
        Ok(resp)
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let reply = match &mut self.transport {
            Transport::Stdio { stdin, rx, child } => {
                writeln!(stdin, "{msg}").context("MCP server closed its input")?;
                stdin.flush()?;
                let deadline = std::time::Instant::now() + self.timeout;
                loop {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    let v = rx.recv_timeout(left).map_err(|_| {
                        if child.try_wait().ok().flatten().is_some() {
                            anyhow!("MCP server `{}` exited", self.name)
                        } else {
                            anyhow!(
                                "MCP server `{}` didn't answer `{method}` in time",
                                self.name
                            )
                        }
                    })?;
                    if v["id"] == json!(id) && v.get("method").is_none() {
                        break v;
                    }
                    // Requests from the server (sampling, roots): decline them so it never waits.
                    if v.get("method").is_some() && !v["id"].is_null() {
                        let no = json!({ "jsonrpc": "2.0", "id": v["id"], "error": { "code": -32601, "message": "not supported by Bridge Native" } });
                        writeln!(stdin, "{no}")?;
                        stdin.flush()?;
                    }
                }
            }
            Transport::Http { .. } => {
                let resp = self.post(&msg)?;
                let status = resp.status();
                let ctype = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let body = resp.text()?;
                if !status.is_success() {
                    bail!(
                        "MCP server `{}` answered {status}: {}",
                        self.name,
                        body.chars().take(300).collect::<String>()
                    );
                }
                if ctype.contains("text/event-stream") {
                    sse_messages(&body)
                        .into_iter()
                        .find(|v| v["id"] == json!(id))
                        .with_context(|| format!("no reply to `{method}` in the event stream"))?
                } else {
                    serde_json::from_str(&body).context("MCP server sent invalid JSON")?
                }
            }
        };
        if let Some(e) = reply.get("error") {
            bail!("{}", e["message"].as_str().unwrap_or("MCP request failed"));
        }
        Ok(reply["result"].clone())
    }

    /// The server's tools (cached for the life of the connection).
    pub fn tool_defs(&mut self) -> Result<Vec<Value>> {
        if let Some(t) = &self.tools {
            return Ok(t.clone());
        }
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let r = self.request("tools/list", params)?;
            all.extend(r["tools"].as_array().cloned().unwrap_or_default());
            cursor = r["nextCursor"].as_str().map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        self.tools = Some(all.clone());
        Ok(all)
    }
}

/// `{query: string, limit?: number}` from a JSON Schema.
pub fn signature(schema: &Value) -> String {
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let Some(props) = schema["properties"].as_object() else {
        return "{}".into();
    };
    let ty = |p: &Value| -> String {
        if let Some(e) = p["enum"].as_array() {
            return e
                .iter()
                .take(6)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" | ");
        }
        match p["type"].as_str() {
            Some("array") => format!("{}[]", p["items"]["type"].as_str().unwrap_or("any")),
            Some(t) => t.replace("integer", "number"),
            None => "any".into(),
        }
    };
    let parts: Vec<String> = props
        .iter()
        .map(|(k, p)| {
            format!(
                "{k}{}: {}",
                if required.contains(&k.as_str()) {
                    ""
                } else {
                    "?"
                },
                ty(p)
            )
        })
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// What a tool call returns to the cell: structured content, or text (parsed as JSON when it is).
pub fn result_value(r: &Value) -> Result<Value> {
    let text: Vec<String> = r["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|c| match c["type"].as_str() {
                    Some("text") => c["text"].as_str().unwrap_or("").to_string(),
                    Some("resource") => c["resource"]["text"]
                        .as_str()
                        .unwrap_or("[resource]")
                        .to_string(),
                    Some(other) => format!("[{other}]"),
                    None => String::new(),
                })
                .collect()
        })
        .unwrap_or_default();
    let joined = text.join("\n");
    if r["isError"].as_bool() == Some(true) {
        bail!(
            "{}",
            if joined.is_empty() {
                "the tool reported an error".into()
            } else {
                joined
            }
        );
    }
    if !r["structuredContent"].is_null() {
        return Ok(r["structuredContent"].clone());
    }
    Ok(serde_json::from_str(&joined).unwrap_or(Value::String(joined)))
}

/// Live connections, shared by every cell.
#[derive(Default)]
pub struct Hub {
    clients: Mutex<HashMap<String, Arc<Mutex<Client>>>>,
}

impl Hub {
    fn server(home: &Path, name: &str) -> Result<Server> {
        let s = load(home)?
            .servers
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow!("no MCP server named `{name}`; mcp.servers() lists them"))?;
        if !s.enabled {
            bail!("the MCP server `{name}` is turned off");
        }
        Ok(s)
    }

    fn client(&self, home: &Path, name: &str) -> Result<Arc<Mutex<Client>>> {
        let s = Self::server(home, name)?;
        if let Some(c) = self.clients.lock().unwrap().get(name) {
            return Ok(c.clone());
        }
        let c = Arc::new(Mutex::new(Client::connect(home, name, &s)?));
        self.clients
            .lock()
            .unwrap()
            .insert(name.to_string(), c.clone());
        Ok(c)
    }

    /// Closes a connection; the next use reconnects with the current configuration.
    pub fn reset(&self, name: &str) {
        self.clients.lock().unwrap().remove(name);
    }

    /// Runs `f` on a connection, reconnecting once if it broke.
    fn with<T>(&self, home: &Path, name: &str, f: impl Fn(&mut Client) -> Result<T>) -> Result<T> {
        let c = self.client(home, name)?;
        let first = f(&mut c.lock().unwrap());
        match first {
            Ok(v) => Ok(v),
            Err(e) if e.to_string().contains("exited") || e.to_string().contains("closed") => {
                self.reset(name);
                let c = self.client(home, name)?;
                let mut guard = c.lock().unwrap();
                f(&mut guard)
            }
            Err(e) => Err(e),
        }
    }

    pub fn tools(&self, home: &Path, name: &str) -> Result<Vec<Tool>> {
        let s = Self::server(home, name)?;
        let defs = self.with(home, name, |c| c.tool_defs())?;
        Ok(defs
            .iter()
            .filter(|t| {
                s.tools.is_empty()
                    || s.tools
                        .iter()
                        .any(|n| Some(n.as_str()) == t["name"].as_str())
            })
            .map(|t| Tool {
                name: t["name"].as_str().unwrap_or("").to_string(),
                description: t["description"]
                    .as_str()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(240)
                    .collect(),
                params: signature(&t["inputSchema"]),
            })
            .collect())
    }

    pub fn call(&self, home: &Path, name: &str, tool: &str, args: Value) -> Result<Value> {
        let s = Self::server(home, name)?;
        if !s.tools.is_empty() && !s.tools.iter().any(|t| t == tool) {
            bail!("`{tool}` isn't offered by `{name}` (mcp.toml limits its tools)");
        }
        let args = if args.is_null() { json!({}) } else { args };
        let r = self.with(home, name, |c| {
            c.request("tools/call", json!({ "name": tool, "arguments": args }))
        })?;
        result_value(&r)
    }

    /// Connects afresh and lists tool names, for "Test connection" in Bridge.
    pub fn test(&self, home: &Path, name: &str) -> Result<Vec<String>> {
        self.reset(name);
        Ok(self
            .tools(home, name)?
            .into_iter()
            .map(|t| t.name)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_and_results() {
        let schema = json!({"type": "object", "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}, "tags": {"type": "array", "items": {"type": "string"}}, "mode": {"enum": ["a", "b"]}}, "required": ["query"]});
        assert_eq!(
            signature(&schema),
            "{limit?: number, mode?: \"a\" | \"b\", query: string, tags?: string[]}"
        );
        assert_eq!(
            result_value(&json!({"content": [{"type": "text", "text": "{\"n\": 2}"}]})).unwrap(),
            json!({"n": 2})
        );
        assert_eq!(
            result_value(
                &json!({"content": [{"type": "text", "text": "hi"}], "structuredContent": {"x": 1}})
            )
            .unwrap(),
            json!({"x": 1})
        );
        assert!(
            result_value(&json!({"content": [{"type": "text", "text": "bad"}], "isError": true}))
                .is_err()
        );
        let sse = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n\n";
        assert_eq!(sse_messages(sse)[0]["id"], 3);
    }
}
