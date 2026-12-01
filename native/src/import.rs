//! Import from Hermes and OpenClaw: personas (as agents), memory, skills and MCP servers.
//!
//! Nothing is overwritten. Agents, skills, saved facts and MCP servers that already exist keep
//! their current version. Memory and skills land in one commit of the memory repository, so a
//! whole import can be undone from Bridge (Settings → Memory → History). Scheduled jobs come
//! with routines.

use crate::engine::{Engine, default_workspace};
use crate::journal::Agent;
use crate::mcp::{self, Server};
use crate::memory::{Belief, PROFILE_TOKENS, slug};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Default, Debug)]
pub struct Report {
    pub agents: Vec<String>,
    pub skills: usize,
    pub beliefs: usize,
    pub profile_lines: usize,
    pub mcp: Vec<String>,
    pub routines: Vec<String>,
    pub notes: Vec<String>,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "Agents: {}",
            if self.agents.is_empty() {
                "none new".into()
            } else {
                self.agents.join(", ")
            }
        )?;
        writeln!(f, "Skills: {} new", self.skills)?;
        writeln!(
            f,
            "Memory: {} saved facts, {} lines added to user.md",
            self.beliefs, self.profile_lines
        )?;
        writeln!(
            f,
            "MCP servers: {}",
            if self.mcp.is_empty() {
                "none new".into()
            } else {
                self.mcp.join(", ")
            }
        )?;
        writeln!(
            f,
            "Routines: {}",
            if self.routines.is_empty() {
                "none new".into()
            } else {
                self.routines.join(", ")
            }
        )?;
        for n in &self.notes {
            writeln!(f, "Note: {n}")?;
        }
        Ok(())
    }
}

struct Importer<'a> {
    engine: &'a Engine,
    source: &'static str,
    report: Report,
    profile: Vec<String>,
}

/// Hermes memory files hold entries separated by lines containing only `§`.
fn entries(text: &str) -> Vec<String> {
    let sep = if text.contains("\n§") { "§" } else { "\n\n" };
    text.split(sep)
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty() && !e.starts_with("# ") || e.lines().count() > 1)
        .filter(|e| e.chars().any(|c| c.is_alphanumeric()))
        .collect()
}

fn subject_of(entry: &str) -> String {
    let first = entry
        .lines()
        .map(|l| l.trim_start_matches(['#', '-', '*', ' ']).trim())
        .find(|l| !l.is_empty())
        .unwrap_or("note");
    first
        .split_whitespace()
        .take(7)
        .collect::<Vec<_>>()
        .join(" ")
}

impl<'a> Importer<'a> {
    fn new(engine: &'a Engine, source: &'static str) -> Self {
        let profile: Vec<String> = engine
            .memory
            .profile()
            .lines()
            .map(String::from)
            .filter(|l| !l.trim().is_empty())
            .collect();
        Importer {
            engine,
            source,
            report: Report::default(),
            profile,
        }
    }

    fn today(&self) -> String {
        crate::context::civil_date(crate::journal::now())[..10].to_string()
    }

    /// Adds facts about the user to user.md while it fits; the rest become shared beliefs.
    fn about_user(&mut self, text: &str) -> Result<()> {
        for e in entries(text) {
            let line = format!("- {}", e.split_whitespace().collect::<Vec<_>>().join(" "));
            let norm = |s: &str| {
                s.to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            };
            if self.profile.iter().any(|l| norm(l) == norm(&line)) {
                continue;
            }
            let next = format!("{}\n{line}", self.profile.join("\n"));
            if crate::context::tokens(&next) <= PROFILE_TOKENS && line.len() <= 400 {
                self.profile.push(line);
                self.report.profile_lines += 1;
            } else {
                self.belief("shared", &format!("About you: {}", subject_of(&e)), &e)?;
            }
        }
        Ok(())
    }

    fn belief(&mut self, scope: &str, subject: &str, text: &str) -> Result<()> {
        // Already imported (or saved since): same text in the same scope.
        if self
            .engine
            .memory
            .list(scope)
            .iter()
            .any(|b| b.scope == scope && b.text.trim() == text.trim())
        {
            return Ok(());
        }
        let mut subject = subject.to_string();
        for n in 2..50 {
            if self.engine.memory.read(scope, &subject).is_none() {
                break;
            }
            subject = format!(
                "{} ({n})",
                subject.trim_end_matches(|c: char| c == ')'
                    || c.is_ascii_digit()
                    || c == '('
                    || c == ' ')
            );
        }
        let b = Belief {
            scope: scope.to_string(),
            subject,
            text: text.trim().to_string(),
            provenance: format!("imported from {}", self.source),
            observed: self.today(),
            source: self.source.to_string(),
        };
        if self.engine.memory.stage(&b)? {
            self.report.beliefs += 1;
        }
        Ok(())
    }

