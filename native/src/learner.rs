//! The learner: a nightly pass that turns what agents do again and again into skills, and
//! tidies memory. Every change is a commit in the memory repository, listed in Bridge's
//! Evolution list, where you approve it or take it back.
//!
//! Skills come from cells: a step that ran successfully in two separate conversations (or
//! three turns) with the same code apart from its literals becomes a skill whose script takes
//! the differing literals as inputs. Before it is proposed, the script is run once with the
//! inputs of its last use, allowed only to read and fetch (its replay test). Proposed skills
//! stay switched off until you approve them.

use crate::engine::Engine;
use crate::journal::{Agent, Event};
use crate::memory::{Belief, slug};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Deserialize, Clone, Debug)]
pub struct LearnerConfig {
    /// Run every night (the learner can always be run from Bridge).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Local hour to run at, 0–23.
    #[serde(default = "default_hour")]
    pub hour: u8,
    /// Conversations a step must succeed in before it becomes a skill.
    #[serde(default = "default_repeats")]
    pub min_repeats: usize,
    /// How far back to look, in days.
    #[serde(default = "default_days")]
    pub days: u32,
}

impl Default for LearnerConfig {
    fn default() -> Self {
        LearnerConfig {
            enabled: true,
            hour: default_hour(),
            min_repeats: default_repeats(),
            days: default_days(),
        }
    }
}

fn yes() -> bool {
    true
}
fn default_hour() -> u8 {
    3
}
fn default_repeats() -> usize {
    2
}
fn default_days() -> u32 {
    30
}

// ---- finding repeated steps ----

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// A string literal: its quote and its raw contents (escapes kept as written).
    Str(char, String),
    Num(String),
}

impl Lit {
    fn source(&self) -> String {
        match self {
            Lit::Str(q, s) => format!("{q}{s}{q}"),
            Lit::Num(n) => n.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Code(String),
    Lit(usize),
}

/// Code split into its shape (literals as placeholders, comments and extra spaces dropped)
/// and its literals.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub shape: String,
    pub lits: Vec<Lit>,
    pub segs: Vec<Seg>,
}

/// Splits JavaScript into code and literals. It is a rough lexer (no regex literals), good
/// enough to tell two steps that differ only in their strings and numbers.
pub fn parse_code(code: &str) -> Parsed {
    let chars: Vec<char> = code.chars().collect();
    let (mut shape, mut lits, mut segs) = (String::new(), Vec::new(), Vec::new());
    let mut cur = String::new();
    let mut i = 0;
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let push_space = |shape: &mut String| {
        if !shape.is_empty() && !shape.ends_with(' ') {
            shape.push(' ');
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if c == '"' || c == '\'' || c == '`' {
            let start = i;
            i += 1;
            let mut body = String::new();
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    body.push(chars[i]);
                    i += 1;
                }
                body.push(chars[i]);
                i += 1;
            }
            i += 1;
            let text: String = chars[start..i.min(chars.len())].iter().collect();
            if c == '`' && body.contains("${") {
                // A template with expressions is code, not a value.
                shape.push_str(&text);
                cur.push_str(&text);
                continue;
            }
            segs.push(Seg::Code(std::mem::take(&mut cur)));
            segs.push(Seg::Lit(lits.len()));
            lits.push(Lit::Str(c, body));
            shape.push('\u{1}');
            continue;
        }
        let prev_ident = i > 0 && ident(chars[i - 1]);
        if c.is_ascii_digit() && !prev_ident {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            segs.push(Seg::Code(std::mem::take(&mut cur)));
            segs.push(Seg::Lit(lits.len()));
            lits.push(Lit::Num(chars[start..i].iter().collect()));
            shape.push('\u{2}');
            continue;
        }
        if c.is_whitespace() {
            push_space(&mut shape);
        } else {
            shape.push(c);
        }
        cur.push(c);
        i += 1;
    }
    segs.push(Seg::Code(cur));
    Parsed {
        shape: shape.trim().to_string(),
        lits,
        segs,
    }
}

/// Calls that only look around (help, snapshots, reading skills): repeating them is not a task.
const LOOKING: [&str; 12] = [
    "help",
    "print",
    "expand",
    "desktop.open",
    "desktop.snapshot",
    "desktop.windows",
    "desktop.apps",
    "browser.snapshot",
    "skills.read",
    "skills.search",
    "skills.list",
    "memory.search",
];

fn calls(code: &str) -> Vec<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '$' {
            word.push(c);
        } else {
            if c == '(' && !word.is_empty() && !word.starts_with('.') {
                out.push(word.trim_start_matches("globalThis.").to_string());
            }
            if !(c == ' ' && chars.get(i + 1) == Some(&'(')) {
                word.clear();
            }
        }
    }
    out
}

const API: [&str; 14] = [
    "fs.",
    "web.",
    "sh",
    "py",
    "desktop.",
    "browser.",
    "mcp.",
    "use",
    "memory.",
    "routines.",
    "agent.",
    "ui.",
    "llm",
    "store",
];

/// A step worth learning: it does something (calls the runtime's API beyond looking around),
/// isn't already a skill, and has some substance.
pub fn worth_learning(code: &str) -> bool {
    let shape = parse_code(code).shape;
    if shape.len() < 30 || code.contains("skills.run(") {
        return false;
    }
    let acting = calls(code)
        .into_iter()
        .filter(|c| {
            !LOOKING.contains(&c.as_str())
                && API
                    .iter()
                    .any(|a| c == a.trim_end_matches('.') || c.starts_with(a))
        })
        .count();
    // A single call with little around it is no shorter as a skill than written out.
    acting >= 2 || (acting == 1 && shape.len() >= 100)
}

