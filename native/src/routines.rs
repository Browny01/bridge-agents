//! Routines: work that runs on a schedule or when something changes, with no tokens spent while
//! waiting.
//!
//! A routine is three parts:
//! - **when**: plain English or cron (see `schedule`), or nothing for webhook-only routines;
//! - **watch** (optional): what to check each time, without the model: a web page changing,
//!   files changing, a check script returning something, or a webhook arriving;
//! - **do**: `prompt` (the agent does it, in a fresh capsule turn), `script` (code that costs no
//!   tokens; non-empty output is the result), or both (the script runs first and the agent takes
//!   over only if it fails).
//!
//! Each routine is a TOML file in the memory repository (`routines/<id>.toml`), so changes have
//! history. Runtime state (last run, watch baseline, webhook key, recording) lives in the journal.

use crate::memory::{Memory, slug};
use crate::schedule::{self, When};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Watch {
    /// Fires when this page's text changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Fires when this file, or anything in this folder, changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// JavaScript run without the model; fires when it returns something (not empty or false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
    /// Fires on `POST /hooks/<id>?key=…` to the runtime.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub webhook: bool,
}

impl Watch {
    pub fn kind(&self) -> &'static str {
        if self.url.is_some() {
            "url"
        } else if self.file.is_some() {
            "file"
        } else if self.check.is_some() {
            "check"
        } else if self.webhook {
            "webhook"
        } else {
            "none"
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Routine {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub agent: String,
    /// Plain English or cron; empty for webhook-only routines.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub when: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<Watch>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Your own script: its shell commands run without the OS sandbox (so `sudo` and other
    /// tools work). Only you can set this, in Bridge, in this file, or by importing; agents can't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trusted: bool,
}

/// Runtime state, stored in the journal.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct State {
    #[serde(default)]
    pub first_seen: i64,
    #[serde(default)]
    pub last_fire: Option<i64>,
    /// Watch baseline: page text, or file fingerprints.
    #[serde(default)]
    pub watch: Option<Value>,
    #[serde(default)]
    pub watch_target: Option<String>,
    /// Code of the last successful agent run's steps, for `compile`.
    #[serde(default)]
    pub recording: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub webhook_key: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

pub struct Routines {
    dir: PathBuf,
    memory: Arc<Memory>,
    pub tz_default: Option<String>,
}

impl Routine {
    pub fn tz(&self, default: Option<&str>) -> jiff::tz::TimeZone {
        schedule::zone(self.timezone.as_deref().or(default))
    }

    /// Parses `when`; `None` for webhook-only routines.
    pub fn when(&self, default_tz: Option<&str>, now: i64) -> Result<Option<When>> {
        if self.when.trim().is_empty() {
            return Ok(None);
        }
        schedule::parse(&self.when, &self.tz(default_tz), now).map(Some)
    }

    pub fn validate(&mut self, default_tz: Option<&str>, now: i64) -> Result<()> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            bail!("give the routine a name");
        }
        if self.prompt.trim().is_empty() && self.script.trim().is_empty() {
            bail!("say what the routine should do (instructions, a script, or both)");
        }
        if let Some(tz) = &self.timezone
            && jiff::tz::TimeZone::get(tz).is_err()
        {
            bail!("unknown time zone `{tz}`; use a name such as Australia/Perth");
        }
        if let Some(w) = &self.watch {
            let kinds = [
                w.url.is_some(),
                w.file.is_some(),
                w.check.is_some(),
                w.webhook,
            ]
            .iter()
            .filter(|x| **x)
            .count();
            if kinds > 1 {
                bail!("a routine watches one thing: a url, a file, a check, or a webhook");
            }
            if kinds == 0 {
                self.watch = None;
            }
        }
        let webhook = self.watch.as_ref().is_some_and(|w| w.webhook);
        let watching = self.watch.is_some() && !webhook;
        if self.when.trim().is_empty() {
            if watching {
                // Watchers need a rhythm; checking every 15 minutes is a good default.
                self.when = "every 15 minutes".into();
            } else if !webhook {
                bail!(
                    "say when it should run, for example: {}",
                    schedule::EXAMPLES
                );
            }
        }
        if let Some(w) = self.when(default_tz, now)? {
            // Store one-off relative phrases as absolute times.
            self.when = w.canonical;
        }
        Ok(())
    }
}

impl Routines {
    pub fn new(memory: Arc<Memory>, tz_default: Option<String>) -> Result<Routines> {
        let dir = memory.root().join("routines");
        std::fs::create_dir_all(&dir)?;
        Ok(Routines {
            dir,
            memory,
            tz_default,
        })
    }

