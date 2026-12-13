//! File checkpoints stored as raw blobs in the agent's shadow Git repository.
//! Workspace locks cover native writes and restores. The repository has its own lock
//! because an agent can change workspaces and several processes can open the same runtime.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct FileVersion {
    oid: String,
    mode: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileChange {
    pub(crate) path: String,
    pub(crate) before: Option<FileVersion>,
    pub(crate) after: FileVersion,
}

impl FileChange {
    pub(crate) fn checkpoint(&self) -> &str {
        self.before.as_ref().map_or(&self.after.oid, |v| &v.oid)
    }

    pub(crate) fn after_id(&self) -> &str {
        &self.after.oid
    }
}

pub(crate) struct FileLock(pub(crate) File);

impl Drop for FileLock {
    fn drop(&mut self) {
        // A forked child can briefly retain the descriptor until it execs.
        let _ = self.0.unlock();
    }
}

pub(crate) fn lock_file(path: &Path) -> Result<FileLock> {
    fs::create_dir_all(path.parent().context("lock file has no parent directory")?)?;
    Ok(FileLock(
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?,
    ))
}

pub(crate) struct Checkpoints {
    git_dir: PathBuf,
    workspace_lock: PathBuf,
    pub(crate) work_tree: PathBuf,
}

impl Checkpoints {
    pub(crate) fn new(home: &Path, agent: &str, workspace: &Path) -> Result<Self> {
        let work_tree = workspace.canonicalize().context("resolve workspace")?;
        let key = hex::encode(Sha256::digest(work_tree.as_os_str().as_encoded_bytes()));
        Ok(Self {
            git_dir: home.join("snapshots").join(format!("{agent}.git")),
            workspace_lock: home.join("session-locks").join(format!("workspace-{key}")),
            work_tree,
        })
    }

    pub(crate) fn lock_workspace(&self, wait: bool) -> Result<FileLock> {
        let lock = lock_file(&self.workspace_lock)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match lock.0.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) if wait && std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => {
                    bail!("this workspace is busy; retry after the running write finishes")
                }
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
    }

    pub(crate) fn lock_command(&self) -> Result<FileLock> {
        let lock = lock_file(&self.workspace_lock)?;
        lock.0.lock_shared()?;
        Ok(lock)
    }

    pub(crate) fn lock_repo(&self) -> Result<FileLock> {
        let repo = lock_file(&self.git_dir.with_extension("lock"))?;
        repo.0.lock()?;
        if !self.git_dir.join("HEAD").exists() {
            let output = crate::memory::git_command()?
                .args(["init", "-q", "--bare", "--template="])
                .arg(&self.git_dir)
                .output()
                .context("run git (needed for checkpoints)")?;
            anyhow::ensure!(
                output.status.success(),
                "git init: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(repo)
    }

    fn git_command(&self) -> Result<Command> {
        let mut cmd = crate::memory::git_command()?;
        cmd.arg("--git-dir")
            .arg(&self.git_dir)
            .arg("-c")
            .arg(format!(
                "core.hooksPath={}",
                self.git_dir.join("bridge-no-hooks").display()
            ))
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .stdin(Stdio::null());
        Ok(cmd)
    }

    fn git(&self, args: &[&str], path: Option<&Path>) -> Result<Vec<u8>> {
        let out = self
            .git_command()?
            .args(args)
            .args(path)
            .output()
            .context("run git (needed for checkpoints)")?;
        anyhow::ensure!(
            out.status.success(),
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(out.stdout)
    }

    pub(crate) fn version(&self, path: &Path, save: bool) -> Result<Option<FileVersion>> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("inspect {}", path.display())),
        };
        anyhow::ensure!(
            meta.is_file(),
            "Undo needs a regular file at {}",
            path.display()
        );
        let mut args = vec!["hash-object", "--no-filters"];
        if save {
            args.push("-w");
        }
        args.push("--");
        let oid = String::from_utf8(self.git(&args, Some(path))?)?
            .trim()
            .to_owned();
        if save {
            // Pin both sides so Git maintenance cannot prune the blobs.
            self.git(
                &["update-ref", &format!("refs/bridge-undo/{oid}"), &oid],
                None,
            )?;
        }
        Ok(Some(FileVersion {
            oid,
            mode: file_mode(&meta.permissions()),
        }))
    }

    pub(crate) fn restore<T>(
        &self,
        changes: &[FileChange],
        finish: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _workspace = self.lock_workspace(false)?;
        let _repo = self.lock_repo()?;
        let mut prepared = Vec::with_capacity(changes.len());
        for change in changes {
            let rel = Path::new(&change.path);
            anyhow::ensure!(
                !rel.as_os_str().is_empty()
                    && rel.components().all(|c| matches!(c, Component::Normal(_))),
                "invalid Undo path {}",
                change.path
            );
            let full = self.work_tree.join(rel);
            let parent = full.parent().context("Undo file has no parent")?;
            anyhow::ensure!(
                parent.canonicalize()? == parent,
                "Undo path moved: {}",
                change.path
            );
            anyhow::ensure!(
                self.version(&full, false)?.as_ref() == Some(&change.after),
                "Undo conflict: {} changed since this step",
                change.path
            );
            let before = change
                .before
                .as_ref()
                .map(|v| self.prepare(&full, v))
                .transpose()?;
            let after = self.prepare(&full, &change.after)?;
            prepared.push((full, before, after));
        }
        let mut applied = 0;
        let outcome = (|| {
            for (path, before, _) in &prepared {
                match before {
                    Some(file) => fs::rename(&file.0, path),
                    None => fs::remove_file(path),
                }
                .with_context(|| format!("restore {}", path.display()))?;
                applied += 1;
            }
            finish()
        })();
        if let Err(e) = &outcome {
            let mut failed = Vec::new();
            for (path, _, after) in prepared[..applied].iter().rev() {
                if let Err(error) = fs::rename(&after.0, path) {
                    failed.push(format!("{}: {error}", path.display()));
                }
            }
            anyhow::ensure!(
                failed.is_empty(),
                "Undo stopped: {e:#}; rollback failed for {}",
                failed.join(", ")
            );
            return outcome;
        }
        drop(prepared);
        for change in changes.iter().filter(|c| c.before.is_none()) {
            let mut path = self.work_tree.join(&change.path);
            while path.pop() && path != self.work_tree && fs::remove_dir(&path).is_ok() {}
        }
        outcome
    }

    fn prepare(&self, path: &Path, version: &FileVersion) -> Result<TempFile> {
        let (tmp, file) = TempFile::create(path)?;
        let out = self
            .git_command()?
            .args(["cat-file", "blob", &version.oid])
            .stdout(file.try_clone()?)
            .output()
            .context("read checkpoint blob")?;
        anyhow::ensure!(
            out.status.success(),
            "git cat-file: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        file.set_permissions(permissions(file.metadata()?.permissions(), version.mode))?;
        Ok(tmp)
    }
}

pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mode = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Some(file_mode(&meta.permissions())),
        Ok(_) => bail!("not a regular file: {}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let file = TempFile::write(path, bytes, mode)?;
    fs::rename(&file.0, path)?;
    Ok(())
}

struct TempFile(PathBuf);

impl TempFile {
    fn create(path: &Path) -> Result<(Self, File)> {
        let name = path.with_file_name(format!(".bridge-write-{}", uuid::Uuid::new_v4()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&name)?;
        Ok((Self(name), file))
    }

    fn write(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<Self> {
        use std::io::Write;
        let (tmp, mut file) = Self::create(path)?;
        file.write_all(bytes)?;
        if let Some(mode) = mode {
            file.set_permissions(permissions(file.metadata()?.permissions(), mode))?;
        }
        Ok(tmp)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
fn file_mode(permissions: &Permissions) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    permissions.mode() & 0o777
}

#[cfg(unix)]
fn permissions(_: Permissions, mode: u32) -> Permissions {
    use std::os::unix::fs::PermissionsExt;
    Permissions::from_mode(mode)
}

#[cfg(not(unix))]
fn file_mode(permissions: &Permissions) -> u32 {
    u32::from(permissions.readonly())
}

#[cfg(not(unix))]
fn permissions(mut permissions: Permissions, mode: u32) -> Permissions {
    permissions.set_readonly(mode != 0);
    permissions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_exact_bytes_and_rolls_back_if_the_receipt_fails() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        fs::create_dir(&ws).unwrap();
        let cp = Checkpoints::new(dir.path(), "agent", &ws).unwrap();
        let path = ws.join("notes");
        let change = {
            let _repo = cp.lock_repo().unwrap();
            fs::write(&path, b"old\r\n").unwrap();
            let before = cp.version(&path, true).unwrap();
            fs::write(&path, b"new\n").unwrap();
            let after = cp.version(&path, true).unwrap().unwrap();
            FileChange {
                path: "notes".into(),
                before,
                after,
            }
        };
        assert!(
            cp.restore(std::slice::from_ref(&change), || -> Result<()> {
                bail!("journal unavailable")
            })
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"new\n");
        cp.restore(&[change], || Ok(())).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old\r\n");
    }
}
