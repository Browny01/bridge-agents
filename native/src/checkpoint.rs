//! Workspace checkpoints, so local changes can be undone from Bridge.
//!
//! Each agent's workspace gets a shadow git repository in `<home>/snapshots/<agent>.git`
//! (`GIT_DIR` outside the workspace), so a git repository you keep in the workspace is never
//! touched. A checkpoint is taken before the first change in each cell; restoring one first
//! checkpoints the current state, so a restore can itself be undone.
//!
//! Sub-agents of one agent run at once in the same workspace, and other conversations of that
//! agent can run beside them, so every operation on a shadow repository holds one process-wide
//! lock for that repository (git's index lock would otherwise fail one of them), and undoing a
//! cell puts back only the paths that cell changed, never a sibling's work.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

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

/// One lock per shadow repository, shared by every `Checkpoints` value in this process.
fn repo_lock(git_dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(git_dir.to_path_buf())
        .or_default()
        .clone()
}

/// Paths given to git per command (keeps argument lists short).
const PATH_CHUNK: usize = 200;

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

    fn git_names(&self, args: &[&str]) -> Result<Vec<String>> {
        let output = String::from_utf8(self.git_output(args)?)
            .context("Undo cannot represent a non-UTF-8 workspace path")?;
        Ok(output.split_terminator('\0').map(String::from).collect())
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.git_output(args)?)
            .trim()
            .to_string())
    }

    fn git_output(&self, args: &[&str]) -> Result<Vec<u8>> {
        let out = Command::new("git")
            .arg("--literal-pathspecs")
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
        Ok(out.stdout)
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
        let m = repo_lock(&self.git_dir);
        let _held = hold(&m);
        self.take_locked(label)
    }

    fn take_locked(&self, label: &str) -> Result<String> {
        self.ensure()?;
        std::fs::create_dir_all(&self.work_tree)?;
        self.git(&["add", "-A", "."])?;
        self.git(&["commit", "-q", "--allow-empty", "--no-verify", "-m", label])?;
        self.git(&["rev-parse", "HEAD"])
    }

    /// Puts the whole workspace back the way it was at `id`. Files created since are removed,
    /// ignored files are left alone. Returns the checkpoint of the state just before the
    /// restore. Prefer `restore_paths` for one cell: this also undoes everything else since.
    pub fn restore(&self, id: &str) -> Result<String> {
        valid_id(id)?;
        let m = repo_lock(&self.git_dir);
        let _held = hold(&m);
        let before = self.take_locked(&format!("before restoring {id}"))?;
        self.git(&["read-tree", "-u", "--reset", id])?;
        Ok(before)
    }

    /// Puts only `paths` (relative to the workspace) back the way they were at `id`: changed
    /// files get their old content, files that didn't exist then are removed. Everything else
    /// in the workspace, such as a sibling sub-agent's files, stays as it is. Returns the
    /// checkpoint of the state just before the restore.
    pub fn restore_paths(&self, id: &str, paths: &[String]) -> Result<String> {
        valid_id(id)?;
        for p in paths {
            let rel = Path::new(p);
            if p.is_empty()
                || rel.is_absolute()
                || rel.components().any(|c| !matches!(c, Component::Normal(_)))
            {
                bail!("not a workspace path: {p}");
            }
        }
        let m = repo_lock(&self.git_dir);
        let _held = hold(&m);
        // Refuse a path whose parent was replaced with a symlink or a file.
        for p in paths {
            for parent in Path::new(p)
                .ancestors()
                .skip(1)
                .filter(|p| !p.as_os_str().is_empty())
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                match std::fs::symlink_metadata(self.work_tree.join(parent)) {
                    Ok(meta) if meta.is_dir() => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Ok(_) => bail!("Undo needs a workspace directory at {}", parent.display()),
                    Err(e) => {
                        return Err(e).with_context(|| format!("inspect {}", parent.display()));
                    }
                }
            }
        }
        let before = self.take_locked(&format!("before restoring {id}"))?;
        let mut existed = std::collections::HashSet::new();
        for chunk in paths.chunks(PATH_CHUNK) {
            let mut args = vec!["ls-tree", "-r", "-z", "--name-only", id, "--"];
            args.extend(chunk.iter().map(String::as_str));
            existed.extend(self.git_names(&args)?);
        }
        let (old, new): (Vec<&String>, Vec<&String>) =
            paths.iter().partition(|p| existed.contains(*p));
        for chunk in old.chunks(PATH_CHUNK) {
            let mut args = vec!["checkout", id, "--"];
            args.extend(chunk.iter().map(|p| p.as_str()));
            self.git(&args)?;
        }
        for p in new {
            let full = self.work_tree.join(p);
            match std::fs::remove_file(&full) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("remove {}", full.display())),
            }
            // Folders the cell created and left empty go too.
            let mut dir = full.parent();
            while let Some(d) =
                dir.filter(|d| *d != self.work_tree && d.starts_with(&self.work_tree))
            {
                if std::fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
        }
        Ok(before)
    }

    /// Files changed between a checkpoint and now (all of them, or only among `within`).
    pub fn changed_since(&self, id: &str) -> Result<Vec<String>> {
        self.changed_within(id, None)
    }

    pub fn changed_within(&self, id: &str, within: Option<&[String]>) -> Result<Vec<String>> {
        let m = repo_lock(&self.git_dir);
        let _held = hold(&m);
        self.ensure()?;
        self.git(&["add", "-A", "."])?;
        let Some(within) = within else {
            return self.git_names(&["diff", "--cached", "--name-only", "--no-renames", "-z", id]);
        };
        let mut out = Vec::new();
        for chunk in within.chunks(PATH_CHUNK) {
            let mut args = vec![
                "diff",
                "--cached",
                "--name-only",
                "--no-renames",
                "-z",
                id,
                "--",
            ];
            args.extend(chunk.iter().map(String::as_str));
            out.extend(self.git_names(&args)?);
        }
        Ok(out)
    }
}

