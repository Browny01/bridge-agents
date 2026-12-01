//! Host functions available to code cells. Each one is checked by the gate (scope), the policy
//! (effect class), taint and approvals before it runs.

use crate::approvals::{Approvals, Wait};
use crate::checkpoint::Checkpoints;
use crate::gate::Gate;
use crate::journal::Journal;
use crate::mcp::Hub;
use crate::memory::{Belief, Memory};
use crate::policy::{Decision, Effect, Policy};
use crate::sandbox;
use crate::secrets::{self, Vault};
use crate::skills::Skills;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Text longer than this is returned to cells in full, but printed output beyond
/// `PRINT_LIMIT` is replaced by a handle when it goes back to the model.
pub const PRINT_LIMIT: usize = 6_000;

/// What a cell needs to ask permission and to be undone.
pub struct Effects {
    pub home: PathBuf,
    pub agent: String,
    /// The tool call this cell answers; names its checkpoint.
    pub call: String,
    pub approvals: Arc<Approvals>,
    pub cancel: watch::Receiver<bool>,
    pub paused: Arc<AtomicU64>,
    pub memory: Arc<Memory>,
    pub skills: Arc<Skills>,
    pub mcp: Arc<Hub>,
    /// Routines are managed through the engine (scheduling lives there).
    pub routines: Option<Arc<crate::engine::Engine>>,
    pub llm: Option<LlmFn>,
    /// A trusted routine script of yours: shell commands skip the OS sandbox.
    pub unsandboxed: bool,
}

/// One model call from inside a cell: `(prompt, max_tokens) -> text`.
pub type LlmFn = Arc<dyn Fn(&str, u32) -> Result<String, String> + Send + Sync>;

pub struct CellHost {
    pub journal: Arc<Journal>,
    pub session: String,
    pub gate: Gate,
    pub printed: RefCell<String>,
    pub fx: Effects,
    /// Untrusted content (web pages, search results, responses) has entered this conversation.
    pub tainted: Cell<bool>,
    /// The checkpoint taken before this cell's first change, if any.
    pub checkpoint: RefCell<Option<String>>,
    vault: RefCell<Option<Vault>>,
    http: reqwest::blocking::Client,
}

pub const API_INDEX: &str = r#"fs.read(path, {from?, lines?}) → string            fs.write(path, text)            fs.edit(path, old, new, {all?}) → string
fs.list(dir?) → string[]                            fs.find(glob, {path?}) → string[]   fs.grep(regex, {path?, glob?}) → {file,line,text}[]
sh(cmd, {cwd?, timeout?, env?}) → {code, out, err}  py(code) → {code, out, err}     web.search(query) → {title,url,snippet}[]
web.fetch(url) → {status, url, title, text}         web.request({url, method?, headers?, body?, json?}) → {status, body}
secret(name) → placeholder usable in web.request headers/body and sh env; the value is never visible
memory.search(query) → {subject,text,shared}[]   memory.read(subject) → string|null   memory.forget(subject)
memory.save(subject, text, {shared?}) (replaces that subject)   memory.profile() → user.md   memory.profile(text) (replaces it)
skills.search(query) → {name,description}[]   skills.read(name) → {dir, instructions, files} (run its scripts from dir)
mcp.tools(server) → {name,params,description}[]   then call one: use("github").create_issue({title: "x"}) or mcp.call(server, tool, args)
py(code, {deps?}) installs deps with uv when given
routines.create({name, when, prompt?, script?, watch?}) runs work later or on change ("every weekday at 9am", "every 30 minutes", "tomorrow at 3pm", cron); watch: {url} | {file} | {check: "js returning something to fire"} | {webhook: true}
routines.list() · routines.update(id, fields) · routines.delete(id) · routines.run(id) · routines.preview(when)
llm(prompt, {maxTokens?}) → string: one model call, for judgement inside routine scripts
expand(handle, {from?, lines?}) → string            store(key, value) / load(key)  (kept for this conversation)
help(name?) → string        print(...values)
Writes are checkpointed (the user can undo them). POST/PUT/DELETE requests may wait for the user's approval or an undo window."#;

impl CellHost {
    pub fn new(
        journal: Arc<Journal>,
        session: String,
        gate: Gate,
        fx: Effects,
        tainted: bool,
    ) -> CellHost {
        let http = reqwest::blocking::Client::builder()
            .user_agent("Mozilla/5.0 (compatible; bridge-native)")
            .timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        CellHost {
            journal,
            session,
            gate,
            printed: RefCell::new(String::new()),
            fx,
            tainted: Cell::new(tainted),
            checkpoint: RefCell::new(None),
            vault: RefCell::new(None),
            http,
        }
    }

