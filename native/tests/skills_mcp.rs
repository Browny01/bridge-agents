//! Day 6 "done when": Hermes skills and MCP servers work unchanged. Covers stdio and HTTP MCP
//! servers as lazy namespaces, skill suggestions and reading, and importing a Hermes install.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A stdio MCP server with one tool, `add`.
const CALC: &str = r#"
import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    if m["method"] == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "calc", "version": "1"}}
    elif m["method"] == "tools/list":
        r = {"tools": [{"name": "add", "description": "Add two numbers.", "inputSchema": {"type": "object", "properties": {"a": {"type": "number"}, "b": {"type": "number"}}, "required": ["a", "b"]}}]}
    elif m["method"] == "tools/call":
        a = m["params"]["arguments"]
        r = {"content": [{"type": "text", "text": json.dumps({"sum": a["a"] + a["b"]})}]}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "no"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

/// A Streamable HTTP MCP server: session id on initialize, SSE for tool calls, bearer required.
fn http_mcp() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let (mut len, mut auth, mut session) = (0usize, String::new(), String::new());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = h[14..].trim().to_string();
                }
                if lower.starts_with("mcp-session-id:") {
                    session = h[15..].trim().to_string();
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let m: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            seen.lock()
                .unwrap()
                .push(format!("{} auth={auth} session={session}", m["method"]));
            let mut out = stream;
            if auth != "Bearer t0k" {
                let _ = write!(
                    out,
                    "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                continue;
            }
            if m["id"].is_null() {
                let _ = write!(
                    out,
                    "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                continue;
            }
            let (ctype, reply, extra) = match m["method"].as_str() {
                Some("initialize") => ("application/json", json!({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "notes"}}}).to_string(), "mcp-session-id: s-42\r\n"),
                Some("tools/list") => ("application/json", json!({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": "find", "description": "Find notes.", "inputSchema": {"type": "object", "properties": {"q": {"type": "string"}}, "required": ["q"]}}]}}).to_string(), ""),
                _ => ("text/event-stream", format!("event: message\ndata: {}\n\n", json!({"jsonrpc": "2.0", "id": m["id"], "result": {"content": [{"type": "text", "text": "note: buy milk"}]}})), ""),
            };
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (port, log)
}

struct Rig {
    engine: Arc<Engine>,
    script: std::path::PathBuf,
    dir: tempfile::TempDir,
}

fn rig(setup: impl FnOnce(&Path)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"default\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            script.display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    setup(&home);
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    Rig {
        engine,
        script,
        dir,
    }
}

impl Rig {
    async fn turn(&self, text: &str, steps: Value, answer: Option<&str>) -> Vec<(String, Value)> {
        std::fs::write(&self.script, steps.to_string()).unwrap();
        let session = self.engine.journal.create_session("default").unwrap().id;
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit(&session, text).unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let e = rx.recv().await.unwrap();
                if e.session != session {
                    continue;
                }
                if e.kind == "approval.request"
                    && let Some(c) = answer
                {
                    self.engine
                        .approvals
                        .answer(e.data["id"].as_str().unwrap(), c)
                        .unwrap();
                }
                if matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                    break;
                }
            }
        })
        .await
        .expect("turn finished");
        self.engine
            .journal
            .session_events(&session)
            .unwrap()
            .into_iter()
            .map(|e| (e.kind, e.data))
            .collect()
    }
}

fn results(events: &[(String, Value)]) -> Vec<String> {
    events
        .iter()
        .filter(|(k, _)| k == "cell.result")
        .map(|(_, d)| d["content"].as_str().unwrap_or("").to_string())
        .collect()
}

#[tokio::test]
async fn stdio_mcp_server_is_a_lazy_namespace() {
    let r = rig(|home| {
        std::fs::write(home.join("calc.py"), CALC).unwrap();
        std::fs::write(
            home.join("mcp.toml"),
            format!(
                "[servers.calc]\ncommand = \"python3\"\nargs = [\"{}\"]\n",
                home.join("calc.py").display()
            ),
        )
        .unwrap();
    });
    // The prefix names the server; its tools aren't in the prompt.
    let agent = r.engine.agent("default").unwrap();
    let prefix = bridge_native::context::system(&agent, "", &r.engine.mcp_servers()).join("");
    assert!(prefix.contains("MCP servers: calc."));
    assert!(!prefix.contains("Add two numbers"));
    let events = r
        .turn(
            "add 2 and 3",
            json!([
                { "code": "const t = mcp.tools('calc'); let wrong; try { use('calc').tool({}) } catch (e) { wrong = e.message } return [t[0].params, use('calc').add({a: 2, b: 3}), wrong]" },
                // MCP results count as untrusted, so the next call asks first.
                { "code": "return use('calc').add({a: 1, b: 1})" },
            ]),
            Some("deny"),
        )
        .await;
    let out = results(&events);
    assert!(out[0].contains("{a: number, b: number}"), "{}", out[0]);
    assert!(out[0].contains("\"sum\":5"), "{}", out[0]);
    assert!(
        out[0].contains("Its tools: add"),
        "a wrong name lists the real ones: {}",
        out[0]
    );
    assert!(
        events
            .iter()
            .any(|(k, d)| k == "approval.request" && d["target"] == "calc.add")
    );
    assert!(out[1].contains("declined"));
}

