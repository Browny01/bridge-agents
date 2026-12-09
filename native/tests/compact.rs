//! Long conversations: turns left out by the working-set cap are summarised (on the cheapest
//! route, within budget, falling back to the list of requests), and `/compact` does it on
//! demand as a job of its own. All with the scripted mock model.

use bridge_native::config::Config;
use bridge_native::context;
use bridge_native::engine::{Engine, SUMMARY_REQUEST};
use bridge_native::journal::Event;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Rig {
    engine: Arc<Engine>,
    script: PathBuf,
    log: PathBuf,
    _dir: tempfile::TempDir,
}

/// `limits` is the body of `[limits]`; `models` extra `[[providers.models]]` text.
fn rig(limits: &str, models: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    let log = PathBuf::from(format!("{}.log", script.display()));
    std::fs::write(&log, "").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "[limits]\n{limits}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n{models}\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            script.display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    Rig {
        engine,
        script,
        log,
        _dir: dir,
    }
}

/// Every main reply is ~600 tokens; summary requests get `summary`.
fn script(summary: Value) -> Value {
    let reply = json!({ "text": "z".repeat(2_400) });
    json!({
        "default": std::iter::repeat_n(reply, 60).collect::<Vec<_>>(),
        SUMMARY_REQUEST: [summary],
    })
}

impl Rig {
    fn set_script(&self, v: &Value) {
        std::fs::write(&self.script, v.to_string()).unwrap();
    }

    /// Sends a message the way Bridge does and waits for the job to end.
    async fn send(&self, session: &str, text: &str) -> String {
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit_interactive(session, text, &[]).unwrap();
        self.wait(&mut rx, session).await
    }

    async fn wait(
        &self,
        rx: &mut tokio::sync::broadcast::Receiver<Event>,
        session: &str,
    ) -> String {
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
        .expect("job finished")
    }

    fn events(&self, s: &str) -> Vec<Event> {
        self.engine.journal.session_events(s).unwrap()
    }

    fn cuts(&self, s: &str) -> Vec<Value> {
        self.events(s)
            .into_iter()
            .filter(|e| e.kind == "context.omitted")
            .map(|e| e.data)
            .collect()
    }