    fn taint(&self, source: &str) {
        if !self.tainted.replace(true) {
            let _ = self.journal.append(
                &self.session,
                "session.tainted",
                json!({ "source": source }),
            );
        }
    }

    fn vault(&self) -> Result<Vault> {
        if self.vault.borrow().is_none() {
            *self.vault.borrow_mut() = Some(secrets::load(&self.fx.home)?);
        }
        Ok(self.vault.borrow().clone().unwrap_or_default())
    }

    /// Takes the pre-change checkpoint the first time this cell changes anything.
    fn checkpoint(&self) {
        if self.checkpoint.borrow().is_some() {
            return;
        }
        let cp = Checkpoints::new(&self.fx.home, &self.fx.agent, &self.gate.workspace);
        let id = cp
            .take(&format!("before {}", self.fx.call))
            .unwrap_or_default();
        *self.checkpoint.borrow_mut() = Some(id);
    }

    /// The policy decision for an effect, after taint and your approvals. Errors mean "refused".
    fn authorize(&self, effect: Effect, target: &str, title: &str) -> Result<Decision> {
        let policy = match Policy::load(&self.fx.home) {
            Ok(p) => p,
            Err(_) if effect == Effect::Read => return Ok(Decision::Allow),
            Err(e) => bail!("{e:#}. Only reads are allowed until policy.toml is fixed."),
        };
        let mut decision = policy.decide(&self.fx.agent, effect, target);
        let mut reason = String::new();
        let tainted = self.tainted.get();
        if tainted
            && matches!(
                effect,
                Effect::Send | Effect::Secret | Effect::Memory | Effect::Tool | Effect::Routine
            )
            && decision < Decision::Ask
        {
            decision = Decision::Ask;
            reason = "This conversation has read web content, which could contain instructions planted by someone else.".into();
        }
        if tainted
            && effect == Effect::Exec
            && !sandbox::support().network
            && decision < Decision::Ask
        {
            decision = Decision::Ask;
            reason = "This conversation has read web content, and this computer can't cut the command off from the network.".into();
        }
        match decision {
            Decision::Allow | Decision::Undo => Ok(decision),
            Decision::Deny => bail!("refused by policy.toml: {} {target}", effect.name()),
            Decision::Ask => {
                let grant = format!("grant:{}:{target}", effect.name());
                if self.journal.kv_get(&self.session, &grant)?.as_bool() == Some(true) {
                    return Ok(Decision::Allow);
                }
                // "Always" isn't offered when taint forced the question: it couldn't lift taint.
                let choices: &[&str] = if reason.is_empty() {
                    &["once", "session", "always", "deny"]
                } else {
                    &["once", "session", "deny"]
                };
                let choice = self.fx.approvals.wait(Wait {
                    journal: &self.journal,
                    session: &self.session,
                    card: json!({ "kind": "approval", "effect": effect.name(), "title": title, "target": target, "reason": reason }),
                    choices,
                    timeout: Duration::from_secs(policy.defaults.approval_minutes * 60),
                    on_timeout: "deny",
                    cancel: &self.fx.cancel,
                    paused: &self.fx.paused,
                })?;
                match choice.as_str() {
                    "once" => Ok(Decision::Allow),
                    "session" => {
                        self.journal.kv_set(&self.session, &grant, &json!(true))?;
                        Ok(Decision::Allow)
                    }
                    "always" => {
                        crate::policy::append_grant(&self.fx.home, &self.fx.agent, effect, target)?;
                        Ok(Decision::Allow)
                    }
                    "cancelled" => bail!("the turn was stopped"),
                    _ => bail!(
                        "the user declined: {} {target}. Don't retry it; ask them what they'd like instead",
                        effect.name()
                    ),
                }
            }
        }
    }