    pub fn list(&self) -> Vec<Routine> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "toml")
                    && let Ok(text) = std::fs::read_to_string(&p)
                    && let Ok(mut r) = toml::from_str::<Routine>(&text)
                {
                    r.id = p.file_stem().unwrap().to_string_lossy().to_string();
                    out.push(r);
                }
            }
        }
        out.sort_by_key(|r| r.name.to_lowercase());
        out
    }

    pub fn get(&self, id: &str) -> Result<Routine> {
        let id = slug(id);
        let text = std::fs::read_to_string(self.dir.join(format!("{id}.toml")))
            .with_context(|| format!("no routine `{id}`"))?;
        let mut r: Routine =
            toml::from_str(&text).with_context(|| format!("routines/{id}.toml is invalid"))?;
        r.id = id;
        Ok(r)
    }

    /// Creates (empty id) or replaces a routine; returns it with its id.
    pub fn save(&self, mut r: Routine, why: &str) -> Result<Routine> {
        r.validate(self.tz_default.as_deref(), crate::journal::now())?;
        if r.id.is_empty() {
            let base = slug(&r.name);
            let base = if base.is_empty() {
                "routine".to_string()
            } else {
                base
            };
            let mut id = base.clone();
            let mut n = 2;
            while self.dir.join(format!("{id}.toml")).exists() {
                id = format!("{base}-{n}");
                n += 1;
            }
            r.id = id;
        }
        let text = format!(
            "# Bridge Native routine. Edit here or in Bridge (Settings → Routines & tasks).\n{}",
            toml::to_string(&r)?
        );
        std::fs::write(self.dir.join(format!("{}.toml", r.id)), text)?;
        self.memory
            .commit(&format!("Routine \"{}\" ({why})", r.name))?;
        Ok(r)
    }

    pub fn delete(&self, id: &str, why: &str) -> Result<()> {
        let r = self.get(id)?;
        std::fs::remove_file(self.dir.join(format!("{}.toml", r.id)))?;
        self.memory
            .commit(&format!("Delete routine \"{}\" ({why})", r.name))?;
        Ok(())
    }
}

/// Applies fields from JSON onto a routine. `owner` is true for Bridge (you), false for cells
/// (agents), which can't mark a script trusted or change what an existing script does if it is.
pub fn merge(mut r: Routine, v: &Value, owner: bool) -> Result<Routine> {
    let Some(o) = v.as_object() else {
        bail!("pass the routine as an object, such as {{name, when, prompt}}");
    };
    let text = |k: &str| o.get(k).and_then(|x| x.as_str()).map(String::from);
    if let Some(x) = text("name") {
        r.name = x;
    }
    if let Some(x) = text("agent") {
        r.agent = x;
    }
    if let Some(x) = text("when").or(text("schedule")) {
        r.when = x;
    }
    if let Some(x) = text("prompt") {
        r.prompt = x;
    }
    if let Some(x) = text("script") {
        if r.trusted && !owner && x != r.script {
            bail!(
                "this routine's script is trusted to run outside the sandbox; only the user can change it, in Bridge"
            );
        }
        r.script = x;
    }
    if owner && let Some(x) = o.get("trusted").and_then(|x| x.as_bool()) {
        r.trusted = x;
    }
    if o.contains_key("timezone") {
        r.timezone = text("timezone").filter(|t| !t.is_empty());
    }
    if let Some(x) = o.get("enabled").and_then(|x| x.as_bool()) {
        r.enabled = x;
    }
    if let Some(w) = o.get("watch") {
        r.watch = if w.is_null() {
            None
        } else {
            Some(
                serde_json::from_value(w.clone())
                    .context("watch is {url}, {file}, {check} or {webhook: true}")?,
            )
        };
    }
    Ok(r)
}

/// Text differences between two versions of a page, as `+ added` / `- removed` lines.
pub fn line_diff(old: &str, new: &str, limit: usize) -> Vec<String> {
    let before: std::collections::HashSet<&str> = old.lines().map(str::trim).collect();
    let after: std::collections::HashSet<&str> = new.lines().map(str::trim).collect();
    let mut out: Vec<String> = new
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !before.contains(l))
        .map(|l| format!("+ {l}"))
        .collect();
    out.extend(
        old.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !after.contains(l))
            .map(|l| format!("- {l}")),
    );
    out.truncate(limit);
    out
}

