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
    let path = home.join("token");
    if let Ok(t) = std::fs::read_to_string(&path)
        && t.trim().len() >= 32
    {
        return Ok(t.trim().to_string());
    }
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    std::fs::write(&path, &token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(token)
}

pub async fn serve(engine: Arc<Engine>) -> Result<()> {
    let token = load_or_create_token(&engine.config.home)?;
    // A quick restart can find the port briefly unavailable; retry for a few seconds.
    let mut attempt = 0;
    let listener = loop {
        match TcpListener::bind(&engine.config.listen).await {
            Ok(l) => break l,
            Err(e) if attempt < 40 => {
                attempt += 1;
                if attempt == 1 {
                    eprintln!("waiting for {} ({e})", engine.config.listen);
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            Err(e) => return Err(e).with_context(|| format!("listen on {}", engine.config.listen)),
        }
    };
    if let Ok(addr) = listener.local_addr() {
        crate::gate::set_runtime_port(addr.port());
    }
    eprintln!("bridge-native listening on ws://{}", engine.config.listen);
    loop {
        let (stream, _) = listener.accept().await?;
        let (engine, token) = (engine.clone(), token.clone());
        tokio::spawn(async move {
            if let Err(e) = connection(engine, stream, token).await {
                eprintln!("connection closed: {e:#}");
            }
        });
    }
}

fn authorized(req: &Request, token: &str) -> (bool, bool) {
    let offered: Vec<String> = req
        .headers()
        .get_all("sec-websocket-protocol")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(',').map(|p| p.trim().to_string()))
        .collect();
    let by_protocol = offered
        .iter()
        .any(|p| p == &format!("bridge-native.token.{token}"));
    let by_query = req
        .uri()
        .query()
        .map(|q| q.split('&').any(|kv| kv == format!("token={token}")))
        .unwrap_or(false);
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
async fn connection(engine: Arc<Engine>, stream: TcpStream, token: String) -> Result<()> {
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
        let reply = if method == "events.subscribe" {
            subscribe(&engine, &params, out_tx.clone()).map(|(handle, seq)| {
                subscriptions.push(handle);
                json!({ "seq": seq })
            })
        } else if matches!(
            method.as_str(),
            "display.observe" | "display.lease.acquire" | "display.lease.release"
        ) {
            display_rpc(&engine, &method, &params, &mut viewers).await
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
    writer.abort();
    Ok(())
}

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

fn subscribe(
    engine: &Arc<Engine>,
    params: &Value,
    out: mpsc::UnboundedSender<String>,
) -> Result<(tokio::task::JoinHandle<()>, i64)> {
    let mut rx = engine.journal.subscribe();
    let journal = engine.journal.clone();
    let latest = journal.last_seq()?;
    let from = params["fromSeq"].as_i64().unwrap_or(latest);
    let filter = params["session"].as_str().map(String::from);
    let backlog = journal.since(from, 100_000)?;
    let notify = move |e: &crate::journal::Event| -> bool {
        if filter.as_deref().is_some_and(|s| s != e.session) {
            return true;
        }
        out.send(json!({"jsonrpc": "2.0", "method": "event", "params": e}).to_string())
            .is_ok()
    };
    let handle = tokio::spawn(async move {
        let mut last = from;
        for e in &backlog {
            last = e.seq;
            if !notify(e) {
                return;
            }
        }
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
                    for e in journal.since(last, 100_000).unwrap_or_default() {
                        last = e.seq;
                        if !notify(&e) {
                            return;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    Ok((handle, from))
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
            "providers": engine.config.providers.iter().map(|p| json!({"id": p.id, "kind": format!("{:?}", p.kind).to_lowercase(), "models": p.models.iter().map(|m| &m.id).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "sandbox": crate::sandbox::support(),
            "desktop": crate::desktop::support(),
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
            let fallback_model = engine
                .config
                .agents
                .first()
                .map(|a| a.model.clone())
                .unwrap_or_default();
            let agent = Agent {
                model: p["model"]
                    .as_str()
                    .map(String::from)
                    .or(existing.as_ref().map(|a| a.model.clone()))
                    .unwrap_or(fallback_model),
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
                meta: merge_meta(existing.as_ref().map(|a| a.meta.clone()), &p["meta"]),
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
        "sessions.list" => {
            let sessions = j.sessions(str_param(p, "agent")?)?;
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
            engine.submit(str_param(p, "session")?, str_param(p, "text")?)?;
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
        "blobs.read" => {
            let bytes = j.get_blob(str_param(p, "handle")?)?;
            if p["image"] == true {
                // Screenshots for Bridge to show next to the step that took them.
                use base64::Engine as _;
                json!({ "dataUrl": format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)) })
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
            if !v.is_null() {
                out[k] = v.clone();
            }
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
