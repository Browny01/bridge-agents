//! OAuth for HTTP MCP servers (the MCP authorization spec): protected-resource discovery,
//! authorization-server metadata, dynamic client registration, PKCE with a loopback redirect,
//! and refresh. Tokens live in `<home>/secrets/mcp/<name>.json`, readable only by you and
//! unreachable from cells.

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Saved {
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
    token_endpoint: String,
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    /// Epoch milliseconds; 0 when the server didn't say.
    #[serde(default)]
    expires_at: i64,
    resource: String,
}

fn path(home: &Path, name: &str) -> PathBuf {
    home.join("secrets")
        .join("mcp")
        .join(format!("{name}.json"))
}

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("BridgeNative/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("http client")
}

fn store(home: &Path, name: &str, s: &Saved) -> Result<()> {
    let p = path(home, name);
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(&p, serde_json::to_vec_pretty(s)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p.parent().unwrap(), std::fs::Permissions::from_mode(0o700))?;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", crate::auth::urlencode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn token_request(s: &Saved, pairs: &[(&str, &str)]) -> Result<Value> {
    let mut all: Vec<(&str, &str)> = pairs.to_vec();
    all.push(("client_id", &s.client_id));
    if let Some(secret) = &s.client_secret {
        all.push(("client_secret", secret));
    }
    let resp = http()
        .post(&s.token_endpoint)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(form(&all))
        .send()?;
    let status = resp.status();
    let v: Value = resp.json().unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "token endpoint answered {status}: {}",
            v["error_description"]
                .as_str()
                .or(v["error"].as_str())
                .unwrap_or("")
        );
    }
    Ok(v)
}

fn absorb(s: &mut Saved, v: &Value) -> Result<()> {
    s.access_token = v["access_token"]
        .as_str()
        .context("no access_token in the token response")?
        .to_string();
    if let Some(r) = v["refresh_token"].as_str() {
        s.refresh_token = Some(r.to_string());
    }
    s.expires_at = v["expires_in"]
        .as_i64()
        .map(|e| crate::journal::now() + e * 1000)
        .unwrap_or(0);
    Ok(())
}

/// A current access token for a server, refreshing it when it is about to expire.
pub fn token(home: &Path, name: &str, _url: &str) -> Result<String> {
    let Ok(bytes) = std::fs::read(path(home, name)) else {
        bail!(
            "not signed in to the MCP server `{name}`; run `bridge mcp login {name}` on this computer"
        );
    };
    let mut s: Saved = serde_json::from_slice(&bytes)?;
    if s.expires_at > 0 && s.expires_at - crate::journal::now() < 60_000 {
        let Some(refresh) = s.refresh_token.clone() else {
            bail!("the sign-in for `{name}` expired; run `bridge mcp login {name}`");
        };
        let v = token_request(
            &s,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("resource", &s.resource.clone()),
            ],
        )
        .with_context(|| format!("refresh the sign-in for `{name}` (run `bridge mcp login {name}` if this keeps failing)"))?;
        absorb(&mut s, &v)?;
        store(home, name, &s)?;
    }
    Ok(s.access_token)
}

pub fn signed_in(home: &Path, name: &str) -> bool {
    path(home, name).exists()
}

fn get_json(url: &str) -> Option<Value> {
    let r = http()
        .get(url)
        .header("accept", "application/json")
        .send()
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.json().ok()
}

/// A quoted parameter from a `WWW-Authenticate` header.
fn auth_param(header: &str, key: &str) -> Option<String> {
    let i = header.find(&format!("{key}=\""))?;
    let rest = &header[i + key.len() + 2..];
    rest.find('"').map(|end| rest[..end].to_string())
}