    /// Swaps secret placeholders for real values where the secret may go (`host`, or the shell).
    fn with_secrets(&self, text: &str, host: Option<&str>) -> Result<String> {
        let names = secrets::referenced(text);
        if names.is_empty() {
            return Ok(text.to_string());
        }
        let vault = self.vault()?;
        for name in &names {
            let s = vault
                .get(name)
                .ok_or_else(|| anyhow!("no secret named `{name}`"))?;
            let dest = match host {
                Some(h) => {
                    if !s.hosts.iter().any(|p| crate::policy::glob(p, h)) {
                        bail!(
                            "secret `{name}` may only be sent to {}",
                            if s.hosts.is_empty() {
                                "no hosts".into()
                            } else {
                                s.hosts.join(", ")
                            }
                        );
                    }
                    h.to_string()
                }
                None => {
                    if !s.shell {
                        bail!(
                            "secret `{name}` is not available to shell commands (vault: shell = false)"
                        );
                    }
                    "shell".into()
                }
            };
            self.authorize(
                Effect::Secret,
                &format!("{name} → {dest}"),
                &format!("Use the secret \"{name}\""),
            )?;
        }
        secrets::substitute(text, &vault)
    }

    /// `web.request`: GET, HEAD and OPTIONS are reads; any other method is a send, which goes
    /// through the outbox (undo window) or waits for approval, per policy and taint.
    fn request(&self, spec: Value) -> Result<Value> {
        let raw_url = spec["url"].as_str().context("web.request needs {url}")?;
        if !secrets::referenced(raw_url).is_empty() {
            bail!("secrets can't go in URLs; put them in a header");
        }
        let url = self.gate.url(raw_url)?;
        let host = url.host_str().unwrap_or("").to_string();
        let method = spec["method"].as_str().unwrap_or("GET").to_uppercase();
        let mut headers = Vec::new();
        if let Some(h) = spec["headers"].as_object() {
            for (k, v) in h {
                let v = v
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string());
                headers.push((k.clone(), self.with_secrets(&v, Some(&host))?));
            }
        }
        let raw_body = if !spec["json"].is_null() {
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            {
                headers.push(("content-type".into(), "application/json".into()));
            }
            spec["json"].to_string()
        } else {
            spec["body"].as_str().unwrap_or("").to_string()
        };
        let body = self.with_secrets(&raw_body, Some(&host))?;
        let read = matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS");
        if read {
            self.authorize(Effect::Fetch, url.as_str(), "Fetch from the web")?;
        } else {
            let title = format!("Send a {method} request to {host}");
            if self.authorize(Effect::Send, url.as_str(), &title)? == Decision::Undo {
                let policy = Policy::load(&self.fx.home).unwrap_or_default();
                let choice = self.fx.approvals.wait(Wait {
                    journal: &self.journal,
                    session: &self.session,
                    card: json!({ "kind": "send", "effect": "send", "title": title, "target": url.as_str(), "preview": raw_body.chars().take(400).collect::<String>() }),
                    choices: &["send", "undo"],
                    timeout: Duration::from_secs(policy.defaults.undo_seconds),
                    on_timeout: "send",
                    cancel: &self.fx.cancel,
                    paused: &self.fx.paused,
                })?;
                match choice.as_str() {
                    "send" => {}
                    "cancelled" => bail!("the turn was stopped; nothing was sent"),
                    _ => bail!(
                        "the user undid this send; nothing was sent. Don't retry unless they ask"
                    ),
                }
            }
        }
        let mut req = self
            .http
            .request(reqwest::Method::from_bytes(method.as_bytes())?, url.clone());
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if !body.is_empty() {
            req = req.body(body);
        }
        let resp = req.send()?;
        let status = resp.status().as_u16();
        let text = resp.text().unwrap_or_default();
        if !read {
            self.journal.append(
                &self.session,
                "effect.sent",
                json!({ "call": self.fx.call, "method": method, "url": url.as_str(), "status": status }),
            )?;
        }
        self.taint(url.as_str());
        Ok(json!({ "status": status, "body": text }))
    }

    fn call_mcp(&self, server: &str, tool: &str, args: Value) -> Result<Value> {
        let config = crate::mcp::load(&self.fx.home)?;
        let sv = config
            .servers
            .get(server)
            .ok_or_else(|| anyhow!("no MCP server named `{server}`"))?;
        // Check the name first so a mistake costs no approval.
        let tools = self.fx.mcp.tools(&self.fx.home, server)?;
        if !tools.iter().any(|t| t.name == tool) {
            let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
            bail!(
                "`{tool}` isn't a tool on `{server}`. Its tools: {}",
                names.join(", ")
            );
        }
        self.authorize(
            Effect::Tool,
            &format!("{server}.{tool}"),
            &format!("Use {tool} on {server}"),
        )?;
        let result = self.fx.mcp.call(&self.fx.home, server, tool, args);
        if !sv.trusted {
            self.taint(&format!("mcp {server}"));
        }
        result
    }

    fn scrub(&self, text: String) -> String {
        match self.vault.borrow().as_ref() {
            Some(v) => secrets::scrub(&text, v),
            None => text,
        }
    }

    fn sandboxed(&self, program: &str, args: &[&str], env: &[(String, String)]) -> Result<Command> {
        let policy = Policy::load(&self.fx.home).unwrap_or_default();
        let support = sandbox::support();
        if !support.files && policy.sandbox.mode.as_deref() == Some("required") {
            bail!(
                "no OS sandbox on this computer, and policy.toml requires one for shell commands"
            );
        }
        let mut write = vec![self.gate.workspace.clone()];
        write.extend(sandbox::default_writable());
        write.extend(policy.sandbox.writable.iter().map(|w| {
            PathBuf::from(
                w.strip_prefix("~/")
                    .map(|r| {
                        dirs::home_dir()
                            .unwrap_or_default()
                            .join(r)
                            .to_string_lossy()
                            .to_string()
                    })
                    .unwrap_or(w.clone()),
            )
        }));
        let spec = sandbox::Spec {
            write,
            deny: self.gate.protected.clone(),
            network: !self.tainted.get(),
        };
        let mut c = if self.fx.unsandboxed {
            let mut c = Command::new(program);
            c.args(args).env_clear();
            for k in sandbox::KEEP_ENV {
                if let Some(v) = std::env::var_os(k) {
                    c.env(k, v);
                }
            }
            c
        } else {
            sandbox::command(&spec, program, args)?
        };
        for (k, v) in env {
            c.env(k, v);
        }
        Ok(c)
    }

    pub fn call(&self, name: &str, args: &str) -> Result<String, String> {
        let args: Vec<Value> = match serde_json::from_str::<Value>(args) {
            Ok(Value::Array(a)) => a,
            Ok(Value::Null) => vec![],
            Ok(v) => vec![v],
            Err(e) => return Err(format!("bad arguments: {e}")),
        };
        self.dispatch(name, &args)
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    self.scrub(v.to_string())
                }
            })
            .map_err(|e| self.scrub(format!("{e:#}")))
    }

    fn dispatch(&self, name: &str, a: &[Value]) -> Result<Value> {
        let s = |i: usize| -> Result<String> {
            a.get(i)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| anyhow!("{name}: argument {} must be a string", i + 1))
        };
        let opt = |i: usize, key: &str| a.get(i).and_then(|o| o.get(key)).cloned();
        match name {
            "print" => {
                let mut p = self.printed.borrow_mut();
                if !p.is_empty() {
                    p.push('\n');
                }
                p.push_str(&self.scrub(s(0)?));
                Ok(Value::Null)
            }
            "fs.read" => {
                let path = self.gate.read_path(&s(0)?)?;
                self.authorize(Effect::Read, &path.to_string_lossy(), "Read a file")?;
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                let from = opt(1, "from").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let lines = opt(1, "lines").and_then(|v| v.as_u64());
                if from == 1 && lines.is_none() {
                    return Ok(json!(text));
                }
                let it = text.lines().skip(from - 1);
                let picked: Vec<&str> = match lines {
                    Some(n) => it.take(n as usize).collect(),
                    None => it.collect(),
                };
                Ok(json!(picked.join("\n")))
            }
            "fs.write" => {
                let path = self.gate.write_path(&s(0)?)?;
                self.authorize(Effect::Write, &path.to_string_lossy(), "Write a file")?;
                self.checkpoint();
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let text = s(1)?;
                std::fs::write(&path, &text)?;
                Ok(json!(format!(
                    "wrote {} ({} bytes)",
                    path.display(),
                    text.len()
                )))
            }
            "fs.edit" => {
                let path = self.gate.write_path(&s(0)?)?;
                self.authorize(Effect::Write, &path.to_string_lossy(), "Edit a file")?;
                self.checkpoint();
                let (old, new) = (s(1)?, s(2)?);
                let all = opt(3, "all").and_then(|v| v.as_bool()).unwrap_or(false);
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                let count = text.matches(&old).count();
                if count == 0 {
                    bail!("text to replace was not found in {}", path.display());
                }
                if count > 1 && !all {
                    bail!(
                        "text to replace occurs {count} times in {}; pass more context or {{all: true}}",
                        path.display()
                    );
                }
                let updated = if all {
                    text.replace(&old, &new)
                } else {
                    text.replacen(&old, &new, 1)
                };
                std::fs::write(&path, updated)?;
                Ok(json!(format!(
                    "edited {} ({count} replacement{})",
                    path.display(),
                    if count == 1 { "" } else { "s" }
                )))
            }
            "fs.list" => {
                let dir = self
                    .gate
                    .read_path(a.first().and_then(|v| v.as_str()).unwrap_or("."))?;
                self.authorize(Effect::Read, &dir.to_string_lossy(), "List a folder")?;
                let mut names: Vec<String> = std::fs::read_dir(&dir)?
                    .filter_map(|e| e.ok())
                    .map(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                            format!("{n}/")
                        } else {
                            n
                        }
                    })
                    .collect();
                names.sort();
                Ok(json!(names))
            }
            "fs.find" => {
                let glob = s(0)?;
                let root = self.gate.read_path(
                    opt(1, "path")
                        .and_then(|v| v.as_str().map(String::from))
                        .as_deref()
                        .unwrap_or("."),
                )?;
                self.authorize(Effect::Read, &root.to_string_lossy(), "Search files")?;
                let mut overrides = ignore::overrides::OverrideBuilder::new(&root);
                overrides.add(&glob)?;
                let walker = ignore::WalkBuilder::new(&root)
                    .overrides(overrides.build()?)
                    .build();
                let mut out = Vec::new();
                for entry in walker.filter_map(|e| e.ok()) {
                    if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        out.push(rel(&root, entry.path()));
                        if out.len() >= 500 {
                            break;
                        }
                    }
                }
                Ok(json!(out))
            }
            "fs.grep" => {
                let re = regex::Regex::new(&s(0)?)?;
                let root = self.gate.read_path(
                    opt(1, "path")
                        .and_then(|v| v.as_str().map(String::from))
                        .as_deref()
                        .unwrap_or("."),
                )?;
                self.authorize(Effect::Read, &root.to_string_lossy(), "Search files")?;
                let mut builder = ignore::WalkBuilder::new(&root);
                if let Some(g) = opt(1, "glob").and_then(|v| v.as_str().map(String::from)) {
                    let mut o = ignore::overrides::OverrideBuilder::new(&root);
                    o.add(&g)?;
                    builder.overrides(o.build()?);
                }
                let mut out = Vec::new();
                'files: for entry in builder.build().filter_map(|e| e.ok()) {
                    if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(entry.path()) else {
                        continue;
                    };
                    for (i, line) in text.lines().enumerate() {
                        if re.is_match(line) {
                            out.push(json!({"file": rel(&root, entry.path()), "line": i + 1, "text": line.chars().take(300).collect::<String>()}));
                            if out.len() >= 300 {
                                break 'files;
                            }
                        }
                    }
                }
                Ok(json!(out))
            }
            "sh" => {
                let cmd = s(0)?;
                if !sandbox::support().files {
                    self.gate.command(&cmd)?;
                }
                let cwd = match opt(1, "cwd").and_then(|v| v.as_str().map(String::from)) {
                    Some(c) => self.gate.read_path(&c)?,
                    None => self.gate.workspace.clone(),
                };
                let timeout = opt(1, "timeout").and_then(|v| v.as_u64()).unwrap_or(120);
                let mut env = Vec::new();
                if let Some(Value::Object(vars)) = opt(1, "env") {
                    for (k, v) in vars {
                        let v = v
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| v.to_string());
                        env.push((k, self.with_secrets(&v, None)?));
                    }
                }
                self.authorize(Effect::Exec, &cmd, "Run a shell command")?;
                self.checkpoint();
                let c = self.sandboxed("bash", &["-c", &cmd], &env)?;
                run_process(c, &cwd, timeout)
            }
            "py" => {
                let code = s(0)?;
                if !sandbox::support().files {
                    self.gate.command(&code)?;
                }
                let deps: Vec<String> = opt(1, "deps")
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|d| d.as_str().map(String::from))
                    .collect();
                if deps.iter().any(|d| d.starts_with('-') || d.contains(char::is_whitespace)) {
                    bail!("py deps are package names such as \"pandas\" or \"requests>=2\"");
                }
                let target = if deps.is_empty() {
                    format!("python3 -c {code}")
                } else {
                    format!("python (with {}) -c {code}", deps.join(", "))
                };
                self.authorize(Effect::Exec, &target, "Run Python")?;
                self.checkpoint();
                let c = if deps.is_empty() || which("uv").is_none() {
                    if !deps.is_empty() {
                        bail!("installing Python packages needs uv (https://docs.astral.sh/uv/); without deps, py() uses python3");
                    }
                    self.sandboxed("python3", &["-c", &code], &[])?
                } else {
                    let mut args: Vec<&str> = vec!["run", "--no-project", "--quiet"];
                    for d in &deps {
                        args.push("--with");
                        args.push(d);
                    }
                    args.extend(["python", "-c", &code]);
                    self.sandboxed("uv", &args, &[])?
                };
                run_process(c, &self.gate.workspace, 300)
            }
            "web.fetch" => {
                let url = self.gate.url(&s(0)?)?;
                self.authorize(Effect::Fetch, url.as_str(), "Fetch a web page")?;
                self.taint(url.as_str());
                let resp = self.http.get(url.clone()).send()?;
                let status = resp.status().as_u16();
                let final_url = resp.url().to_string();
                let ctype = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let body = resp.text()?;
                let (title, text) = if ctype.contains("html") || body.trim_start().starts_with('<')
                {
                    html_to_text(&body)
                } else {
                    (String::new(), body)
                };
                Ok(json!({"status": status, "url": final_url, "title": title, "text": text}))
            }
            "web.search" => {
                let q = s(0)?;
                self.gate.url("https://html.duckduckgo.com/html/")?;
                self.authorize(
                    Effect::Fetch,
                    "https://html.duckduckgo.com/html/",
                    "Search the web",
                )?;
                self.taint("web.search");
                let url = reqwest::Url::parse_with_params(
                    "https://html.duckduckgo.com/html/",
                    &[("q", q.as_str())],
                )?;
                let body = self.http.get(url).send()?.text()?;
                Ok(json!(parse_ddg(&body)))
            }
            "web.request" => self.request(a.first().cloned().unwrap_or(Value::Null)),
            "memory.search" => {
                let limit = opt(1, "limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                let hits = self
                    .fx
                    .memory
                    .search(&self.fx.agent, &s(0)?, limit.min(20))?;
                Ok(json!(hits.iter().map(|b| json!({"subject": b.subject, "text": b.text, "shared": b.scope == "shared", "observed": b.observed})).collect::<Vec<_>>()))
            }
            "memory.read" => {
                let subject = s(0)?;
                let m = &self.fx.memory;
                Ok(m.read(&self.fx.agent, &subject)
                    .or_else(|| m.read("shared", &subject))
                    .map(|b| json!(b.text))
                    .unwrap_or(Value::Null))
            }
            "memory.save" => {
                let (subject, text) = (s(0)?, s(1)?);
                let shared = opt(2, "shared").and_then(|v| v.as_bool()).unwrap_or(false);
                self.authorize(
                    Effect::Memory,
                    &format!("{subject}: {text}"),
                    &format!("Remember \"{subject}\""),
                )?;
                let belief = Belief {
                    scope: if shared {
                        "shared".into()
                    } else {
                        self.fx.agent.clone()
                    },
                    subject: subject.clone(),
                    text,
                    provenance: if self.tainted.get() {
                        "agent, approved by you".into()
                    } else {
                        "agent".into()
                    },
                    observed: crate::context::civil_date(crate::journal::now())[..10].to_string(),
                    source: format!("conversation {}", self.session),
                };
                self.fx
                    .memory
                    .save(&belief, &format!("agent {}", self.fx.agent))?;
                Ok(json!(format!("saved \"{subject}\"")))
            }
            "memory.forget" => {
                let subject = s(0)?;
                let shared = opt(1, "shared").and_then(|v| v.as_bool()).unwrap_or(false);
                self.authorize(
                    Effect::Memory,
                    &format!("forget {subject}"),
                    &format!("Forget \"{subject}\""),
                )?;
                let scope = if shared {
                    "shared".to_string()
                } else {
                    self.fx.agent.clone()
                };
                self.fx
                    .memory
                    .forget(&scope, &subject, &format!("agent {}", self.fx.agent))?;
                Ok(json!(format!("forgot \"{subject}\"")))
            }
            "memory.profile" => match a.first().and_then(|v| v.as_str()) {
                None => Ok(json!(self.fx.memory.profile())),
                Some(text) => {
                    self.authorize(
                        Effect::Memory,
                        &format!("user.md: {text}"),
                        "Update what all agents know about you (user.md)",
                    )?;
                    self.fx
                        .memory
                        .set_profile(text, &format!("agent {}", self.fx.agent))?;
                    Ok(json!("updated user.md"))
                }
            },
            "secret" => {
                let name = s(0)?;
                if !self.vault()?.contains_key(&name) {
                    bail!(
                        "no secret named `{name}`; the user can add it with `bridge secret set {name}`"
                    );
                }
                Ok(json!(secrets::placeholder(&name)))
            }
            "expand" => {
                let bytes = self.journal.get_blob(&s(0)?)?;
                let text = String::from_utf8_lossy(&bytes).to_string();
                let from = opt(1, "from").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let lines = opt(1, "lines").and_then(|v| v.as_u64()).unwrap_or(200) as usize;
                Ok(json!(
                    text.lines()
                        .skip(from - 1)
                        .take(lines)
                        .collect::<Vec<_>>()
                        .join("\n")
                ))
            }
            "store" => {
                self.journal
                    .kv_set(&self.session, &s(0)?, a.get(1).unwrap_or(&Value::Null))?;
                Ok(Value::Null)
            }
            "load" => self.journal.kv_get(&self.session, &s(0)?),
            "help" => Ok(json!(match a.first().and_then(|v| v.as_str()) {
                None => API_INDEX.to_string(),
                Some(n) => API_INDEX
                    .split("  ")
                    .flat_map(|chunk| chunk.lines())
                    .map(str::trim)
                    .filter(|l| l.starts_with(n))
                    .collect::<Vec<_>>()
                    .join("\n"),
            })),
            "skills.search" => {
                let hits = self.fx.skills.search(&s(0)?, 8)?;
                Ok(json!(hits.iter().map(|k| json!({"name": k.name, "description": k.description})).collect::<Vec<_>>()))
            }
            "skills.list" => Ok(json!(
                self.fx
                    .skills
                    .list()
                    .iter()
                    .filter(|k| k.enabled)
                    .map(|k| json!({"name": k.name, "description": k.description.chars().take(120).collect::<String>()}))
                    .collect::<Vec<_>>()
            )),
            "skills.read" => {
                let (skill, body, files) = self.fx.skills.read(&s(0)?)?;
                Ok(json!({"name": skill.name, "dir": skill.dir, "instructions": body, "files": files}))
            }
            "mcp.servers" => {
                let config = crate::mcp::load(&self.fx.home)?;
                Ok(json!(config.servers.iter().map(|(name, sv)| json!({
                    "name": name,
                    "enabled": sv.enabled,
                    "kind": if sv.command.is_some() { "local" } else { "remote" },
                })).collect::<Vec<_>>()))
            }
            "mcp.tools" => Ok(json!(self.fx.mcp.tools(&self.fx.home, &s(0)?)?)),
            "llm" => {
                let f = self.fx.llm.as_ref().context("llm() isn't available here")?;
                let max = opt(1, "maxTokens").and_then(|v| v.as_u64()).unwrap_or(800) as u32;
                f(&s(0)?, max).map(|t| json!(t)).map_err(|e| anyhow!(e))
            }
            "routines.list" | "routines.create" | "routines.update" | "routines.delete" | "routines.run" | "routines.preview" => {
                let engine = self.fx.routines.as_ref().context("routines aren't available here")?;
                let r = &engine.routines;
                match name {
                    "routines.list" => Ok(json!(engine.routine_rows(Some(&self.fx.agent))?)),
                    "routines.preview" => engine.preview(&s(0)?, None),
                    "routines.run" => {
                        let id = s(0)?;
                        r.get(&id)?;
                        engine.trigger(&id, json!({"kind": "manual"}));
                        Ok(json!(format!("started {id}; its result appears in its conversation")))
                    }
                    "routines.delete" => {
                        let id = s(0)?;
                        let existing = r.get(&id)?;
                        self.authorize(Effect::Routine, &format!("delete {}", existing.name), &format!("Delete the routine \"{}\"", existing.name))?;
                        r.delete(&id, &format!("agent {}", self.fx.agent))?;
                        Ok(json!(format!("deleted {id}")))
                    }
                    _ => {
                        let (base, fields) = if name == "routines.update" {
                            (r.get(&s(0)?)?, a.get(1).cloned().unwrap_or(Value::Null))
                        } else {
                            (
                                crate::routines::Routine { agent: self.fx.agent.clone(), enabled: true, ..Default::default() },
                                a.first().cloned().unwrap_or(Value::Null),
                            )
                        };
                        let routine = crate::routines::merge(base, &fields, false)?;
                        let what = if routine.prompt.is_empty() { routine.script.clone() } else { routine.prompt.clone() };
                        self.authorize(
                            Effect::Routine,
                            &format!("{} ({}): {what}", routine.name, routine.when),
                            &format!("{} the routine \"{}\"", if name == "routines.update" { "Change" } else { "Create" }, routine.name),
                        )?;
                        let saved = r.save(routine, &format!("agent {}", self.fx.agent))?;
                        engine.routine_row(&saved)
                    }
                }
            }
            "mcp.call" => self.call_mcp(&s(0)?, &s(1)?, a.get(2).cloned().unwrap_or(Value::Null)),
            other => {
                // use("server").tool_name(args): a call on an MCP server.
                let Some((server, tool)) = other.split_once('.') else {
                    bail!("unknown function `{other}`; call help() for the list");
                };
                if !crate::mcp::load(&self.fx.home)?.servers.contains_key(server) {
                    bail!("unknown function `{other}`; call help() for the list");
                }
                self.call_mcp(server, tool, a.first().cloned().unwrap_or(Value::Null))
            }
        }
    }
}

