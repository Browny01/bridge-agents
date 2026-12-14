//! The OS sandbox for shell commands and Python.
//!
//! - Linux: Landlock. The runtime re-runs itself as `bridge __sandbox SPEC -- PROGRAM…`,
//!   which restricts itself and then `exec`s the program, so the rules apply to everything the
//!   command starts. Reads are allowed everywhere except protected paths; writes only in the
//!   workspace, temp and caches; TCP connections can be blocked (kernel 6.7+).
//! - macOS: Seatbelt through `/usr/bin/sandbox-exec`, with the same rules.
//! - Linux refuses sandboxed commands without Landlock ABI 3 or later (file truncation).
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
    /// Paths the command may not read or write, even inside a `write` root.
    pub deny: Vec<PathBuf>,
    /// Private directories the command owns: granted in full even under a denied path (a CLI
    /// step's scratch directory inside the denied CLI scratch root), without their siblings.
    #[serde(default)]
    pub own: Vec<PathBuf>,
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
        if abi >= 3 {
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
        own: spec.own.iter().filter(|p| p.exists()).map(canon).collect(),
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
        #[cfg(target_os = "linux")]
        _ => bail!(UNENFORCED),
        #[cfg(not(target_os = "linux"))]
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
    for w in spec.write.iter().chain(&spec.own) {
        s.push_str(&format!(" (require-not (subpath {}))", sbpl_str(w)));
    }
    s.push_str("))\n");
    // The last matching rule wins: a step's own directory opens up under a denied root, and
    // denied paths inside it are denied again.
    for o in &spec.own {
        // Metadata only (stat, readlink; no listing, no contents) of the denied directories
        // above it: resolving the working directory walks them (`pwd -P` readlinks every
        // component, Node's realpath lstats them), and without this the CLI cannot start.
        let above: Vec<_> = o
            .ancestors()
            .skip(1)
            .filter(|a| spec.deny.iter().any(|d| a.starts_with(d)))
            .collect();
        if !above.is_empty() {
            s.push_str("(allow file-read-metadata");
            for a in above.into_iter().rev() {
                s.push_str(&format!(" (literal {})", sbpl_str(a)));
            }
            s.push_str(")\n");
        }
        s.push_str(&format!(
            "(allow file-read* file-write* (subpath {}))\n",
            sbpl_str(o)
        ));
        let inside: Vec<_> = spec
            .deny
            .iter()
            .filter(|d| d.starts_with(o) && *d != o)
            .collect();
        if !inside.is_empty() {
            s.push_str("(deny file-read* file-write*");
            for d in inside {
                s.push_str(&format!(" (subpath {})", sbpl_str(d)));
            }
            s.push_str(")\n");
        }
    }
    if !spec.network {
        s.push_str("(deny network*)\n");
    }
    s
}

/// The paths to grant so that everything beneath `root` is covered except the denied paths.
///
/// Landlock only grants, and a rule on a directory covers everything beneath it, so a root that
/// contains a denied path is never granted itself: its entries are, recursing into the ones on
/// the way to a denied path. This holds for the read root `/` and for every write root (a
/// workspace that contains the runtime home, `/tmp` holding a protected path). Consequences:
/// - The directories on the way (the root included) get no rights of their own, because any
///   right on them would reach the denied path too (create a missing `policy.toml`, remove and
///   recreate `runtime.toml`, list `secrets/`). They cannot be listed, and entries cannot be
///   created, removed or renamed directly in them. Existing files and subdirectories beside
///   the denied path keep full access.
/// - Entries that appear in those directories after the command starts are not reachable.
/// - Symlinks are never granted (a rule on a symlink covers its target); a target is reached
///   through its own location, when that is granted.
#[cfg(target_os = "linux")]
fn grants(root: &Path, deny: &[PathBuf], out: &mut Vec<PathBuf>) {
    if deny.iter().any(|d| root.starts_with(d)) {
        return;
    }
    if !deny.iter().any(|d| d.starts_with(root)) {
        out.push(root.to_owned());
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        if e.file_type().is_ok_and(|t| !t.is_symlink()) {
            grants(&e.path(), deny, out);
        }
    }
}

/// Everything readable: the whole filesystem minus the denied paths.
#[cfg(target_os = "linux")]
fn readable(deny: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    grants(Path::new("/"), deny, &mut out);
    out
}

