//! Runs Bridge Native as a background service: a systemd user unit on Linux, a launchd agent on macOS.
//!
//! API keys go in `<home>/env` (KEY=value lines, readable only by you); the runtime loads it at
//! start, so the same file works for the service, the CLI and every platform.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

const LABEL: &str = "dev.bridge.native";

/// Loads `<home>/env` into the process environment without overriding existing variables.
pub fn load_env(home: &Path) -> Result<()> {
    let path = home.join("env");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)?.permissions().mode();
        if mode & 0o077 != 0 {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim().trim_matches('"').trim_matches('\''));
            if !k.is_empty() && std::env::var_os(k).is_none() {
                // SAFETY: called once at startup, before any other threads read the environment.
                unsafe { std::env::set_var(k, v) };
            }
        }
    }
    Ok(())
}

fn exe() -> Result<PathBuf> {
    std::env::current_exe()?
        .canonicalize()
        .context("locate bridge-native")
}

fn systemd_unit(home: &Path) -> Result<String> {
    Ok(format!(
        "[Unit]\nDescription=Bridge Native agent runtime\nAfter=network-online.target\n\n[Service]\nExecStart=\"{}\" --home \"{}\" serve\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n",
        exe()?.display(),
        home.display()
    ))
}

fn launchd_plist(home: &Path) -> Result<String> {
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>--home</string><string>{}</string><string>serve</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>{}/service.log</string>
</dict></plist>
"#,
        exe()?.display(),
        home.display(),
        home.display()
    ))
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("run {cmd:?}"))?;
    if !status.success() {
        bail!("{cmd:?} failed ({status})");
    }
    Ok(())
}

pub fn install(home: &Path) -> Result<()> {
    let user_home = dirs::home_dir().context("no home directory")?;
    if cfg!(target_os = "macos") {
        let path = user_home
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist"));
        std::fs::create_dir_all(path.parent().unwrap())?;
        let _ = Command::new("launchctl").arg("unload").arg(&path).status();
        std::fs::write(&path, launchd_plist(home)?)?;
        run(Command::new("launchctl").arg("load").arg("-w").arg(&path))?;
        println!("Installed {} (starts at login).", path.display());
    } else if cfg!(target_os = "linux") {
        let path = user_home.join(".config/systemd/user/bridge-native.service");
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, systemd_unit(home)?)?;
        run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
        run(Command::new("systemctl").args([
            "--user",
            "enable",
            "--now",
            "bridge-native.service",
        ]))?;
        run(Command::new("systemctl").args(["--user", "restart", "bridge-native.service"]))?;
        println!("Installed {} (starts at login).", path.display());
        println!("To keep it running while logged out: loginctl enable-linger $USER");
    } else {
        bail!(
            "background service install is supported on Linux and macOS; on Windows run `bridge-native serve` from Task Scheduler"
        );
    }
    println!(
        "Put API keys in {} as KEY=value lines.",
        home.join("env").display()
    );
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let user_home = dirs::home_dir().context("no home directory")?;
    if cfg!(target_os = "macos") {
        let path = user_home
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist"));
        let _ = Command::new("launchctl").arg("unload").arg(&path).status();
        let _ = std::fs::remove_file(&path);
    } else if cfg!(target_os = "linux") {
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", "bridge-native.service"])
            .status();
        let _ = std::fs::remove_file(user_home.join(".config/systemd/user/bridge-native.service"));
        let _ = Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status();
    }
    println!("Removed the Bridge Native service. Your agents and history are kept.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_file_sets_missing_variables_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("env"),
            "# keys\nexport BN_TEST_A=\"one\"\nBN_TEST_B=two\nPATH=nope\n",
        )
        .unwrap();
        load_env(dir.path()).unwrap();
        assert_eq!(std::env::var("BN_TEST_A").unwrap(), "one");
        assert_eq!(std::env::var("BN_TEST_B").unwrap(), "two");
        assert_ne!(std::env::var("PATH").unwrap(), "nope");
    }

    #[test]
    fn unit_files_point_at_this_binary_and_home() {
        let unit = systemd_unit(Path::new("/srv/bn")).unwrap();
        assert!(unit.contains("--home \"/srv/bn\" serve"));
        assert!(
            launchd_plist(Path::new("/srv/bn"))
                .unwrap()
                .contains("<string>serve</string>")
        );
    }
}
