use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU32, Ordering},
    sync::Mutex,
    time::Duration,
};
use tauri::{ipc::Channel, State};
use tokio::sync::mpsc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};
use url::Url;

mod acp;
mod runtime;

#[derive(Default)]
struct Transport {
    sockets: Mutex<HashMap<u32, Socket>>,
    next: AtomicU32,
}
struct Socket {
    sender: mpsc::Sender<Message>,
    display: bool,
    origin: String,
    local: bool,
    http_token: Option<String>,
    /// A Bridge Native runtime connection (its own RPC allowlist).
    runtime: bool,
    relay: bool,
}
#[derive(Clone)]
enum WireEvent {
    Text(String),
    Binary(Vec<u8>),
    Closed,
}
// Keep framebuffer bytes binary across IPC rather than allocating JSON arrays for every frame.
impl tauri::ipc::IpcResponse for WireEvent {
    fn body(self) -> tauri::Result<tauri::ipc::InvokeResponseBody> {
        use tauri::ipc::InvokeResponseBody;
        Ok(match self {
            Self::Binary(data) => InvokeResponseBody::Raw(data),
            Self::Text(data) => {
                InvokeResponseBody::Json(json!({"kind":"text","data":data}).to_string())
            }
            Self::Closed => InvokeResponseBody::Json(json!({"kind":"closed"}).to_string()),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GatewayOptions {
    url: String,
    token: Option<String>,
    local: bool,
    remember: bool,
    #[serde(default)]
    relay: bool,
}

fn endpoint(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|_| "Invalid gateway origin")?;
    if !["http", "https"].contains(&url.scheme())
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(
            "Enter a gateway origin without a path, credentials, query, or fragment".into(),
        );
    }
    if url.scheme() == "http"
        && ![Some("localhost"), Some("127.0.0.1"), Some("[::1]")].contains(&url.host_str())
    {
        return Err("Remote connections require HTTPS".into());
    }
    Ok(url)
}
#[cfg(target_os = "android")]
use keyring_core as keyring;

fn credential(origin: &str) -> Result<keyring::Entry, String> {
    secure_entry("org.orbit.agent", origin)
}

fn secure_entry(service: &str, origin: &str) -> Result<keyring::Entry, String> {
    #[cfg(target_os = "android")]
    {
        static STORE: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
        STORE
            .get_or_init(|| {
                let store = android_native_keyring_store::Store::new()
                    .map_err(|_| "Android Keystore unavailable".to_string())?;
                keyring::set_default_store(store);
                Ok(())
            })
            .clone()?;
    }
    // Preserve existing device credentials across the Bridge product rename.
    keyring::Entry::new(service, origin).map_err(|_| "Secure credential storage unavailable".into())
}
#[tauri::command]
fn forget_credential(url: String) -> Result<(), String> {
    let origin = endpoint(&url)?.origin().ascii_serialization();
    match credential(&origin)?.delete_credential() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove saved credential".into()),
    }
}
#[tauri::command]
fn account_key(
    origin: String,
    action: String,
    value: Option<String>,
) -> Result<Option<String>, String> {
    let origin = endpoint(&origin)?.origin().ascii_serialization();
    let entry = secure_entry("org.orbit.agent.account-sessions", &origin)?;
    match action.as_str() {
        "read" => match entry.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read the account key from secure storage".into()),
        },
        "write" => {
            let key = value
                .filter(|s| {
                    matches!(s.len(), 89 | 134)
                        && s.as_bytes()[44] == b'.'
                        && s.split('.').all(|key| {
                            key.len() == 44
                                && key.ends_with('=')
                                && key
                                    .bytes()
                                    .take(43)
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
                        })
                })
                .ok_or("Invalid account key")?;
            entry
                .set_password(&key)
                .map_err(|_| "Could not save the account key")?;
            if let Ok(previous) = secure_entry("org.orbit.agent.accounts", &origin) {
                let _ = previous.delete_credential();
            }
            Ok(None)
        }
        "forget" => match entry.delete_credential() {
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not remove the account key".into()),
        },
        _ => Err("Unknown account key operation".into()),
    }
}

#[tauri::command]
fn open_billing(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let parsed = url::Url::parse(&url).map_err(|_| "Invalid billing URL")?;
    if parsed.scheme() != "https"
        || !matches!(
            parsed.host_str(),
            Some("checkout.stripe.com" | "billing.stripe.com")
        )
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("Invalid billing URL".into());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|_| "Could not open billing".into())
}

#[tauri::command]
async fn account_request(
    origin: String,
    operation: Option<String>,
    method: String,
    auth: String,
    body: Option<Value>,
) -> Result<Value, String> {
    let mut url = endpoint(&origin)?;
    url.set_path(match operation.as_deref() {
        None => "/v1/account",
        Some("relay") if method == "POST" => "/v1/relay",
        Some("billing") if method == "GET" => "/v1/billing",
        Some("checkout") if method == "POST" => "/v1/billing/checkout",
        Some("portal") if method == "POST" => "/v1/billing/portal",
        Some("security") if method == "GET" => "/v1/security",
        Some("verify") if method == "POST" => "/v1/email/verify",
        Some("reset") if method == "POST" => "/v1/password/reset",
        Some("devices") if method == "GET" => "/v1/devices",
        Some("enroll") if method == "POST" => "/v1/devices/enroll",
        Some("revoke") if method == "POST" => "/v1/devices/revoke",
        Some("pair") if method == "POST" => "/v1/pairing",
        Some("claim") if method == "POST" => "/v1/pairing/claim",
        _ => return Err("Invalid account operation".into()),
    });
    let bound = if operation.as_deref() == Some("relay") {
        1 << 20
    } else {
        8192
    };
    if auth.len() != 44
        || !matches!(method.as_str(), "GET" | "PUT" | "POST")
        || body
            .as_ref()
            .is_some_and(|value| value.to_string().len() > bound)
    {
        return Err("Invalid account request".into());
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "Account transport unavailable")?;
    let mut request = client
        .request(method.parse().map_err(|_| "Invalid method")?, url)
        .bearer_auth(auth);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let mut response = request
        .send()
        .await
        .map_err(|_| "Could not reach the Bridge account server")?;
    match response.status().as_u16() {
        200 => {}
        503 if operation.as_deref() == Some("billing") => return Err("Billing not configured".into()),
        429 | 500..=599 if operation.as_deref() == Some("relay") => return Err("relay_busy".into()),
        401 if operation.as_deref() == Some("claim") => {
            return Err("Pairing code expired or was already used".into());
        }
        401 if operation.as_deref() == Some("enroll") => {
            return Err("Email or password was refused.".into());
        }
        401 => return Err("account_session_invalid".into()),
        400 if matches!(operation.as_deref(), Some("verify" | "reset")) => {
            return Err("Check the email and security code, then try again. For a password reset, choose a different password.".into());
        }
        503 if matches!(operation.as_deref(), Some("verify" | "reset")) => {
            return Err("Account email delivery is unavailable. Contact the account server operator.".into());
        }
        403 | 410 if operation.as_deref() == Some("relay") => return Err("Relay session ended".into()),
        403 => return Err("Registration invite was refused".into()),
        409 => return Err("account_conflict".into()),
        422 => return Err("An account already exists for this email. Sign in instead.".into()),
        429 => return Err("Account request limit reached. Try again shortly or contact the beta host if registration is full.".into()),
        _ => return Err("The server did not accept the Bridge account request".into()),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Account response interrupted")?
    {
        if bytes.len() + chunk.len() > bound {
            return Err("Account response is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid account response".into())
}
#[cfg(unix)]
fn local_ticket() -> Result<(Url, String), String> {
    local_ticket_for("interactive", "default")
}
#[cfg(unix)]
fn local_ticket_for(purpose: &str, profile: &str) -> Result<(Url, String), String> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
    };
    let home = dirs::home_dir()
        .ok_or("Home directory unavailable")?
        .join(".hermes");
    let query = |value: Value| -> Result<Value, String> {
        let mut stream = UnixStream::connect(home.join("gateway.sock")).map_err(|_| "No local Hermes gateway. Start Hermes first; custom homes and Windows discovery are not yet supported.")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| "Could not set bootstrap timeout")?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| "Could not set bootstrap timeout")?;
        writeln!(stream, "{}", value).map_err(|_| "Gateway bootstrap write failed")?;
        let mut line = String::new();
        use std::io::Read;
        BufReader::new(stream)
            .take(65536)
            .read_line(&mut line)
            .map_err(|_| "Gateway bootstrap read failed")?;
        let response: Value =
            serde_json::from_str(&line).map_err(|_| "Invalid gateway bootstrap response")?;
        if response["ok"] != true {
            return Err("Hermes refused the local bootstrap request".into());
        }
        Ok(response["result"].clone())
    };
    let identity = query(json!({"protocol":1,"verb":"identify","id":1}))?;
    let url = endpoint(
        identity["api_origin"]
            .as_str()
            .ok_or("Hermes has no native listener")?,
    )?;
    if ![Some("127.0.0.1"), Some("localhost"), Some("[::1]")].contains(&url.host_str()) {
        return Err("Local discovery returned a non-loopback listener".into());
    }
    let ticket = query(
        json!({"protocol":1,"verb":"session-ticket","id":2,"params":{"profile_id":if profile == "default" { home.clone() } else { home.join("profiles").join(profile) }.to_str().ok_or("Invalid home path")?,"instance_id":identity["instance_id"],"purpose":purpose,"scope":if purpose=="interactive" {"host"} else {"profile"}}}),
    )?;
    Ok((
        url,
        ticket["ticket"]
            .as_str()
            .ok_or("Hermes did not issue a ticket")?
            .to_owned(),
    ))
}
#[cfg(not(unix))]
fn local_ticket() -> Result<(Url, String), String> {
    Err("Local discovery on Windows is pending; use an authenticated gateway origin".into())
}

