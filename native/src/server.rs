//! Bridge Native Protocol: JSON-RPC 2.0 over WebSocket.
//!
//! Authentication: the client offers subprotocols `bridge-native-v1` and
//! `bridge-native.token.<token>` (or `?token=` in the URL, for browsers that cannot set
//! subprotocols). The token lives in `<home>/token`, readable only by the user.
//! Events are pushed as `{"method":"event","params":Event}`; durable events carry `seq`
//! so a reconnecting client resumes exactly where it stopped.

use crate::engine::Engine;
use crate::journal::Agent;
use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

pub const PROTOCOL: &str = "bridge-native-v1";

pub fn load_or_create_token(home: &Path) -> Result<String> {
    private_token(&home.join("token"))
}

fn private_token(path: &Path) -> Result<String> {
    if let Ok(t) = std::fs::read_to_string(path)
        && t.trim().len() >= 32
    {
        return Ok(t.trim().to_string());
    }
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    crate::files::write_private(path, token.as_bytes())?;
    Ok(token)
}

pub async fn serve(engine: Arc<Engine>) -> Result<()> {
    let listener = bind(&engine.config.listen).await?;
    serve_bound(engine, listener, false).await
}

pub async fn bind(listen: &str) -> Result<TcpListener> {
    // A quick restart can find the port briefly unavailable; retry for a few seconds.
    let mut attempt = 0;
    let listener = loop {
        match TcpListener::bind(listen).await {
            Ok(l) => break l,
            Err(e) if attempt < 40 => {
                attempt += 1;
                if attempt == 1 {
                    eprintln!("waiting for {} ({e})", listen);
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            Err(e) => return Err(e).with_context(|| format!("listen on {}", listen)),
        }
    };
    Ok(listener)
}

pub async fn serve_bound(engine: Arc<Engine>, listener: TcpListener, sidecar: bool) -> Result<()> {
    let addr = listener.local_addr()?;
    crate::gate::set_runtime_port(addr.port());
    let token = load_or_create_token(&engine.config.home)?;
    private_token(&engine.config.home.join("admin-token"))?;
    let link =
        crate::agent_link::AgentLink::open(&engine.config.home, engine.config.agent_link.clone())?;
    match crate::agent_link::start(link.clone()).await {
        Ok(Some(addr)) => eprintln!("Agent Link (MCP) listening on http://{addr}/mcp"),
        Ok(None) => {}
        Err(e) => eprintln!("Agent Link is off: {e:#}"),
    }
    if sidecar {
        use std::io::Write;
        println!("READY {addr}");
        std::io::stdout().flush()?;
    }
    eprintln!("bridge-native listening on ws://{addr}");
    if !loopback_listen(&engine.config.listen) {
        eprintln!(
            "warning: {} is not a loopback address. This server speaks plain ws://, so the token and \
             everything the agents say would cross the network unencrypted. Keep `listen` on \
             127.0.0.1 and publish it through TLS (a reverse proxy, Tailscale Serve, or an SSH tunnel).",
            engine.config.listen
        );
    }
    loop {
        let (stream, _) = listener.accept().await?;
        let (engine, token, link) = (engine.clone(), token.clone(), link.clone());
        tokio::spawn(async move {
            if let Err(e) = connection(engine, stream, token, link).await {
                eprintln!("connection closed: {e:#}");
            }
        });
    }
}

/// Whether a `listen` setting (`host:port`) only accepts connections from this computer.
pub fn loopback_listen(listen: &str) -> bool {
    match listen.parse::<std::net::SocketAddr>() {
        Ok(addr) => addr.ip().is_loopback(),
        Err(_) => listen
            .rsplit_once(':')
            .is_some_and(|(host, _)| host.eq_ignore_ascii_case("localhost")),
    }
}

/// Compares two secrets without stopping at the first differing byte, so response timing does not
/// reveal how much of a guessed token was right. Lengths are not secret (tokens have a fixed size).
pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn authorized(req: &Request, token: &str) -> (bool, bool) {
    let offered: Vec<String> = req
        .headers()
        .get_all("sec-websocket-protocol")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',').map(|p| p.trim().to_string()))
        .collect();
    // Check every offer (no early exit on the first match) with constant-time comparisons.
    let by_protocol = offered.iter().fold(false, |found, p| {
        found
            | p.strip_prefix("bridge-native.token.")
                .is_some_and(|t| ct_eq(t, token))
    });
    let by_query = req.uri().query().is_some_and(|q| {
        q.split('&').fold(false, |found, kv| {
            found | kv.strip_prefix("token=").is_some_and(|t| ct_eq(t, token))
        })
    });
    (
        by_protocol || by_query,
        offered.iter().any(|p| p == PROTOCOL),
    )
}

