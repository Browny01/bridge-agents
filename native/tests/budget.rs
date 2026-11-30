//! Hard budgets stop a turn before a call that could cross a cap.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use serde_json::json;
use std::time::Duration;

async fn run_turn(
    limits: &str,
    script: serde_json::Value,
    price: f64,
) -> Vec<(String, serde_json::Value)> {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script_path = home.join("script.json");
    std::fs::write(&script_path, script.to_string()).unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "{limits}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[providers.models]]\nid = \"priced\"\ninput = {price}\noutput = 0.0\nmax_output = 100\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"mock/priced\"\nworkspace = \"{}\"\n",
            script_path.display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    let session = engine.journal.create_session("a").unwrap();
    let mut rx = engine.journal.subscribe();
    engine.submit(&session.id, "go").unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == session.id && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    })
    .await
    .expect("turn finished");
    engine
        .journal
        .session_events(&session.id)
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.data))
        .collect()
}

#[tokio::test]
async fn turn_dollar_cap_blocks_before_the_call() {
    // ~200 prompt tokens at $5,000 per million is ~$1 per call; the cap is 50 cents.
    let events = run_turn("[limits]\nturn_usd = 0.5", json!([{"text": "hi"}]), 5000.0).await;
    assert!(
        !events.iter().any(|(k, _)| k == "assistant.message"),
        "no call was made"
    );
    let (_, err) = events.iter().find(|(k, _)| k == "turn.error").unwrap();
    assert!(err["message"].as_str().unwrap().contains("limits.turn_usd"));
}

#[tokio::test]
async fn token_cap_stops_a_runaway_loop() {
    let looping: Vec<_> = (0..30)
        .map(|i| json!({"code": format!("print({i})")}))
        .collect();
    let events = run_turn("[limits]\nturn_tokens = 3000", json!(looping), 0.0).await;
    let calls = events
        .iter()
        .filter(|(k, _)| k == "assistant.message")
        .count();
    assert!(
        (2..30).contains(&calls),
        "stopped after a few calls, not all 30 (made {calls})"
    );
    let (_, err) = events.iter().find(|(k, _)| k == "turn.error").unwrap();
    assert!(
        err["message"]
            .as_str()
            .unwrap()
            .contains("limits.turn_tokens")
    );
}