async fn open(
    url: Url,
    offer: Option<(String, &'static str)>,
    display: bool,
    origin: String,
    events: Channel<WireEvent>,
    state: &Transport,
) -> Result<u32, String> {
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| "Invalid WebSocket endpoint")?;
    if let Some((protocols, _)) = &offer {
        request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            protocols.parse().map_err(|_| "Invalid bootstrap ticket")?,
        );
    }
    let (ws, response) = tokio::time::timeout(Duration::from_secs(15), connect_async(request))
        .await
        .map_err(|_| "Gateway connection timed out")?
        .map_err(|error| {
            use tokio_tungstenite::tungstenite::Error;
            match error {
                Error::Http(response) => match response.status().as_u16() {
                    301..=399 => "Gateway redirected the connection. Use the final HTTPS gateway origin. If it opens a Cloudflare Access sign-in page, use a private HTTPS route Bridge can authenticate to.",
                    401 | 403 => "Gateway authentication refused. Check the session token and make sure this device is allowed by the gateway or VPN.",
                    404 => "The server has no Hermes WebSocket at /api/ws. Check the HTTPS port and that the reverse proxy forwards the gateway route.",
                    502..=504 => "The proxy cannot reach Hermes. Confirm Hermes is running and the proxy points to its gateway listener.",
                    _ => "The server did not accept a Hermes WebSocket upgrade. Check the configured gateway and proxy.",
                },
                Error::Tls(_) => "Gateway TLS verification failed. Use the certificate's HTTPS hostname and check its validity.",
                Error::Io(_) => "Cannot reach the gateway. Check the hostname, port, network, and whether your VPN is connected.",
                _ => "The server could not establish a Hermes WebSocket. Check the gateway address and WebSocket proxy support.",
            }
        })?;
    if let Some((_, expected)) = offer {
        let negotiated = response
            .headers()
            .get("Sec-WebSocket-Protocol")
            .and_then(|v| v.to_str().ok());
        if negotiated != Some(expected) {
            return Err("The server did not negotiate the expected protocol".into());
        }
    }
    let (mut sink, mut source) = ws.split();
    let (sender, mut receiver) = mpsc::channel::<Message>(64);
    let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    state
        .sockets
        .lock()
        .map_err(|_| "Transport unavailable")?
        .insert(
            id,
            Socket {
                sender,
                display,
                origin,
                local: false,
                http_token: None,
                runtime: false,
                relay: false,
            },
        );
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                outgoing = receiver.recv() => match outgoing { Some(Message::Close(_)) | None => { let _ = sink.close().await; break; }, Some(message) => if sink.send(message).await.is_err() {break;} },
                incoming = source.next() => match incoming {
                    Some(Ok(Message::Text(text))) => { if events.send(WireEvent::Text(text.to_string())).is_err() {break;} },
                    Some(Ok(Message::Binary(data))) => { if events.send(WireEvent::Binary(data.to_vec())).is_err() {break;} },
                    Some(Ok(Message::Ping(data))) => { if sink.send(Message::Pong(data)).await.is_err() {break;} },
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
        let _ = events.send(WireEvent::Closed);
    });
    Ok(id)
}
#[tauri::command]
async fn open_gateway(
    options: GatewayOptions,
    events: Channel<WireEvent>,
    state: State<'_, Transport>,
) -> Result<u32, String> {
    let (mut url, ticket) = if options.local {
        tauri::async_runtime::spawn_blocking(local_ticket)
            .await
            .map_err(|_| "Local discovery failed")?
            .map(|(url, t)| (url, Some(t)))?
    } else {
        (endpoint(&options.url)?, None)
    };
    let origin = url.origin().ascii_serialization();
    let mut token = options.token.unwrap_or_default();
    if !options.local && token.is_empty() {
        match credential(&origin)?.get_password() {
            Ok(value) => token = value,
            Err(keyring::Error::NoEntry) => {}
            Err(_) => return Err("Secure credential storage is locked or unavailable".into()),
        }
    }
    if !options.local && token.is_empty() {
        return Err("Enter the Hermes gateway session token".into());
    }
    url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
        .map_err(|_| "Invalid scheme")?;
    url.set_path("/api/ws");
    if ticket.is_none() {
        url.query_pairs_mut().append_pair("token", &token);
    }
    let id = open(
        url,
        ticket.map(hermes_offer),
        false,
        origin.clone(),
        events,
        &state,
    )
    .await?;
    if let Some(socket) = state
        .sockets
        .lock()
        .map_err(|_| "Transport unavailable")?
        .get_mut(&id)
    {
        socket.local = options.local;
        socket.relay = options.relay;
        socket.http_token = if options.local {
            None
        } else {
            Some(token.clone())
        };
    }
    if options.remember
        && !options.local
        && credential(&origin)
            .and_then(|entry| {
                entry
                    .set_password(&token)
                    .map_err(|_| "Could not save gateway credential".into())
            })
            .is_err()
    {
        let _ = close_socket(id, state).await;
        return Err(
            "Connected, but secure credential storage failed. Retry without Remember.".into(),
        );
    }
    Ok(id)
}
fn hermes_offer(ticket: String) -> (String, &'static str) {
    (
        format!("hermes-gateway-v1, hermes-gateway-ticket.{ticket}"),
        "hermes-gateway-v1",
    )
}