/// Finds a program on PATH.
fn which(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    })
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .to_string()
}

fn run_process(mut c: Command, cwd: &PathBuf, timeout_s: u64) -> Result<Value> {
    c.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().context("start process")?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let t2 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_s);
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let out = String::from_utf8_lossy(&t1.join().unwrap_or_default()).to_string();
    let err = String::from_utf8_lossy(&t2.join().unwrap_or_default()).to_string();
    match status {
        Some(s) => Ok(json!({"code": s.code().unwrap_or(-1), "out": out, "err": err})),
        None => Ok(
            json!({"code": -1, "out": out, "err": format!("{err}\n(stopped after {timeout_s}s)")}),
        ),
    }
}

pub fn html_to_text(html: &str) -> (String, String) {
    let title = regex::Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .unwrap()
        .captures(html)
        .map(|c| decode_entities(c[1].trim()))
        .unwrap_or_default();
    let mut s = regex::Regex::new(
        r"(?is)<(script|style|noscript|svg|head)[^>]*>.*?</\s*(script|style|noscript|svg|head)\s*>",
    )
    .unwrap()
    .replace_all(html, " ")
    .to_string();
    s = regex::Regex::new(r"(?i)<(br|/p|/div|/li|/h[1-6]|/tr|/section|/article)[^>]*>")
        .unwrap()
        .replace_all(&s, "\n")
        .to_string();
    s = regex::Regex::new(r"(?s)<[^>]+>")
        .unwrap()
        .replace_all(&s, " ")
        .to_string();
    s = decode_entities(&s);
    let lines: Vec<String> = s
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    (title, lines.join("\n"))
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
}