fn hold(m: &Mutex<()>) -> MutexGuard<'_, ()> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn valid_id(id: &str) -> Result<()> {
    if !id.chars().all(|c| c.is_ascii_hexdigit()) || id.len() < 7 {
        bail!("not a checkpoint id: {id}");
    }
    Ok(())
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

    #[test]
    fn restoring_paths_leaves_everything_else_alone() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("a.txt"), "one").unwrap();
        let cp = Checkpoints::new(&dir.path().join("home"), "agent", &ws);
        let id = cp.take("before cell").unwrap();
        std::fs::write(ws.join("a.txt"), "two").unwrap();
        std::fs::create_dir_all(ws.join("mine/deep")).unwrap();
        std::fs::write(ws.join("mine/deep/new.txt"), "x").unwrap();
        std::fs::write(ws.join("sibling.txt"), "theirs").unwrap();
        let mine = vec!["a.txt".to_string(), "mine/deep/new.txt".to_string()];
        assert_eq!(cp.changed_within(&id, Some(&mine)).unwrap().len(), 2);
        cp.restore_paths(&id, &mine).unwrap();
        assert_eq!(std::fs::read_to_string(ws.join("a.txt")).unwrap(), "one");
        assert!(
            !ws.join("mine").exists(),
            "empty folders the cell made go too"
        );
        assert_eq!(
            std::fs::read_to_string(ws.join("sibling.txt")).unwrap(),
            "theirs"
        );
        assert!(cp.restore_paths(&id, &["../escape".to_string()]).is_err());
    }

    #[test]
    fn renamed_unicode_files_restore_under_their_original_name() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        std::fs::create_dir(&ws).unwrap();
        let cp = Checkpoints::new(&dir.path().join("home"), "agent", &ws);
        std::fs::write(ws.join("café.txt"), "contents").unwrap();
        let id = cp.take("before rename").unwrap();
        std::fs::rename(ws.join("café.txt"), ws.join("été.txt")).unwrap();
        let paths = cp.changed_since(&id).unwrap();
        assert_eq!(paths, ["café.txt", "été.txt"]);
        cp.restore_paths(&id, &paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(ws.join("café.txt")).unwrap(),
            "contents"
        );
        assert!(!ws.join("été.txt").exists());
    }

    #[test]
    fn parallel_checkpoints_of_one_repo_all_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        for i in 0..300 {
            std::fs::write(ws.join(format!("{i}.txt")), "x").unwrap();
        }
        let home = dir.path().join("home");
        let handles: Vec<_> = (0..6)
            .map(|i| {
                let (home, ws) = (home.clone(), ws.clone());
                std::thread::spawn(move || {
                    let cp = Checkpoints::new(&home, "agent", &ws);
                    let id = cp.take(&format!("cell {i}"))?;
                    std::fs::write(ws.join(format!("t{i}.txt")), "y")?;
                    cp.changed_since(&id)
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().expect("every checkpoint succeeds");
        }
    }
}
