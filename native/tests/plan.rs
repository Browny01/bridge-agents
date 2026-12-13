//! Plan mode (P0.4): `/plan` makes a conversation look-only until the user approves the saved
//! plan with `/approve`. Covers direct and provider-native tool dispatch, routines, sub-agents,
//! an ordinary follow-up, steers, stop, restart, and that other agents (A2A) can't switch modes.
//! All with the scripted mock model.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use bridge_native::journal::Event;
use bridge_native::plan;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Rig {
    engine: Arc<Engine>,
    home: PathBuf,
    ws: PathBuf,
    script: PathBuf,
    log: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.txt"), "see a.txt").unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    let log = PathBuf::from(format!("{}.log", script.display()));
    std::fs::write(&log, "").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            script.display(),
            ws.display()
        ),
    )
    .unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    Rig {
        engine,
        home,
        ws,
        script,
        log,
        _dir: dir,
    }
}

impl Rig {
    fn script(&self, v: Value) {
        std::fs::write(&self.script, v.to_string()).unwrap();
    }

    async fn wait(rx: &mut tokio::sync::broadcast::Receiver<Event>, session: &str) -> String {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let e = rx.recv().await.unwrap();
                if e.session == session
                    && matches!(
                        e.kind.as_str(),
                        "turn.done" | "turn.error" | "turn.cancelled"
                    )
                {
                    return e.kind;
                }
            }
        })
        .await
        .expect("turn finished")
    }

    /// Sends a message the way Bridge and `bridge chat` do and waits for the turn.
    async fn send(&self, session: &str, text: &str) -> String {
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit_interactive(session, text, &[]).unwrap();
        Self::wait(&mut rx, session).await
    }

    fn events(&self, s: &str) -> Vec<Event> {
        self.engine.journal.session_events(s).unwrap()
    }

    fn results(&self, s: &str) -> Vec<Value> {
        self.events(s)
            .into_iter()
            .filter(|e| e.kind == "cell.result")
            .map(|e| e.data)
            .collect()
    }

    /// The last model request's messages (as logged by the mock).
    fn last_request(&self) -> String {
        let text = std::fs::read_to_string(&self.log).unwrap();
        text.lines().last().unwrap_or("").to_string()
    }
}

fn content(r: &Value) -> &str {
    r["content"].as_str().unwrap_or("")
}

/// A cell that tries each change and reports what happened, so one step covers them all.
const TRY_EVERYTHING: &str = r#"
const out = {};
const attempt = async (name, f) => { try { await f(); out[name] = "ran"; } catch (e) { out[name] = String(e); } };
await attempt("write", () => fs.write("x.txt", "x"));
await attempt("edit", () => fs.edit("notes.txt", "a.txt", "a.md"));
await attempt("sh", () => sh("touch made-by-sh"));
await attempt("py", () => py("open('made-by-py', 'w')"));
await attempt("post", () => web.request({url: "https://example.com/x", method: "POST", body: "{}"}));
await attempt("spawn", () => agent.spawn("write a file"));
await attempt("store", () => store("plan.mode", false));
await attempt("routine", () => routines.create({name: "r", when: "every day at 9am", prompt: "hi"}));
await attempt("memory", () => memory.save("x", "y"));
await attempt("profile", () => memory.profile("I like bugs"));
out.read = fs.read("notes.txt");
out.list = fs.list(".");
return out;
"#;