/// `POST /hooks/<routine>?key=…` on the same port: runs a webhook routine with the body.
async fn webhook(engine: Arc<Engine>, mut stream: TcpStream) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
            .await??;
        if n == 0 {
            bail!("closed");
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 64 * 1024 {
            bail!("headers too large");
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let len: usize = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse().unwrap_or(0))
        })
        .unwrap_or(0)
        .min(1024 * 1024);
    while buf.len() < header_end + len {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
            .await??;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body =
        String::from_utf8_lossy(&buf[header_end..(header_end + len).min(buf.len())]).to_string();
    let target = head.split_whitespace().nth(1).unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let id = path.trim_start_matches("/hooks/").trim_end_matches('/');
    let key = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("key="))
        .unwrap_or("");
    let (status, text) = match engine.webhook(id, key, &body) {
        Ok(()) => ("202 Accepted", "started"),
        Err(_) => ("404 Not Found", "unknown routine or wrong key"),
    };
    stream
        .write_all(format!("HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len()).as_bytes())
        .await?;
    Ok(())
}

#[allow(clippy::result_large_err)]
async fn connection(
    engine: Arc<Engine>,
    stream: TcpStream,
    token: String,
    link: Arc<crate::agent_link::AgentLink>,
) -> Result<()> {
    let local = stream.peer_addr()?.ip().is_loopback();
    let mut peek = [0u8; 24];
    if let Ok(Ok(n)) =
        tokio::time::timeout(std::time::Duration::from_secs(5), stream.peek(&mut peek)).await
    {
        if peek[..n].starts_with(b"POST /hooks/") {
            return webhook(engine, stream).await;
        }
        if peek[..n].starts_with(b"GET /api/display/ws") {
            return display_socket(engine, stream).await;
        }
        if peek[..n].starts_with(b"GET /a2a/") || peek[..n].starts_with(b"POST /a2a/") {
            return a2a(engine, stream).await;
        }
        if [&b"GET /link/"[..], b"POST /link/", b"DELETE /link/"]
            .iter()
            .any(|p| peek[..n].starts_with(p))
        {
            return crate::agent_link::serve_owner(link, stream, &token, local).await;
        }
    }
    let ws = tokio_tungstenite::accept_hdr_async(stream, |req: &Request, mut resp: Response| {
        let (ok, wants_protocol) = authorized(req, &token);
        if !ok {
            let mut err = ErrorResponse::new(Some("missing or wrong token".into()));
            *err.status_mut() = StatusCode::UNAUTHORIZED;
            return Err(err);
        }
        if wants_protocol {
            resp.headers_mut()
                .insert("sec-websocket-protocol", PROTOCOL.parse().unwrap());
        }
        Ok(resp)
    })
    .await?;
    let (mut sink, mut source) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sink.send(Message::text(text)).await.is_err() {
                break;
            }
        }
    });
    let mut subscriptions: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    // Viewer ids this connection minted: Take Over and Hand Back accept only these.
    let mut viewers: std::collections::HashSet<String> = Default::default();
    static CONNECTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let conn_id = CONNECTIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    // Attachments arriving in pieces (`blobs.write` with `more`), by upload id.
    let mut uploads: std::collections::HashMap<String, Vec<u8>> = Default::default();
    let mut provider_jobs = tokio::task::JoinSet::new();
    while let Some(msg) = source.next().await {
        let msg = msg?;
        let text = match msg {
            Message::Text(t) => t.to_string(),
            Message::Close(_) => break,
            _ => continue,
        };
        let req: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                let _ = out_tx.send(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}).to_string());
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req["method"].as_str().unwrap_or("").to_string();
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let reply = if method.starts_with("providers.") {
            if local
                && std::fs::read_to_string(engine.config.home.join("admin-token")).is_ok_and(
                    |token| {
                        token.trim().len() >= 32
                            && ct_eq(token.trim(), req["adminToken"].as_str().unwrap_or(""))
                    },
                )
            {
                if matches!(
                    method.as_str(),
                    "providers.install"
                        | "providers.probe"
                        | "providers.test"
                        | "providers.models"
                        | "providers.usage"
                ) {
                    while provider_jobs.try_join_next().is_some() {}
                    if provider_jobs.len() < 8 {
                        let engine = engine.clone();
                        let tx = out_tx.clone();
                        provider_jobs.spawn(async move{
                            let reply=crate::providers::rpc(&engine,&method,&params).await;
                            let body=match reply{
                                Ok(result)=>json!({"jsonrpc":"2.0","id":id,"result":result}),
                                Err(e)=>json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":e.to_string()}})
                            };
                            let _=tx.send(body.to_string());
                        });
                        continue;
                    }
                    Err(anyhow!("Provider checks busy. Try again shortly"))
                } else {
                    crate::providers::rpc(&engine, &method, &params).await
                }
            } else {
                Err(anyhow!("Local provider administration required"))
            }
        } else if method == "events.subscribe" {
            subscribe(&engine, &params, out_tx.clone()).map(|(handle, reply)| {
                subscriptions.push(handle);
                reply
            })
        } else if matches!(
            method.as_str(),
            "display.observe" | "display.lease.acquire" | "display.lease.release"
        ) {
            display_rpc(&engine, &method, &params, &mut viewers).await
        } else if method == "agents.relay" {
            // This Bridge can reach these agents on other platforms for agent.ask.
            let agents: Vec<crate::engine::RelayAgent> =
                serde_json::from_value(params["agents"].clone()).unwrap_or_default();
            let n = agents.len();
            engine.relay_join(conn_id, agents, out_tx.clone());
            Ok(json!({ "agents": n }))
        } else if method == "blobs.write" {
            blob_write(&engine, &params, &mut uploads)
        } else if method == "agents.reply" {
            let id = params["id"].as_str().unwrap_or("");
            let reply = match params["error"].as_str() {
                Some(e) => Err(e.to_string()),
                None => Ok(params["text"].as_str().unwrap_or("").to_string()),
            };
            engine.relay_reply(id, reply).map(|_| json!({ "ok": true }))
        } else {
            handle(&engine, &method, &params).await
        };
        let body = match reply {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(e) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": format!("{e:#}")}})
            }
        };
        if id.is_null() {
            continue; // notification
        }
        let _ = out_tx.send(body.to_string());
    }
    for s in subscriptions {
        s.abort();
    }
    engine.relay_leave(conn_id);
    writer.abort();
    Ok(())
}

/// The A2A token: lets remote agents and apps give your agents tasks (and nothing else).
pub fn a2a_token(home: &Path) -> Result<String> {
    let path = home.join("a2a-token");
    if let Ok(t) = std::fs::read_to_string(&path)
        && !t.trim().is_empty()
    {
        return Ok(t.trim().to_string());
    }
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    crate::files::write_private(&path, token.as_bytes())?;
    Ok(token)
}

/// The agent card for one agent (A2A 0.3, JSON-RPC).
fn agent_card(agent: &crate::journal::Agent, base: &str) -> Value {
    json!({
        "protocolVersion": "0.3.0",
        "name": agent.name,
        "description": format!("{}, an agent on Bridge Native. Send it a task in plain language.", agent.name),
        "url": format!("{base}/a2a/{}", agent.id),
        "preferredTransport": "JSONRPC",
        "version": env!("CARGO_PKG_VERSION"),
        "capabilities": { "streaming": false, "pushNotifications": false },
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [{ "id": "tasks", "name": "General tasks", "description": "Research, files, the web, apps and anything its tools allow, under your permissions.", "tags": ["general"] }],
        "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } },
        "security": [{ "bearer": [] }],
    })
}

/// Reads one HTTP request (headers and a body of at most 1 MB).
async fn read_request(stream: &mut TcpStream) -> Result<(String, Vec<(String, String)>, Vec<u8>)> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut chunk))
            .await??;
        if n == 0 {
            bail!("closed");
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 64 * 1024 {
            bail!("headers too large");
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0)
        .min(1024 * 1024);
    while buf.len() < header_end + len {
        let n = tokio::time::timeout(std::time::Duration::from_secs(30), stream.read(&mut chunk))
            .await??;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[header_end..(header_end + len).min(buf.len())].to_vec();
    Ok((request_line, headers, body))
}

async fn respond(stream: &mut TcpStream, status: &str, body: &Value) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let text = body.to_string();
    stream
        .write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len()).as_bytes())
        .await?;
    Ok(())
}

