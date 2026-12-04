//! Skills in the common `SKILL.md` format, loaded on demand.
//!
//! Skills live in the memory repository (`<home>/memory/skills/<name>/`), so they have history
//! and can be undone like memory. Only their names and one-line descriptions are indexed. The
//! prompt never lists them all: the runtime suggests the few that match a message as turn notes,
//! and a cell reads a skill's instructions with `skills.read(name)` when it needs them.

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Operating systems it supports; empty means any.
    pub platforms: Vec<String>,
    /// Keywords from the front matter (`tags`, or `metadata.<tool>.tags`).
    pub tags: Vec<String>,
    pub enabled: bool,
    pub dir: PathBuf,
}

pub struct Skills {
    root: PathBuf,
    index: Mutex<Connection>,
}

/// Name, description and platforms from a `SKILL.md` front-matter block.
pub fn front_matter(text: &str) -> (Option<String>, String, Vec<String>, String) {
    let Some(rest) = text.strip_prefix("---") else {
        return (None, String::new(), vec![], text.to_string());
    };
    let Some(end) = rest.find("\n---") else {
        return (None, String::new(), vec![], text.to_string());
    };
    let body = rest[end + 4..]
        .trim_start_matches(['-', '\r', '\n'])
        .to_string();
    let meta: serde_yaml_ng::Value = serde_yaml_ng::from_str(&rest[..end]).unwrap_or_default();
    let s = |k: &str| {
        meta.get(k)
            .and_then(|v| v.as_str())
            .map(|v| v.trim().to_string())
    };
    let platforms = match meta.get("platforms") {
        Some(serde_yaml_ng::Value::Sequence(v)) => v
            .iter()
            .filter_map(|p| p.as_str().map(|p| p.to_lowercase()))
            .collect(),
        Some(serde_yaml_ng::Value::String(p)) => vec![p.to_lowercase()],
        _ => vec![],
    };
    (
        s("name"),
        s("description").unwrap_or_default(),
        platforms,
        body,
    )
}

