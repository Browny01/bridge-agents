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
        // Grok gets a private GROK_HOME with a copy of its login (see `grok_home`).
        "grok-build" => PathBuf::new(),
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
        // Grok refuses to start when its config is unreadable, so the real home is denied
        // whole and a private one stands in.
        deny.push(state.clone());
        grok_home(dir, &state)?;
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
    // The step's own directory sits under the denied CLI scratch root (and runtime home);
    // only it opens up, never the other steps' directories beside it.
    let own = vec![dir.to_owned()];
    let mut write = vec![PathBuf::from("/dev/null")];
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
            own,
        },
        program.to_str().context("Invalid CLI path")?,
        args,
    )?;
    // Grok and OpenCode locate their login through GROK_HOME and XDG_DATA_HOME, so they get an
    // empty private HOME where no compatibility configs exist.
    let private_home = matches!(cli.id, "grok-build" | "opencode");
    if private_home {
        private_mkdir(&dir.join("home"))?;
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
        "grok-build" => cmd.env("GROK_HOME", dir.join("grok")),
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

/// Settings for the private GROK_HOME: no marketplace or update installs, and none of the
/// Claude Code or Cursor content Grok imports by default (skills, rules, agents, MCP servers,
/// hooks, sessions).
const GROK_CONFIG: &str = r#"[cli]
auto_update = false

[marketplace]
default_skills_installs_purged = true
official_marketplace_auto_installed = true

[compat.claude]
skills = false
rules = false
agents = false
mcps = false
hooks = false
sessions = false

[compat.cursor]
skills = false
rules = false
agents = false
mcps = false
hooks = false
sessions = false

[compat.codex]
sessions = false
"#;

/// A private, unique scratch directory for one CLI run: `<runtime home>/cli/step-XXXX`, mode
/// 0700, removed when dropped (also when the step is cancelled and its future dropped).
/// Logins copied into it are written 0600. The `cli` root is on every gate's protected list, so
/// agent shells and file tools cannot reach it, and another CLI step's sandbox denies the whole
/// runtime home; a step's own sandbox opens up only its directory (`sandbox::Spec::own`).
pub fn private_dir(home: &Path) -> Result<tempfile::TempDir> {
    let root = home.join(crate::providers::CLI_SCRATCH);
    private_mkdir(&root)?;
    let meta = std::fs::symlink_metadata(&root)?;
    ensure!(meta.is_dir(), "CLI scratch root is not a directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        ensure!(
            meta.uid() == unsafe { libc::geteuid() },
            "CLI scratch root belongs to another user"
        );
        if meta.permissions().mode() & 0o777 != 0o700 {
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    sweep(&root);
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    Ok(builder.prefix("step-").tempdir_in(&root)?)
}

/// Removes step directories left behind by a runtime that stopped mid-step. A step runs for
/// minutes at most, so anything untouched for six hours is stale.
fn sweep(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        if !e.file_name().as_encoded_bytes().starts_with(b"step-")
            || !e.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let stale = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(6 * 3600));
        if stale {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn private_mkdir(path: &Path) -> Result<()> {
    if !path.is_dir() {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Err(err) = builder.create(path)
            && !(err.kind() == std::io::ErrorKind::AlreadyExists && path.is_dir())
        {
            return Err(err.into());
        }
    }
    Ok(())
}

/// A private GROK_HOME holding only the generated config and a copy of the cached login.
fn grok_home(dir: &Path, state: &Path) -> Result<()> {
    let private = dir.join("grok");
    private_mkdir(&private)?;
    crate::files::write_private(&private.join("config.toml"), GROK_CONFIG.as_bytes())?;
    if let Ok(auth) = std::fs::read(state.join("auth.json")) {
        crate::files::write_private(&private.join("auth.json"), &auth)?;
        crate::files::write_private(&dir.join("auth.orig"), &auth)?;
    }
    Ok(())
}

/// A login file is tiny. Anything bigger is not one.
const LOGIN_MAX: u64 = 256 * 1024;

/// Reads a regular file without following a symlink in its last component. The private
/// directory is writable by the CLI, so nothing in it is trusted to be what it was left as.
fn read_regular(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = vec![];
    file.take(LOGIN_MAX + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LOGIN_MAX).then_some(bytes)
}

/// Writes back a refreshed Grok login. Only the CLI's own copy is read (never through a
/// symlink, so a misbehaving CLI cannot make Bridge copy another file into its login), it must
/// still look like the login it replaces, and the real login must be unchanged since it was
/// copied, so a login the user refreshed meanwhile is never overwritten.
fn sync_files(dir: &Path, real: &Path) -> Result<()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let private = dir.join("grok");
    if !std::fs::symlink_metadata(&private).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    let (Some(orig), Some(now)) = (
        read_regular(&dir.join("auth.orig")),
        read_regular(&private.join("auth.json")),
    ) else {
        return Ok(());
    };
    if now == orig {
        return Ok(());
    }
    let parse = |b: &[u8]| match serde_json::from_slice::<serde_json::Value>(b) {
        Ok(serde_json::Value::Object(o)) => Some(o),
        _ => None,
    };
    // A refresh changes values. It does not drop fields.
    let (Some(old), Some(new)) = (parse(&orig), parse(&now)) else {
        return Ok(());
    };
    if !old.keys().all(|k| new.contains_key(k)) {
        return Ok(());
    }
    // Keep a symlinked login (dotfile managers) a symlink.
    let target = real.canonicalize().unwrap_or_else(|_| real.to_owned());
    if std::fs::read(&target).is_ok_and(|current| current == orig) {
        crate::files::write_private(&target, &now)?;
    }
    Ok(())
}

/// If Grok refreshed its login copy while the original stayed unchanged, the refreshed login
/// replaces the original, so a rotated refresh token is never lost.
pub fn sync_login(cli: &super::Cli, dir: &Path) -> Result<()> {
    if cli.id != "grok-build" {
        return Ok(());
    }
    let real = cli
        .state(&dirs::home_dir().context("No home directory")?)
        .join("auth.json");
    sync_files(dir, &real)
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

/// Processes whose working directory is inside `dir`: Linux (`/proc`) and macOS (libproc). The
/// process group alone does not reach a daemon that left it.
pub fn strays(dir: &Path) -> Vec<i32> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    let me = std::process::id() as i32;
    all_pids()
        .into_iter()
        .filter(|pid| *pid != me)
        .filter(|pid| cwd(*pid).is_some_and(|cwd| cwd.starts_with(&dir)))
        .collect()
}

#[cfg(target_os = "linux")]
fn all_pids() -> Vec<i32> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .collect()
}
#[cfg(target_os = "linux")]
fn cwd(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(target_os = "macos")]
fn all_pids() -> Vec<i32> {
    // SAFETY: the buffer is `len` pids long and the call writes at most that many.
    unsafe {
        let upper = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if upper <= 0 {
            return vec![];
        }
        let mut pids = vec![0 as libc::pid_t; upper as usize + 64];
        let bytes = (pids.len() * size_of::<libc::pid_t>()) as libc::c_int;
        let got = libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes);
        pids.truncate(got.max(0) as usize);
        pids.retain(|pid| *pid > 0);
        pids
    }
}
#[cfg(target_os = "macos")]
fn cwd(pid: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    // SAFETY: plain integers and arrays, so all-zero is valid. proc_pidinfo fills at most `size`.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if got < size {
        return None;
    }
    let path: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .map(|c| *c as u8)
        .take_while(|b| *b != 0)
        .collect();
    (!path.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(path)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn all_pids() -> Vec<i32> {
    vec![]
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn cwd(_pid: i32) -> Option<PathBuf> {
    None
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

/// One JSON-RPC exchange over a process's standard input and output (Codex's `app-server`):
/// sends `initialize`, waits for its answer, then sends `then` and returns the replies to
/// every request in it, keyed by id. Notifications and other lines are skipped. The process
/// is stopped when this returns.
pub async fn converse(
    mut cmd: Command,
    initialize: serde_json::Value,
    then: &[serde_json::Value],
    seconds: u64,
) -> Result<std::collections::HashMap<i64, serde_json::Value>> {
    use serde_json::Value;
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
        .stderr(Stdio::null())
        .spawn()
        .context("Could not launch provider process")?;
    let _group = Group(child.id().context("Missing process id")?, dir);
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap().take(4 * 1024 * 1024)).lines();
    let wanted: Vec<i64> = then.iter().filter_map(|r| r["id"].as_i64()).collect();
    let init_id = initialize["id"].as_i64().unwrap_or(0);
    tokio::time::timeout(Duration::from_secs(seconds), async {
        let mut replies = std::collections::HashMap::new();
        stdin
            .write_all(format!("{initialize}\n").as_bytes())
            .await?;
        let mut started = false;
        while let Some(line) = lines.next_line().await? {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(id) = v["id"].as_i64().filter(|_| v.get("method").is_none()) else {
                continue;
            };
            if id == init_id && !started {
                ensure!(v.get("error").is_none(), "Provider refused the session");
                started = true;
                let mut batch = String::new();
                for r in then {
                    batch.push_str(&r.to_string());
                    batch.push('\n');
                }
                stdin.write_all(batch.as_bytes()).await?;
            } else if wanted.contains(&id) {
                replies.insert(id, v);
                if replies.len() == wanted.len() {
                    return Ok(replies);
                }
            }
        }
        anyhow::bail!("Provider closed the session early")
    })
    .await
    .context("Provider did not answer in time")?
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A private directory holding the copy of the login Grok started with and the copy it
    /// may have changed, next to a "real" login.
    fn login(real: &str, orig: &str, now: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("step");
        std::fs::create_dir_all(dir.join("grok")).unwrap();
        std::fs::write(dir.join("auth.orig"), orig).unwrap();
        std::fs::write(dir.join("grok/auth.json"), now).unwrap();
        let real_path = tmp.path().join("auth.json");
        std::fs::write(&real_path, real).unwrap();
        (tmp, dir, real_path)
    }

    #[test]
    fn a_refreshed_login_replaces_the_unchanged_original() {
        let (_t, dir, real) = login(
            r#"{"t":"1","u":"x"}"#,
            r#"{"t":"1","u":"x"}"#,
            r#"{"t":"2","u":"x"}"#,
        );
        sync_files(&dir, &real).unwrap();
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            r#"{"t":"2","u":"x"}"#
        );
    }

    #[test]
    fn a_newer_login_is_never_clobbered() {
        // The user signed in again while the step ran.
        let (_t, dir, real) = login(r#"{"t":"new"}"#, r#"{"t":"1"}"#, r#"{"t":"2"}"#);
        sync_files(&dir, &real).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), r#"{"t":"new"}"#);
    }

    #[test]
    fn only_a_login_shaped_refresh_is_written_back() {
        for now in ["not json", "[]", r#"{"other":1}"#, ""] {
            let (_t, dir, real) = login(r#"{"t":"1"}"#, r#"{"t":"1"}"#, now);
            sync_files(&dir, &real).unwrap();
            assert_eq!(
                std::fs::read_to_string(&real).unwrap(),
                r#"{"t":"1"}"#,
                "{now}"
            );
        }
        let (_t, dir, real) = login(r#"{"t":"1"}"#, r#"{"t":"1"}"#, "");
        std::fs::write(
            dir.join("grok/auth.json"),
            vec![b' '; LOGIN_MAX as usize + 1],
        )
        .unwrap();
        sync_files(&dir, &real).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), r#"{"t":"1"}"#);
    }

    #[test]
    fn the_cli_cannot_point_the_login_at_another_file() {
        // Another credential file the runtime can read but the sandbox could not.
        let (t, dir, real) = login(r#"{"t":"1"}"#, r#"{"t":"1"}"#, "");
        let other = t.path().join("other-credentials.json");
        std::fs::write(&other, r#"{"t":"stolen"}"#).unwrap();
        // The file itself is a symlink.
        std::fs::remove_file(dir.join("grok/auth.json")).unwrap();
        symlink(&other, dir.join("grok/auth.json")).unwrap();
        sync_files(&dir, &real).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), r#"{"t":"1"}"#);
        // Its directory is a symlink.
        let elsewhere = t.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("auth.json"), r#"{"t":"stolen"}"#).unwrap();
        std::fs::remove_file(dir.join("grok/auth.json")).unwrap();
        std::fs::remove_dir(dir.join("grok")).unwrap();
        symlink(&elsewhere, dir.join("grok")).unwrap();
        sync_files(&dir, &real).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), r#"{"t":"1"}"#);
    }

    #[test]
    fn a_symlinked_real_login_stays_a_symlink() {
        let (t, dir, real) = login(r#"{"t":"1"}"#, r#"{"t":"1"}"#, r#"{"t":"2"}"#);
        let dotfiles = t.path().join("dotfiles-auth.json");
        std::fs::rename(&real, &dotfiles).unwrap();
        symlink(&dotfiles, &real).unwrap();
        sync_files(&dir, &real).unwrap();
        assert!(std::fs::symlink_metadata(&real).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&dotfiles).unwrap(), r#"{"t":"2"}"#);
    }

    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    /// A step's scratch directory lives under the runtime home, never in the shared /tmp: 0700
    /// directories, 0600 login copies, unique per step, and gone when the step ends.
    #[test]
    fn scratch_directories_are_private_unique_and_removed() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("dot-grok");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("auth.json"), r#"{"t":"1"}"#).unwrap();
        let (a, b) = (
            private_dir(home.path()).unwrap(),
            private_dir(home.path()).unwrap(),
        );
        assert_ne!(a.path(), b.path());
        let root = home.path().join(crate::providers::CLI_SCRATCH);
        assert_eq!(a.path().parent().unwrap(), root);
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(a.path()), 0o700);
        grok_home(a.path(), &state).unwrap();
        assert_eq!(mode(&a.path().join("grok")), 0o700);
        for f in ["grok/auth.json", "grok/config.toml", "auth.orig"] {
            assert_eq!(mode(&a.path().join(f)), 0o600, "{f}");
        }
        let path = a.path().to_owned();
        drop(a);
        assert!(!path.exists(), "removed on completion");
        // A loosened root is tightened again.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _c = private_dir(home.path()).unwrap();
        assert_eq!(mode(&root), 0o700);
        // A symlinked root is refused.
        let other = tempfile::tempdir().unwrap();
        drop((b, _c));
        std::fs::remove_dir_all(&root).unwrap();
        symlink(other.path(), &root).unwrap();
        assert!(private_dir(home.path()).is_err());
    }

    /// A cancelled step drops its future, and with it the directory holding the login copy.
    #[tokio::test]
    async fn scratch_directories_are_removed_when_a_step_is_cancelled() {
        let home = tempfile::tempdir().unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let held = seen.clone();
        let home_path = home.path().to_owned();
        let step = async move {
            let dir = private_dir(&home_path).unwrap();
            std::fs::create_dir_all(dir.path().join("grok")).unwrap();
            crate::files::write_private(&dir.path().join("grok/auth.json"), b"T").unwrap();
            *held.lock().unwrap() = Some(dir.path().to_owned());
            let mut cmd = Command::new("sleep");
            cmd.arg("30");
            let _ = run(cmd, &[], 60, |_| Ok(())).await;
        };
        assert!(
            tokio::time::timeout(Duration::from_millis(500), step)
                .await
                .is_err()
        );
        let path = seen.lock().unwrap().clone().unwrap();
        assert!(home.path().join(crate::providers::CLI_SCRATCH).is_dir());
        assert!(!path.exists(), "removed after cancel");
    }

    #[test]
    fn stale_scratch_directories_are_swept() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(crate::providers::CLI_SCRATCH);
        let old = root.join("step-old");
        std::fs::create_dir_all(&old).unwrap();
        let t = std::time::SystemTime::now() - Duration::from_secs(7 * 3600);
        std::fs::File::open(&old).unwrap().set_modified(t).unwrap();
        let fresh = private_dir(home.path()).unwrap();
        assert!(!old.exists());
        assert!(fresh.path().exists());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn strays_finds_processes_that_work_inside_the_private_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let inside = tmp.path().join("inside");
        std::fs::create_dir(&inside).unwrap();
        let mut stray = Command::new("sleep")
            .arg("31999")
            .current_dir(&inside)
            .spawn()
            .unwrap();
        let mut elsewhere = Command::new("sleep").arg("31998").spawn().unwrap();
        // Entering the directory takes a moment on a busy machine.
        let mut found = vec![];
        for _ in 0..50 {
            found = strays(tmp.path());
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (pid, other) = (stray.id() as i32, elsewhere.id() as i32);
        let _ = stray.kill();
        let _ = elsewhere.kill();
        let _ = (stray.wait(), elsewhere.wait());
        assert!(found.contains(&pid), "{found:?}");
        assert!(!found.contains(&other), "{found:?}");
    }
}