const RUNTIME_PROTOCOL: &str = "bridge-native-v1";

fn runtime_home() -> std::path::PathBuf {
    std::env::var_os("BRIDGE_NATIVE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".bridge-native")))
        .unwrap_or_default()
}

fn runtime_credential(origin: &str) -> Result<keyring::Entry, String> {
    secure_entry("org.orbit.agent.native", origin)
}

#[tauri::command]
async fn open_runtime(
    manager: State<'_, runtime::Manager>,
    options: GatewayOptions,
    events: Channel<WireEvent>,
    state: State<'_, Transport>,
) -> Result<u32, String> {
    let (url, token, origin) = if options.local {
        let (url, token) = manager.connect().await?;
        // The HTTP origin, which the screen viewer (open_display) connects to.
        let mut http = url.clone();
        http.set_scheme("http").map_err(|_| "Invalid scheme")?;
        let origin = http.origin().ascii_serialization();
        (url, token, origin)
    } else {
        let mut url = endpoint(&options.url)?;
        let origin = url.origin().ascii_serialization();
        let mut token = options.token.clone().unwrap_or_default();
        if token.is_empty() {
            match runtime_credential(&origin)?.get_password() {
                Ok(value) => token = value,
                Err(keyring::Error::NoEntry) => {}
                Err(_) => return Err("Secure credential storage is locked or unavailable".into()),
            }
        }
        if token.is_empty() {
            return Err("Enter the Bridge Native pairing token (run `bridge token`)".into());
        }
        url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
            .map_err(|_| "Invalid scheme")?;
        (url, token, origin)
    };
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("The Bridge Native pairing token is malformed".into());
    }
    let offer = (
        format!("{RUNTIME_PROTOCOL}, bridge-native.token.{token}"),
        RUNTIME_PROTOCOL,
    );
    let id = open(url, Some(offer), false, origin.clone(), events, &state).await?;
    if let Some(socket) = state
        .sockets
        .lock()
        .map_err(|_| "Transport unavailable")?
        .get_mut(&id)
    {
        socket.runtime = true;
        // A relayed peer gets the remote allowlist even when the host runs the runtime.
        socket.local = options.local && !options.relay;
        socket.relay = options.relay;
    }
    if options.remember
        && !options.local
        && runtime_credential(&origin)
            .and_then(|entry| {
                entry
                    .set_password(&token)
                    .map_err(|_| "Could not save the pairing token".into())
            })
            .is_err()
    {
        let _ = close_socket(id, state).await;
        return Err(
            "Connected, but secure credential storage failed. Retry without Remember.".into(),
        );
    }
    Ok(id)
}

#[tauri::command]
fn forget_runtime_credential(url: String) -> Result<(), String> {
    let origin = endpoint(&url)?.origin().ascii_serialization();
    match runtime_credential(&origin)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove the saved pairing token".into()),
    }
}

fn permitted_runtime_frame(text: &str, local: bool) -> bool {
    runtime_frame(text, local, false)
}
fn runtime_frame(text: &str, local: bool, relay: bool) -> bool {
    if text.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    if ((!local || relay) && frame.get("adminToken").is_some())
        || frame["jsonrpc"] != "2.0"
        || frame["id"].is_null()
    {
        return false;
    }
    if relay {
        return matches!(
            frame["method"].as_str(),
            Some(
                "runtime.describe"
                    | "agents.list"
                    | "sessions.list"
                    | "sessions.create"
                    | "sessions.get"
                    | "events.subscribe"
                    | "turn.submit"
                    | "turn.cancel"
                    | "usage.summary"
                    | "approval.answer"
            )
        ) && frame["params"].get("attachments").is_none();
    }
    if matches!(
        frame["method"].as_str(),
        Some(
            "providers.list"
                | "providers.save"
                | "providers.remove"
                | "providers.test"
                | "providers.probe"
                | "providers.install"
                | "providers.setDefault"
                | "providers.models"
                | "providers.usage"
        )
    ) {
        return local;
    }
    matches!(
        frame["method"].as_str(),
        Some(
            "runtime.describe"
                | "agents.list"
                | "agents.create"
                | "agents.update"
                | "agents.delete"
                | "learner.list"
                | "learner.run"
                | "learner.approve"
                | "learner.remove"
                | "learner.test"
                | "sessions.list"
                | "sessions.create"
                | "sessions.get"
                | "turn.submit"
                | "turn.cancel"
                | "events.subscribe"
                | "usage.summary"
                | "blobs.read"
                | "blobs.write"
                | "ui.data"
                | "ui.submit"
                | "approval.answer"
                | "checkpoints.restore"
                | "memory.list"
                | "memory.write"
                | "memory.forget"
                | "memory.history"
                | "memory.show"
                | "memory.revert"
                | "skills.list"
                | "skills.configure"
                | "mcp.list"
                | "mcp.configure"
                | "routines.list"
                | "routines.get"
                | "routines.save"
                | "routines.delete"
                | "routines.trigger"
                | "routines.cancel"
                | "routines.runs"
                | "routines.preview"
                | "routines.compile"
                | "display.status"
                | "display.start"
                | "display.observe"
                | "display.lease.acquire"
                | "display.lease.release"
                | "agents.relay"
                | "agents.reply"
        )
    )
}

fn permitted_frame(text: &str) -> bool {
    hermes_frame(text, false)
}

