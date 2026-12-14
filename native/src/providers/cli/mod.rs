pub use reply::complete;
mod reply;
mod runner;
use super::*;
use crate::engine::Engine;
use runner::{Output, isolated, run};
use std::{path::PathBuf, process::Command};

fn private_dir() -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    Ok(builder.prefix("bridge-cli-").tempdir()?)
}

struct Cli {
    id: &'static str,
    name: &'static str,
    bin: &'static str,
    package: Option<&'static str>,
    login: &'static str,
    models: &'static [&'static str],
    flags: &'static [&'static str],
    note: &'static str,
    /// `experimental` (opt-in, real conformance passed) or `disabled`.
    status: &'static str,
    /// Shown before enabling; enabling then requires an explicit acknowledgement.
    warning: Option<&'static str>,
}
pub const CLAUDE_WARNING: &str = "Anthropic's terms don't allow using a Claude Pro or Max subscription login in third-party apps. Using it here could get your Anthropic account limited, and you take that risk. The Anthropic API provider with an API key is the safe option.";
const GROK_URL: &str = "https://x.ai/cli/unified/install.sh";
const CLIS: &[Cli] = &[
    Cli {
        id: "codex",
        name: "Codex",
        bin: "codex",
        package: Some("@openai/codex"),
        login: "codex login",
        models: &["gpt-6.2-sol", "gpt-6-luna"],
        flags: &[
            "--json",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--sandbox",
            "--disable",
            "--output-schema",
            "--skip-git-repo-check",
            "--model",
        ],
        note: "Requires verified tool isolation. Subscription costs are unknown.",
        status: "experimental",
        warning: None,
    },
    Cli {
        id: "claude-code",
        name: "Claude Code",
        bin: "claude",
        package: Some("@anthropic-ai/claude-code@latest"),
        login: "claude auth login",
        models: &["sonnet", "opus", "haiku"],
        flags: &[
            "--tools",
            "--json-schema",
            "--safe-mode",
            "--strict-mcp-config",
            "--mcp-config",
            "--no-session-persistence",
            "--disable-slash-commands",
            "--output-format",
            "--verbose",
            "--model",
        ],
        note: "Uses your Claude Code login. The Anthropic API provider is the safe option.",
        status: "experimental",
        warning: Some(CLAUDE_WARNING),
    },
    Cli {
        id: "grok-build",
        name: "Grok Build",
        bin: "grok",
        package: None,
        login: "grok login",
        models: &["grok-4.6", "grok-4.5"],
        flags: &[
            "--leader-socket",
            "--tools",
            "--prompt-file",
            "--json-schema",
            "--no-subagents",
            "--no-memory",
            "--no-plan",
            "--disable-web-search",
            "--output-format",
            "--model",
        ],
        note: "Disabled until a signed-in conformance run verifies its reply events.",
        status: "disabled",
        warning: None,
    },
    Cli {
        id: "opencode",
        name: "OpenCode",
        bin: "opencode",
        package: Some("@opencode/cli"),
        login: "opencode auth login",
        models: &[
            "openrouter/~anthropic/claude-haiku-latest",
            "openrouter/~openai/gpt-mini-latest",
        ],
        flags: &[
            "--standalone",
            "--archived",
            "--format",
            "--file",
            "--agent",
            "--model",
        ],
        note: "Requires v2. Saved accounts do not guarantee model access.",
        status: "experimental",
        warning: None,
    },
];

impl Cli {
    fn state(&self, home: &Path) -> PathBuf {
        let (var, default) = match self.id {
            "codex" => ("CODEX_HOME", ".codex"),
            "claude-code" => ("CLAUDE_CONFIG_DIR", ".claude"),
            "grok-build" => ("GROK_HOME", ".grok"),
            _ => ("XDG_DATA_HOME", ".local/share"),
        };
        let root = std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(default));
        if self.id == "opencode" {
            root.join("opencode")
        } else {
            root
        }
    }
    fn install(&self) -> String {
        self.package
            .map(|p| format!("npm install -g {p}"))
            .unwrap_or_else(|| format!("curl -fsSL {GROK_URL} | bash"))
    }
}

pub fn merge(c: &mut Config) {
    for cli in CLIS {
        if !c.providers.iter().any(|p| p.id == cli.id) {
            c.providers.push(ProviderConfig {
                id: cli.id.into(),
                kind: ProviderKind::Cli,
                base_url: None,
                api_key_env: None,
                auth: None,
                effort: None,
                models: cli
                    .models
                    .iter()
                    .map(|m| ModelConfig {
                        id: m.to_string(),
                        context: 128000,
                        max_output: 8192,
                        vision: Some(false),
                        ..Default::default()
                    })
                    .collect(),
            });
        }
    }
}

fn lookup(id: &str) -> Result<&'static Cli> {
    CLIS.iter().find(|c| c.id == id).context("Unsupported CLI")
}
pub fn describe(p: &ProviderConfig) -> Value {
    let Ok(cli) = lookup(&p.id) else {
        return json!({"id":p.id,"models":[],"connected":false});
    };
    json!({"id":cli.id,"kind":"cli","name":cli.name,"models":cli.models,"connected":false,"experimental":true,"status":cli.status,"warning":cli.warning,"login":cli.login,"install":cli.install(),"note":cli.note})
}

