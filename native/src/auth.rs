//! ChatGPT-subscription sign-in for OpenAI models (the same account flow Codex uses).
//!
//! Bridge Native keeps its own OAuth session in `<home>/secrets/chatgpt.json` (readable only
//! by the user, and protected from cells by the gate). Until you sign in, it can borrow the
//! current access token from Codex CLI's `~/.codex/auth.json`, read-only: it never refreshes
//! that token, because refresh tokens rotate and refreshing would sign Codex CLI out.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ISSUER: &str = "https://auth.openai.com";
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
}

pub struct Credential {
    pub access_token: String,
    pub account_id: Option<String>,
}

static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn own_path(home: &Path) -> PathBuf {
    home.join("secrets").join("chatgpt.json")
}

fn codex_path() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".codex")))
        .unwrap_or_default()
        .join("auth.json")
}

/// Decoded JWT payload (no signature check: the token is only read for its own expiry and account).
fn claims(jwt: &str) -> Value {
    jwt.split('.')
        .nth(1)
        .and_then(|p| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(p.trim_end_matches('='))
                .ok()
        })
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

fn expires_soon(jwt: &str) -> bool {
    let exp = claims(jwt)["exp"].as_i64().unwrap_or(0);
    exp * 1000 < crate::journal::now() + 5 * 60 * 1000
}

fn account_id(jwt: &str) -> Option<String> {
    claims(jwt)["https://api.openai.com/auth"]["chatgpt_account_id"]
        .as_str()
        .map(String::from)
}

fn save(home: &Path, tokens: &Tokens) -> Result<()> {
    let path = own_path(home);
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, serde_json::to_vec_pretty(tokens)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            path.parent().unwrap(),
            std::fs::Permissions::from_mode(0o700),
        )?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("BridgeNative/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("http client")
}

async fn refresh(home: &Path, tokens: &Tokens) -> Result<Tokens> {
    let resp = http()
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=refresh_token&refresh_token={}&client_id={CLIENT_ID}",
            urlencode(&tokens.refresh_token)
        ))
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!(
            "ChatGPT sign-in expired ({}). Run `bridge-native login chatgpt` again.",
            resp.status()
        );
    }
    let v: Value = resp.json().await?;
    let next = Tokens {
        access_token: v["access_token"]
            .as_str()
            .context("no access_token in refresh")?
            .to_string(),
        refresh_token: v["refresh_token"]
            .as_str()
            .unwrap_or(&tokens.refresh_token)
            .to_string(),
    };
    save(home, &next)?;
    Ok(next)
}

/// A usable access token, refreshing Bridge Native's own session when needed.
pub async fn chatgpt(home: &Path) -> Result<Credential> {
    let path = own_path(home);
    if path.exists() {
        let _guard = REFRESH.lock().await;
        let mut tokens: Tokens = serde_json::from_slice(&std::fs::read(&path)?)?;
        if expires_soon(&tokens.access_token) {
            tokens = refresh(home, &tokens).await?;
        }
        return Ok(Credential {
            account_id: account_id(&tokens.access_token),
            access_token: tokens.access_token,
        });
    }
    let codex: Value = std::fs::read(codex_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| anyhow!("Not signed in to ChatGPT. Run `bridge-native login chatgpt`."))?;
    let access = codex["tokens"]["access_token"]
        .as_str()
        .ok_or_else(|| anyhow!("Not signed in to ChatGPT. Run `bridge-native login chatgpt`."))?;
    if expires_soon(access) {
        bail!(
            "The borrowed Codex CLI token has expired. Run `bridge-native login chatgpt` to give Bridge Native its own sign-in."
        );
    }
    let account = codex["tokens"]["account_id"]
        .as_str()
        .map(String::from)
        .or_else(|| account_id(access));
    Ok(Credential {
        access_token: access.to_string(),
        account_id: account,
    })
}

pub fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Device-code sign-in: open a URL, type a code, done. Works on headless machines too.
pub async fn login_chatgpt(home: &Path) -> Result<()> {
    let client = http();
    let start: Value = client
        .post(format!("{ISSUER}/api/accounts/deviceauth/usercode"))
        .json(&json!({ "client_id": CLIENT_ID }))
        .send()
        .await?
        .error_for_status()
        .context("could not start ChatGPT sign-in")?
        .json()
        .await?;
    let device = start["device_auth_id"]
        .as_str()
        .context("no device_auth_id")?
        .to_string();
    let code = start["user_code"]
        .as_str()
        .or(start["usercode"].as_str())
        .context("no user_code")?
        .to_string();
    let interval = start["interval"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .or(start["interval"].as_u64())
        .unwrap_or(5)
        .max(3);
    println!("1. Open {ISSUER}/codex/device");
    println!("2. Enter this code: {code}");
    println!("Waiting for you to finish (Ctrl+C to cancel)…");
    let deadline = std::time::Instant::now() + Duration::from_secs(15 * 60);
    let granted: Value = loop {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        if std::time::Instant::now() > deadline {
            bail!("sign-in timed out");
        }
        let resp = client
            .post(format!("{ISSUER}/api/accounts/deviceauth/token"))
            .json(&json!({ "device_auth_id": device, "user_code": code }))
            .send()
            .await?;
        match resp.status().as_u16() {
            200 => break resp.json().await?,
            403 | 404 => continue,
            s => bail!("sign-in failed while waiting ({s})"),
        }
    };
    let auth_code = granted["authorization_code"]
        .as_str()
        .context("no authorization_code")?;
    let verifier = granted["code_verifier"]
        .as_str()
        .context("no code_verifier")?;
    let tokens: Value = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={CLIENT_ID}&code_verifier={}",
            urlencode(auth_code),
            urlencode(&format!("{ISSUER}/deviceauth/callback")),
            urlencode(verifier)
        ))
        .send()
        .await?
        .error_for_status()
        .context("token exchange failed")?
        .json()
        .await?;
    save(
        home,
        &Tokens {
            access_token: tokens["access_token"]
                .as_str()
                .context("no access_token")?
                .to_string(),
            refresh_token: tokens["refresh_token"]
                .as_str()
                .context("no refresh_token")?
                .to_string(),
        },
    )?;
    println!("Signed in. Bridge Native now has its own ChatGPT session.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(payload: Value) -> String {
        let enc =
            |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
        format!("{}.{}.sig", enc(&json!({"alg": "none"})), enc(&payload))
    }

    #[test]
    fn reads_expiry_and_account_from_the_token() {
        let far = crate::journal::now() / 1000 + 3600;
        let t = jwt(
            json!({"exp": far, "https://api.openai.com/auth": {"chatgpt_account_id": "acct_1"}}),
        );
        assert!(!expires_soon(&t));
        assert_eq!(account_id(&t).as_deref(), Some("acct_1"));
        assert!(expires_soon(&jwt(json!({"exp": 1}))));
        assert!(expires_soon("not-a-jwt"));
        assert_eq!(urlencode("a b/c"), "a%20b%2Fc");
    }
}
