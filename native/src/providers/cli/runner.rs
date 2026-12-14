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
    deny.push(engine.config.home.clone());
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
    cmd.env_clear()
        .current_dir(dir)
        .env("PATH", search_path())
        .env("HOME", &home)
        .env("LANG", "en_US.UTF-8")
        .env("TMPDIR", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("XDG_STATE_HOME", dir)
        .env("NO_COLOR", "1");
    match cli.id {
        "codex" => cmd.env("CODEX_HOME", state),
        "claude-code" => cmd.env("CLAUDE_CONFIG_DIR", state),
        "grok-build" => cmd.env("GROK_HOME", state),
        _ => cmd
            .env(
                "XDG_DATA_HOME",
                state.parent().context("Invalid OpenCode state")?,
            )
            .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
            .env("OPENCODE_DISABLE_MODELS_FETCH", "1"),
    };
    Ok(cmd)
}

struct Group(u32);
impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.0 as i32), libc::SIGKILL);
        }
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
    let mut child = tokio::process::Command::from(cmd)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not launch provider process")?;
    let _group = Group(child.id().context("Missing process id")?);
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
