//! Built-in endpoints are also the trust boundary for Settings credentials.
use crate::config::{Config, ModelConfig, ProviderConfig, ProviderKind};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{fs, io::ErrorKind, path::Path};

pub mod cli;
/// The folder under the runtime home that holds CLI providers' per-step scratch directories.
pub const CLI_SCRATCH: &str = "cli";
struct Api {
    id: &'static str,
    label: &'static str,
    kind: ProviderKind,
    base: &'static str,
    env: &'static str,
    models: &'static [&'static str],
}

const APIS: &[Api] = &[
    Api {
        id: "openrouter",
        label: "OpenRouter",
        kind: ProviderKind::Openai,
        base: "https://openrouter.ai/api/v1",
        env: "OPENROUTER_API_KEY",
        models: &[
            "openrouter/auto",
            "anthropic/claude-sonnet-4.5",
            "openai/gpt-5",
        ],
    },
    Api {
        id: "openai",
        label: "OpenAI",
        kind: ProviderKind::Responses,
        base: "https://api.openai.com/v1",
        env: "OPENAI_API_KEY",
        models: &["gpt-5.4", "gpt-5-mini", "gpt-4.1"],
    },
    Api {
        id: "anthropic",
        label: "Anthropic",
        kind: ProviderKind::Anthropic,
        base: "https://api.anthropic.com",
        env: "ANTHROPIC_API_KEY",
        models: &["claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5"],
    },
    Api {
        id: "xai",
        label: "xAI",
        kind: ProviderKind::Openai,
        base: "https://api.x.ai/v1",
        env: "XAI_API_KEY",
        models: &["grok-4.3", "grok-4-fast-reasoning"],
    },
];

fn managed(p: &ProviderConfig) -> Option<&'static Api> {
    APIS.iter().find(|a| {
        a.id == p.id
            && a.kind == p.kind
            && p.auth.is_none()
            && p.base_url
                .as_deref()
                .unwrap_or(match p.kind {
                    ProviderKind::Anthropic => "https://api.anthropic.com",
                    _ => "https://api.openai.com/v1",
                })
                .trim_end_matches('/')
                == a.base
    })
}

pub fn merge(c: &mut Config) {
    cli::merge(c);
    for a in APIS {
        if !c.providers.iter().any(|p| p.id == a.id) {
            c.providers.push(ProviderConfig {
                id: a.id.into(),
                kind: a.kind.clone(),
                base_url: Some(a.base.into()),
                api_key_env: Some(a.env.into()),
                auth: None,
                effort: None,
                models: vec![],
            });
        }
    }
    for p in &mut c.providers {
        if let Some(a) = managed(p) {
            p.api_key_env.get_or_insert(a.env.into());
            for id in a.models {
                if !p.models.iter().any(|m| m.id == *id) {
                    p.models.push(ModelConfig {
                        id: id.to_string(),
                        context: 128000,
                        max_output: 8192,
                        ..Default::default()
                    });
                }
            }
        }
    }
}