/// Opens `path` for a Landlock rule without following symlinks, and checks that the opened
/// file is still at `path`. Between walking the tree and opening it, a writable directory on
/// the way can be swapped for a symlink into a denied path; such an entry is skipped. Returns
/// the descriptor and whether it is a directory, or `None` for an entry that is gone or moved.
#[cfg(target_os = "linux")]
fn open_exact(path: &Path) -> Result<Option<(std::os::fd::OwnedFd, bool)>> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let fd = unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Ok(None);
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Ok(None);
    }
    let kind = st.st_mode & libc::S_IFMT;
    if kind == libc::S_IFLNK {
        return Ok(None);
    }
    let real = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .context("the sandbox could not verify its paths (is /proc mounted?)")?;
    if real != path {
        return Ok(None);
    }
    Ok(Some((fd, kind == libc::S_IFDIR)))
}

#[cfg(target_os = "linux")]
const UNENFORCED: &str = "the Landlock sandbox could not be enforced (requires ABI 3 or newer to protect against truncation)";

/// Entry point of `bridge __sandbox SPEC -- PROGRAM ARGS…` (Linux). Any failure to establish
/// the rules refuses to run the program (the caller sees exit code 126 and the reason).
#[cfg(target_os = "linux")]
pub fn enter(args: &[String]) -> Result<std::convert::Infallible> {
    use landlock::{
        ABI, Access, AccessFs, AccessNet, PathBeneath, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetStatus,
    };
    use std::os::unix::process::CommandExt;
    let (Some(spec), Some("--"), Some(program)) =
        (args.first(), args.get(1).map(String::as_str), args.get(2))
    else {
        bail!("usage: bridge __sandbox SPEC -- PROGRAM [ARGS…]");
    };
    let spec: Spec = serde_json::from_str(spec)?;
    // Tests simulate a kernel without Landlock. It can only make the helper refuse.
    if std::env::var_os("BRIDGE_SANDBOX_SIMULATE_UNAVAILABLE").is_some() {
        bail!(UNENFORCED);
    }
    let deny: Vec<PathBuf> = spec
        .deny
        .iter()
        .map(|d| crate::gate::real_prefix(d))
        .collect();
    let mut write = Vec::new();
    for w in &spec.write {
        grants(w, &deny, &mut write);
    }
    for own in &spec.own {
        // Denied ancestors (the CLI scratch root, the runtime home) give way for this one
        // directory; denied paths inside it still apply.
        let inside: Vec<PathBuf> = deny
            .iter()
            .filter(|d| !own.starts_with(d))
            .cloned()
            .collect();
        grants(own, &inside, &mut write);
    }
    // Request only rights this kernel supports so a partial filesystem ruleset is an error.
    let abi = match landlock_abi() {
        3 => ABI::V3,
        4 => ABI::V4,
        5.. => ABI::V5,
        _ => bail!(UNENFORCED),
    };
    let mut ruleset = Ruleset::default().handle_access(AccessFs::from_all(abi))?;
    if !spec.network && abi >= ABI::V4 {
        ruleset = ruleset.handle_access(AccessNet::ConnectTcp)?;
    }
    let mut ruleset = ruleset.create()?;
    for (paths, access) in [
        (readable(&deny), AccessFs::from_read(abi)),
        (write, AccessFs::from_all(abi)),
    ] {
        for p in paths {
            if let Some((fd, dir)) = open_exact(&p)? {
                let access = if dir {
                    access
                } else {
                    access & AccessFs::from_file(abi)
                };
                ruleset = ruleset.add_rule(PathBeneath::new(fd, access))?;
            }
        }
    }
    let status = ruleset.restrict_self()?;
    if status.ruleset != RulesetStatus::FullyEnforced {
        bail!(UNENFORCED);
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
            own: vec![],
        });
        assert!(p.contains("(deny file-read* file-write* (subpath \"/Users/a/.ssh\"))"));
        assert!(p.contains("(require-not (subpath \"/ws\"))"));
        assert!(p.contains("(deny network*)"));
        assert!(
            !p.contains("(allow file-read*"),
            "unchanged without own dirs"
        );
        let p = seatbelt_profile(&Spec {
            write: vec![],
            deny: vec![PathBuf::from("/rt"), PathBuf::from("/rt/cli")],
            own: vec![PathBuf::from("/rt/cli/step")],
            network: true,
        });
        // The step can stat (not list or read) the denied directories above its own, which
        // macOS `pwd -P` and realpath need; nothing above the denied root is mentioned.
        assert!(p.ends_with(
            "(require-not (subpath \"/rt/cli/step\"))))\n\
             (allow file-read-metadata (literal \"/rt\") (literal \"/rt/cli\"))\n\
             (allow file-read* file-write* (subpath \"/rt/cli/step\"))\n"
        ));
        assert!(!p.contains("(literal \"/\")"));
        assert!(!p.contains("file-read-data"));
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
