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
        ".claude/.credentials.json",
        ".npmrc",
        ".pypirc",
        ".cargo/credentials",
        ".cargo/credentials.toml",
    ]
    .iter()
    .map(|p| home.join(p))
    .collect();
    // The runtime's own state; agent workspaces may still live under the runtime home.
    for p in [
        "runtime.db",
        "runtime.db-wal",
        "runtime.db-shm",
        "token",
        "a2a-token",
        "runtime.toml",
        "blobs",
        "secrets",
        "env",
        "policy.toml",
        "mcp.toml",
        "browser",
        "desktop",
        "snapshots",
        "service.log",
    ] {
        let path = runtime_home.join(p);
        v.push(path.canonicalize().unwrap_or(path));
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
        Gate {
            read_roots: vec![],
            protected: default_protected(&home, runtime_home),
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
        let normal = normalize(&joined);
        // Follow symlinks for the existing part so a link cannot escape the scope.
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

    fn check_protected(&self, p: &Path) -> Result<()> {
        for blocked in &self.protected {
            if p.starts_with(blocked) {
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
        if p.starts_with(&ws) || self.read_roots.iter().any(|r| p.starts_with(r)) {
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
        for blocked in &self.protected {
            let full = blocked.to_string_lossy().to_string();
            let tilde = blocked
                .strip_prefix(&home)
                .map(|p| format!("~/{}", p.display()))
                .unwrap_or_default();
            if cmd.contains(&full) || (!tilde.is_empty() && cmd.contains(&tilde)) {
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
}