fn hermes_frame(text: &str, relay: bool) -> bool {
    if text.len() > 16 * 1024 * 1024 {
        return false;
    }
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    if frame["jsonrpc"] != "2.0" || frame["id"].is_null() {
        return false;
    }
    if relay {
        // Responses to Hermes server requests carry no method (approval/clarification).
        return match frame.get("method") {
            None => frame.get("result").is_some() || frame.get("error").is_some(),
            Some(method) => matches!(
                method.as_str(),
                Some(
                    "client.capabilities"
                        | "runtime.describe"
                        | "ping"
                        | "session.list"
                        | "session.create"
                        | "session.resume"
                        | "session.interrupt"
                        | "session.events.since"
                        | "session.transcript"
                        | "prompt.submit"
                        | "profiles.list"
                        | "profiles.describe"
                        | "model.options"
                        | "usage.bars"
                        | "approval.respond"
                        | "clarify.respond"
                )
            ),
        };
    }
    match frame["method"].as_str() {
        Some(method) => [
            "client.capabilities",
            "runtime.describe",
            "ping",
            "session.list",
            "session.create",
            "session.resume",
            "session.interrupt",
            "session.events.since",
            "prompt.submit",
            "profiles.list",
            "profiles.create",
            "profiles.describe",
            "profiles.configure",
            "model.options",
            "session.transcript",
            "commands.catalog",
            "command.dispatch",
            "groups.capabilities",
            "groups.list",
            "groups.create",
            "groups.state",
            "groups.log",
            "groups.send",
            "groups.stop",
            "groups.disband",
            "groups.approve",
            "mcp.servers.list",
            "mcp.servers.add",
            "mcp.servers.set_api_key",
            "mcp.servers.remove",
            "mcp.servers.test",
            "skills.manage",
            "usage.bars",
            "config.get",
            "approval.respond",
            "clarify.respond",
            "image.attach_bytes",
            "file.attach",
            "display.status",
            "display.start",
            "display.observe",
            "display.lease.acquire",
            "display.lease.release",
        ]
        .contains(&method),
        None => frame.get("result").is_some() || frame.get("error").is_some(),
    }
}
fn permitted_http(route: &str, method: &str, body: &Value) -> bool {
    if method == "GET"
        && [
            "/api/fs/read-data-url",
            "/api/fs/read-text",
            "/api/memory",
            "/api/logs",
        ]
        .contains(&route)
    {
        return true;
    }
    if route == "/api/fs/write-text" && method == "POST" {
        let path = body["path"].as_str().unwrap_or("");
        return !path.contains("..")
            && (path.ends_with("/memories/MEMORY.md") || path.ends_with("/memories/USER.md"));
    }
    if route == "/api/memory/provider" && method == "PUT" {
        return true;
    }
    if route == "/api/cron/jobs" {
        return method == "GET" || method == "POST";
    }
    if let Some(tail) = route.strip_prefix("/api/cron/jobs/") {
        let parts: Vec<_> = tail.split('/').collect();
        let valid = !parts[0].is_empty()
            && parts[0].len() <= 128
            && parts[0]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        return valid
            && ((parts.len() == 1 && ["GET", "PUT", "DELETE"].contains(&method))
                || (parts.len() == 2
                    && ((parts[1] == "runs" && method == "GET")
                        || (["pause", "resume", "trigger", "cancel"].contains(&parts[1])
                            && method == "POST"))));
    }
    false
}
#[tauri::command]
async fn gateway_http(
    id: u32,
    route: String,
    method: String,
    query: HashMap<String, String>,
    body: Option<Value>,
    state: State<'_, Transport>,
) -> Result<Value, String> {
    let body = body.unwrap_or(Value::Null);
    if !permitted_http(&route, &method, &body) || body.to_string().len() > 1024 * 1024 {
        return Err("HTTP operation is not allowed".into());
    }
    let (origin, local, token) = {
        let sockets = state.sockets.lock().map_err(|_| "Transport unavailable")?;
        let s = sockets.get(&id).ok_or("Gateway unavailable")?;
        if s.display || s.runtime {
            return Err("Not a gateway".into());
        }
        (s.origin.clone(), s.local, s.http_token.clone())
    };
    let profile = query
        .get("profile")
        .cloned()
        .unwrap_or_else(|| "default".into());
    if profile.is_empty()
        || !profile
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Invalid profile".into());
    }
    let mut url = endpoint(&origin)?;
    url.set_path(&route);
    url.query_pairs_mut().extend_pairs(query.iter());
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "HTTP client failed")?;
    let mut request = client.request(
        method
            .parse::<reqwest::Method>()
            .map_err(|_| "Invalid method")?,
        url,
    );
    if local {
        #[cfg(unix)]
        {
            let p = profile.clone();
            let (_, ticket) =
                tauri::async_runtime::spawn_blocking(move || local_ticket_for("native-http", &p))
                    .await
                    .map_err(|_| "HTTP bootstrap failed")??;
            request = request.header("X-Hermes-Gateway-Ticket", ticket);
        }
        #[cfg(not(unix))]
        {
            return Err("Local HTTP unavailable".into());
        }
    } else if let Some(token) = token {
        request = request.header("X-Hermes-Session-Token", token);
    }
    if !body.is_null() {
        request = request.json(&body);
    }
    let mut response = request
        .send()
        .await
        .map_err(|_| "Hermes HTTP request failed")?;
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Hermes response interrupted")?
    {
        if bytes.len() + chunk.len() > 24 * 1024 * 1024 {
            return Err("Hermes response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        return Err(format!(
            "Hermes HTTP {}: {}",
            status.as_u16(),
            String::from_utf8_lossy(&bytes)
                .chars()
                .take(500)
                .collect::<String>()
        ));
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Hermes response".into())
}
#[tauri::command]
async fn send_frame(id: u32, text: String, state: State<'_, Transport>) -> Result<(), String> {
    let (sender, runtime, local, relay) = {
        let sockets = state.sockets.lock().map_err(|_| "Transport unavailable")?;
        let socket = sockets.get(&id).ok_or("Connection closed")?;
        if socket.display {
            return Err("Not a gateway connection".into());
        }
        (
            socket.sender.clone(),
            socket.runtime,
            socket.local,
            socket.relay,
        )
    };
    let allowed = if runtime && relay {
        runtime_frame(&text, false, true)
    } else if runtime {
        permitted_runtime_frame(&text, local)
    } else if relay {
        hermes_frame(&text, true)
    } else {
        permitted_frame(&text)
    };
    if !allowed {
        return Err("RPC method or frame is not allowed".into());
    }
    let text = if runtime && local {
        let mut frame: Value = serde_json::from_str(&text).map_err(|_| "Invalid frame")?;
        if frame["method"]
            .as_str()
            .is_some_and(|m| m.starts_with("providers."))
        {
            let token = std::fs::read_to_string(runtime_home().join("admin-token"))
                .map_err(|_| "Update and restart Bridge Native to manage providers")?;
            frame["adminToken"] = Value::String(token.trim().to_owned());
            frame.to_string()
        } else {
            text
        }
    } else {
        text
    };
    sender
        .send(Message::Text(text.into()))
        .await
        .map_err(|_| "Connection closed".into())
}
#[tauri::command]
async fn open_display(
    gateway_id: u32,
    ticket: String,
    events: Channel<WireEvent>,
    state: State<'_, Transport>,
) -> Result<u32, String> {
    if ticket.is_empty() || ticket.len() > 4096 {
        return Err("Invalid viewing ticket".into());
    }
    let origin = {
        let sockets = state.sockets.lock().map_err(|_| "Transport unavailable")?;
        let gateway = sockets.get(&gateway_id).ok_or("Connect to Hermes first")?;
        if gateway.display {
            return Err("Not a gateway".into());
        }
        gateway.origin.clone()
    };
    let mut url = endpoint(&origin)?;
    url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
        .map_err(|_| "Invalid scheme")?;
    url.set_path("/api/display/ws");
    url.query_pairs_mut().append_pair("display_ticket", &ticket);
    open(url, None, true, origin, events, &state).await
}
#[tauri::command]
async fn send_display(id: u32, data: Vec<u8>, state: State<'_, Transport>) -> Result<(), String> {
    if data.len() > 1024 * 1024 {
        return Err("Clipboard/input exceeds 1 MB".into());
    }
    let sender = {
        let sockets = state.sockets.lock().map_err(|_| "Transport unavailable")?;
        let socket = sockets.get(&id).ok_or("Viewer disconnected")?;
        if !socket.display {
            return Err("Not a display connection".into());
        }
        socket.sender.clone()
    };
    sender
        .send(Message::Binary(data.into()))
        .await
        .map_err(|_| "Viewer disconnected".into())
}
#[tauri::command]
async fn close_socket(id: u32, state: State<'_, Transport>) -> Result<(), String> {
    let socket = state
        .sockets
        .lock()
        .map_err(|_| "Transport unavailable")?
        .remove(&id);
    if let Some(socket) = socket {
        let _ = socket.sender.send(Message::Close(None)).await;
    }
    Ok(())
}
/// The release's post-quantum update public key (`bridge-pq-pub-v1:…`), set at build time through
/// `BRIDGE_PQ_UPDATE_PUBKEY`. When present, updates without a valid hybrid signature are refused;
/// when absent (older builds, development builds) only the Tauri signature is checked.
#[cfg(desktop)]
const PQ_UPDATE_PUBKEY: Option<&str> = match option_env!("BRIDGE_PQ_UPDATE_PUBKEY") {
    Some(key) if !key.is_empty() => Some(key),
    _ => None,
};