/// Finds the authorization server's metadata for an MCP endpoint, and the scopes to ask for.
///
/// Scopes follow the MCP spec: the ones the server's 401 names, else the protected resource's
/// `scopes_supported`, never the authorization server's full list (asking for everything can be
/// refused). `offline_access` is added when supported, so the sign-in can refresh.
fn discover(url: &str) -> Result<(Value, Vec<String>)> {
    let u = reqwest::Url::parse(url)?;
    let origin = format!("{}://{}", u.scheme(), u.host_str().unwrap_or(""))
        + &u.port().map(|p| format!(":{p}")).unwrap_or_default();
    // 1. The resource tells us where its metadata is (WWW-Authenticate), or we guess.
    let mut candidates = Vec::new();
    let mut scopes: Vec<String> = Vec::new();
    if let Ok(r) = http()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":0,"method":"ping"}"#)
        .send()
        && let Some(h) = r
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
    {
        if let Some(m) = auth_param(h, "resource_metadata") {
            candidates.push(m);
        }
        if let Some(sc) = auth_param(h, "scope") {
            scopes = sc.split_whitespace().map(String::from).collect();
        }
    }
    let path = u.path().trim_end_matches('/');
    candidates.push(format!(
        "{origin}/.well-known/oauth-protected-resource{path}"
    ));
    candidates.push(format!("{origin}/.well-known/oauth-protected-resource"));
    let resource = candidates.iter().find_map(|c| get_json(c));
    if scopes.is_empty()
        && let Some(list) = resource
            .as_ref()
            .and_then(|m| m["scopes_supported"].as_array())
    {
        scopes = list
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
    }
    let issuer = resource
        .as_ref()
        .and_then(|m| m["authorization_servers"][0].as_str().map(String::from))
        .unwrap_or(origin);
    // 2. Authorization-server metadata (RFC 8414 path insertion, then OpenID).
    let iu = reqwest::Url::parse(&issuer)?;
    let iorigin = format!("{}://{}", iu.scheme(), iu.host_str().unwrap_or(""))
        + &iu.port().map(|p| format!(":{p}")).unwrap_or_default();
    let ipath = iu.path().trim_end_matches('/');
    for c in [
        format!("{iorigin}/.well-known/oauth-authorization-server{ipath}"),
        format!("{iorigin}/.well-known/openid-configuration{ipath}"),
        format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        ),
        format!("{iorigin}/.well-known/oauth-authorization-server"),
    ] {
        if let Some(m) = get_json(&c)
            && m["authorization_endpoint"].is_string()
        {
            let offline = m["scopes_supported"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == "offline_access"));
            if offline && !scopes.is_empty() && !scopes.iter().any(|s| s == "offline_access") {
                scopes.push("offline_access".into());
            }
            return Ok((m, scopes));
        }
    }
    bail!("couldn't find the sign-in server for {url}")
}

fn random() -> String {
    let mut bytes = Vec::new();
    for _ in 0..2 {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Interactive sign-in: prints a URL to open in a browser on this computer.
pub fn login(home: &Path, name: &str, url: &str, port: Option<u16>) -> Result<()> {
    let (meta, scopes) = discover(url)?;
    let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0)))
        .context("open a local port for the sign-in redirect")?;
    let port = listener.local_addr()?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let registration = meta["registration_endpoint"]
        .as_str()
        .context("this server doesn't support automatic client registration; add a token in mcp.toml headers instead")?;
    let reg: Value = http()
        .post(registration)
        .json(&json!({
            "client_name": "Bridge Native",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }))
        .send()?
        .error_for_status()
        .context("client registration failed")?
        .json()?;
    let mut saved = Saved {
        client_id: reg["client_id"]
            .as_str()
            .context("no client_id")?
            .to_string(),
        client_secret: reg["client_secret"].as_str().map(String::from),
        token_endpoint: meta["token_endpoint"]
            .as_str()
            .context("no token_endpoint")?
            .to_string(),
        access_token: String::new(),
        refresh_token: None,
        expires_at: 0,
        resource: url.to_string(),
    };
    let verifier = random();
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    let state = random();
    let mut auth = reqwest::Url::parse(
        meta["authorization_endpoint"]
            .as_str()
            .context("no authorization_endpoint")?,
    )?;
    {
        let mut q = auth.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &saved.client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", url);
        if !scopes.is_empty() {
            q.append_pair("scope", &scopes.join(" "));
        }
    }
    println!("Open this link in a browser on this computer to sign in to {name}:\n\n  {auth}\n");
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener)
        .arg(auth.as_str())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    println!("Waiting for the browser (Ctrl+C to cancel)…");
    let code = loop {
        let (mut stream, _) = listener.accept()?;
        let mut line = String::new();
        BufReader::new(stream.try_clone()?).read_line(&mut line)?;
        let target = line.split_whitespace().nth(1).unwrap_or("");
        let Ok(u) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else {
            continue;
        };
        if u.path() != "/callback" {
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n"
            );
            continue;
        }
        let get = |k: &str| {
            u.query_pairs()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.to_string())
        };
        let (ok, msg) = match (get("code"), get("state")) {
            (Some(c), Some(s)) if s == state => (Some(c), "Signed in. You can close this tab."),
            _ => (None, "Sign-in failed. Return to the terminal."),
        };
        let page = format!(
            "<!doctype html><title>Bridge Native</title><p style=\"font:16px system-ui;margin:3em\">{msg}</p>"
        );
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        );
        match ok {
            Some(c) => break c,
            None => bail!(
                "sign-in was refused: {}",
                get("error_description")
                    .or(get("error"))
                    .unwrap_or_default()
            ),
        }
    };
    let v = token_request(
        &saved,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
            ("code_verifier", &verifier),
            ("resource", url),
        ],
    )?;
    absorb(&mut saved, &v)?;
    store(home, name, &saved)?;
    println!("Signed in to {name}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_www_authenticate_parameters() {
        let h = r#"Bearer error="invalid_token", resource_metadata="https://x.dev/.well-known/oauth-protected-resource", scope="files:read files:write""#;
        assert_eq!(
            auth_param(h, "resource_metadata").as_deref(),
            Some("https://x.dev/.well-known/oauth-protected-resource")
        );
        assert_eq!(
            auth_param(h, "scope").as_deref(),
            Some("files:read files:write")
        );
        assert_eq!(auth_param(h, "realm"), None);
    }
}