fn flag(engine: &Engine, cli: &Cli, key: &str) -> Result<Option<bool>> {
    Ok(engine
        .journal
        .preference(&format!("provider.{}.{key}", cli.id))?
        .map(|v| v == "1"))
}
fn status(engine: &Engine, cli: &Cli) -> &'static str {
    if engine.config.conformance_clis.iter().any(|c| c == cli.id) {
        "experimental"
    } else {
        cli.status
    }
}
/// Whether turns may use this CLI. Acknowledgements persist even while disabled.
fn enabled(engine: &Engine, cli: &Cli) -> Result<bool> {
    if status(engine, cli) == "disabled" {
        return Ok(false);
    }
    let on = flag(engine, cli, "enabled")?
        .unwrap_or(cli.id == "codex" && engine.config.experimental_codex);
    Ok(on && (cli.warning.is_none() || flag(engine, cli, "acknowledged")? == Some(true)))
}
/// Per-user state for `providers.list`.
pub fn settings(engine: &Engine, p: &ProviderConfig) -> Result<Value> {
    let Ok(cli) = lookup(&p.id) else {
        return Ok(json!({}));
    };
    let on = enabled(engine, cli)?;
    let status = status(engine, cli);
    Ok(
        json!({"status":status,"enabled":on,"connected":on,"acknowledged":flag(engine,cli,"acknowledged")?==Some(true)}),
    )
}