/// Keywords from `tags:` or any `metadata.<tool>.tags:` list.
pub fn tags(text: &str) -> Vec<String> {
    let Some(rest) = text.strip_prefix("---") else {
        return vec![];
    };
    let Some(end) = rest.find("\n---") else {
        return vec![];
    };
    let meta: serde_yaml_ng::Value = serde_yaml_ng::from_str(&rest[..end]).unwrap_or_default();
    let list = |v: Option<&serde_yaml_ng::Value>| -> Vec<String> {
        v.and_then(|t| t.as_sequence())
            .map(|s| {
                s.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out = list(meta.get("tags"));
    if let Some(m) = meta.get("metadata").and_then(|m| m.as_mapping()) {
        for (_, tool) in m {
            out.extend(list(tool.get("tags")));
        }
    }
    out
}

fn this_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !name.starts_with('.')
}

impl Skills {
    pub fn open(memory_root: &Path) -> Result<Skills> {
        let root = memory_root.join("skills");
        std::fs::create_dir_all(&root)?;
        let index = Connection::open_in_memory()?;
        index.execute_batch(
            "CREATE VIRTUAL TABLE skills USING fts5(name, description, tokenize = 'porter unicode61');",
        )?;
        let s = Skills {
            root,
            index: Mutex::new(index),
        };
        s.reindex()?;
        Ok(s)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn disabled(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join(".disabled"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    pub fn set_disabled(&self, names: &[String]) -> Result<()> {
        let mut names: Vec<&String> = names.iter().filter(|n| valid_name(n)).collect();
        names.sort();
        names.dedup();
        let text: String = names.iter().map(|n| format!("{n}\n")).collect();
        std::fs::write(self.root.join(".disabled"), text)?;
        self.reindex()
    }

    /// Every installed skill, sorted by name.
    pub fn list(&self) -> Vec<Skill> {
        let disabled = self.disabled();
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return out;
        };
        for e in entries.flatten() {
            let dir = e.path();
            let Ok(text) = std::fs::read_to_string(dir.join("SKILL.md")) else {
                continue;
            };
            let folder = e.file_name().to_string_lossy().to_string();
            let (_, description, platforms, _) = front_matter(&text);
            let tags = tags(&text);
            out.push(Skill {
                tags,
                enabled: !disabled.contains(&folder),
                name: folder,
                description,
                platforms,
                dir,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Skills that can run here: enabled and made for this operating system.
    fn usable(&self) -> impl Iterator<Item = Skill> {
        self.list().into_iter().filter(|s| {
            s.enabled
                && (s.platforms.is_empty() || s.platforms.iter().any(|p| p == this_platform()))
        })
    }

    pub fn reindex(&self) -> Result<()> {
        let db = self.index.lock().unwrap();
        db.execute("DELETE FROM skills", [])?;
        for s in self.usable() {
            db.execute(
                "INSERT INTO skills (name, description) VALUES (?1, ?2)",
                params![
                    s.name.replace(['-', '_'], " "),
                    format!("{} {}", s.description, s.tags.join(" "))
                ],
            )?;
        }
        Ok(())
    }

    /// Skills worth suggesting for a message, unasked: the same topic rule as memory recall.
    /// A skill must have at least half of the message's meaningful words in its name or
    /// description, or the message at least half of the words in its name.
    pub fn recall(&self, text: &str, limit: usize) -> Result<Vec<Skill>> {
        let words = crate::memory::topic_words(text);
        if words.is_empty() {
            return Ok(vec![]);
        }
        let quoted = |w: &String| format!("\"{w}\"");
        let q = words.iter().map(quoted).collect::<Vec<_>>().join(" OR ");
        let names: Vec<String> = {
            let db = self.index.lock().unwrap();
            let ids = |m: &str| -> Result<std::collections::HashSet<i64>> {
                let mut stmt = db.prepare("SELECT rowid FROM skills WHERE skills MATCH ?1")?;
                Ok(stmt
                    .query_map(params![m], |r| r.get(0))?
                    .collect::<Result<_, _>>()?)
            };
            let mut anywhere = Vec::new();
            let mut in_name = Vec::new();
            for w in &words {
                anywhere.push(ids(&quoted(w))?);
                in_name.push(ids(&format!("name : {}", quoted(w)))?);
            }
            let mut stmt = db.prepare(
                "SELECT rowid, name FROM skills WHERE skills MATCH ?1 ORDER BY bm25(skills, 3.0, 1.0) LIMIT ?2",
            )?;
            let hits: Vec<(i64, String)> = stmt
                .query_map(params![q, (limit * 4) as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<Result<_, _>>()?;
            hits.into_iter()
                .filter(|(id, name)| {
                    let shared = anywhere.iter().filter(|s| s.contains(id)).count();
                    let named = in_name.iter().filter(|s| s.contains(id)).count();
                    let name_words = crate::memory::topic_words(name).len();
                    shared * 2 >= words.len() || (name_words > 0 && named * 2 >= name_words)
                })
                .take(limit)
                .map(|(_, n)| n)
                .collect()
        };
        let all = self.list();
        Ok(names
            .iter()
            .filter_map(|n| {
                all.iter()
                    .find(|s| s.name.replace(['-', '_'], " ") == *n)
                    .cloned()
            })
            .collect())
    }

    /// Best-matching usable skills for free text.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<Skill>> {
        let Some(q) = crate::memory::fts_query(text) else {
            return Ok(vec![]);
        };
        let names: Vec<String> = {
            let db = self.index.lock().unwrap();
            let mut stmt = db.prepare(
                "SELECT name FROM skills WHERE skills MATCH ?1 ORDER BY bm25(skills, 3.0, 1.0) LIMIT ?2",
            )?;
            stmt.query_map(params![q, limit as i64], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?
        };
        let all = self.list();
        Ok(names
            .iter()
            .filter_map(|n| {
                all.iter()
                    .find(|s| s.name.replace(['-', '_'], " ") == *n)
                    .cloned()
            })
            .collect())
    }

    pub fn get(&self, name: &str) -> Result<Skill> {
        if !valid_name(name) {
            bail!("no skill named `{name}`");
        }
        self.list()
            .into_iter()
            .find(|s| s.name == name)
            .with_context(|| format!("no skill named `{name}`; skills.search(query) finds skills"))
    }

    /// The instructions (front matter removed) and the skill's other files.
    pub fn read(&self, name: &str) -> Result<(Skill, String, Vec<String>)> {
        let skill = self.get(name)?;
        if !skill.enabled {
            bail!("the skill `{name}` is turned off in Bridge (Settings → Skills & tools)");
        }
        let (_, _, _, body) = front_matter(&std::fs::read_to_string(skill.dir.join("SKILL.md"))?);
        let mut files = Vec::new();
        for e in ignore::WalkBuilder::new(&skill.dir).build().flatten() {
            if e.file_type().is_some_and(|t| t.is_file()) {
                let rel = e.path().strip_prefix(&skill.dir).unwrap_or(e.path());
                let rel = rel.to_string_lossy().to_string();
                if rel != "SKILL.md" {
                    files.push(rel);
                }
            }
            if files.len() >= 200 {
                break;
            }
        }
        files.sort();
        Ok((skill, body, files))
    }

    /// Copies a skill folder in. Existing skills with the same name are left alone.
    pub fn install(&self, from: &Path, name: &str) -> Result<bool> {
        if !valid_name(name) {
            bail!("`{name}` is not a valid skill name");
        }
        let dest = self.root.join(name);
        if dest.exists() {
            return Ok(false);
        }
        copy_dir(from, &dest)?;
        Ok(true)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        let skill = self.get(name)?;
        std::fs::remove_dir_all(&skill.dir)?;
        self.reindex()
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let name = e.file_name();
        if name == ".git" || name == "node_modules" || name == "__pycache__" {
            continue;
        }
        let ft = e.file_type()?;
        let (src, dst) = (e.path(), to.join(&name));
        if ft.is_dir() {
            copy_dir(&src, &dst)?;
        } else if ft.is_file() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// A turn note suggesting skills for a message.
pub fn notes(hits: &[Skill]) -> String {
    let mut s =
        String::from("[Skills that may help: read one with skills.read(name) before using it]");
    for k in hits {
        let d: String = k.description.chars().take(160).collect();
        s.push_str(&format!("\n- {}: {d}", k.name));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, name: &str, desc: &str, platforms: &str) {
        let d = root.join(name);
        std::fs::create_dir_all(d.join("scripts")).unwrap();
        std::fs::write(
            d.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: \"{desc}\"\nplatforms: {platforms}\n---\n\n# {name}\n\nRun `scripts/go.sh`.\n"),
        )
        .unwrap();
        std::fs::write(d.join("scripts/go.sh"), "echo hi").unwrap();
    }

    #[test]
    fn search_suggests_matching_usable_skills() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(
            &src,
            "pdf-tools",
            "Merge, split and extract text from PDF files.",
            "[]",
        );
        write(
            &src,
            "apple-notes",
            "Manage Apple Notes via memo CLI.",
            "[macos]",
        );
        write(
            &src,
            "github-pr",
            "Review and open GitHub pull requests.",
            "[linux, macos]",
        );
        let skills = Skills::open(&dir.path().join("mem")).unwrap();
        for n in ["pdf-tools", "apple-notes", "github-pr"] {
            assert!(skills.install(&src.join(n), n).unwrap());
        }
        assert!(
            !skills.install(&src.join("pdf-tools"), "pdf-tools").unwrap(),
            "no overwrite"
        );
        skills.reindex().unwrap();
        assert_eq!(
            skills.search("split this PDF in two", 3).unwrap()[0].name,
            "pdf-tools"
        );
        assert_eq!(
            skills.search("open a pull request", 3).unwrap()[0].name,
            "github-pr"
        );
        if this_platform() != "macos" {
            assert!(
                skills.search("apple notes", 3).unwrap().is_empty(),
                "macOS only"
            );
        }
        // Suggestions unasked need the topic, not one shared word.
        let recall = |q: &str| -> Vec<String> {
            skills
                .recall(q, 2)
                .unwrap()
                .into_iter()
                .map(|k| k.name)
                .collect()
        };
        assert_eq!(recall("split this PDF in two"), vec!["pdf-tools"]);
        assert_eq!(recall("review my pull requests"), vec!["github-pr"]);
        assert!(recall("open the terminal and review the build log").is_empty());
        let (_, body, files) = skills.read("pdf-tools").unwrap();
        assert!(body.starts_with("# pdf-tools"));
        assert_eq!(files, vec!["scripts/go.sh"]);
        skills.set_disabled(&["pdf-tools".into()]).unwrap();
        assert!(skills.search("PDF", 3).unwrap().is_empty());
        assert!(skills.read("pdf-tools").is_err());
        assert!(
            !skills
                .list()
                .iter()
                .find(|s| s.name == "pdf-tools")
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn front_matter_handles_folded_descriptions() {
        let (name, desc, platforms, body) = front_matter(
            "---\nname: x\ndescription: >\n  Two\n  lines.\nplatforms: macos\n---\nBody",
        );
        assert_eq!(name.as_deref(), Some("x"));
        assert_eq!(desc, "Two lines.");
        assert_eq!(platforms, vec!["macos"]);
        assert_eq!(body, "Body");
    }
}