/// Verifies the hybrid signature the release feed carries for the platform entry whose download URL
/// is the one being installed (`platforms.<key>.pqSignature` in `latest.json`). The platform key and
/// version are part of the signed statement, so a signature cannot be moved to another platform or
/// release.
#[cfg(desktop)]
fn verify_pq_update(
    public_key: &str,
    version: &str,
    download_url: &Url,
    manifest: &Value,
    bytes: &[u8],
) -> Result<(), String> {
    let refuse = |why: &str| format!("Update refused: {why}");
    let key = bridge_pqsig::PublicKey::decode(public_key)
        .map_err(|_| refuse("this build has an invalid post-quantum update key"))?;
    let (target, entry) = manifest["platforms"]
        .as_object()
        .and_then(|platforms| {
            platforms
                .iter()
                .find(|(_, entry)| entry["url"].as_str() == Some(download_url.as_str()))
        })
        .ok_or_else(|| refuse("the release feed does not list this download"))?;
    let signature = entry["pqSignature"]
        .as_str()
        .ok_or_else(|| refuse("the release has no post-quantum signature"))?;
    key.verify(version, target, bytes, signature)
        .map_err(|_| refuse("the post-quantum signature does not verify"))
}

#[tauri::command]
async fn desktop_update(
    app: tauri::AppHandle,
    install: Option<String>,
) -> Result<Option<String>, String> {
    #[cfg(desktop)]
    {
        #[cfg(target_os = "linux")]
        use tauri::Manager;
        use tauri_plugin_updater::UpdaterExt;
        if !app.config().plugins.0.contains_key("updater") {
            return Err(
                "This build has no update feed. Install a release build with updates enabled."
                    .into(),
            );
        }
        #[cfg(target_os = "linux")]
        if app.env().appimage.is_none() {
            return Err("Use the Bridge AppImage for in-app updates. Update DEB and RPM packages through their package installer.".into());
        }
        let update = app
            .updater()
            .map_err(|_| "Update configuration is unavailable")?
            .check()
            .await
            .map_err(|_| "Could not reach or read the Bridge update feed")?;
        let Some(update) = update else {
            return Ok(None);
        };
        if let Some(expected) = install {
            if expected != update.version {
                return Err("The available update changed. Check again before installing.".into());
            }
            static INSTALLING: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            use std::sync::atomic::Ordering;
            if INSTALLING.swap(true, Ordering::AcqRel) {
                return Err("An update is already installing.".into());
            }
            // `download` verifies the Tauri (Ed25519/minisign) signature. A build that embeds a
            // post-quantum public key then also requires the hybrid Ed25519 + ML-DSA-65 signature
            // over the same bytes before anything is installed.
            let result: Result<(), String> = async {
                let bytes = update.download(|_, _| {}, || {}).await.map_err(|_| {
                    "Update could not be downloaded or signature-verified".to_string()
                })?;
                if let Some(key) = PQ_UPDATE_PUBKEY {
                    verify_pq_update(
                        key,
                        &update.version,
                        &update.download_url,
                        &update.raw_json,
                        &bytes,
                    )?;
                }
                update
                    .install(&bytes)
                    .map_err(|_| "Update could not be installed".to_string())
            }
            .await;
            INSTALLING.store(false, Ordering::Release);
            result?;
            app.restart();
        }
        Ok(Some(update.version))
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, install);
        Err("Desktop updates are unavailable on this device.".into())
    }
}