/// A2A server: `GET /a2a/<agent>/.well-known/agent-card.json` and JSON-RPC at
/// `POST /a2a/<agent>` (`message/send`, `tasks/get`, `tasks/cancel`), with the A2A token as a
/// bearer token. Each conversation (`contextId`) is a session of that agent, marked as having
/// read untrusted content, so sends, secrets and memory writes still ask you.
async fn a2a(engine: Arc<Engine>, mut stream: TcpStream) -> Result<()> {
    let (line, headers, body) = read_request(&mut stream).await?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let path = target.split('?').next().unwrap_or("");
    let rest = path.trim_start_matches("/a2a/");
    let (agent_id, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let Ok(agent) = engine.agent(agent_id) else {
        return respond(
            &mut stream,
            "404 Not Found",
            &json!({ "error": "no such agent" }),
        )
        .await;
    };
    let host = headers
        .iter()
        .find(|(k, _)| k == "host")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| engine.config.listen.clone());
    let proto = headers
        .iter()
        .find(|(k, _)| k == "x-forwarded-proto")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "http".into());
    if method == "GET"
        && matches!(
            tail,
            ".well-known/agent-card.json" | ".well-known/agent.json"
        )
    {
        return respond(
            &mut stream,
            "200 OK",
            &agent_card(&agent, &format!("{proto}://{host}")),
        )
        .await;
    }
    let token = a2a_token(&engine.config.home)?;
    let given = headers
        .iter()
        .find(|(k, _)| k == "authorization")
        .and_then(|(_, v)| v.strip_prefix("Bearer ").map(str::trim))
        .unwrap_or("");
    let ok_token = ct_eq(given, &token);
    if !ok_token {
        return respond(
            &mut stream,
            "401 Unauthorized",
            &json!({ "error": "missing or wrong bearer token (bridge a2a token)" }),
        )
        .await;
    }
    if method != "POST" || !tail.is_empty() {
        return respond(
            &mut stream,
            "404 Not Found",
            &json!({ "error": "not found" }),
        )
        .await;
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let reply = |result: Result<Value>| match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": format!("{e:#}") } })
        }
    };
    let out = match req["method"].as_str().unwrap_or("") {
        "message/send" => a2a_send(&engine, &agent, &req["params"]).await,
        "tasks/get" => engine
            .journal
            .kv_get(
                "a2a",
                &format!("task:{}", req["params"]["id"].as_str().unwrap_or("")),
            )
            .and_then(|t| {
                if t.is_null() {
                    Err(anyhow!("no such task"))
                } else {
                    Ok(t)
                }
            }),
        "tasks/cancel" => {
            let task = engine.journal.kv_get(
                "a2a",
                &format!("task:{}", req["params"]["id"].as_str().unwrap_or("")),
            )?;
            if let Some(s) = task["contextSession"].as_str() {
                engine.cancel(s);
            }
            Ok(task)
        }
        other => {
            let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method `{other}` isn't supported") } });
            return respond(&mut stream, "200 OK", &body).await;
        }
    };
    respond(&mut stream, "200 OK", &reply(out)).await
}

