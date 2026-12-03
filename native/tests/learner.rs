//! Day 12 "done when": a repeated task produces a proposed skill whose test passes. Also covers
//! approving and using the skill, taking it back for good, read-only tests, and memory
//! consolidation as one revertible commit.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use bridge_native::memory::Belief;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

/// Answers every request with "weather for <path>".
fn weather_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/").to_string();
            let body = format!("weather for {path}");
            let mut out = stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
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
            "[learner]\nenabled = false\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"default\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            home.join("script.json").display(),
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    std::fs::write(
        home.join("policy.toml"),
        "[[rules]]\neffect = \"fetch\"\ntarget = \"http://127.0.0.1:**\"\ndecision = \"allow\"\n",
    )
    .unwrap();
    (Engine::open(Config::load(&home).unwrap()).unwrap(), dir)
}

async fn chat(e: &Arc<Engine>, text: &str) -> String {
    let session = e.journal.create_session("default").unwrap();
    let mut rx = e.journal.subscribe();
    e.submit(&session.id, text).unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if ev.session == session.id && matches!(ev.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    })
    .await
    .expect("turn finished");
    session.id
}

fn cell_outputs(e: &Engine, session: &str) -> Vec<Value> {
    e.journal
        .session_events(session)
        .unwrap()
        .into_iter()
        .filter(|x| x.kind == "cell.result")
        .map(|x| x.data)
        .collect()
}

fn belief(subject: &str, text: &str, observed: &str) -> Belief {
    Belief {
        scope: "shared".into(),
        subject: subject.into(),
        text: text.into(),
        provenance: "you".into(),
        observed: observed.into(),
        source: "test".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repeated_task_becomes_a_tested_skill_you_approve_or_take_back() {
    let port = weather_server();
    let fetch = |city: &str| {
        format!(
            "// check the weather\nconst r = await web.fetch('http://127.0.0.1:{port}/w/{city}?format=3');\nconst line = r.text.split('\\n')[0].trim();\nprint(line.length > 200 ? line.slice(0, 200) : line);"
        )
    };
    // Model prompts first: the mock answers with the first key found in the request.
    let (e, _d) = engine(json!({
        "An agent ran the same code step for these requests:\n- what's the weather in": [{ "text": "Sure: {\"name\": \"city-weather\", \"description\": \"Get the current weather for a city.\", \"inputs\": {\"input1\": \"city\"}}" }],
        "These are saved notes": [{ "text": "[{\"subjects\": [\"city\", \"home\"], \"subject\": \"home city\", \"text\": \"Lives in Perth, WA.\"}]" }],
        "weather in Perth": [{ "code": "print(await help('web'))" }, { "code": fetch("Perth") }, { "text": "Sunny." }],
        "weather in London": [{ "code": fetch("London") }, { "text": "Rainy." }],
        "save note alpha": [{ "code": "await fs.write('notes/alpha.txt', 'first note'); print(await fs.list('notes'))" }, { "text": "Saved." }],
        "save note beta": [{ "code": "await fs.write('notes/beta.txt', 'second note'); print(await fs.list('notes'))" }, { "text": "Saved." }],
        "use the weather skill": [{ "code": "return await skills.run('city-weather', { city: 'Tokyo' })" }, { "text": "Done." }],
        "default": [{ "text": "ok" }]
    }));
    // The same task in two conversations, and a write task twice.
    chat(&e, "what's the weather in Perth?").await;
    chat(&e, "what's the weather in London today").await;
    chat(&e, "save note alpha please").await;
    chat(&e, "save note beta please").await;
    // Memory with an exact repeat and two notes that say the same thing.
    for b in [
        belief("coffee", "Likes flat whites.", "2026-11-01"),
        belief("coffee order", "likes flat whites", "2026-12-01"),
        belief("city", "Lives in Perth.", "2026-11-01"),
        belief("home", "Lives in Perth, WA.", "2026-11-02"),
    ] {
        e.memory.save(&b, "test").unwrap();
    }

    let out = e.learn(None).await.unwrap();
    let skills = out["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 2, "{out:#}");
    let weather = skills
        .iter()
        .find(|s| s["name"] == "city-weather")
        .expect("named by the model");
    assert_eq!(weather["uses"], 2);
    assert_eq!(weather["test"]["ok"], true, "{weather:#}");
    assert!(
        weather["test"]["output"]
            .as_str()
            .unwrap()
            .contains("weather for /w/London?format=3"),
        "the test replays the last use's inputs: {weather:#}"
    );
    // A step that writes can't pass a test that may only read.
    let notes = skills.iter().find(|s| s["name"] != "city-weather").unwrap();
    assert_eq!(notes["test"]["ok"], false);
    assert!(
        notes["test"]["error"]
            .as_str()
            .unwrap()
            .contains("only reads"),
        "{notes:#}"
    );

    // The skill: a parameterized script, switched off until approved, in one commit.
    let dir = e.skills.root().join("city-weather");
    let script = std::fs::read_to_string(dir.join("skill.js")).unwrap();
    assert!(
        script.contains(&format!(
            "web.fetch(`http://127.0.0.1:{port}/w/${{args.city}}?format=3`)"
        )),
        "{script}"
    );
    assert!(!e.skills.get("city-weather").unwrap().enabled);
    let list = e.learner_list(Some("default")).unwrap();
    let row = list["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "city-weather")
        .unwrap()
        .clone();
    assert_eq!(row["status"], "proposed");
    assert_eq!(row["args"], json!({ "city": "London" }));
    assert!(row["commit"].as_str().is_some());
    let history = e.memory.history(10).unwrap();
    assert!(history.iter().any(|c| {
        c.message
            .starts_with("Learner: propose skill `city-weather`")
    }));

    // Memory: the repeat is dropped and the two Perth notes become one, in one commit.
    let shared: Vec<String> = e
        .memory
        .scope_beliefs("shared")
        .iter()
        .map(|b| b.subject.clone())
        .collect();
    assert_eq!(shared, vec!["coffee order", "home city"], "{shared:?}");
    let consolidation = history
        .iter()
        .find(|c| {
            c.message
                .starts_with("Learner: consolidate shared memory (4 → 2")
        })
        .expect("one commit");
    assert_eq!(list["memory"][0]["commit"], json!(consolidation.commit));

    // Approve it, and the agent runs it in one step with new inputs.
    e.learner_approve("city-weather").unwrap();
    assert!(e.skills.get("city-weather").unwrap().enabled);
    assert_eq!(
        e.learner_list(None).unwrap()["skills"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "city-weather")
            .unwrap()["status"],
        "approved"
    );
    let s = chat(&e, "use the weather skill").await;
    let cells = cell_outputs(&e, &s);
    assert_eq!(cells[0]["ok"], true, "{cells:#?}");
    assert!(
        cells[0]["content"].as_str().unwrap().contains("/w/Tokyo"),
        "{cells:#?}"
    );

    // Take the other one back: gone, and the same step isn't proposed again.
    let other = notes["name"].as_str().unwrap().to_string();
    e.learner_remove(&other).unwrap();
    assert!(e.skills.get(&other).is_err());
    let again = e.learn(None).await.unwrap();
    assert!(again["skills"].as_array().unwrap().is_empty(), "{again:#}");

    // A consolidation can be undone like any memory change.
    e.revert_memory(&consolidation.commit).unwrap();
    assert_eq!(e.memory.scope_beliefs("shared").len(), 4);
}