// ───────────── Generic agent HTTP (OpenAI-compatible, A2A, ...) ─────────────
// Scoped to one user-added origin per call. No redirects, bounded bodies, allowlisted
// headers, and credentials that live in the system store (never in webview storage).
#[derive(Default)]
struct AgentRequests {
    handles: Mutex<HashMap<u32, futures_util::future::AbortHandle>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentTarget {
    url: String,
    token: Option<String>,
    remember: bool,
    /// The Bridge Native runtime on this computer: the host supplies its address and pairing
    /// token (and, for settings routes, the local admin token), so neither reaches the webview.
    #[serde(default)]
    local: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentRequest {
    request_id: u32,
    path: String,
    method: String,
    headers: HashMap<String, String>,
    body: Option<String>,
    stream: bool,
}
#[derive(Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum AgentChunk {
    Head { status: u16, content_type: String },
    Data { text: String },
    End,
}
const AGENT_BODY_LIMIT: usize = 16 * 1024 * 1024;
const AGENT_HEADERS: [&str; 6] = [
    "content-type",
    "accept",
    "a2a-version",
    "a2a-extensions",
    "x-openclaw-session-key",
    "x-openclaw-agent-id",
];
fn agent_path_ok(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 2048
        && !path.contains(['?', '#', '\\'])
        && !path.split('/').any(|part| part == "..")
        && path.chars().all(|c| !c.is_control())
        // Encoded dots, slashes and backslashes are how `..` and `//` get past a plain check and
        // are decoded later by the server or a proxy in front of it.
        && !["%2e", "%2f", "%5c"].iter().any(|bad| lower.contains(bad))
}
/// The Agent Link owner routes the app may call on the local runtime. Settings routes
/// (`/link/admin/...`) get the local admin token added by the host; nothing else is reachable.
fn local_link_route_ok(method: &str, path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/link/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let platform = |p: &str| matches!(p, "grok-bot" | "openai-dots" | "muse-app");
    let id = |i: &str| {
        !i.is_empty() && i.len() <= 64 && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    match (method, parts.as_slice()) {
        ("GET", ["status"]) => true,
        ("POST" | "DELETE", ["platforms", p, "token"]) => platform(p),
        ("GET", ["platforms", p, "conversations"]) => platform(p),
        ("POST", ["platforms", p, "messages"]) => platform(p),
        ("GET", ["conversations", c]) => id(c),
        ("POST", ["admin", "enabled" | "public-url" | "check"]) => true,
        ("POST", ["admin", "tunnel", "start" | "stop"]) => true,
        _ => false,
    }
}
fn agent_headers_ok(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    AGENT_HEADERS.contains(&name.as_str())
        || name == "x-openclaw-model"
        || name == "x-openclaw-message-channel"
}
fn agent_credential(origin: &str) -> Result<keyring::Entry, String> {
    // Separate service so a Hermes token for the same origin is never reused for another protocol.
    secure_entry("org.orbit.agent.http", origin)
}
/// Decode as much valid UTF-8 as possible; the remainder waits for the next chunk.
fn take_utf8(buffer: &mut Vec<u8>) -> String {
    match std::str::from_utf8(buffer) {
        Ok(text) => {
            let text = text.to_string();
            buffer.clear();
            text
        }
        Err(error) => {
            let valid = error.valid_up_to();
            if error.error_len().is_some() {
                let text = String::from_utf8_lossy(buffer).into_owned();
                buffer.clear();
                text
            } else {
                let text = String::from_utf8_lossy(&buffer[..valid]).into_owned();
                buffer.drain(..valid);
                text
            }
        }
    }
}
#[tauri::command]
async fn agent_fetch(
    target: AgentTarget,
    request: AgentRequest,
    events: Channel<AgentChunk>,
    state: State<'_, AgentRequests>,
    manager: State<'_, runtime::Manager>,
) -> Result<Value, String> {
    let mut admin_token = None;
    let (url_base, mut token) = if target.local {
        if !local_link_route_ok(&request.method, &request.path) {
            return Err("This agent request is not allowed".into());
        }
        let (mut url, token) = manager.connect().await?;
        url.set_scheme("http").map_err(|_| "Invalid scheme")?;
        if request.path.starts_with("/link/admin/") {
            admin_token = Some(
                std::fs::read_to_string(runtime_home().join("admin-token"))
                    .map_err(|_| "Update and restart Bridge Native to change Agent Link settings")?
                    .trim()
                    .to_owned(),
            );
        }
        (url, token)
    } else {
        // Settings routes exist only on this computer's own runtime.
        if request.path.starts_with("/link/admin/") {
            return Err("This agent request is not allowed".into());
        }
        (endpoint(&target.url)?, target.token.unwrap_or_default())
    };
    let origin = url_base.origin().ascii_serialization();
    if !agent_path_ok(&request.path)
        || !matches!(request.method.as_str(), "GET" | "POST" | "DELETE")
        || request
            .body
            .as_ref()
            .is_some_and(|b| b.len() > AGENT_BODY_LIMIT)
        || request.headers.keys().any(|name| !agent_headers_ok(name))
    {
        return Err("This agent request is not allowed".into());
    }
    if token.is_empty() && !target.local {
        match agent_credential(&origin)?.get_password() {
            Ok(value) => token = value,
            Err(keyring::Error::NoEntry) => {}
            Err(_) => return Err("Secure credential storage is locked or unavailable".into()),
        }
    }
    let mut url = url_base;
    url.set_path(&request.path);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "HTTP client failed")?;
    let mut builder = client.request(
        request
            .method
            .parse::<reqwest::Method>()
            .map_err(|_| "Invalid method")?,
        url,
    );
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    if let Some(admin) = admin_token {
        builder = builder.header("x-bridge-admin", admin);
    }
    if !token.is_empty() {
        builder = builder.bearer_auth(&token);
    }
    if let Some(body) = request.body {
        builder = builder.body(body);
    }
    if !request.stream {
        builder = builder.timeout(Duration::from_secs(300));
    }
    let id = request.request_id;
    let (handle, registration) = futures_util::future::AbortHandle::new_pair();
    state
        .handles
        .lock()
        .map_err(|_| "Transport unavailable")?
        .insert(id, handle);
    let stream = request.stream;
    let work = async move {
        let mut response = builder.send().await.map_err(|e| {
            if e.is_timeout() || e.is_connect() {
                "Cannot reach the agent. Check the address, network, and VPN.".to_string()
            } else {
                "The agent request failed".to_string()
            }
        })?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let mut pending: Vec<u8> = Vec::new();
        let mut collected: Vec<u8> = Vec::new();
        if stream {
            let _ = events.send(AgentChunk::Head {
                status,
                content_type: content_type.clone(),
            });
        }
        loop {
            let next = tokio::time::timeout(Duration::from_secs(300), response.chunk())
                .await
                .map_err(|_| "The agent stopped responding".to_string())?
                .map_err(|_| "The agent response was interrupted".to_string())?;
            let Some(chunk) = next else { break };
            // Error bodies are always buffered so the caller can show them.
            if stream && (200..300).contains(&status) {
                pending.extend_from_slice(&chunk);
                let text = take_utf8(&mut pending);
                if !text.is_empty() {
                    events
                        .send(AgentChunk::Data { text })
                        .map_err(|_| "Stream closed".to_string())?;
                }
            } else {
                if collected.len() + chunk.len() > AGENT_BODY_LIMIT {
                    return Err("The agent response is too large".to_string());
                }
                collected.extend_from_slice(&chunk);
            }
        }
        if stream && (200..300).contains(&status) {
            let _ = events.send(AgentChunk::End);
            return Ok(json!({"status": status, "contentType": content_type, "body": ""}));
        }
        Ok(json!({
            "status": status,
            "contentType": content_type,
            "body": String::from_utf8_lossy(&collected),
        }))
    };
    let outcome = futures_util::future::Abortable::new(work, registration).await;
    if let Ok(mut handles) = state.handles.lock() {
        handles.remove(&id);
    }
    let value: Value = match outcome {
        Ok(result) => result?,
        Err(_) => return Err("cancelled".into()),
    };
    if !target.remember || token.is_empty() {
        return Ok(value);
    }
    // Save the credential only after the server answered without refusing it.
    if value["status"]
        .as_u64()
        .is_some_and(|s| s != 401 && s != 403)
    {
        let _ = agent_credential(&origin).and_then(|entry| {
            entry
                .set_password(&token)
                .map_err(|_| "Could not save credential".to_string())
        });
    }
    Ok(value)
}
#[tauri::command]
fn agent_cancel(request_id: u32, state: State<'_, AgentRequests>) {
    if let Ok(mut handles) = state.handles.lock() {
        if let Some(handle) = handles.remove(&request_id) {
            handle.abort();
        }
    }
}
#[tauri::command]
fn forget_agent_credential(url: String) -> Result<(), String> {
    let origin = endpoint(&url)?.origin().ascii_serialization();
    match agent_credential(&origin)?.delete_credential() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("Could not remove saved credential".into()),
    }
}

/// Makes `aws-lc-rs` the process-wide rustls provider, so every TLS connection this app opens
/// (gateway sockets, HTTP, the updater) offers the X25519MLKEM768 hybrid key exchange (X25519 plus
/// ML-KEM-768, FIPS 203) first. Servers that do not support it negotiate plain X25519 as before, so
/// nothing stops working; traffic to servers that do is protected against record-now-decrypt-later.
#[cfg(desktop)]
fn use_hybrid_tls() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// Text for a system notification: control characters removed (no forged extra lines), whitespace
/// collapsed, and lengths capped, because the text comes from agent and profile names.
fn notification_text(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if clean.chars().count() <= max {
        clean
    } else {
        format!("{}…", clean.chars().take(max - 1).collect::<String>())
    }
}