/// Grok prints its model list and exits 0 even when signed out, so the cached login must
/// also hold something before the CLI counts as signed in.
fn grok_saved(state: &Path) -> bool {
    fs::read_to_string(state.join("auth.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().map(|o| !o.is_empty()))
        .unwrap_or(false)
}
fn auth(id: &str, out: &Output, saved: bool) -> &'static str {
    let data = serde_json::from_str::<Value>(&out.stdout).unwrap_or_default();
    let text = format!("{} {}", out.stdout, out.stderr).to_lowercase();
    match id {
        "codex" if text.contains("not logged in") => "Sign in required",
        "codex" if out.ok && text.contains("logged in") => "Signed in",
        "claude-code" if out.ok && data["loggedIn"] == true => "Signed in",
        "claude-code" if data["loggedIn"] == false => "Sign in required",
        "opencode" if out.ok && data.is_array() => {
            if data.as_array().unwrap().is_empty() {
                "Sign in required"
            } else {
                "Saved accounts"
            }
        }
        "grok-build"
            if out.ok
                && saved
                && !text.contains("not authenticated")
                && !text.contains("not signed in")
                && text.lines().any(|s| s.contains("grok-")) =>
        {
            "Signed in"
        }
        _ if ["not logged in", "not authenticated", "not signed in"]
            .iter()
            .any(|s| text.contains(s)) =>
        {
            "Sign in required"
        }
        _ => "Unknown",
    }
}
async fn probe(engine: &Engine, cli: &Cli) -> Result<Value> {
    if runner::find(cli.bin).is_none() {
        return Ok(json!({"installed":false}));
    }
    let saved = cli.id == "grok-build"
        && grok_saved(&cli.state(&dirs::home_dir().context("No home directory")?));
    // Give concurrent invocations separate XDG roots and startup locks.
    let dirs = [private_dir()?, private_dir()?, private_dir()?];
    let help = match cli.id {
        "codex" => vec!["exec", "--help"],
        "opencode" => vec!["run", "--help"],
        _ => vec!["--help"],
    };
    let login = match cli.id {
        "codex" => vec!["login", "status"],
        // Without --standalone, OpenCode waits on (or starts) its background service.
        "opencode" => vec!["auth", "list", "--standalone", "--format", "json"],
        "claude-code" => vec!["auth", "status"],
        // A private socket keeps `models` off any shared leader. The ACP authenticate
        // path is avoided because it opens a browser when signed out.
        _ => vec!["--leader-socket", "leader.sock", "models"],
    };
    let (version, help, login) = tokio::join!(
        run(
            isolated(engine, cli, dirs[0].path(), &["--version"])?,
            &[],
            15,
            |_| Ok(())
        ),
        run(
            isolated(engine, cli, dirs[1].path(), &help)?,
            &[],
            15,
            |_| Ok(())
        ),
        run(
            isolated(engine, cli, dirs[2].path(), &login)?,
            &[],
            20,
            |_| Ok(())
        )
    );
    runner::sync_login(cli, dirs[2].path())?;
    let version = version.ok().filter(|o| o.ok).and_then(|o| {
        o.stdout
            .split_whitespace()
            .map(|s| s.trim_start_matches('v'))
            .find(|s| s.contains('.') && s.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
            .map(String::from)
    });
    let compatible = version
        .as_ref()
        .is_some_and(|v| cli.id != "opencode" || v.starts_with("2."))
        && help.is_ok_and(|o| {
            o.ok && cli.flags.iter().all(|flag| {
                o.stdout
                    .split_whitespace()
                    .any(|s| s.trim_end_matches(',') == *flag)
            })
        });
    Ok(
        json!({"installed":true,"version":version.as_deref().unwrap_or("Version unknown"),"compatible":compatible,"auth":login.map(|o|auth(cli.id,&o,saved)).unwrap_or("Unknown")}),
    )
}

fn installer(name: &str, dir: &Path) -> Result<Command> {
    let mut cmd =
        Command::new(runner::find(name).context("Installer unavailable. Use the manual command")?);
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", runner::search_path())
        .env("HOME", dirs::home_dir().context("No home directory")?)
        .env("NO_COLOR", "1");
    Ok(cmd)
}
async fn install(cli: &Cli) -> Result<String> {
    let dir = private_dir()?;
    let mut log = vec![cli.install()];
    let out = if let Some(package) = cli.package {
        let mut cmd = installer("npm", dir.path())?;
        cmd.args(["install", "-g", package]);
        run(cmd, &[], 120, |_| Ok(())).await?
    } else {
        let mut cmd = installer("curl", dir.path())?;
        cmd.args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-filesize",
            "1048576",
            GROK_URL,
        ]);
        let script = run(cmd, &[], 25, |_| Ok(())).await?;
        ensure!(
            script.ok && !script.stdout.is_empty(),
            "Could not download the official Grok installer"
        );
        log.push("Downloaded official installer over HTTPS".into());
        run(
            installer("bash", dir.path())?,
            script.stdout.as_bytes(),
            95,
            |_| Ok(()),
        )
        .await?
    };
    // Installer output can include registry credentials and private filesystem paths.
    for line in out.stdout.lines().chain(out.stderr.lines()).take(1000) {
        if let Some(code) = line.strip_prefix("npm error code ").filter(|code| {
            code.len() <= 24
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }) {
            log.push(format!("npm error code {code}"));
        }
        if let Some(amount) = line
            .strip_prefix("added ")
            .and_then(|s| s.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
        {
            log.push(format!("npm added {amount} packages"));
        }
        if log.len() >= 12 {
            break;
        }
    }
    log.push(format!(
        "Installer {} ({} output lines)",
        if out.ok {
            "completed"
        } else {
            "failed. Try the manual command"
        },
        out.stdout.lines().count() + out.stderr.lines().count()
    ));
    Ok(log.join("\n"))
}

pub async fn manage(
    engine: &Engine,
    p: &ProviderConfig,
    method: &str,
    model: &str,
    args: &Value,
) -> Result<Value> {
    let cli = lookup(&p.id)?;
    let set = |key: &str, on: bool| {
        engine.journal.set_preference(
            &format!("provider.{}.{key}", cli.id),
            if on { "1" } else { "0" },
        )
    };
    match method {
        // Only reachable over the local admin connection, like every providers.* method.
        "providers.save" if args["enabled"].is_boolean() => {
            let on = args["enabled"] == true;
            if on {
                ensure!(
                    status(engine, cli) != "disabled",
                    "{} is disabled. {}",
                    cli.name,
                    cli.note
                );
                if cli.warning.is_some() {
                    if args["acknowledged"] == true {
                        set("acknowledged", true)?;
                    }
                    ensure!(
                        flag(engine, cli, "acknowledged")? == Some(true),
                        "Confirm the warning before enabling {}",
                        cli.name
                    );
                }
            }
            set("enabled", on)?;
            if !model.is_empty() {
                engine
                    .journal
                    .set_preference(&format!("provider.{}", cli.id), model)?;
            }
            settings(engine, p)
        }
        "providers.setDefault" => {
            ensure!(
                !model.is_empty() && enabled(engine, cli)?,
                "Enable this CLI and choose a model first"
            );
            let selection = format!("{}/{model}", cli.id);
            engine.config.resolve(&selection)?;
            engine.journal.set_preference("defaultModel", &selection)?;
            Ok(json!({}))
        }
        "providers.probe" => probe(engine, cli).await,
        "providers.install" => {
            ensure!(runner::find(cli.bin).is_none(), "Already installed");
            let log = install(cli).await?;
            let mut result = probe(engine, cli).await?;
            result["log"] = json!(log);
            Ok(result)
        }
        "providers.save" if !model.is_empty() => {
            engine
                .journal
                .set_preference(&format!("provider.{}", cli.id), model)?;
            Ok(json!({}))
        }
        _ => bail!("Experimental CLI unavailable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_auth_never_means_connected() {
        let mut out = Output {
            ok: true,
            stdout: "You are not authenticated.".into(),
            stderr: String::new(),
        };
        assert_eq!(auth("grok-build", &out, true), "Sign in required");
        assert_eq!(auth("codex", &out, false), "Sign in required");
        out.stdout = "{}".into();
        assert_eq!(auth("opencode", &out, false), "Unknown");
        out.stdout = r#"{"loggedIn":true}"#.into();
        assert_eq!(auth("claude-code", &out, false), "Signed in");
        assert!(lookup("npm").is_err());
    }
}
