//! One process group per invocation. Dropping the future also stops descendants.
use crate::{engine::Engine, gate::Gate, sandbox};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

pub fn search_path() -> std::ffi::OsString {
    let mut dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = dirs::home_dir() {
        for dir in [
            ".local/bin",
            ".local/share/mise/shims",
            ".npm-global/bin",
            ".opencode/bin",
            ".grok/bin",
            ".nvm/current/bin",
            ".local/state/omarchy/agent-accounts/bin",
        ] {
            dirs.push(home.join(dir));
        }
        if let Ok(nodes) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            for n in nodes.flatten() {
                dirs.push(n.path().join("bin"))
            }
        }
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    // Desktop services often see an inactive mise shim before a working system
    // install. A shim is still useful when there is no directly installed binary.
    dirs.sort_by_key(|p| p.ends_with("mise/shims"));
    std::env::join_paths(dirs).unwrap_or_default()
}

pub fn find(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&search_path())
        .map(|dir| dir.join(name))
        .find(|p| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            {
                p.is_file()
            }
        })
}

pub fn isolated(engine: &Engine, cli: &super::Cli, dir: &Path, args: &[&str]) -> Result<Command> {
    ensure!(
        sandbox::support().files,
        "CLI providers require an OS filesystem sandbox"
    );
    let program = find(cli.bin).context("CLI not installed")?;
    let home = dirs::home_dir().context("No home directory")?;
    let state = cli.state(&home);
    let mut deny = Gate::new(dir.to_owned(), &engine.config.home).protected;
    let allowed = match cli.id {
        "codex" => state.join("auth.json"),
        "claude-code" => state.join(".credentials.json"),
        _ => state.clone(),
    };
    let allowed = allowed.canonicalize().unwrap_or(allowed);
    deny.retain(|p| *p != allowed);
    // Claude Code keeps its subscription login in the macOS login keychain.
    #[cfg(target_os = "macos")]
    if cli.id == "claude-code" {
        let keychains = home.join("Library/Keychains");
        let keychains = keychains.canonicalize().unwrap_or(keychains);
        deny.retain(|p| *p != keychains);
    }
    deny.push(engine.config.home.clone());
    // Other agents' instructions, skills, plugins and MCP servers, which Grok and OpenCode
    // import for compatibility. They also run with a private HOME, so this is defence in depth.
    let foreign: &[&str] = match cli.id {
        "claude-code" => &[
            ".claude/plugins",
            ".claude/skills",
            ".claude/agents",
            ".claude/commands",
            ".claude/hooks",
            ".claude/output-styles",
            ".claude/CLAUDE.md",
            ".claude/settings.json",
            ".claude/settings.local.json",
            ".codex",
            ".cursor",
            ".agents",
        ],
        "grok-build" | "opencode" => &[
            ".claude",
            ".claude.json",
            ".codex",
            ".cursor",
            ".agents",
            ".mcp.json",
            ".opencode",
        ],
        _ => &[],
    };
    deny.extend(foreign.iter().map(|p| home.join(p)));
    if cli.id == "grok-build" {
        // Its own login stays readable. Config (MCP servers, hooks, plugins, skills,
        // instructions, memory) does not.
        for name in [
            "config.toml",
            "AGENTS.md",
            "hooks",
            "installed-plugins",
            "plugins",
            "skills",
            "memory",
            "mcp_credentials.json",
            "managed_config.toml",
            "settings_cache.json",
        ] {
            deny.push(state.join(name))
        }
    }
    for agent in engine.journal.agents()? {
        let workspace = PathBuf::from(agent.workspace);
        ensure!(
            workspace.is_absolute(),
            "CLI isolation needs absolute workspace paths"
        );
        deny.push(workspace);
    }
    if cli.id == "codex" {
        for name in [
            "AGENTS.md",
            "AGENTS.override.md",
            "skills",
            "plugins",
            "hooks.json",
        ] {
            deny.push(state.join(name))
        }
    }
    // login status loads config.toml even though exec supports --ignore-user-config.
    if cli.id == "codex" && args != ["login", "status"] {
        deny.push(state.join("config.toml"));
    }
    let mut write = vec![dir.to_owned(), PathBuf::from("/dev/null")];
    if cli.id == "opencode" {
        write.push(state.clone())
    }
    if cli.id == "grok-build" {
        // Token refresh and the CLI's own logs. Sessions stay in the private directory.
        for name in [
            "auth.json",
            "auth.json.lock",
            "auth.json.commit.lock",
            "logs",
        ] {
            let child = state.join(name);
            if child.exists() && !child.is_symlink() {
                write.push(child)
            }
        }
    }
    if cli.id == "codex" && args.first() == Some(&"exec") && !args.contains(&"--help") {
        // Only the CLI's pre-existing scratch and lock locations, plus the
        // installation ID it opens read-write at startup. Granting the entire
        // parent under Landlock would also make hooks and config writable.
        for name in [
            "installation_id",
            "tmp",
            ".tmp",
            "thread-writer-locks",
            "auth.lock",
            "auth.json.lock",
            ".sqlite-maintenance.lock",
        ] {
            let child = state.join(name);
            if child.exists() && !child.is_symlink() {
                write.push(child)
            }
        }
    }
    for w in &write {
        let w = w.canonicalize().unwrap_or_else(|_| w.clone());
        ensure!(
            !deny.iter().any(|d| {
                let d = d.canonicalize().unwrap_or_else(|_| d.clone());
                w.starts_with(&d) || d.starts_with(&w)
            }),
            "CLI state overlaps a protected directory"
        );
    }
    let mut cmd = sandbox::command(
        &sandbox::Spec {
            deny,
            write,
            network: true,
        },
        program.to_str().context("Invalid CLI path")?,
        args,
    )?;
    // Grok and OpenCode locate their login through GROK_HOME and XDG_DATA_HOME, so they get an
    // empty private HOME where no compatibility configs exist.
    let private_home = matches!(cli.id, "grok-build" | "opencode");
    if private_home && !dir.join("home").is_dir() {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir.join("home"))?;
    }
    // API keys in the environment would silently switch billing away from the CLI login.
    cmd.env_clear()
        .current_dir(dir)
        .env("PATH", search_path())
        .env(
            "HOME",
            if private_home {
                dir.join("home")
            } else {
                home.clone()
            },
        )
        .env("LANG", "en_US.UTF-8")
        .env("TMPDIR", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("XDG_STATE_HOME", dir)
        // Never open a sign-in page from a background check.
        .env("BROWSER", "false")
        .env("NO_COLOR", "1");
    match cli.id {
        "codex" => cmd.env("CODEX_HOME", state),
        // Claude Code reads ~/.claude.json from a different place when this is set, so only
        // pass an explicit choice through.
        "claude-code" if std::env::var_os("CLAUDE_CONFIG_DIR").is_some() => {
            cmd.env("CLAUDE_CONFIG_DIR", state)
        }
        "claude-code" => &mut cmd,
        "grok-build" => cmd.env("GROK_HOME", state),
        _ => cmd
            .env(
                "XDG_DATA_HOME",
                state.parent().context("Invalid OpenCode state")?,
            )
            .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
            .env("OPENCODE_DISABLE_CLAUDE_CODE", "1")
            .env("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1")
            .env("OPENCODE_DISABLE_LSP_DOWNLOAD", "1"),
    };
    Ok(cmd)
}

