//! Workspace checkpoints, so local changes can be undone from Bridge.
//!
//! Each agent's workspace gets a shadow git repository in `<home>/snapshots/<agent>.git`
//! (`GIT_DIR` outside the workspace), so a git repository you keep in the workspace is never
//! touched. A checkpoint is taken before the first change in each cell; restoring one first
//! checkpoints the current state, so a restore can itself be undone.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Checkpoints {
    git_dir: PathBuf,
    work_tree: PathBuf,
}

impl Checkpoints {
    pub fn new(home: &Path, agent: &str, workspace: &Path) -> Checkpoints {
        Checkpoints {
            git_dir: home.join("snapshots").join(format!("{agent}.git")),
            work_tree: workspace.to_path_buf(),
        }
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let out = Command::new("git")
            .arg("--git-dir")
            .arg(&self.git_dir)
            .arg("--work-tree")
            .arg(&self.work_tree)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_AUTHOR_NAME", "Bridge Native")
            .env("GIT_AUTHOR_EMAIL", "checkpoints@bridge-native.invalid")
            .env("GIT_COMMITTER_NAME", "Bridge Native")
            .env("GIT_COMMITTER_EMAIL", "checkpoints@bridge-native.invalid")
            .stdin(Stdio::null())
            .output()
            .context("run git (needed for checkpoints)")?;
        if !out.status.success() {
            bail!(
                "git {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn ensure(&self) -> Result<()> {
        if self.git_dir.join("HEAD").exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.git_dir)?;
        let out = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&self.git_dir)
            .output()
            .context("run git (needed for checkpoints)")?;
        if !out.status.success() {
            bail!("git init: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        self.git(&["config", "core.bare", "false"])?;
        self.git(&["config", "gc.auto", "0"])?;
        Ok(())
    }

    /// Records the workspace as it is now and returns the checkpoint id.
    pub fn take(&self, label: &str) -> Result<String> {
        self.ensure()?;
        std::fs::create_dir_all(&self.work_tree)?;
        self.git(&["add", "-A", "."])?;
        self.git(&["commit", "-q", "--allow-empty", "--no-verify", "-m", label])?;
        self.git(&["rev-parse", "HEAD"])
    }

    /// Puts the workspace back the way it was at `id`. Files created since are removed, ignored
    /// files are left alone. Returns the checkpoint of the state just before the restore.
    pub fn restore(&self, id: &str) -> Result<String> {
        if !id.chars().all(|c| c.is_ascii_hexdigit()) || id.len() < 7 {
            bail!("not a checkpoint id: {id}");
        }
        let before = self.take(&format!("before restoring {id}"))?;
        self.git(&["read-tree", "-u", "--reset", id])?;
        Ok(before)
    }

    /// Files changed between a checkpoint and now.
    pub fn changed_since(&self, id: &str) -> Result<Vec<String>> {
        self.ensure()?;
        self.git(&["add", "-A", "."])?;
        Ok(self
            .git(&["diff", "--cached", "--name-only", id])?
            .lines()
            .map(String::from)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_brings_back_edits_and_removes_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("a.txt"), "one").unwrap();
        let cp = Checkpoints::new(&dir.path().join("home"), "agent", &ws);
        let id = cp.take("before cell").unwrap();
        std::fs::write(ws.join("a.txt"), "two").unwrap();
        std::fs::write(ws.join("new.txt"), "x").unwrap();
        assert_eq!(cp.changed_since(&id).unwrap().len(), 2);
        let undo = cp.restore(&id).unwrap();
        assert_eq!(std::fs::read_to_string(ws.join("a.txt")).unwrap(), "one");
        assert!(!ws.join("new.txt").exists());
        // The restore itself can be undone.
        cp.restore(&undo).unwrap();
        assert_eq!(std::fs::read_to_string(ws.join("a.txt")).unwrap(), "two");
        assert!(ws.join("new.txt").exists());
    }
}
