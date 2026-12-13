//! Memory: what agents know about you and your world, kept as files in a git repository.
//!
//! ```text
//! <home>/memory/                 a normal git repository: every change is a commit
//!   user.md                      principles about you, shared by all agents (≤ 600 tokens)
//!   shared/<subject>.md          beliefs every agent can recall
//!   agents/<id>/persona.md       who the agent is
//!   agents/<id>/memory/<subject>.md   beliefs only this agent recalls
//! ```
//!
//! A belief file has a small front-matter block (subject, provenance, observed, source) and
//! the claim as Markdown. Saving a subject again supersedes it; the old text stays in git.
//! Search uses an in-memory SQLite FTS5 index rebuilt from the files, so the files are the
//! only source of truth and can be edited by hand.

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// Budget for `user.md`, which is part of every agent's cached prompt prefix.
pub const PROFILE_TOKENS: u64 = 600;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Belief {
    /// `shared` or an agent id.
    pub scope: String,
    pub subject: String,
    pub text: String,
    /// `you`, `agent`, or `agent, approved by you`.
    pub provenance: String,
    pub observed: String,
    pub source: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Change {
    pub commit: String,
    pub at: i64,
    pub message: String,
    pub files: Vec<String>,
}

pub struct Memory {
    root: PathBuf,
    index: Mutex<Connection>,
    git_lock: Mutex<()>,
    pub history_available: bool,
}

/// File-name form of a subject: lowercase words joined by dashes.
pub fn slug(subject: &str) -> String {
    let s: String = subject
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    s.chars().take(80).collect()
}

const STOP: &[&str] = &[
    "the", "and", "for", "you", "your", "are", "was", "with", "that", "this", "what", "can", "how",
    "have", "has", "had", "not", "but", "all", "any", "please", "could", "would", "should",
    "about", "from", "into", "just", "like", "make", "want", "need", "tell", "give", "get", "let",
    "its", "it's", "our", "out", "who", "why", "when", "where", "which", "will", "there", "them",
    "then", "than", "some", "also", "one", "two", "now", "today", "tomorrow", "yes", "okay",
];

/// Words too common in requests to show that a note is about the same thing. They still
/// count for explicit searches; automatic recall ignores them.
const VAGUE: &[&str] = &[
    "open",
    "run",
    "use",
    "used",
    "using",
    "does",
    "did",
    "done",
    "show",
    "see",
    "look",
    "find",
    "check",
    "help",
    "know",
    "thing",
    "things",
    "something",
    "new",
    "old",
    "good",
    "put",
    "try",
    "start",
    "stop",
    "keep",
    "said",
    "say",
    "says",
    "time",
    "way",
    "lot",
    "really",
    "very",
    "still",
    "back",
    "again",
    "first",
    "last",
    "next",
    "more",
    "most",
    "much",
    "many",
    "here",
    "these",
    "those",
    "she",
    "her",
    "his",
    "him",
    "they",
    "their",
    "been",
    "were",
    "being",
    "doing",
    "going",
    "come",
    "take",
    "work",
    "works",
    "working",
    "thanks",
    "thank",
    "hey",
    "hello",
    "sure",
    "fine",
    "right",
    "well",
    "maybe",
    "only",
    "same",
    "other",
    "each",
    "every",
    "reply",
    "word",
    "words",
    "just",
    "exactly",
    "call",
    "return",
    "report",
    "line",
    "https",
    "http",
    "www",
    "com",
    "org",
    "net",
    "html",
];

/// Meaningful words for recall: no filler, nothing vague.
pub(crate) fn topic_words(text: &str) -> Vec<String> {
    query_words(text)
        .into_iter()
        .filter(|w| !VAGUE.contains(&w.as_str()))
        .collect()
}

/// The meaningful words of free text, lowercased, sorted, at most 24.
fn query_words(text: &str) -> Vec<String> {
    terms(text, false)
}

fn terms(text: &str, history: bool) -> Vec<String> {
    let mut words = Vec::new();
    for token in text.split(|c: char| !c.is_alphanumeric() && !(history && c == '.')) {
        let token = token.trim_matches('.');
        if history
            && token.contains('.')
            && token
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            words.push(token.to_string());
            continue;
        }
        words.extend(
            token
                .split('.')
                .filter(|w| !w.is_empty() && (history || w.chars().count() >= 3))
                .map(str::to_lowercase)
                .filter(|w| !STOP.contains(&w.as_str())),
        );
    }
    words.sort();
    words.dedup();
    words.truncate(24);
    words
}