#[tokio::test]
async fn http_mcp_server_with_sessions_and_sse() {
    let (port, log) = http_mcp();
    let r = rig(|home| {
        std::fs::write(
            home.join("mcp.toml"),
            format!("[servers.notes]\nurl = \"http://127.0.0.1:{port}/mcp\"\nheaders = {{ Authorization = \"Bearer t0k\" }}\ntrusted = true\n"),
        )
        .unwrap();
    });
    let events = r
        .turn(
            "find milk",
            json!([{ "code": "return [use('notes').find({q: 'milk'}), use('notes').find({q: 'eggs'})]" }]),
            None,
        )
        .await;
    let out = results(&events);
    assert!(out[0].contains("note: buy milk"), "{}", out[0]);
    let calls = log.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("\"tools/call\"") && c.ends_with("session=s-42")),
        "{calls:?}"
    );
    assert!(
        !events.iter().any(|(k, _)| k == "session.tainted"),
        "trusted servers don't taint"
    );
}

#[tokio::test]
async fn skills_are_suggested_and_read_on_demand() {
    let r = rig(|home| {
        let d = home.join("memory/skills/pdf-tools");
        std::fs::create_dir_all(d.join("scripts")).unwrap();
        std::fs::write(d.join("SKILL.md"), "---\nname: pdf-tools\ndescription: Merge, split and extract text from PDF files.\n---\n\n# PDF tools\n\nRun `python3 scripts/split.py IN OUT`.\n").unwrap();
        std::fs::write(d.join("scripts/split.py"), "print('split')").unwrap();
    });
    let events = r
        .turn(
            "Split report.pdf into pages",
            json!([{ "code": "const s = skills.read('pdf-tools'); return sh(`python3 ${s.dir}/scripts/split.py`).out + s.instructions" }]),
            None,
        )
        .await;
    let recalled = events.iter().find(|(k, _)| k == "memory.recalled").unwrap();
    assert!(recalled.1["notes"].as_str().unwrap().contains("pdf-tools"));
    let out = results(&events);
    assert!(
        out[0].contains("split") && out[0].contains("# PDF tools"),
        "{}",
        out[0]
    );
}

#[tokio::test]
async fn hermes_install_imports_without_overwriting() {
    let r = rig(|_| {});
    let h = r.dir.path().join("hermes");
    let w = |p: &str, t: &str| {
        let path = h.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, t).unwrap();
    };
    w("SOUL.md", "You are Hermes, a calm chief of staff.");
    w(
        "memories/USER.md",
        "User prefers metric units.\n§\nUser works from Lisbon.\n",
    );
    w(
        "memories/MEMORY.md",
        "The NAS is at nas.local.\n§\nBackups run nightly at 2am.\n",
    );
    w(
        "skills/devops/restart-nas/SKILL.md",
        "---\nname: restart-nas\ndescription: Restart the NAS safely.\n---\nSteps.",
    );
    w("profiles/research/SOUL.md", "You research things.");
    w(
        "profiles/research/memories/MEMORY.md",
        "Prefers primary sources.\n",
    );
    w(
        "config.yaml",
        "mcp_servers:\n  shot:\n    command: shotcut-mcp\n    args: [--stdio]\n    env:\n      ROOTS: /tmp\n    enabled: true\n  vercel:\n    url: https://mcp.vercel.com\n    auth: oauth\n    oauth:\n      redirect_port: 8765\n    enabled: false\n",
    );
    let report = bridge_native::import::hermes(&r.engine, Some(h.clone())).unwrap();
    assert_eq!(report.skills, 1);
    assert_eq!(report.beliefs, 3);
    assert_eq!(report.profile_lines, 2);
    assert_eq!(report.mcp, vec!["shot", "vercel"]);
    assert!(report.agents.iter().any(|a| a.contains("research")));
    let e = &r.engine;
    assert!(
        e.agent("default")
            .unwrap()
            .persona
            .contains("chief of staff")
    );
    assert!(e.memory.profile().contains("metric units"));
    assert!(
        e.memory
            .read("research", "Prefers primary sources.")
            .is_some()
    );
    assert_eq!(e.skills.list()[0].name, "restart-nas");
    let cfg = bridge_native::mcp::load(&e.config.home).unwrap();
    assert_eq!(cfg.servers["shot"].env["ROOTS"], "/tmp");
    assert!(cfg.servers["shot"].trusted && !cfg.servers["vercel"].trusted);
    assert_eq!(cfg.servers["vercel"].redirect_port, Some(8765));
    assert!(!cfg.servers["vercel"].enabled);
    // Running it again adds nothing.
    let again = bridge_native::import::hermes(&r.engine, Some(h)).unwrap();
    assert_eq!(
        (again.skills, again.beliefs, again.profile_lines),
        (0, 0, 0)
    );
    assert!(again.mcp.is_empty() && again.agents.is_empty());
}
