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
}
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
            "--no-session-persistence",
            "--output-format",
            "--model",
        ],
        note: "Disabled pending a decision on Anthropic subscription terms.",
    },
    Cli {
        id: "grok-build",
        name: "Grok Build",
        bin: "grok",
        package: None,
        login: "grok login",
        models: &["grok-4.3", "grok-code-fast-1"],
        flags: &[
            "--leader-socket",
            "--tools",
            "--prompt-file",
            "--json-schema",
            "--no-subagents",
            "--no-memory",
            "--disable-web-search",
            "--output-format",
            "--model",
        ],
        note: "Tool, MCP and background leader isolation remain unverified.",
    },
    Cli {
        id: "opencode",
        name: "OpenCode",
        bin: "opencode",
        package: Some("@opencode/cli"),
        login: "opencode auth login",
        models: &["openai/gpt-5.4", "anthropic/claude-sonnet-4-6"],
        flags: &["--standalone", "--format", "--file", "--agent", "--model"],
        note: "Requires v2. Saved accounts do not guarantee model access or tool isolation.",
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
    json!({"id":cli.id,"kind":"cli","name":cli.name,"models":cli.models,"connected":false,"experimental":true,"login":cli.login,"install":cli.install(),"note":cli.note})
}
fn auth(id: &str, out: &Output) -> &'static str {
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
                && !text.contains("not authenticated")
                && text.lines().any(|s| s.trim_start().starts_with("grok-")) =>
        {
            "Models available"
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
    // Give concurrent invocations separate XDG roots and startup locks.
    let dirs = [private_dir()?, private_dir()?, private_dir()?];
    let help = match cli.id {
        "codex" => vec!["exec", "--help"],
        "opencode" => vec!["run", "--help"],
        _ => vec!["--help"],
    };
    let login = match cli.id {
        "codex" => vec!["login", "status"],
        "opencode" => vec!["auth", "list", "--format", "json"],
        "claude-code" => vec!["auth", "status"],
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
        json!({"installed":true,"version":version.as_deref().unwrap_or("Version unknown"),"compatible":compatible,"auth":login.map(|o|auth(cli.id,&o)).unwrap_or("Unknown")}),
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
) -> Result<Value> {
    let cli = lookup(&p.id)?;
    match method {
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
        assert_eq!(auth("grok-build", &out), "Sign in required");
        assert_eq!(auth("codex", &out), "Sign in required");
        out.stdout = "{}".into();
        assert_eq!(auth("opencode", &out), "Unknown");
        out.stdout = r#"{"loggedIn":true}"#.into();
        assert_eq!(auth("claude-code", &out), "Signed in");
        assert!(lookup("npm").is_err());
    }
}
