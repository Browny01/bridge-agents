//! Day 7 "done when": idle routines use no tokens; a recorded routine replays with at least 90%
//! fewer tokens. Also covers watchers (page, check script), webhooks, quiet runs and catch-up.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use bridge_native::routines::{Routine, Watch};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn page_server(body: Arc<Mutex<String>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
            }
            let b = body.lock().unwrap().clone();
            let mut out = stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{b}",
                b.len()
            );
        }
    });
    port
}

fn engine(script: Value) -> (Arc<Engine>, tempfile::TempDir) {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("script.json"), script.to_string()).unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "timezone = \"Australia/Perth\"\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"default\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            home.join("script.json").display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    // Watching a page on this computer is opt-in, as for any fetch.
    std::fs::write(
        home.join("policy.toml"),
        "[[rules]]\neffect = \"fetch\"\ntarget = \"http://127.0.0.1:**\"\ndecision = \"allow\"\n",
    )
    .unwrap();
    (Engine::open(Config::load(&home).unwrap()).unwrap(), dir)
}

fn routine(name: &str) -> Routine {
    Routine {
        name: name.into(),
        agent: "default".into(),
        enabled: true,
        ..Default::default()
    }
}

/// Total model tokens recorded anywhere in the journal.
fn model_tokens(e: &Engine) -> i64 {
    e.journal
        .since(0, i64::MAX)
        .unwrap()
        .iter()
        .filter(|x| matches!(x.kind.as_str(), "assistant.message" | "llm.call"))
        .map(|x| {
            let u = &x.data["usage"];
            ["input", "output", "cache_read", "cache_write"]
                .iter()
                .map(|k| u[k].as_i64().unwrap_or(0))
                .sum::<i64>()
        })
        .sum()
}