fn path(home: &Path, a: &Api, create: bool) -> Result<std::path::PathBuf> {
    let mut path = home.to_owned();
    for part in ["secrets", "providers"] {
        path.push(part);
        if create {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            if let Err(e) = builder.create(&path)
                && e.kind() != ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(m) => ensure!(m.is_dir(), "Invalid credential directory"),
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
        #[cfg(unix)]
        if create {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
    }
    path.push(a.id);
    if let Ok(m) = fs::symlink_metadata(&path) {
        ensure!(m.is_file(), "Invalid credential file");
    }
    Ok(path)
}

pub fn credential(home: &Path, p: &ProviderConfig) -> Result<(Option<String>, &'static str)> {
    if let Some(a) = managed(p) {
        match fs::read_to_string(path(home, a, false)?) {
            Ok(key) => {
                ensure!(!key.trim().is_empty(), "Empty saved key");
                return Ok((Some(key.trim().into()), "saved"));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    if let Some(var) = &p.api_key_env {
        if let Ok(value) = std::env::var(var)
            && !value.trim().is_empty()
        {
            return Ok((Some(value.trim().into()), "environment"));
        }
        if let Ok(file) = fs::read_to_string(home.join("env")) {
            for line in file.lines().map(str::trim) {
                if let Some((k, v)) = line.strip_prefix("export ").unwrap_or(line).split_once('=')
                    && k.trim() == var
                {
                    let key = v.trim().trim_matches(['"', '\'']);
                    if !key.is_empty() {
                        return Ok((Some(key.into()), "environment"));
                    }
                }
            }
        }
    }
    Ok((None, "missing"))
}

/// Provider error bodies explain most failures (unknown model, quota, bad request), but can
/// echo credentials. Keep them, with anything key-like removed, on one bounded line.
pub fn redact(body: &str) -> String {
    redact_with(body, &[])
}

/// As [`redact`], and also removes each of `secrets` (the credentials this request was sent
/// with) wherever they appear, however the provider quoted them.
pub fn redact_with(body: &str, secrets: &[String]) -> String {
    use std::sync::LazyLock;
    static PATTERNS: LazyLock<[regex::Regex; 5]> = LazyLock::new(|| {
        [
            // `Authorization: Token x`, `"authorization":"Bearer x"`: the whole value.
            regex::Regex::new(
                r#"(?i)(\bauthorization\b"?\s*[:=]\s*["']?)(?:[a-z-]+\s+)?[^\s"',;&}]+"#,
            )
            .unwrap(),
            // `Bearer x` anywhere else.
            regex::Regex::new(r#"(?i)\b(bearer|basic)\s+[^\s"',;&]+"#).unwrap(),
            // Labelled secrets, including prefixed names (`OPENROUTER_API_KEY=x`), quoted
            // values with spaces and URL query parameters.
            regex::Regex::new(
                r#"(?i)(\b(?:[a-z0-9]+[_-])*(?:api[_-]?key|access[_-]?token|refresh[_-]?token|id[_-]?token|token|secret|password|passwd|credentials?|key)\b"?\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s"',;&}]+)"#,
            )
            .unwrap(),
            // Credentials inside a URL: `https://user:pass@host`.
            regex::Regex::new(r"(://)[^/\s:@]+:[^/\s@]+@").unwrap(),
            // Vendor key prefixes, JWTs, and any long opaque token.
            regex::Regex::new(
                r"(?:\b(?:sk|rk|pk|xai|gsk|sess|ghp|gho|ghu|ghs|github_pat|hf|nvapi|xox[abp]|AIza)[-_][A-Za-z0-9_\-]{8,}|\bAKIA[0-9A-Z]{16}\b|\beyJ[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]*|\b[A-Za-z0-9_\-]{40,})",
            )
            .unwrap(),
        ]
    });
    let mut flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    for secret in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= 6) {
        flat = flat.replace(secret, "[redacted]");
    }
    let flat = PATTERNS[0].replace_all(&flat, "${1}[redacted]");
    let flat = PATTERNS[1].replace_all(&flat, "$1 [redacted]");
    let flat = PATTERNS[2].replace_all(&flat, "${1}[redacted]");
    let flat = PATTERNS[3].replace_all(&flat, "${1}[redacted]@");
    let flat = PATTERNS[4].replace_all(&flat, "[redacted]");
    const CAP: usize = 500;
    match flat.char_indices().nth(CAP) {
        Some((i, _)) => format!("{}…", &flat[..i]),
        None => flat.into_owned(),
    }
}

pub fn describe(c: &Config, p: &ProviderConfig) -> Value {
    if p.kind == ProviderKind::Cli {
        return cli::describe(p);
    }
    let a = managed(p);
    let source = credential(&c.home, p)
        .map(|(_, s)| s)
        .unwrap_or("storage error");
    let connected = if p.auth.as_deref() == Some("chatgpt") {
        c.home.join("secrets/chatgpt.json").is_file()
    } else {
        p.api_key_env.is_none() || matches!(source, "saved" | "environment")
    };
    json!({"id":p.id,"name":a.map(|a|a.label).unwrap_or(&p.id),"kind":format!("{:?}",p.kind).to_lowercase(),"managed":a.is_some(),"connected":connected,"source":source,"models":p.models.iter().map(|m|&m.id).collect::<Vec<_>>()})
}

async fn test(a: &Api, key: &str) -> Result<Value> {
    let suffix = match a.id {
        "anthropic" => "/v1/models",
        "openrouter" => "/key",
        _ => "/models",
    };
    let req = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()?
        .get(format!("{}{suffix}", a.base));
    let req = if a.id == "anthropic" {
        req.header("anthropic-version", "2023-06-01")
            .header("x-api-key", key)
    } else {
        req.bearer_auth(key)
    };
    let res = req
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Unable to contact provider"))?;
    let status = res.status();
    if !status.is_success() {
        let body = redact_with(&res.text().await.unwrap_or_default(), &[key.to_string()]);
        bail!(
            "Credential check failed ({status}){}{body}",
            if body.is_empty() { "" } else { ": " }
        );
    }
    let data: Value = res.json().await.context("Invalid provider response")?;
    ensure!(
        data["data"].is_array() || (a.id == "openrouter" && data["data"].is_object()),
        "Unexpected provider response"
    );
    let ids: Vec<_> = data["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["id"].as_str())
        .filter(|s| !s.contains(key))
        .take(500)
        .collect();
    Ok(json!({"models":ids}))
}

pub async fn rpc(engine: &crate::engine::Engine, method: &str, args: &Value) -> Result<Value> {
    let c = &engine.config;
    let j = &engine.journal;
    if method == "providers.list" {
        let mut rows = vec![];
        for p in &c.providers {
            let mut row = describe(c, p);
            row["selected"] = json!(j.preference(&format!("provider.{}", p.id))?);
            if p.kind == ProviderKind::Cli
                && let (Some(row), Value::Object(extra)) =
                    (row.as_object_mut(), cli::settings(engine, p)?)
            {
                row.extend(extra);
            }
            rows.push(row);
        }
        return Ok(json!({"defaultModel":engine.default_model()?,"providers":rows}));
    }
    let id = args["id"].as_str().context("Missing provider")?;
    let p = c
        .providers
        .iter()
        .find(|p| p.id == id)
        .context("Unknown provider")?;
    let model = args["model"].as_str().unwrap_or("").trim();
    ensure!(
        model.len() <= 256 && !model.starts_with('-') && !model.contains(char::is_control),
        "Invalid model"
    );
    if p.kind == ProviderKind::Cli {
        return cli::manage(engine, p, method, model, args).await;
    }
    if method == "providers.setDefault" {
        ensure!(
            !model.is_empty() && describe(c, p)["connected"] == true,
            "Connect this provider and choose a model first"
        );
        let selection = format!("{id}/{model}");
        c.resolve(&selection)?;
        j.set_preference("defaultModel", &selection)?;
        return Ok(json!({}));
    }
    let a = managed(p).context("This provider is configured in runtime.toml")?;
    let key = args["key"].as_str().unwrap_or("").trim();
    ensure!(
        key.len() <= 8192 && !key.contains(char::is_whitespace),
        "Invalid API key"
    );
    match method {
        "providers.test" => {
            let value = if key.is_empty() {
                credential(&c.home, p)?.0.context("Enter an API key")?
            } else {
                key.into()
            };
            return test(a, &value).await;
        }
        "providers.save" => {
            if !key.is_empty() || args["migrate"] == true {
                let value = if key.is_empty() {
                    credential(&c.home, p)?.0.context("No environment key")?
                } else {
                    key.into()
                };
                crate::files::write_private(&path(&c.home, a, true)?, value.as_bytes())?;
            }
            if !model.is_empty() {
                j.set_preference(&format!("provider.{id}"), model)?;
            }
        }
        "providers.remove" => {
            if let Err(e) = fs::remove_file(path(&c.home, a, false)?)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e.into());
            }
        }
        _ => bail!("Unknown provider method"),
    }
    Ok(describe(c, p))
}

#[cfg(test)]
mod tests {
    use super::{redact, redact_with};
    #[test]
    fn error_bodies_keep_the_reason_but_not_secrets() {
        let body = r#"{"error":{"message":"Model gpt-9 not found","api_key":"abc123secret","hint":"Authorization: Bearer sk-proj-AAAAAAAAAAAAAAAAAAAA"}}"#;
        let out = redact(body);
        assert!(out.contains("Model gpt-9 not found"), "{out}");
        for leak in ["abc123secret", "sk-proj", "AAAAAAAA"] {
            assert!(!out.contains(leak), "{out}");
        }
        let out = redact("invalid key xai-0123456789abcdefghij and token=plain-secret-value");
        assert!(
            !out.contains("xai-0123") && !out.contains("plain-secret"),
            "{out}"
        );
        assert!(out.starts_with("invalid key [redacted]"), "{out}");
        // Ordinary words that contain "key" or "token" survive.
        assert_eq!(
            redact("monkey: 1, max_tokens: 2"),
            "monkey: 1, max_tokens: 2"
        );
        // Header schemes other than Bearer, prefixed variable names, quoted values with spaces,
        // URL credentials and query keys, JWTs.
        for (body, leak) in [
            ("Authorization: Token tok-12345-plain", "tok-12345"),
            (
                r#"{"authorization":"ApiKey plain-secret-1"}"#,
                "plain-secret-1",
            ),
            ("OPENROUTER_API_KEY=plainvalue123 set", "plainvalue123"),
            (r#"{"password": "my secret pass phrase"}"#, "pass phrase"),
            ("see https://user:hunter2@api.example.com/v1", "hunter2"),
            ("GET /v1/models?key=AbCdEf123456&alt=json", "AbCdEf123456"),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2lnbmF0dXJl",
                "c2lnbmF0dXJl",
            ),
            (
                "AKIAABCDEFGHIJKLMNOP is not allowed",
                "AKIAABCDEFGHIJKLMNOP",
            ),
        ] {
            let out = redact(body);
            assert!(!out.contains(leak), "{body} -> {out}");
        }
        // The rest of the message stays useful.
        assert_eq!(
            redact("quota exceeded for ?key=AbCdEf123456&alt=json"),
            "quota exceeded for ?key=[redacted]&alt=json"
        );
        // A credential this request was sent with is removed even when nothing marks it.
        let out = redact_with(
            "Incorrect key provided: hunter-two. Expected hunter-two or Bearer hunter-two",
            &[
                "Bearer hunter-two".into(),
                "hunter-two".into(),
                "abc".into(),
            ],
        );
        assert!(!out.contains("hunter"), "{out}");
        // Very short values are ignored, so ordinary words are not wiped out.
        assert_eq!(redact_with("an abc here", &["abc".into()]), "an abc here");
        let long = redact(&"word ".repeat(400));
        assert!(long.chars().count() <= 501 && long.ends_with('…'));
        assert_eq!(redact("  a\n\n b "), "a b");
    }
}