    fn memory_file(&mut self, scope: &str, path: &Path) -> Result<()> {
        if let Ok(text) = std::fs::read_to_string(path) {
            for e in entries(&text) {
                self.belief(scope, &subject_of(&e), &e)?;
            }
        }
        Ok(())
    }

    fn skills_from(&mut self, root: &Path) -> Result<()> {
        if !root.exists() {
            return Ok(());
        }
        for e in ignore::WalkBuilder::new(root)
            .hidden(false)
            .build()
            .flatten()
        {
            if e.file_name() != "SKILL.md" {
                continue;
            }
            let dir = e.path().parent().unwrap();
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let (name, ..) = crate::skills::front_matter(&text);
            let folder = dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let name = name
                .filter(|n| crate::skills::valid_name(n))
                .unwrap_or(folder);
            if crate::skills::valid_name(&name) && self.engine.skills.install(dir, &name)? {
                self.report.skills += 1;
            }
        }
        Ok(())
    }

    /// Creates an agent with a persona, unless one with that id exists.
    fn agent(&mut self, id: &str, name: &str, persona: &str) -> Result<()> {
        let id = slug(id);
        if id.is_empty() || self.engine.journal.agent(&id).is_ok() {
            return Ok(());
        }
        let model = self
            .engine
            .config
            .agents
            .first()
            .map(|a| a.model.clone())
            .or_else(|| {
                self.engine
                    .journal
                    .agents()
                    .ok()?
                    .first()
                    .map(|a| a.model.clone())
            })
            .context("no model configured to give imported agents")?;
        self.engine.journal.upsert_agent(&Agent {
            id: id.clone(),
            name: name.to_string(),
            model,
            workspace: default_workspace(&id).to_string_lossy().to_string(),
            persona: persona.trim().to_string(),
            meta: json!({ "description": format!("Imported from {}", self.source) }),
        })?;
        self.engine
            .memory
            .stage_file(&format!("agents/{id}/persona.md"), persona)?;
        self.report.agents.push(format!("{name} ({id})"));
        Ok(())
    }

    /// The default agent takes the main persona when it has none yet.
    fn main_persona(
        &mut self,
        persona: &str,
        fallback_id: &str,
        fallback_name: &str,
    ) -> Result<()> {
        if persona.trim().is_empty() {
            return Ok(());
        }
        let default = self
            .engine
            .journal
            .agents()?
            .into_iter()
            .find(|a| a.id == "default");
        if let Some(a) = &default
            && self.engine.agent(&a.id)?.persona.trim() == persona.trim()
        {
            return Ok(()); // imported before
        }
        match default {
            Some(a) if self.engine.agent(&a.id)?.persona.trim().is_empty() => {
                self.engine.journal.upsert_agent(&Agent {
                    persona: persona.trim().into(),
                    ..a
                })?;
                self.engine
                    .memory
                    .stage_file("agents/default/persona.md", persona)?;
                self.report.notes.push(format!(
                    "The default agent now uses your {} persona.",
                    self.source
                ));
                Ok(())
            }
            _ => self.agent(fallback_id, fallback_name, persona),
        }
    }

    fn mcp_server(&mut self, name: &str, s: Server) -> Result<()> {
        if !mcp::valid_name(name) {
            self.report
                .notes
                .push(format!("Skipped MCP server `{name}`: unsupported name."));
            return Ok(());
        }
        let home = &self.engine.config.home;
        let mut config = mcp::load(home)?;
        if config.servers.contains_key(name) {
            return Ok(());
        }
        if s.auth.as_deref() == Some("oauth") {
            self.report.notes.push(format!(
                "Sign in to `{name}` once with `bridge mcp login {name}`."
            ));
        }
        config.servers.insert(name.to_string(), s);
        mcp::save(home, &config)?;
        self.report.mcp.push(name.to_string());
        Ok(())
    }

    fn finish(mut self) -> Result<Report> {
        if self.report.profile_lines > 0 {
            self.engine
                .memory
                .stage_file("user.md", &self.profile.join("\n"))?;
        }
        self.engine
            .memory
            .commit(&format!("Import from {}", self.source))?;
        self.engine.memory.reindex()?;
        self.engine.skills.reindex()?;
        // Keep agent rows in step with personas written to the repository.
        for a in self.engine.journal.agents()? {
            if let Some(p) = self.engine.memory.persona(&a.id)
                && p != a.persona
            {
                self.engine
                    .journal
                    .upsert_agent(&Agent { persona: p, ..a })?;
            }
        }
        self.report.notes.retain(|n| !n.is_empty());
        Ok(self.report)
    }
}

