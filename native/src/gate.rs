//! The effect gate: every capability a cell uses is checked here.
//!
//! Version 1 enforces path scope (workspace plus readable roots), protects credential
//! stores and the runtime's own state, and validates URLs. Policies, effect classes,
//! staging, taint and budgets layer on top of this same choke point.

use anyhow::{Result, bail};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Gate {
    /// Where the agent works. Relative paths resolve here; writes are allowed under it.
    pub workspace: PathBuf,
    /// Extra roots the agent may read (but not write).
    pub read_roots: Vec<PathBuf>,
    /// Paths that are never readable or writable by cells.
    pub protected: Vec<PathBuf>,
}

/// Credential stores and secrets that agents must never touch directly.
fn default_protected(home: &Path, runtime_home: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".docker/config.json",
        ".netrc",
        ".git-credentials",
        ".config/gh/hosts.yml",
        ".password-store",
        ".local/share/keyrings",
        "Library/Keychains",
        ".hermes/.env",
        ".hermes/auth.json",
        ".codex/auth.json",
        ".grok",
        ".local/share/opencode",
        ".config/opencode",
        ".claude/.credentials.json",
        ".npmrc",
        ".pypirc",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        // Added in the 1.0 gate review: more CLI credential stores, other agents' tokens, and
        // browser profiles (their cookies are live sign-ins to every site).
        ".config/gcloud",
        ".config/op",
        ".vault-token",
        ".pgpass",
        ".my.cnf",
        ".s3cfg",
        ".boto",
        ".terraform.d/credentials.tfrc.json",
        ".config/rclone/rclone.conf",
        ".wrangler/config",
        ".config/.wrangler/config",
        ".fly/config.yml",
        ".openclaw/credentials",
        ".openclaw/identity",
        ".openclaw/openclaw.json",
        ".mozilla",
        ".config/google-chrome",
        ".config/chromium",
        ".config/BraveSoftware",
        ".config/microsoft-edge",
        "Library/Application Support/Google/Chrome",
        "Library/Application Support/Firefox",
        "Library/Cookies",
    ]
    .iter()
    .map(|p| real_prefix(&home.join(p)))
    .collect();
    for (var, suffix) in [
        ("CODEX_HOME", "auth.json"),
        ("CLAUDE_CONFIG_DIR", ".credentials.json"),
        ("GROK_HOME", ""),
        ("XDG_DATA_HOME", "opencode"),
        ("XDG_CONFIG_HOME", "opencode"),
    ] {
        if let Some(dir) = std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            v.push(real_prefix(&dir.join(suffix)));
        }
    }
    // The runtime's own state; agent workspaces may still live under the runtime home.
    for p in [
        "runtime.db",
        "runtime.db-wal",
        "runtime.db-shm",
        "token",
        "a2a-token",
        "admin-token",
        "runtime.toml",
        "blobs",
        "secrets",
        "env",
        "policy.toml",
        "mcp.toml",
        "browser",
        "desktop",
        "snapshots",
        "session-locks",
        "service.log",
        // CLI providers' per-step scratch directories, which hold copies of their logins.
        crate::providers::CLI_SCRATCH,
    ] {
        v.push(real_prefix(&runtime_home.join(p)));
    }
    v
}

static RUNTIME_PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

/// Records the port this runtime listens on, so tools can never reach it.
pub fn set_runtime_port(port: u16) {
    let _ = RUNTIME_PORT.set(port);
}

/// Whether a URL points at this runtime's own server (on any loopback name).
pub fn runtime_address(url: &reqwest::Url) -> bool {
    let Some(port) = RUNTIME_PORT.get() else {
        return false;
    };
    url.port_or_known_default() == Some(*port) && crate::policy::private_url(url.as_str())
}

/// The path with its existing part resolved through symlinks (the rest kept as written).
///
/// Protected paths and read roots must be compared in the same form as resolved targets. Before
/// this, a home directory reached through a symlink (`/home` → `/var/home` on Fedora Atomic,
/// `/tmp` → `/private/tmp` on macOS) resolved targets to the real path while the protected list
/// kept the symlinked one, so with the workspace set to the home folder `~/.ssh` was writable.
pub(crate) fn real_prefix(p: &Path) -> PathBuf {
    let normal = normalize(p);
    let mut existing = normal.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match (
            existing.file_name().map(|n| n.to_os_string()),
            existing.parent(),
        ) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                existing = parent.to_path_buf();
            }
            _ => break,
        }
    }
    let mut real = existing.canonicalize().unwrap_or(existing);
    for part in rest.into_iter().rev() {
        real.push(part);
    }
    real
}

