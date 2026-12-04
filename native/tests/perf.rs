//! Kernel overhead per step, measured from the journal: the time from one step's cell result
//! to the next model reply is the runtime's own work (loading events, recall, folding, building
//! the prompt, budget checks) plus a mock model that answers instantly. Run with
//! `cargo test --release --test perf -- --ignored --nocapture`.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn engine(script: Value, extra: &str) -> (Arc<Engine>, tempfile::TempDir) {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("script.json"), script.to_string()).unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "[learner]\nenabled = false\n{extra}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"default\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            home.join("script.json").display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    (Engine::open(Config::load(&home).unwrap()).unwrap(), dir)
}

/// Runs one turn and returns the gaps (ms) between each cell result and the next reply.
async fn step_gaps(e: &Arc<Engine>, session: &str, text: &str) -> Vec<i64> {
    let mut rx = e.journal.subscribe();
    let from = e.journal.last_seq().unwrap();
    e.submit(session, text).unwrap();
    tokio::time::timeout(Duration::from_secs(600), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if ev.session == session && matches!(ev.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    })
    .await
    .expect("turn finished");
    let events: Vec<_> = e
        .journal
        .session_events(session)
        .unwrap()
        .into_iter()
        .filter(|x| x.seq > from)
        .collect();
    let mut gaps = Vec::new();
    for (i, ev) in events.iter().enumerate() {
        if ev.kind != "cell.result" {
            continue;
        }
        if let Some(next) = events[i + 1..]
            .iter()
            .find(|x| x.kind == "assistant.message")
        {
            gaps.push(next.at - ev.at);
        }
    }
    gaps
}

fn report(label: &str, gaps: &[i64]) {
    let mut g = gaps.to_vec();
    g.sort();
    let mean = g.iter().sum::<i64>() as f64 / g.len().max(1) as f64;
    let p95 = g[(g.len() * 95 / 100).min(g.len() - 1)];
    println!(
        "{label}: {} steps, kernel overhead mean {mean:.1} ms, p95 {p95} ms, max {} ms",
        g.len(),
        g.last().unwrap()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "benchmark"]
async fn kernel_overhead_per_step() {
    // Each step prints ~1,500 characters, so the conversation grows and folds as it goes.
    let step = json!({ "code": "print('lorem ipsum dolor sit amet '.repeat(55))" });
    let steps: Vec<Value> = std::iter::repeat_n(step, 2000).collect();
    let (e, _d) = engine(
        json!({ "bench": steps, "default": [{ "text": "ok" }] }),
        "[limits]\nmax_steps_per_turn = 600\nturn_tokens = 100000000\ndaily_usd = 100.0",
    );
    // Some memory to search, as a real agent would have.
    for i in 0..200 {
        e.memory
            .save(
                &bridge_native::memory::Belief {
                    scope: "shared".into(),
                    subject: format!("note {i}"),
                    text: format!(
                        "Project {i} uses the staging server and a weekly report about invoices and customers {i}."
                    ),
                    provenance: "you".into(),
                    observed: "2026-12-01".into(),
                    source: "bench".into(),
                },
                "bench",
            )
            .unwrap();
    }
    let session = e.journal.create_session("default").unwrap().id;
    let t = Instant::now();
    let first = step_gaps(&e, &session, "bench: run the report for the staging server").await;
    report("one long turn (600 steps)", &first);
    // A second turn on the now-long conversation (steering continues the same script).
    let second = step_gaps(&e, &session, "bench again: one more pass").await;
    report("second turn on a long conversation", &second);
    println!(
        "conversation: {} events, total {:.1} s",
        e.journal.session_events(&session).unwrap().len(),
        t.elapsed().as_secs_f64()
    );
}

/// Recall on a real home: tokens of [Memory] notes per user message, broad search vs recall.
/// `BRIDGE_EVAL_HOME=~/.bridge-native cargo test --release --test perf recall -- --ignored --nocapture`
/// Prints counts only.
#[test]
#[ignore = "benchmark on a real home"]
fn recall_tokens_on_a_real_home() {
    let Ok(home) = std::env::var("BRIDGE_EVAL_HOME") else {
        return;
    };
    let home = std::path::PathBuf::from(home);
    let memory = bridge_native::memory::Memory::open(&home).unwrap();
    let journal = bridge_native::journal::Journal::open(&home).unwrap();
    let mut messages: Vec<(String, String)> = Vec::new();
    for s in journal.all_sessions().unwrap() {
        for e in journal.session_events(&s.id).unwrap() {
            if e.kind == "user.message" {
                let text: String = e.data["text"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(600)
                    .collect();
                messages.push((s.agent.clone(), text));
            }
        }
    }
    let tokens = |hits: &[bridge_native::memory::Belief]| {
        if hits.is_empty() {
            0
        } else {
            bridge_native::context::tokens(&bridge_native::memory::notes(hits))
        }
    };
    let (mut before, mut after, mut with_before, mut with_after) = (0, 0, 0, 0);
    for (agent, text) in &messages {
        let b: Vec<_> = memory.search(agent, text, 3).unwrap();
        let a: Vec<_> = memory.recall(agent, text, 3).unwrap();
        before += tokens(&b);
        after += tokens(&a);
        with_before += (!b.is_empty()) as usize;
        with_after += (!a.is_empty()) as usize;
    }
    println!(
        "{} user messages: [Memory] notes on {with_before} → {with_after}, {before} → {after} tokens in all",
        messages.len()
    );
    let skills = bridge_native::skills::Skills::open(memory.root()).unwrap();
    let tokens = |hits: &[bridge_native::skills::Skill]| {
        if hits.is_empty() {
            0
        } else {
            bridge_native::context::tokens(&bridge_native::skills::notes(hits))
        }
    };
    let (mut before, mut after, mut with_before, mut with_after) = (0, 0, 0, 0);
    for (_, text) in &messages {
        let b = skills.search(text, 2).unwrap();
        let a = skills.recall(text, 2).unwrap();
        before += tokens(&b);
        after += tokens(&a);
        with_before += (!b.is_empty()) as usize;
        with_after += (!a.is_empty()) as usize;
    }
    println!(
        "{} skills: [Skills] notes on {with_before} → {with_after} messages, {before} → {after} tokens in all",
        skills.list().len()
    );
}