/// Stores an attachment: `{data: base64, name?, upload?, more?}`. Large files come in pieces:
/// each call with `more: true` returns the `upload` id to send the next piece with; the last
/// piece returns `{handle, size, mime}`.
fn blob_write(
    engine: &Arc<Engine>,
    p: &Value,
    uploads: &mut std::collections::HashMap<String, Vec<u8>>,
) -> Result<Value> {
    use base64::Engine as _;
    let piece = base64::engine::general_purpose::STANDARD
        .decode(p["data"].as_str().unwrap_or("").trim())
        .context("data must be base64")?;
    let id = p["upload"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut buf = match p["upload"].as_str() {
        Some(u) => uploads.remove(u).context("unknown or finished upload")?,
        None => Vec::new(),
    };
    buf.extend_from_slice(&piece);
    if buf.len() > crate::files::MAX_BYTES {
        bail!(
            "attachments are limited to {} MB",
            crate::files::MAX_BYTES / 1024 / 1024
        );
    }
    if p["more"] == true {
        let size = buf.len();
        uploads.insert(id.clone(), buf);
        return Ok(json!({ "upload": id, "size": size }));
    }
    let name = crate::files::safe_name(p["name"].as_str().unwrap_or("file"));
    Ok(json!({
        "handle": engine.journal.put_blob(&buf, "upload")?,
        "size": buf.len(),
        "mime": crate::files::mime_for(&name),
        "name": name,
    }))
}

async fn a2a_send(engine: &Arc<Engine>, agent: &crate::journal::Agent, p: &Value) -> Result<Value> {
    let msg = &p["message"];
    let text: String = msg["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|x| x["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let j = &engine.journal;
    // File parts with inline bytes become attachments (URIs are left to the agent to fetch).
    let mut files = Vec::new();
    for part in msg["parts"].as_array().into_iter().flatten() {
        let f = &part["file"];
        if let Some(b64) = f["bytes"].as_str() {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .context("file part bytes must be base64")?;
            if bytes.len() > crate::files::MAX_BYTES {
                bail!(
                    "files are limited to {} MB",
                    crate::files::MAX_BYTES / 1024 / 1024
                );
            }
            files.push(json!({ "handle": j.put_blob(&bytes, "upload")?, "name": f["name"].as_str().unwrap_or("file"), "mime": f["mimeType"].as_str().unwrap_or("") }));
        } else if let Some(uri) = f["uri"].as_str() {
            files.push(json!({ "uri": uri }));
        }
    }
    let mut text = text;
    for f in files.iter().filter_map(|f| f["uri"].as_str()) {
        text.push_str(&format!("\n[File: {f}]"));
    }
    files.retain(|f| f["handle"].is_string());
    if text.trim().is_empty() && files.is_empty() {
        bail!("the message has no text");
    }
    let context = msg["contextId"]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let key = format!("ctx:{}:{context}", agent.id);
    let session = match j.kv_get("a2a", &key)?.as_str() {
        Some(s) if j.session(s).is_ok() => s.to_string(),
        _ => {
            let s = j.create_session(&agent.id)?;
            let title: String = text.chars().take(50).collect();
            j.set_title(&s.id, &format!("A2A: {title}"))?;
            j.append(&s.id, "session.tainted", json!({ "source": "a2a" }))?;
            j.kv_set("a2a", &key, &json!(s.id))?;
            s.id
        }
    };
    anyhow::ensure!(
        !j.allows_history_lookup(&session)?,
        "the peer conversation is missing its origin marker"
    );
    if engine.is_running(&session) {
        bail!("this conversation is still working on the last message");
    }
    let task_id = uuid::Uuid::new_v4().to_string();
    let mut rx = j.subscribe();
    let from_seq = j.last_seq()?;
    engine.submit_with(&session, &text, &files)?;
    let working = json!({ "kind": "task", "id": task_id, "contextId": context, "contextSession": session, "status": { "state": "working" } });
    j.kv_set("a2a", &format!("task:{task_id}"), &working)?;
    let end = tokio::time::timeout(std::time::Duration::from_secs(20 * 60), async {
        loop {
            match rx.recv().await {
                Ok(e)
                    if e.session == session
                        && TURN_ENDS.contains(&e.kind.as_str())
                        && e.seq > from_seq =>
                {
                    return e;
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => {
                    return crate::journal::Event {
                        seq: 0,
                        session: session.clone(),
                        kind: "turn.error".into(),
                        data: json!({"message": "runtime stopping"}),
                        at: 0,
                    };
                }
            }
        }
    })
    .await;
    let answer = j
        .session_events(&session)?
        .iter()
        .rev()
        .find(|e| {
            e.kind == "assistant.message"
                && e.seq > from_seq
                && !e.data["text"].as_str().unwrap_or("").is_empty()
        })
        .map(|e| e.data["text"].as_str().unwrap_or("").to_string())
        .unwrap_or_default();
    let (state, note) = match &end {
        Err(_) => (
            "working",
            "still working; ask again with tasks/get".to_string(),
        ),
        Ok(e) if e.kind == "turn.done" => ("completed", String::new()),
        Ok(e) if e.kind == "turn.cancelled" => ("canceled", "stopped".to_string()),
        Ok(e) => (
            "failed",
            e.data["message"].as_str().unwrap_or("failed").to_string(),
        ),
    };
    let mut task = json!({
        "kind": "task",
        "id": task_id,
        "contextId": context,
        "contextSession": session,
        "status": { "state": state, "timestamp": crate::journal::now() },
    });
    // Files the agent shared this turn go back as file parts.
    let mut parts = Vec::new();
    if !answer.is_empty() {
        parts.push(json!({ "kind": "text", "text": answer }));
    }
    for e in j
        .session_events(&session)?
        .iter()
        .filter(|e| e.kind == "cell.result" && e.seq > from_seq)
    {
        for f in e.data["files"].as_array().into_iter().flatten() {
            if let Ok(bytes) = j.get_blob(f["handle"].as_str().unwrap_or("")) {
                use base64::Engine as _;
                parts.push(json!({ "kind": "file", "file": { "name": f["name"], "mimeType": f["mime"], "bytes": base64::engine::general_purpose::STANDARD.encode(bytes) } }));
            }
        }
    }
    if !parts.is_empty() {
        task["artifacts"] = json!([{ "artifactId": uuid::Uuid::new_v4().to_string(), "name": "answer", "parts": parts }]);
    }
    if !note.is_empty() {
        task["status"]["message"] = json!({ "kind": "message", "role": "agent", "messageId": uuid::Uuid::new_v4().to_string(), "parts": [{ "kind": "text", "text": note }] });
    }
    j.kv_set("a2a", &format!("task:{task_id}"), &task)?;
    Ok(task)
}

const TURN_ENDS: [&str; 3] = ["turn.done", "turn.error", "turn.cancelled"];

/// Bridge's screen viewer: a viewing ticket and the control lease (Take Over / Hand Back).
async fn display_rpc(
    engine: &Arc<Engine>,
    method: &str,
    p: &Value,
    viewers: &mut std::collections::HashSet<String>,
) -> Result<Value> {
    let agent = str_param(p, "profile")?.to_string();
    engine.journal.agent(&agent)?;
    let ds = engine.desktops.clone();
    match method {
        "display.observe" => {
            let d = ds
                .existing(&agent)
                .context("this agent's screen isn't running; call display.start first")?;
            if d.rfb_socket().is_none() {
                bail!("there's no separate screen to watch on this computer");
            }
            // A reconnecting viewer keeps its id (and its lease); others get a fresh one.
            let viewer = match p["viewer_id"].as_str() {
                Some(v) if viewers.contains(v) => v.to_string(),
                _ => {
                    let v = uuid::Uuid::new_v4().simple().to_string();
                    viewers.insert(v.clone());
                    v
                }
            };
            let mut out = ds.status(&agent);
            out["ticket"] = json!(ds.mint_ticket(&agent, &viewer));
            out["path"] = json!("/api/display/ws");
            out["viewer_id"] = json!(viewer);
            Ok(out)
        }
        "display.lease.acquire" => {
            let viewer = str_param(p, "viewer_id")?;
            if !viewers.contains(viewer) {
                bail!("viewer_id was not issued to this connection; call display.observe first");
            }
            let d = ds
                .existing(&agent)
                .context("this agent's screen isn't running")?;
            let reason = p["reason"].as_str().unwrap_or("");
            Ok(json!({ "lease": d.acquire(viewer, reason) }))
        }
        _ => {
            let force = p["force"] == true;
            let viewer = p["viewer_id"].as_str();
            if !force && !viewer.is_some_and(|v| viewers.contains(v)) {
                bail!("viewer_id was not issued to this connection");
            }
            let d = ds
                .existing(&agent)
                .context("this agent's screen isn't running")?;
            Ok(json!({ "lease": d.release(viewer, force)? }))
        }
    }
}

/// `GET /api/display/ws?display_ticket=…`: the RFB stream of an agent's screen. The ticket
/// (single use, 30 s, from display.observe) is the credential. Viewer input reaches the screen
/// only while that viewer holds the control lease, which the runtime checks per message.
#[allow(clippy::result_large_err)]
async fn display_socket(engine: Arc<Engine>, stream: TcpStream) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let redeemed: Arc<std::sync::Mutex<Option<(String, String)>>> = Default::default();
    let slot = redeemed.clone();
    let ds = engine.desktops.clone();
    let ws = tokio_tungstenite::accept_hdr_async(stream, move |req: &Request, resp: Response| {
        let ticket = req
            .uri()
            .query()
            .and_then(|q| {
                q.split('&')
                    .find_map(|kv| kv.strip_prefix("display_ticket="))
            })
            .unwrap_or("");
        match ds.redeem(ticket) {
            Some(found) => {
                *slot.lock().unwrap() = Some(found);
                Ok(resp)
            }
            None => {
                let mut err =
                    ErrorResponse::new(Some("missing, used or expired viewing ticket".into()));
                *err.status_mut() = StatusCode::FORBIDDEN;
                Err(err)
            }
        }
    })
    .await?;
    let (agent, viewer) = redeemed.lock().unwrap().take().context("no ticket")?;
    let d = engine
        .desktops
        .existing(&agent)
        .context("the screen stopped")?;
    let socket = d.rfb_socket().context("no screen stream")?;
    let unix = tokio::net::UnixStream::connect(&socket).await?;
    let (mut from_screen, mut to_screen) = unix.into_split();
    let (mut sink, mut source) = ws.split();
    d.viewers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let pump = tokio::spawn(async move {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match from_screen.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sink.send(Message::binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });
    let mut filter = crate::rfb::ClientFilter::default();
    let result: Result<()> = async {
        while let Some(msg) = source.next().await {
            match msg? {
                Message::Binary(bytes) => {
                    let (dd, v) = (d.clone(), viewer.clone());
                    let (out, inputs) = filter.feed(&bytes, &move || dd.may_input(&v))?;
                    if !inputs.is_empty() {
                        d.touch(None);
                        d.on_human_input(&inputs);
                    }
                    if !out.is_empty() {
                        to_screen.write_all(&out).await?;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        Ok(())
    }
    .await;
    pump.abort();
    d.viewers.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    result
}

/// Events read from the journal per query while replaying a backlog.
const REPLAY_PAGE: i64 = 2_000;

/// Sends every durable event after `from` through `notify`, a page at a time, and returns the
/// last `seq` sent (or `from`). `None` means the client went away. Paging matters: one capped
/// read used to stop at 100,000 events and the rest of a long absence was never replayed.
pub fn replay(
    journal: &crate::journal::Journal,
    from: i64,
    page: i64,
    notify: &mut dyn FnMut(&crate::journal::Event) -> bool,
) -> Option<i64> {
    let mut last = from;
    loop {
        let rows = journal.since(last, page).unwrap_or_default();
        let n = rows.len() as i64;
        for e in &rows {
            last = e.seq;
            if !notify(e) {
                return None;
            }
        }
        if n < page {
            return Some(last);
        }
    }
}

/// Where a subscription starts. A `fromSeq` beyond the newest event (the client remembers a
/// journal that was replaced or restored) starts live from now and says so with `reset`, so the
/// client reloads instead of silently dropping every event until `seq` catches up.
pub fn subscription_start(from: Option<i64>, latest: i64) -> (i64, bool) {
    match from {
        Some(f) if f > latest => (latest, true),
        Some(f) => (f.max(0), false),
        None => (latest, false),
    }
}

fn subscribe(
    engine: &Arc<Engine>,
    params: &Value,
    out: mpsc::UnboundedSender<String>,
) -> Result<(tokio::task::JoinHandle<()>, Value)> {
    // Subscribe to the live feed before reading the backlog, so nothing falls in between.
    let mut rx = engine.journal.subscribe();
    let journal = engine.journal.clone();
    let latest = journal.last_seq()?;
    let (from, reset) = subscription_start(params["fromSeq"].as_i64(), latest);
    let filter = params["session"].as_str().map(String::from);
    let mut notify = move |e: &crate::journal::Event| -> bool {
        if filter.as_deref().is_some_and(|s| s != e.session) {
            return true;
        }
        out.send(json!({"jsonrpc": "2.0", "method": "event", "params": e}).to_string())
            .is_ok()
    };
    let handle = tokio::spawn(async move {
        let Some(mut last) = replay(&journal, from, REPLAY_PAGE, &mut notify) else {
            return;
        };
        loop {
            match rx.recv().await {
                Ok(e) => {
                    if e.seq != 0 {
                        if e.seq <= last {
                            continue;
                        }
                        last = e.seq;
                    }
                    if !notify(&e) {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Too slow for the live feed: catch up from the journal instead.
                    match replay(&journal, last, REPLAY_PAGE, &mut notify) {
                        Some(l) => last = l,
                        None => return,
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let id = engine.journal.id()?;
    Ok((
        handle,
        json!({ "seq": from, "latest": latest, "journal": id, "reset": reset }),
    ))
}

fn str_param<'a>(p: &'a Value, key: &str) -> Result<&'a str> {
    p[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("missing parameter `{key}`"))
}

async fn handle(engine: &Arc<Engine>, method: &str, p: &Value) -> Result<Value> {
    let j = &engine.journal;
    Ok(match method {
        "runtime.describe" => json!({
            "name": "Bridge Native",
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": PROTOCOL,
            "seq": j.last_seq()?,
            "journal": j.id()?,
            "providerManagement":true,
            "defaultModel":engine.default_model()?,
            // Enabled CLIs count as connected, so every model picker can offer them.
            "providers": crate::providers::catalog(engine)?,
            "memoryHistory": engine.memory.history_available,
            "sandbox": crate::sandbox::support(),
            "desktop": crate::desktop::support(),
            // Commands this runtime reads from a message (Bridge's slash menu lists them).
            "commands": crate::engine::COMMANDS,
        }),
        "agents.list" => {
            let mut rows = Vec::new();
            for a in j.agents()? {
                let a = engine.agent(&a.id).unwrap_or(a);
                let mut v = json!(a);
                if let Some(s) = j.sessions(&a.id)?.into_iter().next() {
                    v["sessionId"] = json!(s.id);
                    v["lastActive"] = json!(s.updated / 1000);
                    v["preview"] = json!(
                        j.last_reply(&s.id)?
                            .map(|t| t.chars().take(160).collect::<String>())
                    );
                }
                rows.push(v);
            }
            json!(rows)
        }
        "agents.create" | "agents.update" => {
            let existing = p["id"].as_str().and_then(|id| j.agent(id).ok());
            if method == "agents.update" && existing.is_none() {
                bail!("no agent `{}`", p["id"]);
            }
            let name = p["name"]
                .as_str()
                .map(String::from)
                .or(existing.as_ref().map(|a| a.name.clone()))
                .ok_or_else(|| anyhow!("missing parameter `name`"))?;
            let id = existing
                .as_ref()
                .map(|a| a.id.clone())
                .unwrap_or_else(|| slug(&name, j));
            let mut meta = merge_meta(existing.as_ref().map(|a| a.meta.clone()), &p["meta"]);
            let model = match (p["model"].as_str(), &existing) {
                (Some(value), _) if !value.is_empty() => {
                    meta["modelSource"] = json!("explicit");
                    value.to_owned()
                }
                (None, Some(a)) => a.model.clone(),
                _ => {
                    meta["modelSource"] = json!("default");
                    engine.default_model()?
                }
            };
            let agent = Agent {
                model,
                workspace: p["workspace"]
                    .as_str()
                    .map(String::from)
                    .or(existing.as_ref().map(|a| a.workspace.clone()))
                    .unwrap_or_else(|| {
                        crate::engine::default_workspace(&id)
                            .to_string_lossy()
                            .to_string()
                    }),
                persona: p["persona"]
                    .as_str()
                    .map(String::from)
                    .or(existing.as_ref().map(|a| a.persona.clone()))
                    .unwrap_or_default(),
                meta,
                id,
                name,
            };
            engine.config.resolve(&agent.model)?;
            let before = existing
                .as_ref()
                .and_then(|a| engine.agent(&a.id).ok())
                .map(|a| a.persona)
                .unwrap_or_default();
            j.upsert_agent(&agent)?;
            if before != agent.persona {
                engine.set_persona(&agent.id, &agent.persona, "edited in Bridge")?;
            }
            json!(agent)
        }
        "agents.delete" => engine.delete_agent(str_param(p, "id")?)?,
        "sessions.list" => {
            // Sub-agent sessions ("↳ …") belong to the conversation that started them.
            let sessions: Vec<_> = j
                .sessions(str_param(p, "agent")?)?
                .into_iter()
                .filter(|s| !s.title.starts_with('↳'))
                .collect();
            json!(
                sessions
                    .into_iter()
                    .map(|s| {
                        let running = engine.is_running(&s.id);
                        let mut v = json!(s);
                        v["running"] = json!(running);
                        v
                    })
                    .collect::<Vec<_>>()
            )
        }
        "sessions.create" => json!(j.create_session(str_param(p, "agent")?)?),
        "sessions.get" => {
            let id = str_param(p, "id")?;
            json!({ "session": j.session(id)?, "events": j.session_events(id)?, "running": engine.is_running(id) })
        }
        "turn.submit" => {
            let attachments = p["attachments"].as_array().cloned().unwrap_or_default();
            let text = p["text"].as_str().unwrap_or("");
            if text.trim().is_empty() && attachments.is_empty() {
                bail!("missing `text`");
            }
            engine.submit_interactive(str_param(p, "session")?, text, &attachments)?;
            json!({ "ok": true })
        }
        "turn.cancel" => json!({ "cancelled": engine.cancel(str_param(p, "session")?) }),
        "usage.summary" => engine.budget(p["session"].as_str())?,
        "approval.answer" => {
            engine
                .approvals
                .answer(str_param(p, "id")?, str_param(p, "choice")?)?;
            json!({ "ok": true })
        }
        "checkpoints.restore" => engine.restore(str_param(p, "session")?, str_param(p, "call")?)?,
        "memory.list" => {
            let agent = str_param(p, "agent")?;
            let m = &engine.memory;
            let profile = m.profile();
            json!({
                "profile": profile,
                "profileTokens": crate::context::tokens(&profile),
                "memoryHistory": m.history_available,
                "profileLimit": crate::memory::PROFILE_TOKENS,
                "persona": engine.agent(agent)?.persona,
                "beliefs": m.list(agent),
                "path": m.root(),
            })
        }
        "memory.write" => {
            let agent = str_param(p, "agent")?;
            let text = str_param(p, "text")?;
            match str_param(p, "kind")? {
                "profile" => engine.memory.set_profile(text, "edited in Bridge")?,
                "persona" => engine.set_persona(agent, text, "edited in Bridge")?,
                "belief" => {
                    let shared = p["shared"].as_bool().unwrap_or(false);
                    let subject = str_param(p, "subject")?;
                    let scope = if shared {
                        "shared".to_string()
                    } else {
                        agent.to_string()
                    };
                    // An edit keeps the original source; the content is now yours.
                    let old = engine.memory.read(&scope, subject);
                    let why = if old.is_some() {
                        "edited in Bridge"
                    } else {
                        "added in Bridge"
                    };
                    engine.memory.save(
                        &crate::memory::Belief {
                            scope,
                            subject: subject.to_string(),
                            text: text.to_string(),
                            provenance: "you".into(),
                            observed: crate::context::civil_date(crate::journal::now())[..10]
                                .to_string(),
                            source: old
                                .map(|b| b.source)
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "Bridge".into()),
                        },
                        why,
                    )?
                }
                other => bail!("unknown memory kind `{other}`"),
            }
            json!({ "ok": true })
        }
        "memory.forget" => {
            let agent = str_param(p, "agent")?;
            let scope = if p["shared"].as_bool().unwrap_or(false) {
                "shared"
            } else {
                agent
            };
            engine
                .memory
                .forget(scope, str_param(p, "subject")?, "removed in Bridge")?;
            json!({ "ok": true })
        }
        "memory.history" => {
            let limit = p["limit"].as_u64().unwrap_or(50).min(500) as usize;
            json!(engine.memory.history(limit)?)
        }
        "memory.show" => json!({ "diff": engine.memory.show(str_param(p, "commit")?)? }),
        "memory.revert" => json!({ "files": engine.revert_memory(str_param(p, "commit")?)? }),
        "skills.list" => json!(engine.skills.list()),
        "learner.list" => engine.learner_list(p["agent"].as_str())?,
        "learner.run" => {
            let engine = engine.clone();
            let agent = p["agent"].as_str().map(String::from);
            tokio::spawn(async move {
                if let Err(e) = engine.learn(agent.as_deref()).await {
                    eprintln!("learner: {e:#}");
                }
            });
            json!({ "started": true })
        }
        "learner.approve" => engine.learner_approve(str_param(p, "name")?)?,
        "learner.remove" => engine.learner_remove(str_param(p, "name")?)?,
        "learner.test" => engine.learner_test(str_param(p, "name")?).await?,
        "skills.configure" => {
            let disabled: Vec<String> = p["disabled"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            engine.skills.set_disabled(&disabled)?;
            engine.memory.commit("Turn skills on or off (Bridge)")?;
            json!({ "ok": true })
        }
        "mcp.list" => {
            let home = &engine.config.home;
            let cfg = crate::mcp::load(home)?;
            json!(cfg.servers.iter().map(|(name, s)| json!({
                "name": name,
                "url": s.url,
                "command": s.command,
                "enabled": s.enabled,
                "trusted": s.trusted,
                "auth": s.auth,
                "signedIn": s.auth.as_deref() != Some("oauth") || crate::mcp_auth::signed_in(home, name),
            })).collect::<Vec<_>>())
        }
        "mcp.configure" => {
            let home = engine.config.home.clone();
            let name = str_param(p, "name").unwrap_or("").to_string();
            let mut cfg = crate::mcp::load(&home)?;
            let action = str_param(p, "action")?;
            let result = match action {
                "add" => {
                    if !crate::mcp::valid_name(&name) {
                        bail!("server names use letters, digits, - and _");
                    }
                    if cfg.servers.contains_key(&name) {
                        bail!("an MCP server named `{name}` already exists");
                    }
                    let c = &p["config"];
                    let mut server = crate::mcp::Server {
                        command: c["command"].as_str().map(String::from),
                        args: c["args"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|v| v.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        env: c["env"]
                            .as_object()
                            .map(|m| {
                                m.iter()
                                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        url: c["url"].as_str().map(String::from),
                        enabled: true,
                        ..Default::default()
                    };
                    if server.command.is_none() && server.url.is_none() {
                        bail!("give a URL or a command");
                    }
                    if let Some(t) = p["bearer_token"].as_str().filter(|t| !t.is_empty()) {
                        server
                            .headers
                            .insert("Authorization".into(), format!("Bearer {t}"));
                    }
                    cfg.servers.insert(name.clone(), server);
                    json!({ "ok": true })
                }
                "remove" => {
                    cfg.servers.remove(&name);
                    json!({ "ok": true })
                }
                "enabled" => {
                    let on: Vec<String> = p["names"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    for (n, s) in cfg.servers.iter_mut() {
                        s.enabled = on.contains(n);
                    }
                    json!({ "ok": true })
                }
                "credential" => {
                    let value = str_param(p, "value")?.to_string();
                    let s = cfg
                        .servers
                        .get_mut(&name)
                        .ok_or_else(|| anyhow!("no MCP server named `{name}`"))?;
                    match p["env_var"].as_str().filter(|v| !v.is_empty()) {
                        Some(var) => {
                            s.env.insert(var.to_string(), value);
                        }
                        None if s.url.is_some() => {
                            s.headers
                                .insert("Authorization".into(), format!("Bearer {value}"));
                        }
                        None => bail!(
                            "local servers take credentials as an environment variable; name one"
                        ),
                    }
                    json!({ "ok": true })
                }
                "test" => {
                    let hub = engine.mcp.clone();
                    let n = name.clone();
                    let tools = tokio::task::spawn_blocking(move || hub.test(&home, &n)).await??;
                    return Ok(json!({ "ok": true, "tools": tools }));
                }
                other => bail!("unknown MCP action `{other}`"),
            };
            crate::mcp::save(&engine.config.home, &cfg)?;
            engine.mcp.reset(&name);
            if action == "enabled" {
                for n in cfg.servers.keys() {
                    engine.mcp.reset(n);
                }
            }
            result
        }
        "routines.list" => json!(engine.routine_rows(p["agent"].as_str())?),
        "routines.get" => engine.routine_row(&engine.routines.get(str_param(p, "id")?)?)?,
        "routines.save" => {
            let base = match p["id"].as_str().filter(|s| !s.is_empty()) {
                Some(id) => engine.routines.get(id)?,
                None => crate::routines::Routine {
                    agent: p["agent"].as_str().unwrap_or("default").to_string(),
                    enabled: true,
                    ..Default::default()
                },
            };
            let r = crate::routines::merge(base, p, true)?;
            engine
                .journal
                .agent(&r.agent)
                .map_err(|_| anyhow!("no agent `{}`", r.agent))?;
            let saved = engine.routines.save(r, "edited in Bridge")?;
            engine.routine_row(&saved)?
        }
        "routines.delete" => {
            engine
                .routines
                .delete(str_param(p, "id")?, "removed in Bridge")?;
            json!({ "ok": true })
        }
        "routines.trigger" => {
            let id = str_param(p, "id")?;
            engine.routines.get(id)?;
            engine.trigger(id, json!({ "kind": "manual" }));
            json!({ "ok": true })
        }
        "routines.cancel" => {
            let st = engine.routine_state(str_param(p, "id")?);
            json!({ "cancelled": st.session.map(|s| engine.cancel(&s)).unwrap_or(false) })
        }
        "routines.runs" => json!(engine.journal.runs(
            str_param(p, "id")?,
            p["limit"].as_i64().unwrap_or(30).min(200)
        )?),
        "routines.preview" => engine.preview(str_param(p, "when")?, p["timezone"].as_str())?,
        "routines.compile" => engine.routine_row(&engine.compile_routine(str_param(p, "id")?)?)?,
        "display.status" => {
            let agent = str_param(p, "profile")?.to_string();
            j.agent(&agent)?;
            engine.desktops.status(&agent)
        }
        "display.start" => {
            let agent = str_param(p, "profile")?.to_string();
            j.agent(&agent)?;
            let ds = engine.desktops.clone();
            let a = agent.clone();
            tokio::task::spawn_blocking(move || ds.get(&a).map(|_| ())).await??;
            engine.desktops.status(&agent)
        }
        "display.stop" => {
            let agent = str_param(p, "profile")?.to_string();
            let ds = engine.desktops.clone();
            let force = p["force"] == true;
            let a = agent.clone();
            let stopped = tokio::task::spawn_blocking(move || ds.stop(&a, force)).await??;
            let mut s = engine.desktops.status(&agent);
            s["stopped"] = json!(stopped);
            s
        }
        "ui.data" => {
            // What Bridge shows of a table or chart: a page of rows, or a chart's points.
            let ds = crate::ui::Dataset::from_blob(&j.get_blob(str_param(p, "handle")?)?)?;
            if let Some(chart) = p["chart"].as_str() {
                let ys: Vec<String> = p["y"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect();
                ds.series(
                    chart,
                    str_param(p, "x")?,
                    &ys,
                    p["points"].as_u64().unwrap_or(400) as usize,
                )?
            } else {
                ds.page(
                    p["offset"].as_u64().unwrap_or(0) as usize,
                    p["limit"].as_u64().unwrap_or(50) as usize,
                    p["sort"].as_str(),
                    p["desc"] == true,
                    p["filter"].as_str().unwrap_or(""),
                )?
            }
        }
        "ui.submit" => {
            let values = engine.submit_form(
                str_param(p, "session")?,
                str_param(p, "ui")?,
                p["form"].as_str(),
                &p["values"],
            )?;
            json!({ "ok": true, "values": values })
        }
        "blobs.read" => {
            let bytes = j.get_blob(str_param(p, "handle")?)?;
            if let Some(offset) = p["offset"].as_u64() {
                // A piece of a large file, so downloads fit relays with frame limits.
                use base64::Engine as _;
                let start = (offset as usize).min(bytes.len());
                let len = p["length"].as_u64().unwrap_or(4 << 20).min(8 << 20) as usize;
                let end = start.saturating_add(len).min(bytes.len());
                return Ok(
                    json!({ "data": base64::engine::general_purpose::STANDARD.encode(&bytes[start..end]), "size": bytes.len() }),
                );
            }
            if p["image"] == true || p["mime"].is_string() {
                // Screenshots (JPEG) and attachments, as data URLs for Bridge to show or save.
                use base64::Engine as _;
                let mime = p["mime"]
                    .as_str()
                    .filter(|m| !m.contains([';', ',']) && m.contains('/'))
                    .unwrap_or("image/jpeg");
                json!({ "dataUrl": format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)) })
            } else {
                json!({ "text": String::from_utf8_lossy(&bytes) })
            }
        }
        other => bail!("unknown method `{other}`"),
    })
}

fn merge_meta(old: Option<Value>, new: &Value) -> Value {
    let mut out = old.filter(|v| v.is_object()).unwrap_or_else(|| json!({}));
    if let Some(fields) = new.as_object() {
        for (k, v) in fields {
            if v.is_null() || matches!(k.as_str(), "modelSource" | "seedModel") {
                continue;
            }
            // Changing the compute dial keeps the cheaper tiers set in runtime.toml.
            if k == "compute" && v.get("tiers").is_none() && out["compute"]["tiers"].is_array() {
                let tiers = out["compute"]["tiers"].clone();
                out[k] = v.clone();
                out[k]["tiers"] = tiers;
                continue;
            }
            out[k] = v.clone();
        }
    }
    out
}

fn slug(name: &str, j: &crate::journal::Journal) -> String {
    let base: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if base.is_empty() {
        "agent".to_string()
    } else {
        base
    };
    let mut id = base.clone();
    let mut n = 2;
    while j.agent(&id).is_ok() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::http;

    fn journal_with(n: usize) -> (crate::journal::Journal, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let j = crate::journal::Journal::open(dir.path()).unwrap();
        for i in 0..n {
            j.append("s", "user.message", json!({ "text": i })).unwrap();
        }
        (j, dir)
    }

    #[test]
    fn replay_pages_through_a_backlog_larger_than_one_read() {
        let (j, _dir) = journal_with(23);
        let mut seen = vec![];
        let last = replay(&j, 0, 5, &mut |e| {
            seen.push(e.seq);
            true
        });
        assert_eq!(last, Some(23));
        assert_eq!(
            seen,
            (1..=23).collect::<Vec<i64>>(),
            "every event once, in order"
        );
        // From the middle, and exactly on a page boundary.
        let mut seen = vec![];
        replay(&j, 10, 5, &mut |e| {
            seen.push(e.seq);
            true
        });
        assert_eq!(seen, (11..=23).collect::<Vec<i64>>());
        // A client that goes away stops the replay.
        let mut count = 0;
        assert_eq!(
            replay(&j, 0, 5, &mut |_| {
                count += 1;
                count < 7
            }),
            None
        );
        assert_eq!(count, 7);
    }

    #[test]
    fn a_seq_from_another_journal_resets_instead_of_stalling() {
        assert_eq!(subscription_start(Some(50), 12), (12, true));
        assert_eq!(subscription_start(Some(12), 12), (12, false));
        assert_eq!(subscription_start(Some(3), 12), (3, false));
        assert_eq!(subscription_start(Some(-4), 12), (0, false));
        assert_eq!(subscription_start(None, 12), (12, false));
    }

    #[test]
    fn only_loopback_listen_addresses_are_quiet() {
        for ok in [
            "127.0.0.1:9150",
            "[::1]:9150",
            "localhost:9150",
            "127.1.2.3:80",
        ] {
            assert!(loopback_listen(ok), "{ok}");
        }
        for warn in [
            "0.0.0.0:9150",
            "[::]:9150",
            "192.168.1.5:9150",
            "example.com:9150",
            "9150",
        ] {
            assert!(!loopback_listen(warn), "{warn}");
        }
    }

    #[test]
    fn secrets_compare_exactly() {
        assert!(ct_eq("abc123", "abc123"));
        assert!(!ct_eq("abc123", "abc124"));
        assert!(!ct_eq("abc123", "abc12"));
        assert!(!ct_eq("", "x"));
        assert!(ct_eq("", ""));
    }

    fn request(uri: &str, protocols: &[&str]) -> Request {
        let mut builder = http::Request::builder().uri(uri);
        for p in protocols {
            builder = builder.header("sec-websocket-protocol", *p);
        }
        builder.body(()).unwrap()
    }

    #[test]
    fn the_token_is_accepted_by_subprotocol_or_query_only_when_exact() {
        let token = "t".repeat(64);
        let by_protocol = request(
            "/",
            &[&format!("bridge-native-v1, bridge-native.token.{token}")],
        );
        assert_eq!(authorized(&by_protocol, &token), (true, true));
        let by_query = request(&format!("/?x=1&token={token}"), &[]);
        assert_eq!(authorized(&by_query, &token), (true, false));
        let wrong = format!("{}x", "t".repeat(63));
        for bad in [
            request("/", &["bridge-native-v1"]),
            request("/", &[&format!("bridge-native.token.{wrong}")]),
            request("/", &[&format!("bridge-native.token.{token}x")]),
            request(&format!("/?token={wrong}"), &[]),
            request(&format!("/?mytoken={token}"), &[]),
        ] {
            assert!(!authorized(&bad, &token).0);
        }
    }
}
