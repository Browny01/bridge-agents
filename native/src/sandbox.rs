//! The OS sandbox for shell commands and Python.
//!
//! - Linux: Landlock. The runtime re-runs itself as `bridge-native __sandbox SPEC -- PROGRAM…`,
//!   which restricts itself and then `exec`s the program, so the rules apply to everything the
//!   command starts. Reads are allowed everywhere except protected paths; writes only in the
//!   workspace, temp and caches; TCP connections can be blocked (kernel 6.7+).
//! - macOS: Seatbelt through `/usr/bin/sandbox-exec`, with the same rules.
//! - Elsewhere, or on kernels without Landlock: no OS sandbox (reported by `runtime.describe`).
//!
//! Children never inherit the runtime's environment, which holds model API keys.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spec {
    /// Directories (and files) the command may write.
    pub write: Vec<PathBuf>,
    /// Paths the command may not read or write.
    pub deny: Vec<PathBuf>,
    /// Whether outgoing network connections are allowed.
    pub network: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Support {
    /// `landlock`, `seatbelt` or `none`.
    pub kind: &'static str,
    pub files: bool,
    pub network: bool,
}

/// Environment variables passed through to commands; everything else is dropped.
pub const KEEP_ENV: [&str; 14] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TZ",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
];

#[cfg(target_os = "linux")]
fn landlock_abi() -> i64 {
    // LANDLOCK_CREATE_RULESET_VERSION: returns the highest ABI the kernel supports.
    unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<u8>(),
            0usize,
            1u32,
        )
    }
}

pub fn support() -> Support {
    #[cfg(target_os = "linux")]
    {
        let abi = landlock_abi();
        if abi >= 1 {
            return Support {
                kind: "landlock",
                files: true,
                network: abi >= 4,
            };
        }
    }
    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/sandbox-exec").exists() {
            return Support {
                kind: "seatbelt",
                files: true,
                network: true,
            };
        }
    }
    Support {
        kind: "none",
        files: false,
        network: false,
    }
}

/// The binary that applies Landlock before running a command: this one, unless overridden
/// (tests run inside a test harness binary, not `bridge-native`).
fn helper() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("BRIDGE_NATIVE_EXE") {
        return Ok(PathBuf::from(p));
    }
    std::env::current_exe().context("locate bridge-native for the sandbox")
}

/// Directories commands may always write to: temp and per-user caches.
pub fn default_writable() -> Vec<PathBuf> {
    let mut v = vec![
        std::env::temp_dir(),
        PathBuf::from("/tmp"),
        PathBuf::from("/dev"),
    ];
    if let Some(h) = dirs::home_dir() {
        for d in [
            ".cache",
            ".npm",
            ".cargo/registry",
            ".cargo/git",
            "Library/Caches",
        ] {
            v.push(h.join(d));
        }
    }
    v
}