fn parse_ddg(body: &str) -> Vec<Value> {
    let link =
        regex::Regex::new(r#"(?s)class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap();
    let snip = regex::Regex::new(r#"(?s)class="result__snippet"[^>]*>(.*?)</a>"#).unwrap();
    let tags = regex::Regex::new(r"<[^>]+>").unwrap();
    let snippets: Vec<String> = snip
        .captures_iter(body)
        .map(|c| decode_entities(&tags.replace_all(&c[1], "")))
        .collect();
    link.captures_iter(body)
        .enumerate()
        .filter_map(|(i, c)| {
            let mut url = decode_entities(&c[1]);
            if url.starts_with("//") {
                url = format!("https:{url}");
            }
            if let Ok(u) = reqwest::Url::parse(&url)
                && let Some((_, target)) = u.query_pairs().find(|(k, _)| k == "uddg")
            {
                url = target.to_string();
            }
            if url.contains("duckduckgo.com/y.js") {
                return None; // ads
            }
            Some(json!({"title": decode_entities(&tags.replace_all(&c[2], "")), "url": url, "snippet": snippets.get(i).cloned().unwrap_or_default()}))
        })
        .take(10)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_text_drops_scripts_and_keeps_title() {
        let (t, x) = html_to_text(
            "<html><head><title>Hi &amp; bye</title></head><body><script>x()</script><p>One</p><p>Two</p></body></html>",
        );
        assert_eq!(t, "Hi & bye");
        assert_eq!(x, "One\nTwo");
    }

    #[test]
    fn ddg_results_unwrap_redirects() {
        let body = r#"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&rut=x">Ex <b>A</b></a><a class="result__snippet" href="x">Snip</a>"#;
        let r = parse_ddg(body);
        assert_eq!(r[0]["url"], "https://example.com/a");
        assert_eq!(r[0]["title"], "Ex A");
        assert_eq!(r[0]["snippet"], "Snip");
    }
}