fn yaml_str(v: &serde_yaml_ng::Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(String::from)
}

fn yaml_map(v: &serde_yaml_ng::Value, k: &str) -> std::collections::BTreeMap<String, String> {
    v.get(k)
        .and_then(|m| m.as_mapping())
        .map(|m| {
            m.iter()
                .filter_map(|(a, b)| {
                    let val = match b {
                        serde_yaml_ng::Value::String(s) => s.clone(),
                        serde_yaml_ng::Value::Number(n) => n.to_string(),
                        serde_yaml_ng::Value::Bool(x) => x.to_string(),
                        _ => return None,
                    };
                    Some((a.as_str()?.to_string(), val))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Hermes `mcp_servers` entry → mcp.toml server.
fn hermes_server(v: &serde_yaml_ng::Value) -> Server {
    Server {
        command: yaml_str(v, "command"),
        args: v
            .get("args")
            .and_then(|a| a.as_sequence())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        env: yaml_map(v, "env"),
        url: yaml_str(v, "url"),
        headers: yaml_map(v, "headers"),
        auth: yaml_str(v, "auth").filter(|a| a == "oauth"),
        enabled: v.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true),
        // Local servers you set up yourself are trusted; remote services' results are not.
        trusted: yaml_str(v, "command").is_some(),
        tools: v
            .get("tools")
            .and_then(|t| t.get("include"))
            .and_then(|a| a.as_sequence())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default(),
        redirect_port: v
            .get("oauth")
            .and_then(|o| o.get("redirect_port"))
            .and_then(|p| p.as_u64())
            .map(|p| p as u16),
        timeout: v.get("timeout").and_then(|t| t.as_u64()),
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

pub fn hermes(engine: &Engine, root: Option<PathBuf>) -> Result<Report> {
    let root = root
        .or_else(|| std::env::var_os("HERMES_HOME").map(PathBuf::from))
        .or_else(|| dirs::home_dir().map(|h| h.join(".hermes")))
        .context("no home directory")?;
    if !root.join("config.yaml").exists() && !root.join("SOUL.md").exists() {
        bail!("no Hermes installation found at {}", root.display());
    }
    let mut im = Importer::new(engine, "Hermes");
    im.main_persona(&read(&root.join("SOUL.md")), "hermes", "Hermes")?;
    im.about_user(&read(&root.join("memories/USER.md")))?;
    im.memory_file("shared", &root.join("memories/MEMORY.md"))?;
    im.skills_from(&root.join("skills"))?;
    if let Ok(entries) = std::fs::read_dir(root.join("profiles")) {
        for e in entries.flatten() {
            let dir = e.path();
            if !dir.is_dir() {
                continue;
            }
            let id = e.file_name().to_string_lossy().to_string();
            if id.starts_with('.') {
                continue; // Hermes keeps removed profiles in `.deleted`
            }
            let meta: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&read(&dir.join("profile.yaml"))).unwrap_or_default();
            let name = yaml_str(&meta, "display_name")
                .or_else(|| yaml_str(&meta, "name"))
                .unwrap_or_else(|| id.clone());
            im.agent(&id, &name, &read(&dir.join("SOUL.md")))?;
            im.about_user(&read(&dir.join("memories/USER.md")))?;
            im.memory_file(&slug(&id), &dir.join("memories/MEMORY.md"))?;
            im.skills_from(&dir.join("skills"))?;
        }
    }
    let config: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&read(&root.join("config.yaml"))).unwrap_or_default();
    if let Some(servers) = config.get("mcp_servers").and_then(|m| m.as_mapping()) {
        for (k, v) in servers {
            if let Some(name) = k.as_str() {
                im.mcp_server(name, hermes_server(v))?;
            }
        }
    }
    let running = hermes_running(&root);
    let default_agent = if engine
        .agent("default")
        .map(|a| a.persona.contains(read(&root.join("SOUL.md")).trim()))
        .unwrap_or(false)
    {
        "default".to_string()
    } else if engine.journal.agent("hermes").is_ok() {
        "hermes".to_string()
    } else {
        "default".to_string()
    };
    let tz = yaml_str(&config, "timezone");
    let mut jobs = vec![(default_agent, root.join("cron/jobs.json"))];
    if let Ok(entries) = std::fs::read_dir(root.join("profiles")) {
        for e in entries.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !id.starts_with('.') {
                jobs.push((slug(&id), e.path().join("cron/jobs.json")));
            }
        }
    }
    for (agent, path) in jobs {
        hermes_jobs(&mut im, &root, &agent, &path, tz.as_deref(), running)?;
    }
    if running && !im.report.routines.is_empty() {
        im.report.notes.push("Hermes is still running, so its scheduled jobs were imported paused to avoid running twice. Turn them on in Bridge (Settings → Routines & tasks) once Hermes is off.".into());
    }
    im.finish()
}

fn hermes_running(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("gateway.pid")) else {
        return false;
    };
    let pid = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["pid"].as_u64())
        .or_else(|| text.trim().parse().ok());
    pid.is_some_and(|p| Path::new(&format!("/proc/{p}")).exists())
}

/// JavaScript that runs a Hermes job script and returns its output (empty output stays quiet).
fn script_runner(root: &Path, script: &str) -> String {
    let path = if Path::new(script).is_absolute() {
        PathBuf::from(script)
    } else if let Some(rest) = script.strip_prefix("~/") {
        dirs::home_dir().unwrap_or_default().join(rest)
    } else {
        root.join("scripts").join(script)
    };
    let p = path.display().to_string().replace('\'', "'\\''");
    let cmd = match path.extension().and_then(|x| x.to_str()) {
        Some("py") => format!("python3 '{p}'"),
        Some("sh") | Some("bash") => format!("bash '{p}'"),
        Some("js") | Some("mjs") => format!("node '{p}'"),
        _ => format!("'{p}'"),
    };
    format!(
        "// Imported from Hermes: runs {} and reports its output.\nconst r = sh({}, {{ timeout: 600 }});\nif (r.code !== 0) throw new Error((r.err || r.out).trim() || `exit ${{r.code}}`);\nreturn r.out.trim();\n",
        path.display(),
        serde_json::to_string(&cmd).unwrap()
    )
}

fn hermes_jobs(
    im: &mut Importer,
    root: &Path,
    agent: &str,
    path: &Path,
    tz: Option<&str>,
    hermes_running: bool,
) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let doc: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let jobs = doc["jobs"]
        .as_array()
        .or(doc.as_array())
        .cloned()
        .unwrap_or_default();
    let engine = im.engine;
    let agent = if engine.journal.agent(agent).is_ok() {
        agent.to_string()
    } else {
        "default".to_string()
    };
    for j in jobs {
        let name = j["name"].as_str().unwrap_or("Hermes job").to_string();
        if engine
            .routines
            .list()
            .iter()
            .any(|r| r.name == name && r.agent == agent)
        {
            continue;
        }
        let sched = &j["schedule"];
        let when = match sched["kind"].as_str() {
            Some("interval") => {
                format!("every {} minutes", sched["minutes"].as_u64().unwrap_or(60))
            }
            Some("cron") => sched["expr"].as_str().unwrap_or("").to_string(),
            Some("once") => {
                let at = sched["run_at"].as_str().unwrap_or("");
                match at.parse::<jiff::Timestamp>() {
                    Ok(t) if t.as_millisecond() > crate::journal::now() => {
                        let z = t.to_zoned_datetime(crate::schedule::zone(
                            j["timezone"].as_str().or(tz),
                        ));
                        format!(
                            "{} {:02}:{:02}",
                            z.date(),
                            z.datetime().hour(),
                            z.datetime().minute()
                        )
                    }
                    _ => continue, // already happened
                }
            }
            _ => {
                im.report.notes.push(format!(
                    "Skipped the Hermes job \"{name}\": unknown schedule."
                ));
                continue;
            }
        };
        let mut prompt = j["prompt"].as_str().unwrap_or("").trim().to_string();
        let skills: Vec<String> = j["skills"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if !skills.is_empty() && !prompt.is_empty() {
            prompt = format!(
                "Use the skill{} {} (skills.read).\n\n{prompt}",
                if skills.len() > 1 { "s" } else { "" },
                skills.join(", ")
            );
        }
        let script = j["script"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| script_runner(root, s));
        let no_agent = j["no_agent"].as_bool().unwrap_or(false);
        let mut watch = None;
        let mut routine_script = String::new();
        match (script, no_agent) {
            (Some(s), true) => routine_script = s,
            (Some(s), false) => {
                watch = Some(crate::routines::Watch {
                    check: Some(s),
                    ..Default::default()
                })
            }
            (None, _) => {}
        }
        if let Some(url) = j["monitor_url"].as_str() {
            watch = Some(crate::routines::Watch {
                url: Some(url.to_string()),
                ..Default::default()
            });
        }
        if prompt.is_empty() && routine_script.is_empty() {
            im.report
                .notes
                .push(format!("Skipped the Hermes job \"{name}\": nothing to do."));
            continue;
        }
        let r = crate::routines::Routine {
            id: String::new(),
            name: name.clone(),
            agent: agent.clone(),
            when,
            timezone: j["timezone"]
                .as_str()
                .map(String::from)
                .or(tz.map(String::from)),
            prompt,
            script: routine_script,
            watch,
            enabled: j["enabled"].as_bool().unwrap_or(true) && !hermes_running,
            // Hermes ran your scripts as you; keep them working (sudo, docker…).
            trusted: j["script"].as_str().is_some_and(|s| !s.is_empty()),
        };
        match engine.routines.save(r, "imported from Hermes") {
            Ok(_) => im.report.routines.push(name.clone()),
            Err(e) => im
                .report
                .notes
                .push(format!("Skipped the Hermes job \"{name}\": {e:#}")),
        }
        if j["deliver"]
            .as_str()
            .is_some_and(|d| d.starts_with("telegram"))
        {
            im.report.notes.push(format!("\"{name}\" delivered to Telegram in Hermes; in Bridge Native its results go to its conversation in Bridge."));
        }
    }
    Ok(())
}

pub fn openclaw(engine: &Engine, root: Option<PathBuf>) -> Result<Report> {
    let root = root
        .or_else(|| dirs::home_dir().map(|h| h.join(".openclaw")))
        .context("no home directory")?;
    let config: Value = serde_json::from_str(&read(&root.join("openclaw.json")))
        .with_context(|| format!("no OpenClaw installation found at {}", root.display()))?;
    let mut im = Importer::new(engine, "OpenClaw");
    let list = config["agents"]["list"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let ids: Vec<Value> = if list.is_empty() {
        vec![json!({"id": "main"})]
    } else {
        list
    };
    for a in ids {
        let id = a["id"].as_str().unwrap_or("main").to_string();
        let ws = a["workspace"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                root.join(if id == "main" {
                    "workspace".to_string()
                } else {
                    format!("workspace-{id}")
                })
            });
        let persona = [read(&ws.join("IDENTITY.md")), read(&ws.join("SOUL.md"))]
            .iter()
            .filter(|t| !t.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        let name = a["name"]
            .as_str()
            .unwrap_or(if id == "main" { "OpenClaw" } else { &id })
            .to_string();
        if id == "main" {
            im.main_persona(&persona, "openclaw", "OpenClaw")?;
        } else {
            im.agent(&id, &name, &persona)?;
        }
        let scope = if id == "main" {
            "shared".to_string()
        } else {
            slug(&id)
        };
        im.about_user(&read(&ws.join("USER.md")))?;
        im.memory_file(&scope, &ws.join("MEMORY.md"))?;
        if let Ok(days) = std::fs::read_dir(ws.join("memory")) {
            for d in days.flatten() {
                let p = d.path();
                if p.extension().is_some_and(|x| x == "md") {
                    let day = p.file_stem().unwrap().to_string_lossy().to_string();
                    let text = read(&p);
                    if !text.trim().is_empty() {
                        im.belief(&scope, &format!("OpenClaw notes {day}"), &text)?;
                    }
                }
            }
        }
        im.skills_from(&ws.join("skills"))?;
    }
    im.skills_from(&root.join("plugin-skills"))?;
    if let Some(servers) = config["mcp"]["servers"].as_object() {
        for (name, v) in servers {
            let s = Server {
                command: v["command"].as_str().map(String::from),
                args: v["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                env: v["env"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                            .collect()
                    })
                    .unwrap_or_default(),
                url: v["url"].as_str().map(String::from),
                headers: v["headers"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                            .collect()
                    })
                    .unwrap_or_default(),
                auth: (v["auth"].as_str() == Some("oauth") || v["oauth"].is_object())
                    .then(|| "oauth".to_string()),
                enabled: v["enabled"].as_bool().unwrap_or(true),
                trusted: v["command"].is_string(),
                tools: vec![],
                redirect_port: None,
                timeout: v["timeout"]
                    .as_u64()
                    .map(|t| if t > 1000 { t / 1000 } else { t }),
            };
            im.mcp_server(name, s)?;
        }
    }
    im.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hermes_entries_split_on_section_marks() {
        let e =
            entries("First fact about the host.\n§\nUser prefers dark mode\nin every app.\n§\n");
        assert_eq!(e.len(), 2);
        assert_eq!(subject_of(&e[1]), "User prefers dark mode");
    }
}
