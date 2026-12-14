//! The OS sandbox enforces denied paths even inside a writable root (Linux Landlock).
//!
//! Landlock only grants, so a write root that contains a denied path is granted around it.
//! These run the real helper (`bridge __sandbox SPEC -- PROGRAM`), so the kernel enforces them.
#![cfg(target_os = "linux")]

use bridge_native::sandbox::{Spec, support};
use std::path::PathBuf;
use std::process::Output;

/// A scratch directory outside `/tmp`, so no default root covers it.
fn scratch() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

fn sh(spec: &Spec, script: &str) -> Output {
    let spec = serde_json::to_string(spec).unwrap();
    std::process::Command::new(env!("CARGO_BIN_EXE_bridge"))
        .args(["__sandbox", &spec, "--", "/bin/sh", "-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap()
}

fn ok(o: &Output) -> bool {
    o.status.success()
}

fn available() -> bool {
    if !support().files {
        eprintln!("no Landlock here; skipping");
        return false;
    }
    true
}

#[test]
fn denied_paths_inside_a_write_root_stay_denied() {
    if !available() {
        return;
    }
    let (_d, ws) = scratch();
    std::fs::write(ws.join("secret"), "SECRET").unwrap();
    std::fs::create_dir_all(ws.join("vault/inner")).unwrap();
    std::fs::write(ws.join("vault/inner/key"), "KEY").unwrap();
    std::fs::write(ws.join(".dotsecret"), "DOT").unwrap();
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("notes.txt"), "notes").unwrap();
    let spec = Spec {
        write: vec![ws.clone()],
        deny: vec![
            ws.join("secret"),
            ws.join("vault"),
            ws.join(".dotsecret"),
            // Does not exist yet: it must not be creatable.
            ws.join("policy.toml"),
        ],
        network: false,
        ..Spec::default()
    };
    let w = ws.display();
    for (script, what) in [
        (
            format!("touch {w}/new"),
            "create directly in a split parent",
        ),
        (format!("truncate -s 0 {w}/secret"), "truncate by path"),
        (format!("cat {w}/secret"), "read a denied file"),
        (format!("echo x >> {w}/secret"), "append to a denied file"),
        (format!(": > {w}/secret"), "truncate a denied file"),
        (
            format!("rm -f {w}/secret && test ! -e {w}/secret"),
            "delete a denied file",
        ),
        (format!("mv {w}/secret {w}/src/x"), "rename a denied file"),
        (
            format!("ln {w}/secret {w}/src/hard"),
            "hard-link a denied file",
        ),
        (format!("cat {w}/.dotsecret"), "read a denied dotfile"),
        (
            format!("cat {w}/vault/inner/key"),
            "read inside a denied dir",
        ),
        (format!("ls {w}/vault"), "list a denied dir"),
        (
            format!("echo x > {w}/vault/new"),
            "create inside a denied dir",
        ),
        (format!("echo x > {w}/policy.toml"), "create a denied path"),
        (
            format!("rm -rf {w}/vault; test ! -e {w}/vault"),
            "delete a denied dir",
        ),
    ] {
        let o = sh(&spec, &script);
        assert!(!ok(&o), "could {what}: {script}");
    }
    assert_eq!(
        std::fs::read_to_string(ws.join("secret")).unwrap(),
        "SECRET"
    );
    assert_eq!(
        std::fs::read_to_string(ws.join(".dotsecret")).unwrap(),
        "DOT"
    );
    assert_eq!(
        std::fs::read_to_string(ws.join("vault/inner/key")).unwrap(),
        "KEY"
    );
    assert!(!ws.join("policy.toml").exists());
    assert!(!ws.join("vault/new").exists());

    // The rest of the workspace still works.
    for script in [
        format!("cat {w}/notes.txt"),
        format!("echo more >> {w}/notes.txt"),
        format!("echo hi > {w}/src/new.rs && cat {w}/src/new.rs"),
        format!("mkdir -p {w}/src/a/b && echo x > {w}/src/a/b/c && rm -r {w}/src/a"),
        format!("ls {w}/src"),
    ] {
        let o = sh(&spec, &script);
        assert!(ok(&o), "{script}: {}", String::from_utf8_lossy(&o.stderr));
    }
    assert_eq!(
        std::fs::read_to_string(ws.join("notes.txt")).unwrap(),
        "notesmore\n"
    );
}

#[test]
fn symlinks_never_lead_into_denied_paths() {
    if !available() {
        return;
    }
    let (_d, ws) = scratch();
    std::fs::create_dir_all(ws.join("home/secrets")).unwrap();
    std::fs::write(ws.join("home/secrets/k"), "K").unwrap();
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::os::unix::fs::symlink(ws.join("home/secrets"), ws.join("src/link")).unwrap();
    std::os::unix::fs::symlink(ws.join("home/secrets/k"), ws.join("filelink")).unwrap();
    let spec = Spec {
        write: vec![ws.clone()],
        deny: vec![ws.join("home/secrets")],
        network: false,
        ..Spec::default()
    };
    let w = ws.display();
    for script in [
        format!("cat {w}/src/link/k"),
        format!("cat {w}/filelink"),
        format!("echo x > {w}/src/link/new"),
    ] {
        assert!(!ok(&sh(&spec, &script)), "{script}");
    }
    assert!(ok(&sh(&spec, &format!("echo x > {w}/src/ok"))));
}

/// A private directory under a denied path can be opened up for one command (a CLI's own
/// scratch directory) without exposing its siblings.
#[test]
fn an_own_directory_under_a_denied_root_is_granted_alone() {
    if !available() {
        return;
    }
    let (_d, root) = scratch();
    let cli = root.join("cli");
    std::fs::create_dir_all(cli.join("mine")).unwrap();
    std::fs::create_dir_all(cli.join("theirs")).unwrap();
    std::fs::write(cli.join("theirs/auth.json"), "TOKEN").unwrap();
    let spec = Spec {
        write: vec![],
        deny: vec![root.clone(), cli.clone()],
        own: vec![cli.join("mine")],
        network: false,
    };
    let c = cli.display();
    assert!(ok(&sh(
        &spec,
        &format!("echo x > {c}/mine/a && cat {c}/mine/a && mkdir {c}/mine/d")
    )));
    assert!(!ok(&sh(&spec, &format!("cat {c}/theirs/auth.json"))));
    assert!(!ok(&sh(&spec, &format!("ls {c}"))));
}

/// When enforcement cannot be established, the command never runs.
#[test]
fn fails_closed_when_landlock_is_unavailable() {
    let (_d, ws) = scratch();
    let marker = ws.join("ran");
    let spec = serde_json::to_string(&Spec {
        write: vec![ws.clone()],
        ..Spec::default()
    })
    .unwrap();
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_bridge"))
        .args(["__sandbox", &spec, "--", "/bin/sh", "-c"])
        .arg(format!("touch {}", marker.display()))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("BRIDGE_SANDBOX_SIMULATE_UNAVAILABLE", "1")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(126));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("could not be enforced"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(!marker.exists());
}

/// Two CLI steps run at once: neither the other step's sandbox nor an agent's shell (even one
/// whose workspace holds the runtime home) can read a step's copy of its login.
#[test]
fn a_steps_login_copy_is_private_to_that_step() {
    if !available() {
        return;
    }
    use bridge_native::gate::Gate;
    use bridge_native::providers::cli::private_dir;
    let (_d, root) = scratch();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let a = private_dir(&home).unwrap();
    let b = private_dir(&home).unwrap();
    let (a, b) = (a.path().to_owned(), b.path().to_owned());
    std::fs::create_dir_all(a.join("grok")).unwrap();
    std::fs::write(a.join("grok/auth.json"), "TOKEN").unwrap();
    // The CLI step's sandbox, as `runner::isolated` builds it.
    let mut deny = Gate::new(b.clone(), &home).protected;
    deny.push(home.clone());
    let step = Spec {
        write: vec![PathBuf::from("/dev/null")],
        deny,
        own: vec![b.clone()],
        network: false,
    };
    let (ap, bp) = (a.display(), b.display());
    assert!(!ok(&sh(&step, &format!("cat {ap}/grok/auth.json"))));
    assert!(!ok(&sh(
        &step,
        &format!("ls {}", home.join("cli").display())
    )));
    let o = sh(&step, &format!("echo x > {bp}/mine && cat {bp}/mine"));
    assert!(ok(&o), "{}", String::from_utf8_lossy(&o.stderr));
    // An agent's shell whose workspace contains the runtime home.
    let mut write = vec![root.clone()];
    write.extend(bridge_native::sandbox::default_writable());
    let agent = Spec {
        write,
        deny: Gate::new(root.clone(), &home).protected,
        own: vec![],
        network: false,
    };
    assert!(!ok(&sh(&agent, &format!("cat {ap}/grok/auth.json"))));
    assert!(!ok(&sh(&agent, &format!("echo x > {bp}/planted"))));
    assert!(!b.join("planted").exists());
}
