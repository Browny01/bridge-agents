//! Secrets the agent can use but never see.
//!
//! Stored in `<home>/secrets/vault.toml` (owner-only, unreadable from cells and the sandbox):
//!
//! ```toml
//! [github]
//! value = "ghp_…"
//! hosts = ["api.github.com"]   # where web.request may send it
//! shell = false                # whether sh/py may receive it as an environment variable
//! ```
//!
//! `secret("github")` in a cell returns the placeholder `{{secret:github}}`. The gate swaps in the
//! real value only inside an allowed effect, and scrubs it from everything returned to the cell.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Secret {
    pub value: String,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub shell: bool,
}

pub type Vault = BTreeMap<String, Secret>;

fn path(home: &Path) -> PathBuf {
    home.join("secrets").join("vault.toml")
}

pub fn load(home: &Path) -> Result<Vault> {
    match std::fs::read_to_string(path(home)) {
        Ok(text) => toml::from_str(&text).context("secrets/vault.toml is invalid"),
        Err(_) => Ok(Vault::new()),
    }
}

pub fn save(home: &Path, vault: &Vault) -> Result<()> {
    let p = path(home);
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(&p, toml::to_string(vault)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p.parent().unwrap(), std::fs::Permissions::from_mode(0o700))?;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn placeholder(name: &str) -> String {
    format!("{{{{secret:{name}}}}}")
}

/// Names of every secret placeholder in `text`.
pub fn referenced(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("{{secret:") {
        let after = &rest[i + 9..];
        match after.find("}}") {
            Some(j) => {
                let name = &after[..j];
                if !name.is_empty() && !out.iter().any(|n| n == name) {
                    out.push(name.to_string());
                }
                rest = &after[j + 2..];
            }
            None => break,
        }
    }
    out
}

/// Replaces placeholders with real values. Fails for unknown names.
pub fn substitute(text: &str, vault: &Vault) -> Result<String> {
    let mut out = text.to_string();
    for name in referenced(text) {
        let Some(s) = vault.get(&name) else {
            bail!("no secret named `{name}`; add it with `bridge-native secret set {name}`");
        };
        out = out.replace(&placeholder(&name), &s.value);
    }
    Ok(out)
}

/// Replaces any real secret value in `text` with its placeholder.
pub fn scrub(text: &str, vault: &Vault) -> String {
    let mut out = text.to_string();
    for (name, s) in vault {
        if s.value.len() >= 4 && out.contains(&s.value) {
            out = out.replace(&s.value, &placeholder(name));
        }
    }
    out
}

/// `bridge-native secret set|list|rm`.
pub fn cli(home: &Path, args: &[String]) -> Result<()> {
    let mut vault = load(home)?;
    match args.first().map(String::as_str) {
        Some("set") => {
            let name = args
                .get(1)
                .context("usage: bridge-native secret set NAME [--host HOST]… [--shell]")?;
            if !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                bail!("secret names use letters, digits, - and _");
            }
            let mut s = Secret::default();
            let mut it = args[2..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--host" => s
                        .hosts
                        .push(it.next().context("--host needs a value")?.clone()),
                    "--shell" => s.shell = true,
                    other => bail!("unknown option {other}"),
                }
            }
            eprintln!("Paste the value for `{name}` and press Enter:");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            s.value = line.trim_end_matches(['\r', '\n']).to_string();
            if s.value.is_empty() {
                bail!("empty value; nothing saved");
            }
            vault.insert(name.clone(), s);
            save(home, &vault)?;
            println!("Saved. Cells use it as secret(\"{name}\").");
        }
        Some("list") => {
            for (name, s) in &vault {
                println!(
                    "{name}\thosts: {}\tshell: {}",
                    if s.hosts.is_empty() {
                        "-".into()
                    } else {
                        s.hosts.join(", ")
                    },
                    s.shell
                );
            }
        }
        Some("rm") => {
            let name = args.get(1).context("usage: bridge-native secret rm NAME")?;
            if vault.remove(name).is_none() {
                bail!("no secret named `{name}`");
            }
            save(home, &vault)?;
            println!("Removed {name}.");
        }
        _ => {
            bail!("usage: bridge-native secret set NAME [--host HOST]… [--shell] | list | rm NAME")
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_round_trip() {
        let mut v = Vault::new();
        v.insert(
            "gh".into(),
            Secret {
                value: "tok_123456".into(),
                hosts: vec!["api.github.com".into()],
                shell: false,
            },
        );
        let header = format!("Bearer {}", placeholder("gh"));
        assert_eq!(referenced(&header), vec!["gh"]);
        assert_eq!(substitute(&header, &v).unwrap(), "Bearer tok_123456");
        assert_eq!(scrub("echo tok_123456!", &v), "echo {{secret:gh}}!");
        assert!(substitute("{{secret:nope}}", &v).is_err());
    }
}