/// The invocation's process group plus anything that left it (`setsid`, daemons such as a
/// Grok leader or OpenCode service) while still running inside the private directory.
struct Group(u32, Option<PathBuf>);
impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.0 as i32), libc::SIGKILL);
        }
        if let Some(dir) = &self.1 {
            for pid in strays(dir) {
                #[cfg(unix)]
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }
}

/// Processes whose working directory is inside `dir`. Linux only; elsewhere the process
/// group is the boundary.
pub fn strays(dir: &Path) -> Vec<i32> {
    #[cfg(target_os = "linux")]
    {
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
        let me = std::process::id() as i32;
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
            .filter(|pid| *pid != me)
            .filter(|pid| {
                std::fs::read_link(format!("/proc/{pid}/cwd"))
                    .is_ok_and(|cwd| cwd.starts_with(&dir))
            })
            .collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        vec![]
    }
}
pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run(
    mut cmd: Command,
    input: &[u8],
    seconds: u64,
    mut event: impl FnMut(&str) -> Result<()> + Send,
) -> Result<Output> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let dir = cmd.get_current_dir().map(PathBuf::from);
    let mut child = tokio::process::Command::from(cmd)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not launch provider process")?;
    let _group = Group(child.id().context("Missing process id")?, dir);
    let mut stdin = child.stdin.take().unwrap();
    const LIMIT: u64 = 2 * 1024 * 1024;
    let mut lines = BufReader::new(child.stdout.take().unwrap().take(LIMIT + 1)).lines();
    let mut errors = child.stderr.take().unwrap().take(LIMIT + 1);
    tokio::time::timeout(Duration::from_secs(seconds), async {
        let send = async move {
            stdin.write_all(input).await?;
            drop(stdin);
            Ok::<_, anyhow::Error>(())
        };
        let read = async {
            let mut out = String::new();
            while let Some(line) = tokio::time::timeout(Duration::from_secs(60), lines.next_line())
                .await
                .context("Provider stopped responding")??
            {
                ensure!(
                    out.len() + line.len() < LIMIT as usize,
                    "Provider output limit reached"
                );
                event(&line)?;
                out.push_str(&line);
                out.push('\n');
            }
            Ok::<_, anyhow::Error>(out)
        };
        let err = async {
            let mut bytes = vec![];
            errors.read_to_end(&mut bytes).await?;
            ensure!(
                bytes.len() <= LIMIT as usize,
                "Provider error output limit reached"
            );
            Ok::<_, anyhow::Error>(String::from_utf8_lossy(&bytes).into_owned())
        };
        let (_, stdout, stderr) = tokio::try_join!(send, read, err)?;
        Ok(Output {
            ok: child.wait().await?.success(),
            stdout,
            stderr,
        })
    })
    .await
    .context("Provider process timed out")?
}