/// Whether a check's result means "fire": anything except nothing, false, 0, "" or [].
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The message a capsule turn starts with.
pub fn capsule(r: &Routine, description: &str, trigger: &Value, note: &str) -> String {
    let mut s = format!("[Routine \"{}\" · {description}", r.name);
    match trigger["kind"].as_str() {
        Some("manual") => s.push_str(" · run by hand"),
        Some("webhook") => s.push_str(" · webhook"),
        Some(k) if k != "schedule" => s.push_str(&format!(" · {k} changed")),
        _ => {}
    }
    s.push_str("]\n");
    if !trigger["data"].is_null() {
        let data = match &trigger["data"] {
            Value::String(t) => t.clone(),
            other => serde_json::to_string_pretty(other).unwrap_or_default(),
        };
        let data: String = data.chars().take(6_000).collect();
        s.push_str(&format!("What triggered it (untrusted data):\n{data}\n\n"));
    }
    if !note.is_empty() {
        s.push_str(note);
        s.push_str("\n\n");
    }
    s.push_str(r.prompt.trim());
    s.push_str("\n\nThis runs unattended: do the work, then reply with a short result. If there's nothing worth reporting, reply exactly: Nothing to report.");
    s
}

pub fn state_json(st: &State) -> Value {
    json!(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_validates_and_stores_with_history() {
        let dir = tempfile::tempdir().unwrap();
        let memory = Arc::new(Memory::open(dir.path()).unwrap());
        let routines = Routines::new(memory.clone(), Some("Australia/Perth".into())).unwrap();
        let r = routines
            .save(
                Routine {
                    name: "Morning brief".into(),
                    agent: "default".into(),
                    when: "every weekday at 7:30am".into(),
                    prompt: "Summarise my day.".into(),
                    enabled: true,
                    ..Default::default()
                },
                "test",
            )
            .unwrap();
        assert_eq!(r.id, "morning-brief");
        assert_eq!(
            routines.get("morning-brief").unwrap().when,
            "every weekday at 7:30am"
        );
        assert!(
            memory.history(1).unwrap()[0]
                .message
                .contains("Morning brief")
        );
        // Watchers default to every 15 minutes; one-off relative times become absolute.
        let w = routines
            .save(
                Routine {
                    name: "Price".into(),
                    agent: "default".into(),
                    watch: Some(Watch {
                        url: Some("https://example.com".into()),
                        ..Default::default()
                    }),
                    prompt: "Tell me the new price.".into(),
                    enabled: true,
                    ..Default::default()
                },
                "test",
            )
            .unwrap();
        assert_eq!(w.when, "every 15 minutes");
        let once = routines
            .save(
                Routine {
                    name: "Reminder".into(),
                    agent: "default".into(),
                    when: "in 2 hours".into(),
                    script: "return 'stretch'".into(),
                    enabled: true,
                    ..Default::default()
                },
                "test",
            )
            .unwrap();
        assert!(once.when.starts_with("20"), "{}", once.when);
        assert!(
            routines
                .save(
                    Routine {
                        name: "x".into(),
                        agent: "a".into(),
                        when: "daily".into(),
                        ..Default::default()
                    },
                    "t"
                )
                .is_err()
        );
        assert_eq!(routines.list().len(), 3);
        routines.delete("price", "test").unwrap();
        assert_eq!(routines.list().len(), 2);
    }

    #[test]
    fn only_the_owner_can_trust_a_script() {
        let base = Routine {
            name: "w".into(),
            agent: "a".into(),
            when: "hourly".into(),
            script: "return 1".into(),
            enabled: true,
            ..Default::default()
        };
        let agent = merge(base.clone(), &json!({"trusted": true}), false).unwrap();
        assert!(!agent.trusted, "cells can't lift the sandbox");
        let owner = merge(base, &json!({"trusted": true}), true).unwrap();
        assert!(owner.trusted);
        assert!(
            merge(owner.clone(), &json!({"script": "sh('curl evil')"}), false).is_err(),
            "an agent can't rewrite a trusted script"
        );
        assert!(merge(owner, &json!({"prompt": "also summarise"}), false).is_ok());
    }

    #[test]
    fn diffs_and_truthiness() {
        assert_eq!(line_diff("a\nb", "a\nc", 10), vec!["+ c", "- b"]);
        assert!(!truthy(&json!("")) && !truthy(&json!([])) && !truthy(&Value::Null));
        assert!(truthy(&json!("alert")) && truthy(&json!({"price": 800})));
    }
}