#[tokio::test]
async fn idle_routines_use_no_tokens() {
    let body = Arc::new(Mutex::new("Price: 999".to_string()));
    let port = page_server(body.clone());
    let (e, _d) = engine(json!([{ "text": "should not be called" }]));
    e.routines
        .save(
            Routine {
                when: "every day at 9am".into(),
                prompt: "Brief me.".into(),
                ..routine("Brief")
            },
            "t",
        )
        .unwrap();
    e.routines
        .save(
            Routine {
                watch: Some(Watch {
                    url: Some(format!("http://127.0.0.1:{port}/")),
                    ..Default::default()
                }),
                prompt: "Tell me the new price.".into(),
                ..routine("Price")
            },
            "t",
        )
        .unwrap();
    e.routines
        .save(
            Routine {
                when: "every 1 minutes".into(),
                watch: Some(Watch {
                    check: Some("return 0".into()),
                    ..Default::default()
                }),
                prompt: "Act on it.".into(),
                ..routine("Check")
            },
            "t",
        )
        .unwrap();
    // Make the check due, and let the page watcher take its baseline.
    let mut st = e.routine_state("check");
    st.first_seen = bridge_native::journal::now() - 120_000;
    e.journal
        .kv_set("routines", "check", &serde_json::to_value(&st).unwrap())
        .unwrap();
    for _ in 0..3 {
        e.tick().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    // The page didn't change, the check returned nothing, and 9am isn't here: no model calls.
    let fired = e
        .fire("price", json!({ "kind": "schedule" }))
        .await
        .unwrap();
    assert_eq!(fired, 0, "an unchanged page doesn't wake the agent");
    assert_eq!(model_tokens(&e), 0);
    assert!(e.journal.runs("check", 10).unwrap().is_empty());
    assert!(
        e.routine_state("price").watch.is_some(),
        "baseline taken without the model"
    );
}

#[tokio::test]
async fn page_change_wakes_the_agent_with_the_diff() {
    let body = Arc::new(Mutex::new("Price: 999\nIn stock: no".to_string()));
    let port = page_server(body.clone());
    let (e, _d) = engine(json!([{ "text": "Price dropped to 899." }]));
    e.routines
        .save(
            Routine {
                watch: Some(Watch {
                    url: Some(format!("http://127.0.0.1:{port}/")),
                    ..Default::default()
                }),
                prompt: "Tell me what changed.".into(),
                ..routine("Price")
            },
            "t",
        )
        .unwrap();
    e.tick().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    *body.lock().unwrap() = "Price: 899\nIn stock: no".into();
    let run = e
        .fire("price", json!({ "kind": "schedule" }))
        .await
        .unwrap();
    assert!(run > 0);
    let r = &e.journal.runs("price", 1).unwrap()[0];
    assert_eq!((r.status.as_str(), r.trigger.as_str()), ("ok", "url"));
    let session = e.routine_state("price").session.unwrap();
    let events = e.journal.session_events(&session).unwrap();
    let ask = events.iter().find(|x| x.kind == "user.message").unwrap();
    let text = ask.data["text"].as_str().unwrap();
    assert!(
        text.contains("+ Price: 899") && text.contains("- Price: 999"),
        "{text}"
    );
    assert!(text.contains("untrusted data"));
}

#[tokio::test]
async fn recorded_routine_replays_with_far_fewer_tokens() {
    let (e, _d) = engine(json!([
        { "code": "const n = 2 + 3; print('computed'); return n" },
        { "code": "return 'Total: ' + (2 + 3)" },
        { "text": "Total: 5" }
    ]));
    e.routines
        .save(
            Routine {
                when: "every day at 9am".into(),
                prompt: "Add the numbers and report the total.".into(),
                ..routine("Totals")
            },
            "t",
        )
        .unwrap();
    e.fire("totals", json!({ "kind": "manual" })).await.unwrap();
    let first = e.journal.runs("totals", 1).unwrap()[0].clone();
    assert_eq!(
        (first.status.as_str(), first.mode.as_str()),
        ("ok", "agent")
    );
    assert!(first.tokens > 0);
    let compiled = e.compile_routine("totals").unwrap();
    assert!(compiled.script.contains("2 + 3"));
    e.fire("totals", json!({ "kind": "manual" })).await.unwrap();
    let second = e.journal.runs("totals", 1).unwrap()[0].clone();
    assert_eq!(
        (second.status.as_str(), second.mode.as_str()),
        ("ok", "script")
    );
    assert!(
        second.tokens * 10 <= first.tokens,
        "replay used {} tokens vs {}",
        second.tokens,
        first.tokens
    );
    assert_eq!(second.summary, "Total: 5");
    let session = e.routine_state("totals").session.unwrap();
    let out = e.journal.session_events(&session).unwrap();
    assert!(
        out.iter().any(|x| x.kind == "routine.output"
            && x.data["text"].as_str().unwrap().ends_with("Total: 5"))
    );
}

#[tokio::test]
async fn scripts_are_quiet_without_output_and_fall_back_to_the_agent() {
    let (e, _d) = engine(json!([{ "text": "Fixed it by hand." }]));
    e.routines
        .save(
            Routine {
                when: "every 30 minutes".into(),
                script: "return ''".into(),
                ..routine("Watchdog")
            },
            "t",
        )
        .unwrap();
    e.fire("watchdog", json!({ "kind": "schedule" }))
        .await
        .unwrap();
    assert_eq!(e.journal.runs("watchdog", 1).unwrap()[0].status, "quiet");
    assert!(
        e.routine_state("watchdog")
            .session
            .map(|s| e.journal.session_events(&s).unwrap().is_empty())
            .unwrap_or(true),
        "a quiet run adds nothing to the conversation"
    );
    e.routines
        .save(
            Routine {
                when: "every day at 9am".into(),
                script: "throw new Error('site changed')".into(),
                prompt: "Do the report.".into(),
                ..routine("Report")
            },
            "t",
        )
        .unwrap();
    e.fire("report", json!({ "kind": "manual" })).await.unwrap();
    let r = &e.journal.runs("report", 1).unwrap()[0];
    assert_eq!(
        (r.status.as_str(), r.mode.as_str()),
        ("ok", "script → agent")
    );
    let session = e.routine_state("report").session.unwrap();
    let ask = e
        .journal
        .session_events(&session)
        .unwrap()
        .into_iter()
        .find(|x| x.kind == "user.message")
        .unwrap();
    assert!(ask.data["text"].as_str().unwrap().contains("site changed"));
}

#[tokio::test]
async fn checks_and_webhooks_fire_with_their_data() {
    let (e, _d) = engine(json!([{ "text": "Bought." }, { "text": "Deployed." }]));
    e.routines
        .save(
            Routine {
                when: "every 5 minutes".into(),
                watch: Some(Watch {
                    check: Some("return { price: 800, below: 900 }".into()),
                    ..Default::default()
                }),
                prompt: "Buy if it's below the target.".into(),
                ..routine("Deal")
            },
            "t",
        )
        .unwrap();
    e.fire("deal", json!({ "kind": "schedule" })).await.unwrap();
    let r = &e.journal.runs("deal", 1).unwrap()[0];
    assert_eq!(r.trigger, "check");
    let session = e.routine_state("deal").session.unwrap();
    let ask = e
        .journal
        .session_events(&session)
        .unwrap()
        .into_iter()
        .find(|x| x.kind == "user.message")
        .unwrap();
    assert!(
        ask.data["text"]
            .as_str()
            .unwrap()
            .contains("\"price\": 800")
    );

    e.routines
        .save(
            Routine {
                watch: Some(Watch {
                    webhook: true,
                    ..Default::default()
                }),
                prompt: "A deploy finished; check it.".into(),
                ..routine("Deploys")
            },
            "t",
        )
        .unwrap();
    e.tick().await; // issues the webhook key
    let key = e.routine_state("deploys").webhook_key.unwrap();
    assert!(e.webhook("deploys", "wrong", "{}").is_err());
    e.webhook("deploys", &key, r#"{"status": "ready"}"#)
        .unwrap();
    for _ in 0..50 {
        if e.journal
            .runs("deploys", 1)
            .unwrap()
            .first()
            .is_some_and(|r| r.status != "running")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let r = &e.journal.runs("deploys", 1).unwrap()[0];
    assert_eq!((r.status.as_str(), r.trigger.as_str()), ("ok", "webhook"));
}

#[tokio::test]
async fn due_schedules_fire_and_long_missed_ones_wait() {
    let (e, _d) = engine(json!([{ "text": "Nothing to report." }]));
    e.routines
        .save(
            Routine {
                when: "every 2 minutes".into(),
                prompt: "Check.".into(),
                ..routine("Often")
            },
            "t",
        )
        .unwrap();
    let mut st = e.routine_state("often");
    st.first_seen = bridge_native::journal::now() - 5 * 60_000;
    e.journal
        .kv_set("routines", "often", &serde_json::to_value(&st).unwrap())
        .unwrap();
    e.tick().await;
    for _ in 0..50 {
        if e.journal
            .runs("often", 1)
            .unwrap()
            .first()
            .is_some_and(|r| r.status != "running")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        e.journal.runs("often", 1).unwrap()[0].status,
        "quiet",
        "'Nothing to report' is quiet"
    );
    let row = e.routine_row(&e.routines.get("often").unwrap()).unwrap();
    assert!(row["next"].as_i64().unwrap() > bridge_native::journal::now());
    assert!(
        row["description"]
            .as_str()
            .unwrap()
            .starts_with("Every 2 minutes")
    );
}