/// One successful step in a conversation, with what the user had asked for.
#[derive(Clone, Debug)]
pub struct Step {
    pub session: String,
    /// The user message the step answered (its event seq) and its text.
    pub turn: i64,
    pub ask: String,
    pub code: String,
    pub at: i64,
}

/// Successful steps of a conversation, each with the user message it answered.
pub fn steps_of(session: &str, events: &[Event]) -> Vec<Step> {
    let ok: HashSet<&str> = events
        .iter()
        .filter(|e| e.kind == "cell.result" && e.data["ok"] == true)
        .filter_map(|e| e.data["call"].as_str())
        .collect();
    let (mut turn, mut ask) = (0, String::new());
    let mut out = Vec::new();
    for e in events {
        match e.kind.as_str() {
            "user.message" => {
                turn = e.seq;
                ask = e.data["text"].as_str().unwrap_or("").to_string();
            }
            "assistant.message" => {
                for call in e.data["calls"].as_array().into_iter().flatten() {
                    if !ok.contains(call["id"].as_str().unwrap_or("")) {
                        continue;
                    }
                    let code = serde_json::from_str::<Value>(call["args"].as_str().unwrap_or("{}"))
                        .ok()
                        .and_then(|v| v["code"].as_str().map(String::from));
                    if let Some(code) = code
                        && turn > 0
                    {
                        out.push(Step {
                            session: session.to_string(),
                            turn,
                            ask: ask.clone(),
                            code,
                            at: e.at,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A step that repeated: every use of it, oldest first.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub signature: String,
    pub uses: Vec<Step>,
}

pub fn signature(shape: &str) -> String {
    use sha2::Digest;
    hex::encode(&sha2::Sha256::digest(shape.as_bytes())[..6])
}

/// Steps with the same shape used in `min` conversations (or `min + 1` turns), most used first.
pub fn repeated(steps: &[Step], min: usize) -> Vec<Candidate> {
    let mut groups: BTreeMap<String, Vec<Step>> = BTreeMap::new();
    for s in steps.iter().filter(|s| worth_learning(&s.code)) {
        groups
            .entry(parse_code(&s.code).shape)
            .or_default()
            .push(s.clone());
    }
    let mut out: Vec<Candidate> = groups
        .into_iter()
        .filter_map(|(shape, mut uses)| {
            uses.sort_by_key(|u| u.at);
            // One use per turn: retries inside a turn are not repetition.
            let mut seen = HashSet::new();
            uses.retain(|u| seen.insert((u.session.clone(), u.turn)));
            let sessions: HashSet<&str> = uses.iter().map(|u| u.session.as_str()).collect();
            (sessions.len() >= min.max(1) || uses.len() > min.max(1)).then(|| Candidate {
                signature: signature(&shape),
                uses,
            })
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.uses.len()));
    out
}

/// An input of a learned skill: its name and the values it had.
#[derive(Clone, Debug)]
pub struct Input {
    pub name: String,
    pub examples: Vec<Value>,
}

fn common_prefix(vals: &[&str]) -> usize {
    let first: Vec<char> = vals[0].chars().collect();
    let mut n = first.len();
    for v in &vals[1..] {
        n = n.min(
            first
                .iter()
                .zip(v.chars())
                .take_while(|(a, b)| **a == *b)
                .count(),
        );
    }
    n
}

fn template_escape(s: &str) -> String {
    s.replace('`', "\\`").replace("${", "\\${")
}

/// The skill's script: the latest use's code with the literals that changed between uses
/// replaced by `args.<name>` (keeping the parts of a string that never changed).
pub fn parameterize(c: &Candidate) -> (String, Vec<Input>) {
    let parsed: Vec<Parsed> = c.uses.iter().map(|u| parse_code(&u.code)).collect();
    let latest = parsed.last().expect("a candidate has uses");
    let mut inputs: Vec<Input> = Vec::new();
    let mut replaced: HashMap<usize, String> = HashMap::new();
    for (i, lit) in latest.lits.iter().enumerate() {
        let vals: Vec<&Lit> = parsed.iter().filter_map(|p| p.lits.get(i)).collect();
        if vals.iter().all(|v| *v == vals[0]) {
            continue;
        }
        let name = format!("input{}", inputs.len() + 1);
        match lit {
            Lit::Str(_, _) => {
                let raws: Vec<&str> = vals
                    .iter()
                    .map(|v| match v {
                        Lit::Str(_, s) => s.as_str(),
                        Lit::Num(n) => n.as_str(),
                    })
                    .collect();
                let pre = common_prefix(&raws);
                let rev: Vec<String> = raws
                    .iter()
                    .map(|r| {
                        r.chars()
                            .skip(pre)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect()
                    })
                    .collect();
                let rev_refs: Vec<&str> = rev.iter().map(String::as_str).collect();
                let suf = common_prefix(&rev_refs);
                let middle = |r: &str| -> String {
                    let cs: Vec<char> = r.chars().collect();
                    cs[pre..cs.len() - suf].iter().collect()
                };
                let first: Vec<char> = raws[0].chars().collect();
                let prefix: String = first[..pre].iter().collect();
                let suffix: String = first[first.len() - suf..].iter().collect();
                replaced.insert(
                    i,
                    if prefix.is_empty() && suffix.is_empty() {
                        format!("args.{name}")
                    } else {
                        format!(
                            "`{}${{args.{name}}}{}`",
                            template_escape(&prefix),
                            template_escape(&suffix)
                        )
                    },
                );
                let mut examples: Vec<Value> = Vec::new();
                for r in &raws {
                    let v = json!(middle(r));
                    if !examples.contains(&v) {
                        examples.push(v);
                    }
                }
                inputs.push(Input { name, examples });
            }
            Lit::Num(_) => {
                replaced.insert(i, format!("args.{name}"));
                let mut examples: Vec<Value> = Vec::new();
                for v in &vals {
                    if let Lit::Num(n) = v {
                        let v = n.parse::<f64>().map(|f| json!(f)).unwrap_or(json!(n));
                        if !examples.contains(&v) {
                            examples.push(v);
                        }
                    }
                }
                inputs.push(Input { name, examples });
            }
        }
    }
    let mut body = String::new();
    for seg in &latest.segs {
        match seg {
            Seg::Code(c) => body.push_str(c),
            Seg::Lit(i) => body.push_str(
                &replaced
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| latest.lits[*i].source()),
            ),
        }
    }
    (body.trim().to_string(), inputs)
}

/// Renames `args.input1` to a better name everywhere in a script.
pub fn rename_input(body: &str, from: &str, to: &str) -> String {
    let pat = format!("args.{from}");
    let mut out = String::new();
    let mut rest = body;
    while let Some(i) = rest.find(&pat) {
        let after = &rest[i + pat.len()..];
        out.push_str(&rest[..i]);
        if after.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            out.push_str(&pat);
        } else {
            out.push_str(&format!("args.{to}"));
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn words_of(text: &str) -> Vec<String> {
    let stop = [
        "the", "and", "for", "you", "your", "can", "please", "what", "with", "this", "that",
        "into", "from", "then", "tell", "show", "give", "get", "now", "me", "my", "it", "is", "of",
        "in", "on", "to", "a", "an", "at", "do", "run", "exactly", "printed", "open", "use",
    ];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2 && !stop.contains(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .map(String::from)
        .collect()
}

/// A name for a skill when no model is around: words every request shared.
pub fn fallback_name(c: &Candidate) -> String {
    let lists: Vec<Vec<String>> = c.uses.iter().map(|u| words_of(&u.ask)).collect();
    let shared: Vec<String> = lists
        .first()
        .map(|first| {
            let mut out: Vec<String> = Vec::new();
            for w in first {
                if lists.iter().all(|l| l.contains(w)) && !out.contains(w) {
                    out.push(w.clone());
                }
            }
            out
        })
        .unwrap_or_default();
    let name = slug(&shared.into_iter().take(3).collect::<Vec<_>>().join(" "));
    if name.len() >= 3 {
        name
    } else {
        format!("learned-{}", &c.signature[..6])
    }
}

// ---- memory consolidation ----

fn norm(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Beliefs that say the same thing in other words are merged; exact repeats are dropped,
/// keeping the newest. Returns (keep, drop) subject pairs.
pub fn exact_duplicates(beliefs: &[Belief]) -> Vec<(String, String)> {
    let mut by_text: HashMap<String, Vec<&Belief>> = HashMap::new();
    for b in beliefs {
        by_text.entry(norm(&b.text)).or_default().push(b);
    }
    let mut out = Vec::new();
    for (_, mut group) in by_text {
        if group.len() < 2 {
            continue;
        }
        group.sort_by(|a, b| b.observed.cmp(&a.observed).then(a.subject.cmp(&b.subject)));
        for other in &group[1..] {
            out.push((group[0].subject.clone(), other.subject.clone()));
        }
    }
    out.sort();
    out
}

/// A merge the model suggested: beliefs to replace and the belief that replaces them.
#[derive(Deserialize, Debug, Clone)]
pub struct Merge {
    pub subjects: Vec<String>,
    pub subject: String,
    pub text: String,
}

/// The first JSON value of a kind in a model's reply.
fn json_in(text: &str, open: char, close: char) -> Option<Value> {
    let start = text.find(open)?;
    let end = text.rfind(close)?;
    serde_json::from_str(&text[start..=end]).ok()
}

/// Checks the model's merges: real subjects, at least two each, no subject twice, and text
/// that isn't much longer than what it replaces.
pub fn valid_merges(beliefs: &[Belief], merges: Vec<Merge>) -> Vec<Merge> {
    let mut used = HashSet::new();
    merges
        .into_iter()
        .filter(|m| {
            let found: Vec<&Belief> = m
                .subjects
                .iter()
                .filter_map(|s| beliefs.iter().find(|b| &b.subject == s))
                .collect();
            let total: usize = found.iter().map(|b| b.text.len()).sum();
            let distinct: HashSet<&String> = m.subjects.iter().collect();
            found.len() == m.subjects.len()
                && distinct.len() >= 2
                && !m.subject.trim().is_empty()
                && !m.text.trim().is_empty()
                && m.text.len() <= total + 120
                && m.subjects.iter().all(|s| !used.contains(s))
                && {
                    used.extend(m.subjects.iter().cloned());
                    true
                }
        })
        .collect()
}

// ---- the learner on the engine ----

static RUNNING: AtomicBool = AtomicBool::new(false);

fn state_path(e: &Engine) -> PathBuf {
    e.config.home.join("learner.json")
}

fn read_state(e: &Engine) -> Value {
    std::fs::read_to_string(state_path(e))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}))
}

fn write_state(e: &Engine, v: &Value) {
    let _ = std::fs::write(
        state_path(e),
        serde_json::to_string_pretty(v).unwrap_or_default(),
    );
}

/// The front matter's `learned:` block of a skill, if the learner made it.
fn learned_meta(text: &str) -> Option<serde_yaml_ng::Value> {
    let rest = text.strip_prefix("---")?;
    let end = rest.find("\n---")?;
    let meta: serde_yaml_ng::Value = serde_yaml_ng::from_str(&rest[..end]).ok()?;
    meta.get("learned").cloned()
}

fn yaml_str(v: &serde_yaml_ng::Value, k: &str) -> String {
    v.get(k)
        .and_then(|x| {
            x.as_str()
                .map(String::from)
                .or_else(|| x.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default()
}

fn quote_yaml(s: &str) -> String {
    serde_json::to_string(&s.replace('\n', " ")).unwrap_or_default()
}

impl Engine {
    /// A hidden conversation the learner uses for its model calls and skill tests.
    fn learner_session(&self, agent: &str) -> Result<String> {
        let mut st = read_state(self);
        if let Some(id) = st["sessions"][agent].as_str()
            && self.journal.session(id).is_ok()
        {
            return Ok(id.to_string());
        }
        let s = self.journal.create_session(agent)?;
        self.journal.set_title(&s.id, "↳ Learner")?;
        st["sessions"][agent] = json!(s.id);
        write_state(self, &st);
        Ok(s.id)
    }

    fn rejected_signatures(&self) -> Vec<String> {
        std::fs::read_to_string(self.skills.root().join(".learner-rejected"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    fn known_signatures(&self) -> HashSet<String> {
        let mut out: HashSet<String> = self.rejected_signatures().into_iter().collect();
        for s in self.skills.list() {
            if let Ok(text) = std::fs::read_to_string(s.dir.join("SKILL.md"))
                && let Some(m) = learned_meta(&text)
            {
                out.insert(yaml_str(&m, "signature"));
            }
        }
        out
    }

    /// Successful steps of an agent's own conversations (not routines, sub-tasks or the
    /// learner's) from the last `days`.
    fn agent_steps(&self, agent: &str, days: u32) -> Result<Vec<Step>> {
        let since = crate::journal::now() - days as i64 * 86_400_000;
        let routine_sessions: HashSet<String> = self
            .routines
            .list()
            .iter()
            .filter_map(|r| self.routine_state(&r.id).session)
            .collect();
        let mut out = Vec::new();
        for s in self.journal.sessions(agent)? {
            if s.updated < since || s.title.starts_with('↳') || routine_sessions.contains(&s.id) {
                continue;
            }
            let events = self.journal.session_events(&s.id)?;
            out.extend(
                steps_of(&s.id, &events)
                    .into_iter()
                    .filter(|st| st.at >= since),
            );
        }
        Ok(out)
    }

    /// Runs the learner now: proposes skills from repeated steps and consolidates memory.
    /// `agent` limits it to one agent.
    pub async fn learn(self: &Arc<Self>, agent: Option<&str>) -> Result<Value> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            bail!("the learner is already running");
        }
        let result = self.learn_inner(agent).await;
        RUNNING.store(false, Ordering::SeqCst);
        let mut st = read_state(self);
        st["last_run"] = json!(crate::journal::now());
        st["last_result"] = match &result {
            Ok(v) => v.clone(),
            Err(e) => json!({ "error": format!("{e:#}") }),
        };
        write_state(self, &st);
        result
    }

    async fn learn_inner(self: &Arc<Self>, only: Option<&str>) -> Result<Value> {
        let cfg = self.config.learner.clone();
        let agents: Vec<Agent> = self
            .journal
            .agents()?
            .into_iter()
            .filter(|a| only.is_none_or(|o| o == a.id))
            .collect();
        let mut proposed = Vec::new();
        let mut known = self.known_signatures();
        for agent in &agents {
            let steps = self.agent_steps(&agent.id, cfg.days)?;
            for c in repeated(&steps, cfg.min_repeats) {
                if known.contains(&c.signature) {
                    continue;
                }
                known.insert(c.signature.clone());
                match self.propose_skill(agent, &c).await {
                    Ok(v) => proposed.push(v),
                    Err(e) => eprintln!("learner: couldn't propose a skill: {e:#}"),
                }
            }
        }
        let mut consolidated = Vec::new();
        let mut scopes: Vec<(String, Option<&Agent>)> =
            vec![("shared".to_string(), agents.first())];
        if only.is_some() {
            scopes.clear();
        }
        scopes.extend(agents.iter().map(|a| (a.id.clone(), Some(a))));
        for (scope, agent) in scopes {
            match self.consolidate(&scope, agent).await {
                Ok(Some(v)) => consolidated.push(v),
                Ok(None) => {}
                Err(e) => eprintln!("learner: couldn't consolidate {scope}: {e:#}"),
            }
        }
        Ok(json!({ "skills": proposed, "memory": consolidated }))
    }

    /// Names a repeated step (with the model when it can), writes it as a switched-off skill,
    /// tests it, and commits the proposal.
    async fn propose_skill(self: &Arc<Self>, agent: &Agent, c: &Candidate) -> Result<Value> {
        let (mut body, mut inputs) = parameterize(c);
        let mut name = fallback_name(c);
        let mut description = format!(
            "Repeats a step {} has done {} times: {}",
            agent.name,
            c.uses.len(),
            c.uses
                .last()
                .map(|u| u.ask.chars().take(80).collect::<String>())
                .unwrap_or_default()
        );
        let session = self.learner_session(&agent.id)?;
        let asks: Vec<String> = c
            .uses
            .iter()
            .map(|u| format!("- {}", u.ask.chars().take(200).collect::<String>()))
            .collect();
        let prompt = format!(
            "An agent ran the same code step for these requests:\n{}\n\nThe step, with inputs as args.inputN:\n```js\n{}\n```\nInputs and the values they had: {}\n\nName this as a reusable skill. Reply with JSON only: {{\"name\": \"kebab-case-name\", \"description\": \"one sentence: what it does and when to use it\", \"inputs\": {{\"input1\": \"camelCaseName\"}}}}",
            asks.join("\n"),
            body,
            inputs
                .iter()
                .map(|i| format!("{} = {}", i.name, Value::Array(i.examples.clone())))
                .collect::<Vec<_>>()
                .join("; ")
        );
        if let Ok(reply) = self.llm_once(agent, &session, &prompt, 300).await
            && let Some(v) = json_in(&reply, '{', '}')
        {
            if let Some(n) = v["name"].as_str().map(slug)
                && crate::skills::valid_name(&n)
                && n.len() >= 3
            {
                name = n;
            }
            if let Some(d) = v["description"].as_str().filter(|d| d.len() > 10) {
                description = d.trim().to_string();
            }
            let mut taken: HashSet<String> = HashSet::new();
            for input in inputs.iter_mut() {
                if let Some(n) = v["inputs"][&input.name].as_str()
                    && n.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                    && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && taken.insert(n.to_string())
                {
                    body = rename_input(&body, &input.name, n);
                    input.name = n.to_string();
                }
            }
        }
        // Never overwrite a skill that is already there.
        let base = name.clone();
        let mut n = 2;
        while self.skills.root().join(&name).exists() {
            name = format!("{base}-{n}");
            n += 1;
        }
        let dir = self.skills.root().join(&name);
        std::fs::create_dir_all(&dir)?;
        let args: serde_json::Map<String, Value> = inputs
            .iter()
            .map(|i| {
                (
                    i.name.clone(),
                    i.examples.last().cloned().unwrap_or(Value::Null),
                )
            })
            .collect();
        let args = Value::Object(args);
        let first = c
            .uses
            .first()
            .map(|u| {
                crate::context::civil_date(u.at)
                    .chars()
                    .take(10)
                    .collect::<String>()
            })
            .unwrap_or_default();
        let last = c
            .uses
            .last()
            .map(|u| {
                crate::context::civil_date(u.at)
                    .chars()
                    .take(10)
                    .collect::<String>()
            })
            .unwrap_or_default();
        let title = name.replace('-', " ");
        let title = format!("{}{}", title[..1].to_uppercase(), &title[1..]);
        let inputs_md: String = if inputs.is_empty() {
            "No inputs.\n".into()
        } else {
            inputs
                .iter()
                .map(|i| {
                    let ex: Vec<String> =
                        i.examples.iter().take(4).map(|e| e.to_string()).collect();
                    format!("- `{}`: for example {}\n", i.name, ex.join(", "))
                })
                .collect()
        };
        let skill_md = format!(
            "---\nname: {name}\ndescription: {}\ntags: [learned]\nlearned:\n  agent: {}\n  status: proposed\n  signature: {}\n  uses: {}\n  first: {first}\n  last: {last}\n---\n\n# {title}\n\nLearned from {} conversations where {} did this:\n\n{}\n\nRun it in one step:\n\n```js\nconst result = await skills.run(\"{name}\", {});\n```\n\n## Inputs\n\n{inputs_md}\nThe script is `skill.js` in this folder.\n",
            quote_yaml(&description),
            agent.id,
            c.signature,
            c.uses.len(),
            c.uses
                .iter()
                .map(|u| u.session.as_str())
                .collect::<HashSet<_>>()
                .len(),
            agent.name,
            asks.iter().take(5).cloned().collect::<Vec<_>>().join("\n"),
            args
        );
        std::fs::write(dir.join("SKILL.md"), skill_md)?;
        std::fs::write(
            dir.join("skill.js"),
            format!(
                "// Learned by Bridge Native from {} uses ({first} to {last}). Inputs: {}.\n{body}\n",
                c.uses.len(),
                if inputs.is_empty() {
                    "none".to_string()
                } else {
                    inputs
                        .iter()
                        .map(|i| format!("args.{}", i.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ),
        )?;
        // Proposed skills stay off until you approve them.
        let mut disabled: Vec<String> = self
            .skills
            .list()
            .iter()
            .filter(|s| !s.enabled)
            .map(|s| s.name.clone())
            .collect();
        disabled.push(name.clone());
        self.skills.set_disabled(&disabled)?;
        let test = self.test_skill(agent, &session, &name, &args).await;
        std::fs::write(
            dir.join("test.json"),
            serde_json::to_string_pretty(&json!({ "args": args, "last": test }))?,
        )?;
        self.memory.commit(&format!(
            "Learner: propose skill `{name}` for {} (used {} times)",
            agent.id,
            c.uses.len()
        ))?;
        self.skills.reindex()?;
        Ok(json!({ "name": name, "agent": agent.id, "uses": c.uses.len(), "test": test }))
    }

    /// The replay test: the skill's script with the inputs of its last use, allowed only to
    /// read and fetch.
    async fn test_skill(
        self: &Arc<Self>,
        agent: &Agent,
        session: &str,
        name: &str,
        args: &Value,
    ) -> Value {
        let (_tx, cancel) = tokio::sync::watch::channel(false);
        let code = format!("return await skills.run({}, {});", json!(name), args);
        let call = format!("learner-test-{}", uuid::Uuid::new_v4().simple());
        let at = crate::journal::now();
        match self
            .run_cell(session, agent, &call, code, &cancel, false, true)
            .await
        {
            Ok(out) => {
                let output: String = out
                    .printed
                    .chars()
                    .chain(out.result.value.clone().unwrap_or_default().chars())
                    .take(400)
                    .collect();
                match out.result.error {
                    None => json!({ "ok": true, "at": at, "output": output }),
                    Some(e) => {
                        json!({ "ok": false, "at": at, "error": e.chars().take(400).collect::<String>() })
                    }
                }
            }
            Err(e) => json!({ "ok": false, "at": at, "error": format!("{e:#}") }),
        }
    }

    /// Merges duplicate beliefs in one scope, in one commit. The model suggests merges when
    /// there are enough beliefs; exact repeats are dropped without it.
    async fn consolidate(
        self: &Arc<Self>,
        scope: &str,
        agent: Option<&Agent>,
    ) -> Result<Option<Value>> {
        let beliefs = self.memory.scope_beliefs(scope);
        if beliefs.len() < 2 {
            return Ok(None);
        }
        let mut gone: HashSet<String> = HashSet::new();
        for (_, drop) in exact_duplicates(&beliefs) {
            self.memory.unstage(scope, &drop)?;
            gone.insert(drop);
        }
        let left: Vec<Belief> = beliefs
            .iter()
            .filter(|b| !gone.contains(&b.subject))
            .cloned()
            .collect();
        let mut merged = 0;
        if left.len() >= 3
            && let Some(agent) = agent
        {
            let session = self.learner_session(&agent.id)?;
            let list: String = left
                .iter()
                .take(80)
                .map(|b| {
                    format!(
                        "- {}: {}\n",
                        b.subject,
                        b.text
                            .replace('\n', " ")
                            .chars()
                            .take(300)
                            .collect::<String>()
                    )
                })
                .collect();
            let prompt = format!(
                "These are saved notes about a user. Find notes that say the same thing, or where one is an older version of another. Do not merge notes that are only related, and do not add facts.\n\n{list}\nReply with JSON only: an array of merges, [{{\"subjects\": [\"a\", \"b\"], \"subject\": \"merged subject\", \"text\": \"one note that keeps every fact\"}}], or [] when nothing should merge."
            );
            if let Ok(reply) = self.llm_once(agent, &session, &prompt, 800).await
                && let Some(v) = json_in(&reply, '[', ']')
                && let Ok(merges) = serde_json::from_value::<Vec<Merge>>(v)
            {
                for m in valid_merges(&left, merges) {
                    let newest = left
                        .iter()
                        .filter(|b| m.subjects.contains(&b.subject))
                        .map(|b| b.observed.clone())
                        .max()
                        .unwrap_or_default();
                    for s in &m.subjects {
                        self.memory.unstage(scope, s)?;
                    }
                    self.memory.stage_replace(&Belief {
                        scope: scope.to_string(),
                        subject: m.subject.trim().to_string(),
                        text: m.text.trim().to_string(),
                        provenance: "agent".into(),
                        observed: newest,
                        source: format!("learner: merged {}", m.subjects.join(", ")),
                    })?;
                    merged += m.subjects.len() - 1;
                }
            }
        }
        let removed = gone.len() + merged;
        if removed == 0 {
            return Ok(None);
        }
        let after = beliefs.len() - removed;
        let label = if scope == "shared" {
            "shared memory".to_string()
        } else {
            format!("{scope}'s memory")
        };
        self.memory.commit(&format!(
            "Learner: consolidate {label} ({} → {after} notes)",
            beliefs.len()
        ))?;
        self.memory.reindex()?;
        Ok(Some(
            json!({ "scope": scope, "before": beliefs.len(), "after": after }),
        ))
    }

    /// The Evolution list: learned skills (proposed or approved) and memory consolidations.
    pub fn learner_list(&self, agent: Option<&str>) -> Result<Value> {
        let mut skills = Vec::new();
        for s in self.skills.list() {
            let Ok(text) = std::fs::read_to_string(s.dir.join("SKILL.md")) else {
                continue;
            };
            let Some(m) = learned_meta(&text) else {
                continue;
            };
            let owner = yaml_str(&m, "agent");
            if agent.is_some_and(|a| a != owner) {
                continue;
            }
            let test: Value = std::fs::read_to_string(s.dir.join("test.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null);
            let script = std::fs::read_to_string(s.dir.join("skill.js")).unwrap_or_default();
            skills.push(json!({
                "name": s.name,
                "description": s.description,
                "agent": owner,
                "status": yaml_str(&m, "status"),
                "uses": yaml_str(&m, "uses").parse::<u64>().unwrap_or(0),
                "first": yaml_str(&m, "first"),
                "last": yaml_str(&m, "last"),
                "test": test["last"],
                "args": test["args"],
                "script": script,
                "commit": self.memory.last_commit_for(&format!("skills/{}", s.name)),
            }));
        }
        let history = if self.memory.history_available {
            self.memory.history(200)?
        } else {
            Vec::new()
        };
        let memory: Vec<Value> = history
            .into_iter()
            .filter(|c| c.message.starts_with("Learner: consolidate"))
            .filter(|c| {
                agent.is_none_or(|a| {
                    c.files.iter().any(|f| {
                        f.starts_with(&format!("agents/{}/", slug(a))) || f.starts_with("shared/")
                    })
                })
            })
            .take(20)
            .map(|c| json!(c))
            .collect();
        let st = read_state(self);
        Ok(json!({
            "skills": skills,
            "memory": memory,
            "lastRun": st["last_run"],
            "lastResult": st["last_result"],
            "running": RUNNING.load(Ordering::SeqCst),
            "nightly": self.config.learner.enabled,
            "hour": self.config.learner.hour,
        }))
    }

    fn learned_dir(&self, name: &str) -> Result<(PathBuf, String)> {
        let s = self.skills.get(name)?;
        let text = std::fs::read_to_string(s.dir.join("SKILL.md"))?;
        if learned_meta(&text).is_none() {
            bail!("`{name}` wasn't made by the learner");
        }
        Ok((s.dir, text))
    }

    /// Switches a proposed skill on.
    pub fn learner_approve(&self, name: &str) -> Result<Value> {
        let (dir, text) = self.learned_dir(name)?;
        std::fs::write(
            dir.join("SKILL.md"),
            text.replacen("status: proposed", "status: approved", 1),
        )?;
        let disabled: Vec<String> = self
            .skills
            .list()
            .iter()
            .filter(|s| !s.enabled && s.name != name)
            .map(|s| s.name.clone())
            .collect();
        self.skills.set_disabled(&disabled)?;
        self.memory
            .commit(&format!("Learner: approve skill `{name}`"))?;
        Ok(json!({ "ok": true }))
    }

    /// Takes a learned skill back: removes it, and never proposes the same step again.
    pub fn learner_remove(&self, name: &str) -> Result<Value> {
        let (dir, text) = self.learned_dir(name)?;
        if let Some(m) = learned_meta(&text) {
            let path = self.skills.root().join(".learner-rejected");
            let mut list = self.rejected_signatures();
            list.push(yaml_str(&m, "signature"));
            std::fs::write(path, list.join("\n") + "\n")?;
        }
        std::fs::remove_dir_all(&dir).context("remove the skill's folder")?;
        let disabled: Vec<String> = self
            .skills
            .list()
            .iter()
            .filter(|s| !s.enabled)
            .map(|s| s.name.clone())
            .collect();
        self.skills.set_disabled(&disabled)?;
        self.memory
            .commit(&format!("Learner: remove skill `{name}`"))?;
        self.skills.reindex()?;
        Ok(json!({ "ok": true }))
    }

    /// Runs a learned skill's replay test again.
    pub async fn learner_test(self: &Arc<Self>, name: &str) -> Result<Value> {
        let (dir, text) = self.learned_dir(name)?;
        let m = learned_meta(&text).context("not a learned skill")?;
        let agent = self.agent(&yaml_str(&m, "agent"))?;
        let mut t: Value = std::fs::read_to_string(dir.join("test.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!({ "args": {} }));
        let session = self.learner_session(&agent.id)?;
        let result = self
            .test_skill(&agent, &session, name, &t["args"].clone())
            .await;
        t["last"] = result.clone();
        std::fs::write(dir.join("test.json"), serde_json::to_string_pretty(&t)?)?;
        self.memory
            .commit(&format!("Learner: test skill `{name}`"))?;
        Ok(result)
    }

    /// Starts the nightly pass when it is due (called from the scheduler's loop).
    pub fn learner_tick(self: &Arc<Self>, now: i64) {
        let cfg = &self.config.learner;
        if !cfg.enabled || RUNNING.load(Ordering::SeqCst) {
            return;
        }
        let tz = crate::schedule::zone(self.config.timezone.as_deref());
        let Ok(t) = jiff::Timestamp::from_millisecond(now) else {
            return;
        };
        let z = t.to_zoned_datetime(tz.clone());
        if z.hour() < cfg.hour as i8 {
            return;
        }
        let today = z.date().to_string();
        let st = read_state(self);
        let last_day = st["last_run"]
            .as_i64()
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
            .map(|t| t.to_zoned_datetime(tz).date().to_string());
        if last_day.as_deref() == Some(today.as_str()) {
            return;
        }
        // Mark the day first, so a failing pass doesn't retry every few seconds.
        let mut st = st;
        st["last_run"] = json!(now);
        write_state(self, &st);
        let engine = self.clone();
        tokio::spawn(async move {
            if let Err(e) = engine.learn(None).await {
                eprintln!("learner: {e:#}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(session: &str, turn: i64, ask: &str, code: &str) -> Step {
        Step {
            session: session.into(),
            turn,
            ask: ask.into(),
            code: code.into(),
            at: turn,
        }
    }

    #[test]
    fn shapes_ignore_literals_comments_and_spacing() {
        let a = parse_code(
            "// weather\nconst r = await web.fetch(\"https://wttr.in/Perth?format=3\");\nprint(r.text.slice(0, 200))",
        );
        let b = parse_code(
            "const r =   await web.fetch('https://wttr.in/London?format=3'); /* x */ print(r.text.slice(0, 120))",
        );
        assert_eq!(a.shape.replace(' ', ""), b.shape.replace(' ', ""));
        assert_eq!(a.lits.len(), 3);
        assert_eq!(a.lits[1], Lit::Num("0".into()));
        let t = parse_code("print(`${x} items`)");
        assert!(t.lits.is_empty());
    }

    #[test]
    fn only_steps_that_do_something_are_learned() {
        assert!(!worth_learning("print(await help('desktop'))"));
        assert!(!worth_learning(
            "const r = await desktop.snapshot(); print(r.view)"
        ));
        assert!(!worth_learning(
            "const r = await web.fetch('https://wttr.in/Perth?format=3'); print(r.text)"
        ));
        assert!(worth_learning(
            "const r = await web.fetch('https://wttr.in/Perth?format=3'); await fs.write('w.txt', r.text)"
        ));
        assert!(!worth_learning(
            "const out = await sh('df -h /'); print(out.stdout)"
        ));
        assert!(worth_learning(
            "const out = await sh('df -h /');\nconst lines = out.stdout.trim().split('\\n').slice(1);\nprint(lines.map((l) => l.split(/\\s+/)[4]).join(', '))"
        ));
        assert!(!worth_learning(
            "await skills.run('weather', {city: 'Perth'})"
        ));
    }

    #[test]
    fn repeated_steps_become_scripts_with_inputs() {
        let steps = vec![
            step(
                "s1",
                1,
                "weather in Perth?",
                "const r = await web.fetch(\"https://wttr.in/Perth?format=3\");\nawait fs.write(\"weather.txt\", r.text)",
            ),
            step(
                "s1",
                1,
                "weather in Perth?",
                "const r = await web.fetch(\"https://wttr.in/Perth?format=3\");\nawait fs.write(\"weather.txt\", r.text)",
            ),
            step(
                "s2",
                5,
                "what's the weather in London",
                "const r = await web.fetch('https://wttr.in/London?format=3');\nawait fs.write(\"weather.txt\", r.text)",
            ),
            step("s3", 9, "hi", "print(await help('web'))"),
            step("s3", 9, "hi", "const x = await fs.read('a.txt'); print(x)"),
        ];
        let found = repeated(&steps, 2);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].uses.len(),
            2,
            "a retry in the same turn counts once"
        );
        let (body, inputs) = parameterize(&found[0]);
        assert_eq!(
            body,
            "const r = await web.fetch(`https://wttr.in/${args.input1}?format=3`);\nawait fs.write(\"weather.txt\", r.text)"
        );
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].examples, vec![json!("Perth"), json!("London")]);
        assert_eq!(
            rename_input(&body, "input1", "city"),
            body.replace("args.input1", "args.city")
        );
        assert_eq!(fallback_name(&found[0]), "weather");
        // One conversation isn't enough, unless the step came up in three turns.
        assert!(repeated(&steps[..2], 2).is_empty());
        let three = vec![
            step(
                "s1",
                1,
                "a",
                "const o = await sh('df -h /home'); await fs.write('df.txt', o.stdout)",
            ),
            step(
                "s1",
                2,
                "b",
                "const o = await sh('df -h /tmp'); await fs.write('df.txt', o.stdout)",
            ),
            step(
                "s1",
                3,
                "c",
                "const o = await sh('df -h /'); await fs.write('df.txt', o.stdout)",
            ),
        ];
        assert_eq!(repeated(&three, 2).len(), 1);
    }

    #[test]
    fn numbers_and_constant_literals() {
        let c = Candidate {
            signature: "abc123def456".into(),
            uses: vec![
                step(
                    "a",
                    1,
                    "top 5 stories",
                    "const r = await web.fetch('https://hn.example/top'); print(r.text.slice(0, 5))",
                ),
                step(
                    "b",
                    2,
                    "top 9 stories",
                    "const r = await web.fetch('https://hn.example/top'); print(r.text.slice(0, 9))",
                ),
            ],
        };
        let (body, inputs) = parameterize(&c);
        assert_eq!(
            body,
            "const r = await web.fetch('https://hn.example/top'); print(r.text.slice(0, args.input1))"
        );
        assert_eq!(inputs[0].examples, vec![json!(5.0), json!(9.0)]);
        assert_eq!(fallback_name(&c), "top-stories");
    }

    fn belief(subject: &str, text: &str, observed: &str) -> Belief {
        Belief {
            scope: "shared".into(),
            subject: subject.into(),
            text: text.into(),
            provenance: "you".into(),
            observed: observed.into(),
            source: String::new(),
        }
    }

    #[test]
    fn duplicates_and_merges_are_checked() {
        let bs = vec![
            belief("coffee", "Likes flat whites.", "2026-11-01"),
            belief("coffee order", "likes flat whites", "2026-12-01"),
            belief("city", "Lives in Perth.", "2026-11-01"),
            belief("home", "Lives in Perth, WA.", "2026-11-02"),
        ];
        assert_eq!(
            exact_duplicates(&bs),
            vec![("coffee order".into(), "coffee".into())]
        );
        let merges = vec![
            Merge {
                subjects: vec!["city".into(), "home".into()],
                subject: "home city".into(),
                text: "Lives in Perth, WA.".into(),
            },
            Merge {
                subjects: vec!["city".into(), "coffee".into()],
                subject: "x".into(),
                text: "y".into(),
            },
            Merge {
                subjects: vec!["nope".into(), "home".into()],
                subject: "x".into(),
                text: "y".into(),
            },
            Merge {
                subjects: vec!["coffee".into()],
                subject: "x".into(),
                text: "y".into(),
            },
        ];
        let ok = valid_merges(&bs, merges);
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].subject, "home city");
    }
}