/// Builds the command, sandboxed when the OS supports it.
pub fn command(spec: &Spec, program: &str, args: &[&str]) -> Result<Command> {
    let canon = |p: &PathBuf| p.canonicalize().unwrap_or_else(|_| p.clone());
    let spec = Spec {
        write: spec
            .write
            .iter()
            .filter(|p| p.exists())
            .map(canon)
            .collect(),
        deny: spec.deny.iter().map(canon).collect(),
        network: spec.network,
    };
    let s = support();
    let mut c = match s.kind {
        "landlock" => {
            let mut c = Command::new(helper()?);
            c.arg("__sandbox")
                .arg(serde_json::to_string(&spec)?)
                .arg("--")
                .arg(program)
                .args(args);
            c
        }
        "seatbelt" => {
            let mut c = Command::new("/usr/bin/sandbox-exec");
            c.arg("-p")
                .arg(seatbelt_profile(&spec))
                .arg(program)
                .args(args);
            c
        }
        _ => {
            let mut c = Command::new(program);
            c.args(args);
            c
        }
    };
    c.env_clear();
    for k in KEEP_ENV {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    Ok(c)
}

fn sbpl_str(p: &Path) -> String {
    format!(
        "\"{}\"",
        p.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    )
}

pub fn seatbelt_profile(spec: &Spec) -> String {
    let mut s = String::from("(version 1)\n(allow default)\n");
    if !spec.deny.is_empty() {
        s.push_str("(deny file-read* file-write*");
        for d in &spec.deny {
            s.push_str(&format!(" (subpath {})", sbpl_str(d)));
        }
        s.push_str(")\n");
    }
    s.push_str("(deny file-write* (require-all");
    for w in &spec.write {
        s.push_str(&format!(" (require-not (subpath {}))", sbpl_str(w)));
    }
    s.push_str("))\n");
    if !spec.network {
        s.push_str("(deny network*)\n");
    }
    s
}

/// Everything readable: the whole filesystem minus the denied paths. Landlock only grants, so
/// the tree is walked down to each denied path and its siblings are granted instead.
#[cfg(target_os = "linux")]
fn readable(deny: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, deny: &[PathBuf], out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let is_link = e.file_type().map(|t| t.is_symlink()).unwrap_or(false);
            let real = if is_link {
                match p.canonicalize() {
                    Ok(r) => r,
                    Err(_) => continue,
                }
            } else {
                p.clone()
            };
            if deny.iter().any(|d| real.starts_with(d)) {
                continue;
            }
            if deny.iter().any(|d| d.starts_with(&real)) {
                // A symlink to an ancestor of a denied path would grant it; the real directory
                // is reached through its own location instead.
                if !is_link && real.is_dir() {
                    walk(&p, deny, out);
                }
                continue;
            }
            out.push(p);
        }
    }
    let mut out = Vec::new();
    walk(Path::new("/"), deny, &mut out);
    out
}

/// Entry point of `bridge-native __sandbox SPEC -- PROGRAM ARGS…` (Linux).
#[cfg(target_os = "linux")]
pub fn enter(args: &[String]) -> Result<std::convert::Infallible> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
        path_beneath_rules,
    };
    use std::os::unix::process::CommandExt;
    let (Some(spec), Some("--"), Some(program)) =
        (args.first(), args.get(1).map(String::as_str), args.get(2))
    else {
        bail!("usage: bridge-native __sandbox SPEC -- PROGRAM [ARGS…]");
    };
    let spec: Spec = serde_json::from_str(spec)?;
    let abi = ABI::V5;
    let mut ruleset = Ruleset::default().handle_access(AccessFs::from_all(abi))?;
    if !spec.network {
        ruleset = ruleset.handle_access(AccessNet::ConnectTcp)?;
    }
    let status = ruleset
        .create()?
        .add_rules(path_beneath_rules(
            readable(&spec.deny),
            AccessFs::from_read(abi),
        ))?
        .add_rules(path_beneath_rules(
            spec.write
                .iter()
                .filter(|w| !spec.deny.iter().any(|d| w.starts_with(d))),
            AccessFs::from_all(abi),
        ))?
        .restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced {
        bail!("the Landlock sandbox could not be enforced on this kernel");
    }
    let err = Command::new(program).args(&args[3..]).exec();
    Err(err).with_context(|| format!("run {program}"))
}

#[cfg(not(target_os = "linux"))]
pub fn enter(_args: &[String]) -> Result<std::convert::Infallible> {
    bail!("__sandbox is only used on Linux")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seatbelt_profile_denies_and_scopes_writes() {
        let p = seatbelt_profile(&Spec {
            write: vec![PathBuf::from("/ws")],
            deny: vec![PathBuf::from("/Users/a/.ssh")],
            network: false,
        });
        assert!(p.contains("(deny file-read* file-write* (subpath \"/Users/a/.ssh\"))"));
        assert!(p.contains("(require-not (subpath \"/ws\"))"));
        assert!(p.contains("(deny network*)"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn readable_skips_denied_paths_but_keeps_siblings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("home/.ssh")).unwrap();
        std::fs::create_dir_all(root.join("home/code")).unwrap();
        let all = readable(&[root.join("home/.ssh")]);
        assert!(all.contains(&root.join("home/code")));
        assert!(!all.iter().any(|p| p.starts_with(root.join("home/.ssh"))));
        assert!(!all.contains(&root));
    }
}