/// An FTS5 query matching any meaningful word of free text.
pub fn fts_query(text: &str) -> Option<String> {
    quoted_query(query_words(text))
}

/// Conversation lookup also supports short terms and dotted numbers as phrases.
pub(crate) fn history_query(text: &str) -> Option<String> {
    quoted_query(terms(text, true))
}

fn quoted_query(words: Vec<String>) -> Option<String> {
    if words.is_empty() {
        None
    } else {
        Some(
            words
                .iter()
                .map(|w| format!("\"{w}\""))
                .collect::<Vec<_>>()
                .join(" OR "),
        )
    }
}

fn parse(scope: &str, text: &str, fallback_subject: &str) -> Belief {
    let mut b = Belief {
        scope: scope.to_string(),
        subject: fallback_subject.to_string(),
        text: text.trim().to_string(),
        provenance: String::new(),
        observed: String::new(),
        source: String::new(),
    };
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---")
    {
        for line in rest[..end].lines() {
            if let Some((k, v)) = line.split_once(':') {
                let v = v.trim().to_string();
                match k.trim() {
                    "subject" => b.subject = v,
                    "provenance" => b.provenance = v,
                    "observed" => b.observed = v,
                    "source" => b.source = v,
                    _ => {}
                }
            }
        }
        b.text = rest[end + 4..].trim().to_string();
    }
    b
}

fn render(b: &Belief) -> String {
    let one = |s: &str| s.replace('\n', " ");
    format!(
        "---\nsubject: {}\nprovenance: {}\nobserved: {}\nsource: {}\n---\n\n{}\n",
        one(&b.subject),
        one(&b.provenance),
        one(&b.observed),
        one(&b.source),
        b.text.trim()
    )
}

// With no developer tools, even asking /usr/bin/git for its version opens an installer.
#[cfg(any(target_os = "macos", test))]
fn macos_git(developer_tools: bool, usable: impl Fn(&str) -> bool) -> Option<&'static str> {
    if developer_tools {
        return Some("git");
    }
    [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/opt/local/bin/git",
        "/usr/local/git/bin/git",
    ]
    .into_iter()
    .find(|path| usable(path))
}

pub(crate) fn git_command() -> Result<Command> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        static GIT: std::sync::OnceLock<Option<&str>> = std::sync::OnceLock::new();
        let path = GIT.get_or_init(|| {
            let tools = Command::new("/usr/bin/xcode-select")
                .arg("-p")
                .output()
                .is_ok_and(|out| out.status.success());
            macos_git(tools, |path| {
                std::fs::canonicalize(path).is_ok_and(|p| {
                    !p.starts_with("/usr/bin")
                        && p.metadata()
                            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                })
            })
        });
        Ok(Command::new(path.context(
            "Install Git or the Xcode Command Line Tools and restart Bridge Native",
        )?))
    }
    #[cfg(not(target_os = "macos"))]
    Ok(Command::new("git"))
}

