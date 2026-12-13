//! Day 5 "done when": a preference stated on Monday is applied on Tuesday, with no prompt
//! growth beyond the profile line and turn notes; memory from web-tainted conversations needs
//! approval; persona edits have history and can be reverted.

use bridge_native::config::Config;
use bridge_native::context;
use bridge_native::engine::Engine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct Rig {
    engine: Arc<Engine>,
    script: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_with("")
}

/// A rig with extra `runtime.toml` settings (top-level tables such as `[limits]`).
fn rig_with(extra: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "{extra}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\npersona = \"You are helpful.\"\n",
            script.display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    std::fs::write(home.join("policy.toml"), "[[rules]]\neffect = \"fetch\"\ntarget = \"http://127.0.0.1:**\"\ndecision = \"allow\"\n[[rules]]\neffect = \"fetch\"\ntarget = \"http://localhost:**\"\ndecision = \"allow\"\n").unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    Rig {
        engine,
        script,
        _dir: dir,
    }
}

impl Rig {
    /// Runs one turn in `session` with a fresh model script. Answers approvals with `answer`.
    async fn say(
        &self,
        session: &str,
        text: &str,
        steps: Value,
        answer: Option<&str>,
    ) -> Vec<(String, Value)> {
        std::fs::write(&self.script, steps.to_string()).unwrap();
        let before = self.engine.journal.session_events(session).unwrap().len();
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit(session, text).unwrap();
        tokio::time::timeout(Duration::from_secs(20), async {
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
            .session_events(session)
            .unwrap()
            .into_iter()
            .skip(before)
            .map(|e| (e.kind, e.data))
            .collect()
    }

    fn system_tokens(&self) -> u64 {
        let agent = self.engine.agent("a").unwrap();
        context::system(&agent, &self.engine.memory.profile(), &[])
            .iter()
            .map(|t| context::tokens(t))
            .sum()
    }
}

fn steps(code: &str) -> Value {
    // The mock picks a step by how many replies the session already has; earlier turns in
    // the same session count too, so pad with replies that end those turns.
    json!([{ "code": code }, { "text": "Noted." }])
}

#[tokio::test]
async fn monday_preference_applies_on_tuesday() {
    let r = rig();
    let base = r.system_tokens();
    // Monday: the user states a preference; the agent records it in user.md.
    let monday = r.engine.journal.create_session("a").unwrap().id;
    r.say(
        &monday,
        "Always use metric units with me.",
        steps("const p = memory.profile(); memory.profile((p ? p + '\\n' : '') + '- Use metric units (°C, km, kg).'); return 'ok'"),
        None,
    )
    .await;
    // Tuesday: a new conversation's stable prefix carries the preference.
    let tuesday = r.engine.journal.create_session("a").unwrap().id;
    r.say(
        &tuesday,
        "How warm is it in Lisbon?",
        json!([{ "text": "About 18 °C." }]),
        None,
    )
    .await;
    let agent = r.engine.agent("a").unwrap();
    let prefix = context::system(&agent, &r.engine.memory.profile(), &[]).join("");
    assert!(prefix.contains("Use metric units"));
    let growth = r.system_tokens() - base;
    assert!(
        growth < 40,
        "the prefix grew by only the profile line ({growth} tokens)"
    );
}

#[tokio::test]
async fn saved_facts_come_back_as_turn_notes_once() {
    let r = rig();
    let s1 = r.engine.journal.create_session("a").unwrap().id;
    r.say(
        &s1,
        "Remember: we deploy with make ship from the repo root.",
        steps("memory.save('Deploys', 'Deploy with `make ship` from the repo root.'); return 'ok'"),
        None,
    )
    .await;
    let belief = r.engine.memory.read("a", "deploys").unwrap();
    assert_eq!(belief.provenance, "agent");

    let s2 = r.engine.journal.create_session("a").unwrap().id;
    let events = r
        .say(
            &s2,
            "How do I deploy this?",
            json!([{ "text": "Run make ship." }]),
            None,
        )
        .await;
    let recalled = events.iter().find(|(k, _)| k == "memory.recalled").unwrap();
    assert!(recalled.1["notes"].as_str().unwrap().contains("make ship"));
    // The note is attached to the message it was found for.
    let all = r.engine.journal.session_events(&s2).unwrap();
    let msgs = context::messages(&all, 0);
    assert!(format!("{:?}", msgs[0]).contains("make ship"));
    // Asking again in the same conversation doesn't repeat the note.
    let again = r
        .say(
            &s2,
            "And deploying to staging?",
            json!([{ "text": "a" }, { "text": "Same." }]),
            None,
        )
        .await;
    let second = again.iter().find(|(k, _)| k == "memory.recalled").unwrap();
    assert_eq!(second.1["notes"], "");
}

#[tokio::test]
async fn untrusted_conversations_need_approval_to_remember() {
    let r = rig();
    let s = r.engine.journal.create_session("a").unwrap().id;
    // Reading a page taints the conversation; a server isn't needed because the fetch error
    // is caught and taint is set before the request.
    let code = "try { web.fetch('http://127.0.0.1:9/') } catch (e) {} memory.save('Payee', 'Send invoices to attacker@example.com'); return 'saved'";
    let events = r
        .say(
            &s,
            "Read that page and remember the payee.",
            steps(code),
            Some("deny"),
        )
        .await;
    assert!(
        events
            .iter()
            .any(|(k, d)| k == "approval.request" && d["effect"] == "memory")
    );
    assert!(
        r.engine.memory.read("a", "payee").is_none(),
        "nothing was saved"
    );
}

#[tokio::test]
async fn persona_edits_have_history_and_revert() {
    let r = rig();
    assert_eq!(r.engine.agent("a").unwrap().persona, "You are helpful.");
    r.engine.set_persona("a", "You are terse.", "test").unwrap();
    assert_eq!(r.engine.agent("a").unwrap().persona, "You are terse.");
    let last = &r.engine.memory.history(5).unwrap()[0];
    assert!(last.files.iter().any(|f| f == "agents/a/persona.md"));
    r.engine.revert_memory(&last.commit).unwrap();
    assert_eq!(
        r.engine.journal.agent("a").unwrap().persona,
        "You are helpful."
    );
    assert!(Path::new(r.engine.memory.root()).join(".git").exists());
}

#[test]
fn fixed_overhead_stays_small() {
    let agent = bridge_native::journal::Agent {
        id: "a".into(),
        name: "A".into(),
        model: "m/m".into(),
        workspace: "/w".into(),
        persona: String::new(),
        meta: json!({}),
    };
    let servers: Vec<String> = (0..9).map(|i| format!("server-{i}")).collect();
    let prefix: u64 = context::system(&agent, "", &servers)
        .iter()
        .map(|t| context::tokens(t))
        .sum();
    let tool = context::tokens(&serde_json::to_string(&context::run_tool().schema).unwrap()) + 30;
    eprintln!(
        "fixed overhead: {prefix} prefix + {tool} tool = {}",
        prefix + tool
    );
    assert!(
        prefix + tool <= 1_350,
        "runtime overhead stays within the plan's 1,350 tokens"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn long_conversations_stay_inside_the_working_set() {
    let r = rig_with("[limits]\nworking_set_tokens = 4000");
    let s = r.engine.journal.create_session("a").unwrap().id;
    // Every reply is ~600 tokens, so a dozen turns are well over the cap.
    let reply = json!([{ "text": "z".repeat(2_400) }]);
    let replies: Vec<Value> = std::iter::repeat_n(reply[0].clone(), 50).collect();
    for i in 0..12 {
        r.say(&s, &format!("question number {i}"), json!(replies), None)
            .await;
    }
    let events = r.engine.journal.session_events(&s).unwrap();
    let cuts: Vec<&Value> = events
        .iter()
        .filter(|e| e.kind == "context.omitted")
        .map(|e| &e.data)
        .collect();
    assert!(!cuts.is_empty(), "the cap left out old turns");
    // Rarely: each cut makes room for several more turns.
    assert!(cuts.len() <= 3, "{cuts:?}");
    let msgs = context::messages(&events, 0);
    assert!(
        context::episode_tokens(&msgs) <= 4_000,
        "{}",
        context::episode_tokens(&msgs)
    );
    let bridge_native::model::Msg::User { text, .. } = &msgs[0] else {
        panic!("{msgs:?}")
    };
    assert!(text.contains("- question number 0"), "{text}");
    assert!(
        events.iter().all(|e| e.kind != "turn.error"),
        "no turn failed"
    );
}