/// The in-app alert toggle's system notifications. `request` asks the OS for permission when it
/// hasn't been decided; with `title` it shows one notification (only after permission). Returns
/// `granted`, `denied` or `prompt`. The web view gets this one command, not the plugin's API.
#[tauri::command]
fn system_notification(
    app: tauri::AppHandle,
    request: bool,
    title: Option<String>,
    body: Option<String>,
) -> Result<String, String> {
    use tauri_plugin_notification::{NotificationExt, PermissionState};
    let n = app.notification();
    let mut state = n.permission_state().map_err(|e| e.to_string())?;
    if request && state != PermissionState::Granted && state != PermissionState::Denied {
        state = n.request_permission().map_err(|e| e.to_string())?;
    }
    let answer = match state {
        PermissionState::Granted => "granted",
        PermissionState::Denied => "denied",
        _ => "prompt",
    };
    if let (Some(title), "granted") = (title, answer) {
        n.builder()
            .title(notification_text(&title, 80))
            .body(notification_text(body.as_deref().unwrap_or(""), 200))
            .show()
            .map_err(|e| e.to_string())?;
    }
    Ok(answer.into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(desktop)]
    use_hybrid_tls();
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = if context.config().plugins.0.contains_key("updater") {
        builder.plugin(tauri_plugin_updater::Builder::new().build())
    } else {
        builder
    };
    let builder = builder
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .manage(runtime::Manager::default())
        .manage(Transport::default())
        .manage(AgentRequests::default());
    #[cfg(desktop)]
    let builder = builder.manage(acp::AcpProcesses::default());
    builder
        .invoke_handler(tauri::generate_handler![
            acp::acp_spawn,
            acp::acp_send,
            acp::acp_close,
            open_gateway,
            runtime::prepare_local_runtime,
            open_runtime,
            forget_runtime_credential,
            gateway_http,
            agent_fetch,
            agent_cancel,
            forget_agent_credential,
            send_frame,
            close_socket,
            open_display,
            send_display,
            forget_credential,
            account_key,
            open_billing,
            account_request,
            desktop_update,
            system_notification
        ])
        .build(context)
        .expect("error building Bridge")
        .run(|_app, _event| {
            // Stop every launched coding agent when Bridge quits.
            #[cfg(desktop)]
            if let tauri::RunEvent::Exit = _event {
                use tauri::Manager;
                _app.state::<acp::AcpProcesses>().clear();
                tauri::async_runtime::block_on(_app.state::<runtime::Manager>().shutdown());
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notification_text_is_one_short_line() {
        assert_eq!(
            notification_text("Bot\nFAKE: approve\r\u{7}x", 80),
            "Bot FAKE: approve x"
        );
        assert_eq!(notification_text("  a   b  ", 80), "a b");
        let long = notification_text(&"é".repeat(300), 80);
        assert_eq!(long.chars().count(), 80);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn agent_request_policy() {
        for ok in [
            "/v1/chat/completions",
            "/.well-known/agent-card.json",
            "/message:send",
        ] {
            assert!(agent_path_ok(ok), "{ok}");
        }
        for bad in [
            "v1/x",
            "//evil.example/x",
            "/a/../b",
            "/x?y=1",
            "/x#f",
            "/a\\b",
            "/a\nb",
            "/a/%2e%2e/b",
            "/a/%2E./b",
            "/a%2Fb",
            "/a%5cb",
        ] {
            assert!(!agent_path_ok(bad), "{bad}");
        }
        assert!(agent_headers_ok("Content-Type") && agent_headers_ok("X-OpenClaw-Model"));
        assert!(
            !agent_headers_ok("authorization")
                && !agent_headers_ok("cookie")
                && !agent_headers_ok("host")
        );
    }
    #[cfg(desktop)]
    #[test]
    fn tls_offers_the_post_quantum_hybrid_first() {
        use_hybrid_tls();
        let provider = rustls::crypto::CryptoProvider::get_default().expect("provider installed");
        let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups[0], rustls::NamedGroup::X25519MLKEM768);
        // Classical groups stay available for servers without ML-KEM.
        assert!(groups.contains(&rustls::NamedGroup::X25519));
        assert!(groups.contains(&rustls::NamedGroup::secp256r1));
    }
    #[cfg(desktop)]
    #[test]
    fn update_requires_a_valid_hybrid_signature_for_this_download() {
        let secret = bridge_pqsig::SecretKey::generate().unwrap();
        let public = secret.public().encode();
        let bytes = b"update package";
        let url: Url = "https://updates.example/releases/1.2.3/linux-x86_64/Bridge.AppImage"
            .parse()
            .unwrap();
        let signature = secret.sign("1.2.3", "linux-x86_64", bytes).unwrap();
        let manifest = |signature: Option<&str>| {
            let mut entry = json!({"url": url.as_str(), "signature": "minisign"});
            if let Some(signature) = signature {
                entry["pqSignature"] = json!(signature);
            }
            json!({"version": "1.2.3", "platforms": {"linux-x86_64": entry}})
        };
        let ok = |manifest: &Value, version: &str, bytes: &[u8]| {
            verify_pq_update(&public, version, &url, manifest, bytes)
        };
        assert!(ok(&manifest(Some(&signature)), "1.2.3", bytes).is_ok());
        // A feed that drops the signature cannot downgrade a build that requires it.
        assert!(ok(&manifest(None), "1.2.3", bytes).is_err());
        // Wrong version, tampered package, a different download URL, or another key: all refused.
        assert!(ok(&manifest(Some(&signature)), "1.2.4", bytes).is_err());
        assert!(ok(&manifest(Some(&signature)), "1.2.3", b"tampered").is_err());
        let other: Url = "https://updates.example/other".parse().unwrap();
        assert!(
            verify_pq_update(&public, "1.2.3", &other, &manifest(Some(&signature)), bytes).is_err()
        );
        let stranger = bridge_pqsig::SecretKey::generate()
            .unwrap()
            .public()
            .encode();
        assert!(
            verify_pq_update(&stranger, "1.2.3", &url, &manifest(Some(&signature)), bytes).is_err()
        );
        assert!(verify_pq_update(
            "not a key",
            "1.2.3",
            &url,
            &manifest(Some(&signature)),
            bytes
        )
        .is_err());
    }
    #[test]
    fn utf8_chunks_wait_for_complete_characters() {
        let bytes = "héllo".as_bytes();
        let mut buffer = bytes[..2].to_vec(); // 'h' + first half of 'é'
        assert_eq!(take_utf8(&mut buffer), "h");
        buffer.extend_from_slice(&bytes[2..]);
        assert_eq!(take_utf8(&mut buffer), "éllo");
        assert!(buffer.is_empty());
    }
    #[test]
    fn endpoint_policy() {
        for raw in [
            "https://agent.example",
            "http://127.0.0.1:40841",
            "http://[::1]:4000",
        ] {
            assert!(endpoint(raw).is_ok(), "{raw}");
        }
        for raw in [
            "http://agent.example",
            "https://u:p@agent.example",
            "file:///etc/passwd",
            "https://agent.example/api",
            "https://agent.example?token=abc",
        ] {
            assert!(endpoint(raw).is_err(), "{raw}");
        }
    }
    #[test]
    fn local_agent_link_routes_are_an_allowlist() {
        for (method, path) in [
            ("GET", "/link/status"),
            ("POST", "/link/platforms/grok-bot/token"),
            ("DELETE", "/link/platforms/muse-app/token"),
            ("GET", "/link/platforms/openai-dots/conversations"),
            ("POST", "/link/platforms/grok-bot/messages"),
            ("GET", "/link/conversations/3f2a-91"),
            ("POST", "/link/admin/enabled"),
            ("POST", "/link/admin/public-url"),
            ("POST", "/link/admin/check"),
            ("POST", "/link/admin/tunnel/start"),
            ("POST", "/link/admin/tunnel/stop"),
        ] {
            assert!(local_link_route_ok(method, path), "{method} {path}");
        }
        for (method, path) in [
            ("GET", "/api/fs/read-text"),
            ("GET", "/link/admin/enabled"),
            ("DELETE", "/link/admin/enabled"),
            ("POST", "/link/admin/anything"),
            ("POST", "/link/admin/tunnel/other"),
            ("POST", "/link/platforms/other/token"),
            ("GET", "/link/conversations/../status"),
            ("GET", "/link/conversations/"),
            ("GET", "/link/"),
            ("GET", "/hooks/routine"),
            ("POST", "/a2a/agent"),
        ] {
            assert!(!local_link_route_ok(method, path), "{method} {path}");
        }
    }
    #[test]
    fn narrow_http_surface() {
        assert!(permitted_http("/api/fs/read-data-url", "GET", &Value::Null));
        assert!(!permitted_http("https://example.com", "GET", &Value::Null));
        assert!(!permitted_http(
            "/api/fs/write-text",
            "POST",
            &json!({"path":"/etc/passwd"})
        ));
        assert!(!permitted_http(
            "/api/fs/write-text",
            "POST",
            &json!({"path":"/tmp/../memories/USER.md"})
        ));
        assert!(permitted_http(
            "/api/cron/jobs/job_123/pause",
            "POST",
            &Value::Null
        ));
        assert!(!permitted_http(
            "/api/cron/jobs/../pause",
            "POST",
            &Value::Null
        ));
    }
    #[test]
    fn relay_hermes_surface() {
        for method in [
            "config.get",
            "mcp.servers.add",
            "skills.manage",
            "file.attach",
            "image.attach_bytes",
            "command.dispatch",
            "display.start",
            "profiles.configure",
        ] {
            let frame = json!({"jsonrpc":"2.0","id":1,"method":method}).to_string();
            assert!(permitted_frame(&frame));
            assert!(!hermes_frame(&frame, true));
        }
        assert!(hermes_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"prompt.submit"}"#,
            true
        ));
        assert!(!hermes_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"unknown","result":{}}"#,
            true
        ));
    }
    #[test]
    fn runtime_relay_surface() {
        for method in [
            "providers.save",
            "skills.configure",
            "mcp.configure",
            "routines.save",
            "agents.delete",
            "blobs.read",
            "display.observe",
            "agents.relay",
        ] {
            let frame = json!({"jsonrpc":"2.0","id":1,"method":method}).to_string();
            assert!(permitted_runtime_frame(&frame, true));
            assert!(!runtime_frame(&frame, true, true));
        }
        assert!(runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"turn.submit"}"#,
            false,
            true
        ));
        assert!(!runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"turn.submit","params":{"attachments":[{}]}}"#,
            false,
            true
        ));
    }
    #[test]
    fn runtime_rpc_surface() {
        let provider = r#"{"jsonrpc":"2.0","id":1,"method":"providers.save","params":{}}"#;
        assert!(permitted_runtime_frame(provider, true));
        assert!(!permitted_runtime_frame(provider, false));
        assert!(!permitted_runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"runtime.describe","adminToken":"injected"}"#,
            false
        ));
        assert!(!permitted_frame(provider));
        // Live model lists and usage limits read with saved credentials: local only.
        for method in ["providers.models", "providers.usage"] {
            let frame = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{method}","params":{{}}}}"#);
            assert!(permitted_runtime_frame(&frame, true));
            assert!(!permitted_runtime_frame(&frame, false));
        }
        assert!(permitted_runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"turn.submit","params":{}}"#,
            false
        ));
        assert!(permitted_runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"display.lease.acquire","params":{}}"#,
            false
        ));
        assert!(!permitted_runtime_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"prompt.submit","params":{}}"#,
            false
        ));
        assert!(!permitted_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"turn.submit","params":{}}"#
        ));
    }
    #[test]
    fn narrow_rpc_surface() {
        assert!(permitted_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"session.list","params":{}}"#
        ));
        assert!(permitted_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"profiles.create","params":{"name":"research"}}"#
        ));
        assert!(!permitted_frame(
            r#"{"jsonrpc":"2.0","id":1,"method":"terminal.exec"}"#
        ));
        assert!(!permitted_frame("[]"));
    }
}