impl Memory {
    pub fn open(home: &Path) -> Result<Memory> {
        let root = home.join("memory");
        std::fs::create_dir_all(root.join("shared"))?;
        let index = Connection::open_in_memory()?;
        index.execute_batch(
            "CREATE VIRTUAL TABLE beliefs USING fts5(scope UNINDEXED, slug UNINDEXED, subject, text, tokenize = 'porter unicode61');",
        )?;
        let mut m = Memory {
            root,
            index: Mutex::new(index),
            git_lock: Mutex::new(()),
            history_available: false,
        };
        let fresh = !m.root.join(".git").exists();
        if fresh {
            if !m.root.join("user.md").exists() {
                std::fs::write(m.root.join("user.md"), "")?;
            }
            if !m.root.join("README.md").exists() {
                std::fs::write(
                    m.root.join("README.md"),
                    "# Bridge Native memory\n\nWith Git available, changes here are committed. `user.md` is shared by all agents; `shared/` holds beliefs every agent can recall; `agents/<id>/` holds each agent's persona and private beliefs. Edit by hand or from Bridge (Settings → Memory).\n",
                )?;
            }
        }
        // A missing Git (including the macOS developer tools stub) must not block file memory.
        m.history_available = if fresh {
            m.git(&["init", "-q"]).is_ok()
        } else {
            m.git(&["rev-parse", "--git-dir"]).is_ok()
        };
        if m.history_available
            && (fresh || m.git(&["rev-parse", "--verify", "HEAD"]).is_err())
            && m.commit("Start memory").is_err()
        {
            m.history_available = false;
        }
        if !m.history_available {
            eprintln!("Memory history unavailable. Install Git and restart Bridge Native.");
        }
        m.reindex()?;
        Ok(m)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        if !self.history_available && !matches!(args.first(), Some(&"init" | &"rev-parse")) {
            bail!("Memory history unavailable. Install Git and restart Bridge Native.");
        }
        let out = git_command()?
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_AUTHOR_NAME", "Bridge Native")
            .env("GIT_AUTHOR_EMAIL", "memory@bridge-native.invalid")
            .env("GIT_COMMITTER_NAME", "Bridge Native")
            .env("GIT_COMMITTER_EMAIL", "memory@bridge-native.invalid")
            .stdin(Stdio::null())
            .output()
            .context("run git (memory is a git repository)")?;
        if !out.status.success() {
            bail!(
                "git {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }

    /// Commits everything that changed. Returns false when nothing did.
    pub fn commit(&self, message: &str) -> Result<bool> {
        let _g = self.git_lock.lock().unwrap();
        if !self.history_available {
            return Ok(false);
        }
        self.git(&["add", "-A"])?;
        if self.git(&["status", "--porcelain"])?.trim().is_empty() {
            return Ok(false);
        }
        self.git(&["commit", "-q", "--no-verify", "-m", message])?;
        Ok(true)
    }

    fn scope_dir(&self, scope: &str) -> PathBuf {
        if scope == "shared" {
            self.root.join("shared")
        } else {
            self.root.join("agents").join(slug(scope)).join("memory")
        }
    }

    pub fn reindex(&self) -> Result<()> {
        let db = self.index.lock().unwrap();
        db.execute("DELETE FROM beliefs", [])?;
        let mut dirs = vec![("shared".to_string(), self.root.join("shared"))];
        if let Ok(entries) = std::fs::read_dir(self.root.join("agents")) {
            for e in entries.flatten() {
                let id = e.file_name().to_string_lossy().to_string();
                dirs.push((id, e.path().join("memory")));
            }
        }
        for (scope, dir) in dirs {
            let Ok(files) = std::fs::read_dir(&dir) else {
                continue;
            };
            for f in files.flatten() {
                let path = f.path();
                if path.extension().is_none_or(|x| x != "md") {
                    continue;
                }
                let name = path.file_stem().unwrap().to_string_lossy().to_string();
                let b = parse(&scope, &std::fs::read_to_string(&path)?, &name);
                db.execute(
                    "INSERT INTO beliefs (scope, slug, subject, text) VALUES (?1, ?2, ?3, ?4)",
                    params![scope, name, b.subject, b.text],
                )?;
            }
        }
        Ok(())
    }

    pub fn profile(&self) -> String {
        std::fs::read_to_string(self.root.join("user.md"))
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    pub fn set_profile(&self, text: &str, why: &str) -> Result<()> {
        let t = crate::context::tokens(text);
        if t > PROFILE_TOKENS {
            bail!(
                "user.md would be about {t} tokens; the limit is {PROFILE_TOKENS}. Keep only lasting principles and merge similar lines"
            );
        }
        std::fs::write(self.root.join("user.md"), format!("{}\n", text.trim()))?;
        self.commit(&format!("Update user.md ({why})"))?;
        Ok(())
    }

    pub fn persona(&self, agent: &str) -> Option<String> {
        std::fs::read_to_string(
            self.root
                .join("agents")
                .join(slug(agent))
                .join("persona.md"),
        )
        .ok()
        .map(|s| s.trim().to_string())
    }

    pub fn set_persona(&self, agent: &str, text: &str, why: &str) -> Result<()> {
        let dir = self.root.join("agents").join(slug(agent));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("persona.md"), format!("{}\n", text.trim()))?;
        self.commit(&format!("Update {agent} persona ({why})"))?;
        Ok(())
    }

    pub fn save(&self, b: &Belief, why: &str) -> Result<()> {
        let name = slug(&b.subject);
        if name.is_empty() {
            bail!("a memory needs a subject, such as \"coffee\" or \"work hours\"");
        }
        if b.text.trim().is_empty() {
            bail!("a memory needs some text");
        }
        let dir = self.scope_dir(&b.scope);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{name}.md")), render(b))?;
        self.commit(&format!("Remember \"{}\" ({why})", b.subject))?;
        self.reindex()
    }

    /// Writes a belief without committing (for imports, which commit once at the end).
    /// Returns false when that subject already exists.
    pub fn stage(&self, b: &Belief) -> Result<bool> {
        let name = slug(&b.subject);
        if name.is_empty() || b.text.trim().is_empty() {
            return Ok(false);
        }
        let dir = self.scope_dir(&b.scope);
        let path = dir.join(format!("{name}.md"));
        if path.exists() {
            return Ok(false);
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::write(path, render(b))?;
        Ok(true)
    }

    /// Writes a belief without committing, replacing that subject if it exists (the learner
    /// commits a whole consolidation at once).
    pub fn stage_replace(&self, b: &Belief) -> Result<()> {
        let name = slug(&b.subject);
        if name.is_empty() || b.text.trim().is_empty() {
            bail!("a memory needs a subject and some text");
        }
        let dir = self.scope_dir(&b.scope);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{name}.md")), render(b))?;
        Ok(())
    }

    /// Removes a belief file without committing.
    pub fn unstage(&self, scope: &str, subject: &str) -> Result<()> {
        let path = self.scope_dir(scope).join(format!("{}.md", slug(subject)));
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Beliefs saved in one scope only (`shared` or an agent id).
    pub fn scope_beliefs(&self, scope: &str) -> Vec<Belief> {
        let mut out: Vec<Belief> = std::fs::read_dir(self.scope_dir(scope))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
            .filter_map(|e| {
                let stem = e.path().file_stem()?.to_string_lossy().into_owned();
                let text = std::fs::read_to_string(e.path()).ok()?;
                Some(parse(scope, &text, &stem))
            })
            .collect();
        out.sort_by(|a, b| a.subject.cmp(&b.subject));
        out
    }

    /// The last commit that touched a path in the repository.
    pub fn last_commit_for(&self, rel: &str) -> Option<String> {
        self.git(&["log", "-1", "--format=%H", "--", rel])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    /// Writes user.md or a persona without committing.
    pub fn stage_file(&self, rel: &str, text: &str) -> Result<()> {
        let path = self.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, format!("{}\n", text.trim()))?;
        Ok(())
    }

    pub fn read(&self, scope: &str, subject: &str) -> Option<Belief> {
        let path = self.scope_dir(scope).join(format!("{}.md", slug(subject)));
        std::fs::read_to_string(path)
            .ok()
            .map(|t| parse(scope, &t, &slug(subject)))
    }

    pub fn forget(&self, scope: &str, subject: &str, why: &str) -> Result<()> {
        let path = self.scope_dir(scope).join(format!("{}.md", slug(subject)));
        if !path.exists() {
            bail!("no memory about \"{subject}\"");
        }
        std::fs::remove_file(path)?;
        self.commit(&format!("Forget \"{subject}\" ({why})"))?;
        self.reindex()
    }

    /// Every belief this agent can recall: shared ones and its own.
    pub fn list(&self, agent: &str) -> Vec<Belief> {
        let mut out = Vec::new();
        for scope in ["shared".to_string(), agent.to_string()] {
            let Ok(files) = std::fs::read_dir(self.scope_dir(&scope)) else {
                continue;
            };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().is_some_and(|x| x == "md")
                    && let Ok(t) = std::fs::read_to_string(&p)
                {
                    let name = p.file_stem().unwrap().to_string_lossy().to_string();
                    out.push(parse(&scope, &t, &name));
                }
            }
        }
        out.sort_by_key(|b| b.subject.to_lowercase());
        out
    }

    /// Notes worth putting in front of the agent for a message, unasked. Search alone matches
    /// any shared word, so long notes match almost anything. A note is recalled only when it
    /// plainly shares the topic: it has at least half of the message's meaningful words, or the
    /// message has at least half of the note's subject.
    pub fn recall(&self, agent: &str, text: &str, limit: usize) -> Result<Vec<Belief>> {
        let words = topic_words(text);
        if words.is_empty() {
            return Ok(vec![]);
        }
        let q = words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        let kept: Vec<(String, String)> = {
            let db = self.index.lock().unwrap();
            let scope = slug(agent);
            let ids = |m: &str| -> Result<std::collections::HashSet<i64>> {
                let mut stmt = db.prepare(
                    "SELECT rowid FROM beliefs WHERE beliefs MATCH ?1 AND (scope = 'shared' OR scope = ?2)",
                )?;
                Ok(stmt
                    .query_map(params![m, scope], |r| r.get(0))?
                    .collect::<Result<_, _>>()?)
            };
            // Which notes have each word (stemmed, as search matches it), anywhere and in the
            // subject.
            let mut anywhere = Vec::new();
            let mut in_subject = Vec::new();
            for w in &words {
                anywhere.push(ids(&format!("\"{w}\""))?);
                in_subject.push(ids(&format!("subject : \"{w}\""))?);
            }
            let mut stmt = db.prepare(
                "SELECT rowid, scope, slug, subject FROM beliefs WHERE beliefs MATCH ?1 AND (scope = 'shared' OR scope = ?2)
                 ORDER BY bm25(beliefs, 0.0, 0.0, 4.0, 1.0) LIMIT ?3",
            )?;
            let hits: Vec<(i64, String, String, String)> = stmt
                .query_map(params![q, scope, (limit * 4) as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<Result<_, _>>()?;
            hits.into_iter()
                .filter(|(id, _, _, subject)| {
                    let shared = anywhere.iter().filter(|s| s.contains(id)).count();
                    let named = in_subject.iter().filter(|s| s.contains(id)).count();
                    let subject_words = topic_words(subject).len();
                    shared * 2 >= words.len() || (subject_words > 0 && named * 2 >= subject_words)
                })
                .take(limit)
                .map(|(_, scope, name, _)| (scope, name))
                .collect()
        };
        Ok(kept
            .into_iter()
            .filter_map(|(scope, name)| self.read(&scope, &name))
            .collect())
    }

    /// Best matches for free text among this agent's beliefs.
    pub fn search(&self, agent: &str, text: &str, limit: usize) -> Result<Vec<Belief>> {
        let Some(q) = fts_query(text) else {
            return Ok(vec![]);
        };
        let hits: Vec<(String, String)> = {
            let db = self.index.lock().unwrap();
            let mut stmt = db.prepare(
                "SELECT scope, slug FROM beliefs WHERE beliefs MATCH ?1 AND (scope = 'shared' OR scope = ?2)
                 ORDER BY bm25(beliefs, 0.0, 0.0, 4.0, 1.0) LIMIT ?3",
            )?;
            stmt.query_map(params![q, slug(agent), limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?
        };
        Ok(hits
            .into_iter()
            .filter_map(|(scope, name)| self.read(&scope, &name))
            .collect())
    }

    pub fn history(&self, limit: usize) -> Result<Vec<Change>> {
        let out = self.git(&[
            "log",
            &format!("-{limit}"),
            "--name-only",
            "--format=%x1e%H%x1f%at%x1f%s",
        ])?;
        Ok(out
            .split('\u{1e}')
            .filter(|c| !c.trim().is_empty())
            .filter_map(|c| {
                let mut lines = c.lines();
                let head: Vec<&str> = lines.next()?.split('\u{1f}').collect();
                Some(Change {
                    commit: head.first()?.to_string(),
                    at: head.get(1)?.parse::<i64>().ok()? * 1000,
                    message: head.get(2).unwrap_or(&"").to_string(),
                    files: lines
                        .filter(|l| !l.trim().is_empty())
                        .map(String::from)
                        .collect(),
                })
            })
            .collect())
    }

    pub fn show(&self, commit: &str) -> Result<String> {
        check_commit(commit)?;
        self.git(&["show", "--format=", "--no-color", commit])
    }

    /// Undoes one change with a new commit. Returns the files it touched.
    pub fn revert(&self, commit: &str) -> Result<Vec<String>> {
        check_commit(commit)?;
        let files = {
            let _g = self.git_lock.lock().unwrap();
            let files: Vec<String> = self
                .git(&["show", "--name-only", "--format=", commit])?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(String::from)
                .collect();
            if let Err(e) = self.git(&["revert", "--no-edit", commit]) {
                let _ = self.git(&["revert", "--abort"]);
                bail!(
                    "couldn't undo that change because later changes touched the same lines ({e})"
                );
            }
            files
        };
        self.reindex()?;
        Ok(files)
    }
}

fn check_commit(commit: &str) -> Result<()> {
    if commit.len() < 7 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("not a memory change id: {commit}");
    }
    Ok(())
}

/// Turn notes for a user message: beliefs worth knowing, skipping ones already recalled in
/// this conversation. Kept under about 300 tokens.
pub fn notes(hits: &[Belief]) -> String {
    let mut s = String::from(
        "[Memory: notes the runtime found for this message. They may be outdated; the user's words win.]",
    );
    for b in hits {
        let text: String = b.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text: String = text.chars().take(360).collect();
        let when = if b.observed.is_empty() {
            String::new()
        } else {
            format!(" (saved {})", b.observed)
        };
        // Imported notes take their subject from their first words; don't say them twice.
        let subject = b
            .subject
            .trim_end_matches(['.', ':', '…', ' '])
            .to_lowercase();
        if !subject.is_empty() && text.to_lowercase().starts_with(&subject) {
            s.push_str(&format!("\n- {text}{when}"));
        } else {
            s.push_str(&format!("\n- {}: {text}{when}", b.subject));
        }
        if s.len() > 1200 {
            break;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_avoids_the_git_stub_without_developer_tools() {
        assert_eq!(macos_git(false, |_| false), None);
        assert_eq!(
            macos_git(false, |p| p == "/opt/homebrew/bin/git"),
            Some("/opt/homebrew/bin/git")
        );
        assert_eq!(
            macos_git(true, |_| panic!("use normal PATH lookup")),
            Some("git")
        );
    }

    fn belief(scope: &str, subject: &str, text: &str) -> Belief {
        Belief {
            scope: scope.into(),
            subject: subject.into(),
            text: text.into(),
            provenance: "you".into(),
            observed: "2026-11-30".into(),
            source: "test".into(),
        }
    }

    #[test]
    fn save_search_supersede_forget_and_revert() {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::open(dir.path()).unwrap();
        m.save(
            &belief("shared", "Coffee", "Takes oat milk, no sugar."),
            "t",
        )
        .unwrap();
        m.save(
            &belief(
                "alpha",
                "Deploys",
                "Deploy with `make ship` from the repo root.",
            ),
            "t",
        )
        .unwrap();
        // Stemming: "deploying" finds "Deploy"; scope keeps other agents out.
        assert_eq!(
            m.search("alpha", "how do I go about deploying?", 3)
                .unwrap()[0]
                .subject,
            "Deploys"
        );
        assert!(m.search("beta", "deploying", 3).unwrap().is_empty());
        assert_eq!(
            m.search("beta", "make me a coffee", 3).unwrap()[0].subject,
            "Coffee"
        );
        // Saving the subject again supersedes it; git keeps the old text.
        m.save(
            &belief("shared", "Coffee", "Switched to black coffee."),
            "t",
        )
        .unwrap();
        assert_eq!(
            m.read("shared", "coffee").unwrap().text,
            "Switched to black coffee."
        );
        let h = m.history(10).unwrap();
        assert!(h[0].message.contains("Coffee"));
        m.revert(&h[0].commit).unwrap();
        assert_eq!(
            m.read("shared", "coffee").unwrap().text,
            "Takes oat milk, no sugar."
        );
        m.forget("shared", "Coffee", "t").unwrap();
        assert!(m.search("beta", "coffee", 3).unwrap().is_empty());
        assert_eq!(m.list("alpha").len(), 1);
    }

    #[test]
    fn profile_has_a_token_budget() {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::open(dir.path()).unwrap();
        m.set_profile("- Uses metric units.", "t").unwrap();
        assert_eq!(m.profile(), "- Uses metric units.");
        assert!(m.set_profile(&"word ".repeat(800), "t").is_err());
        m.set_persona("alpha", "You are terse.", "t").unwrap();
        assert_eq!(m.persona("alpha").as_deref(), Some("You are terse."));
    }

    #[test]
    fn recall_brings_only_notes_on_the_same_topic() {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::open(dir.path()).unwrap();
        let long = format!(
            "Weekly log. {} We run the open-source build, listed the tasks and ran the checks.",
            "Lorem ipsum dolor sit amet. ".repeat(30)
        );
        for (subject, text) in [
            ("coffee order", "Likes flat whites with oat milk."),
            (
                "work hours",
                "Usually free after 10; no meetings before then.",
            ),
            ("project log", long.as_str()),
            ("sister", "Anna's birthday is on 3 March."),
            ("dentist", "Dr Lee at Smile Clinic, Tuesdays."),
        ] {
            m.stage(&belief("shared", subject, text)).unwrap();
        }
        m.reindex().unwrap();
        let recall = |q: &str| -> Vec<String> {
            m.recall("a", q, 3)
                .unwrap()
                .into_iter()
                .map(|b| b.subject)
                .collect()
        };
        // A long note that shares only everyday words isn't recalled; a search still finds it.
        assert!(
            recall("Open the terminal on your desktop and run ls, then echo listed").is_empty()
        );
        assert!(!m.search("a", "open the desktop", 3).unwrap().is_empty());
        // The note's subject, half the message's words, a one-word question.
        assert_eq!(recall("book the dentist for me"), vec!["dentist"]);
        assert_eq!(
            recall("what should I get my sister for her birthday?"),
            vec!["sister"]
        );
        assert_eq!(recall("when am I free for meetings?"), vec!["work hours"]);
        // One shared word out of several is a coincidence, not a topic.
        assert!(recall("schedule a budget review meeting with Sam").is_empty());
        assert_eq!(recall("coffee?"), vec!["coffee order"]);
        assert!(recall("thanks!").is_empty());
        assert!(recall("Reply with just the word pong").is_empty());
    }

    #[test]
    fn note_lines_dont_repeat_a_subject_taken_from_the_text() {
        let n = notes(&[
            belief("shared", "The build uses", "The build uses cargo and npm."),
            belief("shared", "coffee", "Flat white."),
        ]);
        assert!(
            n.contains("\n- The build uses cargo and npm. (saved"),
            "{n}"
        );
        assert!(n.contains("\n- coffee: Flat white."), "{n}");
    }

    #[test]
    fn queries_ignore_filler_words() {
        assert_eq!(fts_query("can you tell me the"), None);
        assert_eq!(fts_query("Coffee, coffee!").as_deref(), Some("\"coffee\""));
    }
}