/// `starts_with` that ignores letter case where the file system usually does (macOS, Windows),
/// so `~/.SSH/id_ed25519` is the same protected file as `~/.ssh/id_ed25519`.
fn under(p: &Path, root: &Path) -> bool {
    if cfg!(any(target_os = "macos", windows)) {
        let lower = |x: &Path| PathBuf::from(x.to_string_lossy().to_lowercase());
        lower(p).starts_with(lower(root))
    } else {
        p.starts_with(root)
    }
}

/// Lexically normalizes `.` and `..` without touching the filesystem.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl Gate {
    pub fn new(workspace: PathBuf, runtime_home: &Path) -> Gate {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        Gate::for_home(workspace, runtime_home, &home)
    }

    /// A gate for a given home folder (tests use a temporary one).
    pub fn for_home(workspace: PathBuf, runtime_home: &Path, home: &Path) -> Gate {
        Gate {
            read_roots: vec![],
            protected: default_protected(home, runtime_home),
            workspace,
        }
    }

    fn resolve(&self, raw: &str) -> PathBuf {
        let expanded = if let Some(rest) = raw.strip_prefix("~/") {
            dirs::home_dir().unwrap_or_default().join(rest)
        } else {
            PathBuf::from(raw)
        };
        let joined = if expanded.is_absolute() {
            expanded
        } else {
            self.workspace.join(expanded)
        };
        real_prefix(&joined)
    }

    fn check_protected(&self, p: &Path) -> Result<()> {
        for blocked in &self.protected {
            if under(p, blocked) {
                bail!(
                    "{} is protected (credentials or runtime state)",
                    p.display()
                );
            }
        }
        Ok(())
    }

    pub fn read_path(&self, raw: &str) -> Result<PathBuf> {
        let p = self.resolve(raw);
        self.check_protected(&p)?;
        let ws = self
            .workspace
            .canonicalize()
            .unwrap_or(self.workspace.clone());
        if p.starts_with(&ws)
            || self
                .read_roots
                .iter()
                .any(|r| p.starts_with(real_prefix(r)))
        {
            return Ok(p);
        }
        bail!(
            "{} is outside this agent's workspace ({})",
            p.display(),
            ws.display()
        )
    }

    pub fn write_path(&self, raw: &str) -> Result<PathBuf> {
        let p = self.resolve(raw);
        self.check_protected(&p)?;
        let ws = self
            .workspace
            .canonicalize()
            .unwrap_or(self.workspace.clone());
        if p.starts_with(&ws) {
            return Ok(p);
        }
        bail!(
            "writing {} is outside this agent's workspace ({})",
            p.display(),
            ws.display()
        )
    }

    pub fn url(&self, raw: &str) -> Result<reqwest::Url> {
        let url = reqwest::Url::parse(raw)?;
        if !matches!(url.scheme(), "http" | "https") {
            bail!("only http and https URLs are allowed");
        }
        if runtime_address(&url) {
            bail!("the runtime's own address is off limits");
        }
        if !url.username().is_empty() || url.password().is_some() {
            bail!("URLs with embedded credentials are not allowed");
        }
        Ok(url)
    }

    /// Shell commands where no OS sandbox is available: refuse ones that name protected stores.
    pub fn command(&self, cmd: &str) -> Result<()> {
        let home = dirs::home_dir().unwrap_or_default();
        let real_home = real_prefix(&home);
        for blocked in &self.protected {
            // The path relative to home, however home is spelled (protected paths are real paths).
            let rel = blocked
                .strip_prefix(&real_home)
                .or_else(|_| blocked.strip_prefix(&home))
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let mut forms = vec![blocked.to_string_lossy().to_string()];
            if !rel.is_empty() {
                forms.extend([
                    home.join(&rel).to_string_lossy().to_string(),
                    format!("~/{rel}"),
                    format!("$HOME/{rel}"),
                    format!("${{HOME}}/{rel}"),
                ]);
            }
            if forms.iter().any(|f| cmd.contains(f.as_str())) {
                bail!("command touches a protected path ({})", blocked.display());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_protection() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let g = Gate::new(ws.clone(), &dir.path().join("runtime"));
        assert!(
            g.write_path("notes/a.md")
                .unwrap()
                .starts_with(ws.canonicalize().unwrap())
        );
        assert!(g.write_path("../escape.txt").is_err());
        assert!(g.read_path("/etc/passwd").is_err());
        assert!(
            g.read_path(&dir.path().join("runtime/runtime.db").to_string_lossy())
                .is_err()
        );
        assert!(g.command("cat ~/.ssh/id_ed25519").is_err());
        assert!(
            g.read_path(&dir.path().join("runtime/env").to_string_lossy())
                .is_err()
        );
        assert!(g.command("ls -la").is_ok());
        assert!(g.url("file:///etc/passwd").is_err());
        assert!(g.url("https://user:pw@example.com").is_err());
    }

    #[test]
    fn the_runtime_port_is_off_limits() {
        set_runtime_port(59_150);
        let dir = tempfile::tempdir().unwrap();
        let g = Gate::new(dir.path().to_path_buf(), &dir.path().join("runtime"));
        assert!(g.url("http://127.0.0.1:59150/").is_err());
        assert!(g.url("http://localhost:59150/x").is_err());
        assert!(g.url("http://127.0.0.1:3000/").is_ok());
    }

    /// Review finding G1: a home folder reached through a symlink (`/home` → `/var/home`) left
    /// the protected list in the symlinked form while targets resolved to the real path.
    #[cfg(unix)]
    #[test]
    fn protected_stores_hold_when_home_is_behind_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real_home = dir.path().join("var/home/me");
        std::fs::create_dir_all(real_home.join(".ssh")).unwrap();
        std::fs::write(real_home.join(".ssh/id_ed25519"), "key").unwrap();
        std::os::unix::fs::symlink(dir.path().join("var/home"), dir.path().join("home")).unwrap();
        let home = dir.path().join("home/me");
        // The worst case: the agent's workspace is the home folder itself.
        let g = Gate::for_home(home.clone(), &home.join(".bridge-native"), &home);
        assert!(g.read_path("notes.txt").is_ok());
        for target in [
            home.join(".ssh/id_ed25519"),
            real_home.join(".ssh/id_ed25519"),
            home.join(".ssh/authorized_keys"),
        ] {
            let t = target.to_string_lossy();
            assert!(g.read_path(&t).is_err(), "read {t}");
            assert!(g.write_path(&t).is_err(), "write {t}");
        }
        assert!(g.read_path(".ssh/../.ssh/id_ed25519").is_err());
        assert!(g.write_path(".bridge-native/token").is_err());
        // Read roots given in the symlinked form still work.
        let mut g = Gate::for_home(dir.path().join("ws"), &dir.path().join("rt"), &home);
        std::fs::write(real_home.join("readme.md"), "hi").unwrap();
        g.read_roots.push(home.clone());
        assert!(
            g.read_path(&home.join("readme.md").to_string_lossy())
                .is_ok()
        );
        assert!(
            g.read_path(&home.join(".ssh/id_ed25519").to_string_lossy())
                .is_err()
        );
    }

    #[test]
    fn letter_case_counts_only_where_the_file_system_ignores_it() {
        let insensitive = cfg!(any(target_os = "macos", windows));
        assert!(under(Path::new("/u/me/.ssh/id"), Path::new("/u/me/.ssh")));
        assert_eq!(
            under(Path::new("/u/me/.SSH/id"), Path::new("/u/me/.ssh")),
            insensitive
        );
        assert!(!under(Path::new("/u/me/.sshx"), Path::new("/u/me/.ssh")));
    }

    #[test]
    fn commands_naming_stores_through_home_variables_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let g = Gate::new(dir.path().to_path_buf(), &dir.path().join("runtime"));
        for cmd in [
            "cat ~/.ssh/id_ed25519",
            "cat $HOME/.ssh/id_ed25519",
            "cat ${HOME}/.aws/credentials",
            "cp $HOME/.git-credentials /tmp/x",
        ] {
            assert!(g.command(cmd).is_err(), "{cmd}");
        }
        assert!(g.command("echo $HOME/projects").is_ok());
        for cmd in [
            "sqlite3 ~/.config/google-chrome/Default/Cookies .dump",
            "cat ~/.openclaw/openclaw.json",
            "cat ~/.config/gcloud/application_default_credentials.json",
        ] {
            assert!(g.command(cmd).is_err(), "{cmd}");
        }
    }

    #[test]
    fn symlinks_cannot_escape() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
        let g = Gate::new(ws, &dir.path().join("runtime"));
        assert!(g.write_path("link/x.txt").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn protected_stores_are_denied_even_when_the_workspace_contains_them() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let g = Gate::for_home(home.to_path_buf(), &home.join(".bridge-native"), home);
        for target in [
            ".config/gcloud/credentials.db",
            ".vault-token",
            ".pgpass",
            ".openclaw/credentials/fixture.json",
            ".config/chromium/Default/Cookies",
            ".bridge-native/policy.toml",
        ] {
            let path = home.join(target);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "fixture").unwrap();
            let alias = home.join("alias");
            std::os::unix::fs::symlink(&path, &alias).unwrap();
            for name in [target, "alias"] {
                assert!(
                    g.read_path(name)
                        .unwrap_err()
                        .to_string()
                        .contains("protected")
                );
                assert!(
                    g.write_path(name)
                        .unwrap_err()
                        .to_string()
                        .contains("protected")
                );
            }
            std::fs::remove_file(alias).unwrap();
        }
        assert!(g.write_path(".config/chromium-notes.txt").is_ok());
    }
}