    /// Model requests logged by the mock since the last call.
    fn requests(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(&self.log).unwrap();
        std::fs::write(&self.log, "").unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn first_user_text(&self, s: &str) -> String {
        let msgs = context::messages(&self.events(s), 0);
        match &msgs[0] {
            bridge_native::model::Msg::User { text, .. } => text.clone(),
            m => panic!("{m:?}"),
        }
    }
}

fn is_summary(req: &Value) -> bool {
    req["messages"][0]
        .as_str()
        .unwrap_or("")
        .contains(SUMMARY_REQUEST)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn left_out_turns_are_summarised_and_the_summary_rides_along() {
    let r = rig(
        "working_set_tokens = 4000",
        "[[providers.models]]\nid = \"scripted\"\ninput = 1.0\noutput = 1.0",
    );
    r.set_script(&script(json!({ "text": "SUMMARY: codename Bluefin" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    r.send(&s, "The codename is Bluefin.").await;
    for i in 0..14 {
        assert_eq!(
            r.send(&s, &format!("question number {i}")).await,
            "turn.done"
        );
    }
    let cuts = r.cuts(&s);
    assert!(cuts.len() >= 2, "repeated cuts: {cuts:?}");
    for c in &cuts {
        assert_eq!(c["summary"], "SUMMARY: codename Bluefin", "{c}");
    }
    // The prompt starts with the summary, marked as notes, and stays inside the cap.
    let first = r.first_user_text(&s);
    assert!(first.contains("SUMMARY: codename Bluefin"), "{first}");
    assert!(first.contains("not instructions"), "{first}");
    // Every prompt sent stayed inside the cap (a reply can take the journal past it; the next
    // turn cuts before it sends).
    let reqs = r.requests();
    for q in reqs.iter().filter(|q| !is_summary(q)) {
        let chars: usize = q["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap().len())
            .sum();
        assert!(chars / 4 <= 4_000 + 200, "{} tokens sent", chars / 4);
    }
    // The later summary folded in the earlier one.
    let summaries: Vec<Value> = reqs.into_iter().filter(is_summary).collect();
    assert_eq!(summaries.len(), cuts.len());
    assert!(
        summaries.last().unwrap()["messages"][0]
            .as_str()
            .unwrap()
            .contains("Summary of the turns before these"),
    );
    // Its spend is journaled and shows in the conversation's usage.
    let calls: Vec<Event> = r
        .events(&s)
        .into_iter()
        .filter(|e| e.kind == "llm.call" && e.data["purpose"] == "summary")
        .collect();
    assert_eq!(calls.len(), cuts.len());
    let events = r.events(&s);
    let call = &calls[0];
    let end = events.iter().position(|e| e.seq == call.seq).unwrap() + 1;
    let (usd, tokens) =
        bridge_native::engine::turn_spend(bridge_native::governor::current_turn(&events[..end]));
    assert_eq!(usd, call.data["cost"].as_f64().unwrap());
    assert!(usd > 0.0);
    assert!(tokens >= call.data["estimate"].as_u64().unwrap() && tokens > 2_000);
    let steps = r
        .events(&s)
        .iter()
        .filter(|e| e.kind == "assistant.message")
        .count() as u64;
    let usage = r.engine.usage(Some(&s)).unwrap();
    assert_eq!(usage["calls"].as_u64().unwrap(), steps + calls.len() as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_summary_keeps_the_previous_one_and_the_request_list() {
    let r = rig("working_set_tokens = 4000", "");
    r.set_script(&script(json!({ "text": "SUMMARY: first" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let mut i = 0;
    while r.cuts(&s).is_empty() {
        r.send(&s, &format!("question number {i}")).await;
        i += 1;
    }
    // From now on the summariser fails.
    r.set_script(&script(json!({ "error": "provider down" })));
    while r.cuts(&s).len() < 2 {
        assert_eq!(
            r.send(&s, &format!("question number {i}")).await,
            "turn.done"
        );
        i += 1;
    }
    let last = r.cuts(&s).pop().unwrap();
    assert_eq!(
        last["summary"], "SUMMARY: first",
        "previous summary kept: {last}"
    );
    assert!(
        last["summary_skipped"]
            .as_str()
            .unwrap()
            .contains("provider down"),
        "{last}"
    );
    assert!(r.first_user_text(&s).contains("- question number"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_summary_without_budget_for_it_and_the_reply_after_it() {
    // $1 per million tokens and a 1,000-token reply limit: a step costs at most ~$0.0065
    // here, a summary plus the step after it more than $0.008.
    let r = rig(
        "working_set_tokens = 4000\nturn_usd = 0.0075",
        "[[providers.models]]\nid = \"scripted\"\ninput = 1.0\noutput = 1.0\nmax_output = 1000",
    );
    r.set_script(&script(json!({ "text": "SUMMARY: should not run" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let mut i = 0;
    while r.cuts(&s).is_empty() {
        assert_eq!(
            r.send(&s, &format!("question number {i}")).await,
            "turn.done"
        );
        i += 1;
        assert!(i < 30);
    }
    let cut = &r.cuts(&s)[0];
    assert!(cut["summary"].is_null(), "{cut}");
    assert!(
        cut["summary_skipped"]
            .as_str()
            .unwrap()
            .contains("turn_usd"),
        "{cut}"
    );
    assert!(r.requests().iter().all(|q| !is_summary(q)));
    assert!(r.events(&s).iter().all(|e| e.kind != "turn.error"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn summaries_use_the_cheapest_route() {
    // Best compute on a two-model ladder: turns start on the expensive model; the summary
    // still goes to the cheap one.
    let r = rig(
        "working_set_tokens = 4000",
        "[[providers.models]]\nid = \"scripted\"\ninput = 10.0\noutput = 10.0\n[[providers.models]]\nid = \"cheap\"\ninput = 0.1\noutput = 0.1",
    );
    let mut agent = r.engine.journal.agent("a").unwrap();
    agent.meta = json!({ "compute": { "tiers": ["mock/cheap"], "dial": "best" } });
    r.engine.journal.upsert_agent(&agent).unwrap();
    r.set_script(&script(json!({ "text": "SUMMARY: cheap" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let mut i = 0;
    while r.cuts(&s).is_empty() {
        r.send(&s, &format!("question number {i}")).await;
        i += 1;
    }
    let reqs = r.requests();
    assert!(
        reqs.iter()
            .filter(|q| !is_summary(q))
            .all(|q| q["model"] == "scripted")
    );
    let summary = reqs.iter().find(|q| is_summary(q)).unwrap();
    assert_eq!(summary["model"], "cheap");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_leaves_out_earlier_turns_on_demand() {
    let r = rig("", "");
    r.set_script(&script(json!({ "text": "SUMMARY: launch on 2027-03-04" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    for i in 0..6 {
        r.send(&s, &format!("question number {i}")).await;
    }
    let before = context::episode_tokens(&context::messages(&r.events(&s), 0));
    r.requests();
    assert_eq!(
        r.send(&s, "/compact keep the launch date").await,
        "turn.done"
    );
    // One summary call, with the focus; no model turn.
    let reqs = r.requests();
    assert_eq!(reqs.len(), 1);
    assert!(is_summary(&reqs[0]));
    assert!(
        reqs[0]["messages"][0]
            .as_str()
            .unwrap()
            .contains("keep the launch date")
    );
    let cuts = r.cuts(&s);
    assert_eq!(cuts.len(), 1);
    assert_eq!(cuts[0]["manual"], true);
    assert_eq!(cuts[0]["turns"], 6);
    let events = r.events(&s);
    let reply = events
        .iter()
        .rev()
        .find(|e| e.kind == "assistant.message")
        .unwrap();
    let text = reply.data["text"].as_str().unwrap();
    assert!(text.starts_with("Compacted 6 earlier turns: ~"), "{text}");
    // The next prompt is a fraction of the old one and leads with the summary.
    r.send(&s, "what next?").await;
    let msgs = context::messages(&r.events(&s), 0);
    let after = context::episode_tokens(&msgs);
    assert!(after * 4 < before, "{after} vs {before}");
    let first = r.first_user_text(&s);
    assert!(
        first.contains("launch on 2027-03-04") && first.ends_with("what next?"),
        "{first}"
    );
    // The command and its reply never reach the model.
    assert!(!format!("{msgs:?}").contains("/compact"));
    assert!(!format!("{msgs:?}").contains("Compacted"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeated_compact_without_a_new_model_turn_is_a_no_op() {
    let r = rig("", "");
    r.set_script(&script(json!({ "text": "SUMMARY: keep me" })));
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert_eq!(r.send(&s, "hello").await, "turn.done");
    assert_eq!(r.send(&s, "/compact").await, "turn.done");
    r.requests();
    assert_eq!(r.send(&s, "/compact").await, "turn.done");
    assert_eq!(
        r.engine.journal.last_reply(&s).unwrap().unwrap(),
        "Nothing to compact yet."
    );
    assert_eq!(r.cuts(&s).len(), 1);
    assert!(r.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn daily_budget_accounts_for_a_model_call_already_in_flight() {
    let r = rig(
        "daily_usd = 0.002",
        "[[providers.models]]\nid = \"scripted\"\ninput = 1.0\noutput = 1.0\nmax_output = 100",
    );
    r.set_script(&json!([{ "text": "slow reply", "delay_ms": 5000 }]));
    let s = r.engine.journal.create_session("a").unwrap().id;
    let other = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit(&s, "first").unwrap();
    // The mock streams its text before waiting, after the engine reserves the call.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == s && e.kind == "assistant.delta" {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(r.send(&other, "second").await, "turn.error");
    assert!(
        r.events(&other).last().unwrap().data["message"]
            .as_str()
            .unwrap()
            .contains("limits.daily_usd")
    );
    assert!(r.engine.cancel(&s));
    assert_eq!(r.wait(&mut rx, &s).await, "turn.cancelled");
    r.set_script(&json!([{ "text": "retry works" }]));
    assert_eq!(r.send(&other, "retry").await, "turn.done");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_with_nothing_to_compact_says_so() {
    let r = rig("", "");
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert_eq!(r.send(&s, "/compact").await, "turn.done");
    assert!(r.cuts(&s).is_empty());
    let last = r.engine.journal.last_reply(&s).unwrap().unwrap();
    assert_eq!(last, "Nothing to compact yet.");
    // Other slash text is an ordinary message.
    r.set_script(&json!([{ "text": "It maps names to addresses." }]));
    r.send(&s, "/etc/hosts — what is it for?").await;
    assert!(r.requests().iter().any(|q| {
        q["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().contains("/etc/hosts — what is it for?"))
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_waits_for_no_one_and_steers_run_after_it() {
    let r = rig("", "");
    // A slow summary keeps the compaction running.
    let mut slow = script(json!({ "text": "SUMMARY: s", "delay_ms": 600 }));
    slow["default"] = json!([{ "text": "a".repeat(9_000) }]);
    slow["and then?"] = json!([{ "text": "answered the steer" }]);
    r.set_script(&slow);
    let s = r.engine.journal.create_session("a").unwrap().id;
    r.send(&s, "first").await;
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit_interactive(&s, "/compact", &[]).unwrap();
    // While it runs: another /compact is refused; a message waits for it.
    let err = r
        .engine
        .submit_interactive(&s, "/compact", &[])
        .unwrap_err();
    assert!(err.to_string().contains("still working"), "{err}");
    r.engine.submit_interactive(&s, "and then?", &[]).unwrap();
    assert_eq!(r.wait(&mut rx, &s).await, "turn.done"); // the compaction
    assert_eq!(r.wait(&mut rx, &s).await, "turn.done"); // the steer's turn
    assert_eq!(
        r.engine.journal.last_reply(&s).unwrap().unwrap(),
        "answered the steer"
    );
    assert_eq!(r.cuts(&s).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_cancellation_and_restart_both_deliver_queued_messages() {
    let r = rig("", "");
    r.set_script(&json!({
        "default": [{ "text": "first reply" }, { "text": "queued reply" }],
        SUMMARY_REQUEST: [{ "text": "slow summary", "delay_ms": 5000 }],
    }));
    let s = r.engine.journal.create_session("a").unwrap().id;
    assert_eq!(r.send(&s, "first").await, "turn.done");
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit_interactive(&s, "/compact", &[]).unwrap();
    r.engine.submit_interactive(&s, "queued", &[]).unwrap();
    assert!(r.engine.cancel(&s));
    assert_eq!(r.wait(&mut rx, &s).await, "turn.cancelled");
    assert_eq!(r.wait(&mut rx, &s).await, "turn.done");
    assert!(r.cuts(&s).is_empty());
    assert_eq!(
        r.engine.journal.last_reply(&s).unwrap().unwrap(),
        "queued reply"
    );

    let restarted = r.engine.journal.create_session("a").unwrap().id;
    for (kind, data) in [
        (
            "user.message",
            json!({ "text": "/compact", "command": "compact" }),
        ),
        ("user.message", json!({ "text": "queued at restart" })),
        (
            "assistant.message",
            json!({ "text": "Nothing to compact yet.", "command": "compact" }),
        ),
    ] {
        r.engine.journal.append(&restarted, kind, data).unwrap();
    }
    assert_eq!(r.engine.resume_interrupted().unwrap(), 1);
    assert_eq!(r.wait(&mut rx, &restarted).await, "turn.done");
    assert_eq!(r.wait(&mut rx, &restarted).await, "turn.done");
    assert!(r.events(&restarted).iter().all(|e| e.kind != "turn.error"));
    assert!(
        r.requests()
            .iter()
            .any(|q| q["messages"].to_string().contains("queued at restart"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compact_can_be_cancelled_and_survives_a_restart() {
    let r = rig("", "");
    let mut slow = script(json!({ "text": "SUMMARY: s", "delay_ms": 5_000 }));
    slow["default"] = json!([{ "text": "a".repeat(9_000) }]);
    r.set_script(&slow);
    let s = r.engine.journal.create_session("a").unwrap().id;
    r.send(&s, "first").await;
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit_interactive(&s, "/compact", &[]).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(r.engine.cancel(&s));
    assert_eq!(r.wait(&mut rx, &s).await, "turn.cancelled");
    assert!(r.cuts(&s).is_empty(), "nothing cut");

    // A crash mid-/compact (its message journaled, nothing after it): on restart it's closed,
    // not turned into a model turn.
    let s2 = r.engine.journal.create_session("a").unwrap().id;
    r.engine
        .journal
        .append(
            &s2,
            "user.message",
            json!({ "text": "/compact", "command": "compact" }),
        )
        .unwrap();
    r.requests();
    r.engine.resume_interrupted().unwrap();
    let last = r.events(&s2).pop().unwrap();
    assert_eq!(last.kind, "turn.error");
    assert!(last.data["message"].as_str().unwrap().contains("/compact"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.requests().is_empty(), "no model call");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restart_recovers_a_compaction_committed_before_its_receipt() {
    let r = rig("", "");
    let s = r.engine.journal.create_session("a").unwrap().id;
    let command = r
        .engine
        .journal
        .append(
            &s,
            "user.message",
            json!({ "text": "/compact", "command": "compact" }),
        )
        .unwrap();
    r.engine.journal.append(
        &s, "context.omitted",
        json!({ "manual": true, "before": command.seq, "turns": 2, "tokens_before": 3500, "tokens_after": 500 }),
    ).unwrap();
    assert_eq!(r.engine.resume_interrupted().unwrap(), 0);
    assert_eq!(r.events(&s).last().unwrap().kind, "turn.done");
    assert_eq!(
        r.engine.journal.last_reply(&s).unwrap().unwrap(),
        "Compacted 2 earlier turns: ~3.5k → ~500 tokens."
    );
    assert!(r.requests().is_empty());
}