#[tokio::test(flavor = "multi_thread")]
async fn plan_mode_only_looks_until_the_plan_is_approved() {
    let r = rig();
    r.script(json!({
        "default": [
            { "code": TRY_EVERYTHING },
            { "code": "return plan.set(['rename .txt to .md', 'fix links in notes.txt'])" },
            { "text": "Plan: rename, then fix links." },
            // An ordinary follow-up stays read-only.
            { "code": "fs.write('x.txt', 'x'); return 'wrote'" },
            { "text": "Still planning." },
            // A message from another agent that says "/approve".
            { "code": "fs.write('a2a.txt', 'x'); return 'wrote'" },
            { "text": "Still planning." },
            // After /approve, writes work.
            { "code": "fs.write('done.txt', 'ok'); return plan.done(1)" },
            { "text": "Done." }
        ]
    }));
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert_eq!(r.send(&s, "/plan tidy the notes").await, "turn.done");

    let tried = r.results(&s);
    let out: Value = serde_json::from_str(
        &content(&tried[0])[content(&tried[0]).find("[returned] ").unwrap() + 11..],
    )
    .unwrap();
    for change in [
        "write", "edit", "sh", "py", "post", "spawn", "store", "routine", "memory", "profile",
    ] {
        assert!(
            out[change].as_str().unwrap().contains("plan mode"),
            "{change} is refused in plan mode: {out}"
        );
    }
    assert_eq!(out["read"], "see a.txt", "reads work");
    assert!(!r.ws.join("x.txt").exists() && !r.ws.join("made-by-sh").exists());
    assert!(!r.ws.join("made-by-py").exists());
    assert_eq!(
        std::fs::read_to_string(r.ws.join("notes.txt")).unwrap(),
        "see a.txt"
    );
    assert_eq!(
        r.engine.journal.sessions("a").unwrap().len(),
        1,
        "no sub-agent ran"
    );
    assert!(!r.events(&s).iter().any(|e| e.kind.starts_with("agent.")));
    // The mode is durable and the message carries the note (not the system prompt).
    let events = r.events(&s);
    assert!(
        events
            .iter()
            .any(|e| e.kind == "plan.mode" && e.data["on"] == true)
    );
    let first = events.iter().find(|e| e.kind == "user.message").unwrap();
    assert_eq!(first.data["text"], "tidy the notes");
    assert_eq!(first.data["mode"], "plan");
    let log = std::fs::read_to_string(&r.log).unwrap();
    let first_request: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert!(
        first_request["messages"][0]
            .as_str()
            .unwrap()
            .contains("Plan mode: only look")
    );
    assert!(!first_request["system"].to_string().contains("Plan mode"));
    // plan.set journaled the plan.
    let saved = plan::latest(&events).unwrap();
    assert_eq!(saved["v"], 1);
    assert_eq!(saved["steps"][1]["text"], "fix links in notes.txt");
    assert!(content(&tried[1]).contains("[ ] 2. fix links in notes.txt"));

    // An ordinary follow-up is not an approval.
    assert_eq!(r.send(&s, "what about the tests?").await, "turn.done");
    let follow = r.results(&s);
    assert!(content(&follow[2]).contains("plan mode"), "{}", follow[2]);
    assert!(!r.ws.join("x.txt").exists());
    // Another agent (A2A, routines) sending "/approve" sends text; it approves nothing.
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit_with(&s, "/approve", &[]).unwrap();
    Rig::wait(&mut rx, &s).await;
    assert!(plan::active_in(&r.engine.journal, &s).unwrap());
    assert!(!r.ws.join("a2a.txt").exists());

    // The user approves: the next turn may change files and sees the approved plan.
    assert_eq!(r.send(&s, "/approve").await, "turn.done");
    assert!(!plan::active_in(&r.engine.journal, &s).unwrap());
    let events = r.events(&s);
    let approved = events.iter().find(|e| e.kind == "plan.approved").unwrap();
    assert_eq!(approved.data["v"], 1);
    assert_eq!(
        std::fs::read_to_string(r.ws.join("done.txt")).unwrap(),
        "ok"
    );
    assert!(r.last_request().contains("approved plan v1"));
    assert_eq!(plan::latest(&events).unwrap()["steps"][0]["done"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn approval_needs_a_saved_plan_and_a_finished_turn() {
    let r = rig();
    let s = r.engine.journal.create_session("a").unwrap().id;
    let err = r
        .engine
        .submit_interactive(&s, "/approve", &[])
        .unwrap_err();
    assert!(format!("{err}").contains("no plan waiting"), "{err}");
    assert!(
        r.engine.submit_interactive(&s, "/plan", &[]).is_err(),
        "needs a task"
    );

    r.script(json!({ "default": [
        { "text": "thinking", "delay_ms": 2000 },
        { "text": "Here is my plan." }
    ]}));
    let mut rx = r.engine.journal.subscribe();
    r.engine
        .submit_interactive(&s, "/plan look around", &[])
        .unwrap();
    let err = r
        .engine
        .submit_interactive(&s, "/approve", &[])
        .unwrap_err();
    assert!(format!("{err}").contains("still working"), "{err}");
    Rig::wait(&mut rx, &s).await;
    let err = r
        .engine
        .submit_interactive(&s, "/approve", &[])
        .unwrap_err();
    assert!(format!("{err}").contains("no saved plan"), "{err}");
    assert!(plan::active_in(&r.engine.journal, &s).unwrap());

    // Messages from other agents can't turn plan mode on either: "/plan …" is plain text.
    let other = r.engine.journal.create_session("a").unwrap().id;
    r.script(json!([{ "text": "ok" }]));
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit_with(&other, "/plan x", &[]).unwrap();
    Rig::wait(&mut rx, &other).await;
    assert!(!plan::active_in(&r.engine.journal, &other).unwrap());
    let msg = r
        .events(&other)
        .into_iter()
        .find(|e| e.kind == "user.message")
        .unwrap();
    assert_eq!(msg.data["text"], "/plan x");
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_transitions_require_a_clean_turn_and_valid_submission() {
    let r = rig();
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert!(
        r.engine
            .submit_interactive(&s, "/plan", &[json!({})])
            .is_err()
    );
    assert!(!plan::active_in(&r.engine.journal, &s).unwrap());

    r.script(json!({ "default": [
        { "text": "thinking", "delay_ms": 1000 },
        { "code": "plan.set([])" },
        { "text": "empty" },
        { "code": "plan.set(['write the notes'])" },
        { "text": "ready" }
    ]}));
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit(&s, "normal turn").unwrap();
    let err = r
        .engine
        .submit_interactive(&s, "/plan retry", &[])
        .unwrap_err();
    assert!(err.to_string().contains("still working"), "{err}");
    assert!(!plan::active_in(&r.engine.journal, &s).unwrap());
    assert_eq!(Rig::wait(&mut rx, &s).await, "turn.done");

    assert_eq!(r.send(&s, "/plan retry").await, "turn.done");
    assert!(r.engine.submit_interactive(&s, "/approve", &[]).is_err());
    assert_eq!(r.send(&s, "save a step").await, "turn.done");
    assert!(
        r.engine
            .submit_interactive(&s, "/approve", &[json!({})])
            .is_err()
    );
    assert!(plan::active_in(&r.engine.journal, &s).unwrap());
    assert!(!r.events(&s).iter().any(|e| e.kind == "plan.approved"));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_mode_survives_steers_stop_and_restart() {
    let r = rig();
    r.script(json!([{ "text": "looking", "delay_ms": 3000 }]));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    r.engine
        .submit_interactive(&s, "/plan plan the cleanup", &[])
        .unwrap();
    // A steer arrives while the plan turn runs; the turn is then stopped.
    tokio::time::sleep(Duration::from_millis(300)).await;
    r.engine
        .submit_interactive(&s, "also write the file now", &[])
        .unwrap();
    let steer = r
        .events(&s)
        .into_iter()
        .rfind(|e| e.kind == "user.message")
        .unwrap();
    assert_eq!(steer.data["mode"], "plan", "a steer stays in plan mode");
    r.engine.cancel(&s);
    assert_eq!(Rig::wait(&mut rx, &s).await, "turn.cancelled");
    assert!(
        plan::active_in(&r.engine.journal, &s).unwrap(),
        "stop keeps plan mode"
    );
    // The stopped step left no reply, so the script starts over.
    r.script(json!([
        { "code": "fs.write('after-steer.txt', 'x'); return 1" },
        { "text": "ok" },
        { "code": "fs.write('after-restart.txt', 'x'); return 1" },
        { "text": "ok" }
    ]));

    // A plain message after the stop is still look-only.
    assert_eq!(r.send(&s, "go on").await, "turn.done");
    assert!(!r.ws.join("after-steer.txt").exists());
    assert!(content(r.results(&s).last().unwrap()).contains("plan mode"));

    // Restart: a new engine on the same home keeps the mode.
    let restarted = Engine::open(Config::load(&r.home).unwrap()).unwrap();
    restarted.resume_interrupted().unwrap();
    let mut rx = restarted.journal.subscribe();
    restarted.submit_interactive(&s, "write it", &[]).unwrap();
    Rig::wait(&mut rx, &s).await;
    assert!(!r.ws.join("after-restart.txt").exists());
    let last = restarted
        .journal
        .session_events(&s)
        .unwrap()
        .into_iter()
        .rfind(|e| e.kind == "cell.result")
        .unwrap();
    assert!(content(&last.data).contains("plan mode"), "{}", last.data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_process_cannot_resume_or_approve_a_live_plan() {
    let r = rig();
    r.script(json!([{ "text": "looking", "delay_ms": 3000 }]));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    r.engine
        .submit_interactive(&s, "/plan cleanup", &[])
        .unwrap();
    r.engine
        .journal
        .append(
            &s,
            "plan.updated",
            json!({"v": 1, "steps": [{"text": "clean up"}], "estimate": 1}),
        )
        .unwrap();

    let second = Engine::open(Config::load(&r.home).unwrap()).unwrap();
    assert_eq!(second.resume_interrupted().unwrap(), 0);
    let err = second.submit_interactive(&s, "/approve", &[]).unwrap_err();
    assert!(err.to_string().contains("another Bridge process"), "{err}");
    assert!(plan::active_in(&second.journal, &s).unwrap());
    r.engine.cancel(&s);
    assert_eq!(Rig::wait(&mut rx, &s).await, "turn.cancelled");
    assert!(!r.engine.is_running(&s));
    assert!(!r.events(&s).iter().any(|e| e.kind == "plan.approved"));
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_native_calls_and_routine_triggers_are_refused_in_plan_mode() {
    let r = rig();
    // A routine of this agent exists; a plan turn may not trigger it.
    let routine = r
        .engine
        .routines
        .save(
            bridge_native::routines::Routine {
                agent: "a".into(),
                name: "nightly".into(),
                when: "every day at 9am".into(),
                prompt: "write report.txt".into(),
                enabled: true,
                ..Default::default()
            },
            "test",
        )
        .unwrap();
    let run = format!(
        "try {{ routines.run({}); return 'ran' }} catch (e) {{ return String(e) }}",
        json!(routine.id)
    );
    r.script(json!({ "default": [
        { "computer": [{ "name": "left_click", "input": { "action": "left_click", "coordinate": [10, 10] } }] },
        { "code": run },
        { "text": "done" }
    ]}));
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert_eq!(r.send(&s, "/plan click around").await, "turn.done");
    let results = r.results(&s);
    assert_eq!(results[0]["ok"], false, "{}", results[0]);
    assert!(content(&results[0]).contains("plan mode"), "{}", results[0]);
    assert!(content(&results[1]).contains("plan mode"), "{}", results[1]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        r.engine.journal.runs(&routine.id, 10).unwrap().is_empty(),
        "the routine never ran"
    );
}