#[cfg(all(test, unix))]
mod live_tests {
    use super::*;
    use tauri::ipc::InvokeResponseBody;
    fn channel() -> (
        Channel<WireEvent>,
        tokio::sync::mpsc::UnboundedReceiver<Value>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let events = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = &body {
                let _ = tx.send(json!({"kind":"binary","data":bytes}));
            }
            if let InvokeResponseBody::Json(text) = body {
                if let Ok(value) = serde_json::from_str(&text) {
                    let _ = tx.send(value);
                }
            }
            Ok(())
        });
        (events, rx)
    }
    async fn response(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Value>, id: i64) -> Value {
        tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(event) = rx.recv().await {
                if event["kind"] == "text" {
                    let frame: Value =
                        serde_json::from_str(event["data"].as_str().unwrap()).unwrap();
                    if frame["id"] == id {
                        assert!(
                            frame.get("error").is_none(),
                            "Hermes refused the verification RPC"
                        );
                        return frame["result"].clone();
                    }
                }
            }
            panic!("Gateway disconnected during verification")
        })
        .await
        .expect("Hermes RPC verification timed out")
    }
    #[tokio::test]
    #[ignore = "Needs an existing local Hermes gateway; reads status only and never starts or controls a desktop"]
    async fn real_native_gateway_and_display() {
        let (mut url, ticket) = local_ticket().unwrap();
        let origin = url.origin().ascii_serialization();
        url.set_scheme("ws").unwrap();
        url.set_path("/api/ws");
        let (events, mut rx) = channel();
        let state = Transport::default();
        let id = open(
            url,
            Some(hermes_offer(ticket)),
            false,
            origin.clone(),
            events,
            &state,
        )
        .await
        .unwrap();
        let sender = state
            .sockets
            .lock()
            .unwrap()
            .get(&id)
            .unwrap()
            .sender
            .clone();
        let (_, http_ticket) = local_ticket_for("native-http", "default").unwrap();
        let http_response = reqwest::Client::new()
            .get(format!("{origin}/api/memory?profile=default"))
            .header("X-Hermes-Gateway-Ticket", http_ticket)
            .send()
            .await
            .unwrap();
        assert!(
            http_response.status().is_success(),
            "Authenticated management HTTP must work"
        );
        for (rid, method, params) in [
            (1, "client.capabilities", json!({"server_requests":false})),
            (2, "runtime.describe", json!({})),
            (5, "profiles.list", json!({})),
            (3, "display.status", json!({"profile":"default"})),
        ] {
            sender
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":rid,"method":method,"params":params})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            let result = response(&mut rx, rid).await;
            if rid == 5 {
                assert!(result["profiles"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty()));
            }
            if rid == 3 && result["running"] == true {
                sender.send(Message::Text(json!({"jsonrpc":"2.0","id":4,"method":"display.observe","params":{"profile":"default"}}).to_string().into())).await.unwrap();
                let ticket = response(&mut rx, 4).await;
                let mut display_url = endpoint(&origin).unwrap();
                display_url.set_scheme("ws").unwrap();
                display_url.set_path("/api/display/ws");
                display_url
                    .query_pairs_mut()
                    .append_pair("display_ticket", ticket["ticket"].as_str().unwrap());
                let (events, mut display_rx) = channel();
                let display_id = open(display_url, None, true, origin.clone(), events, &state)
                    .await
                    .unwrap();
                let event = tokio::time::timeout(Duration::from_secs(10), display_rx.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    event["kind"], "binary",
                    "Expected the Bot Screen RFB greeting"
                );
                let bytes: Vec<u8> = serde_json::from_value(event["data"].clone()).unwrap();
                assert!(bytes.starts_with(b"RFB "));
                let socket = state.sockets.lock().unwrap().remove(&display_id).unwrap();
                let _ = socket.sender.send(Message::Close(None)).await;
                println!("Native Bot Screen ticket and RFB greeting verified (watch only)");
            }
        }
        let socket = state.sockets.lock().unwrap().remove(&id).unwrap();
        let _ = socket.sender.send(Message::Close(None)).await;
    }
}
