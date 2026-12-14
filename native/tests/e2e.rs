//! End to end: the real binary, the WebSocket protocol, a scripted model, and kill -9.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn setup(home: &Path, ws: &Path, port: u16, script: Value) {
    std::fs::create_dir_all(home).unwrap();
    let script_path = home.join("script.json");
    std::fs::write(&script_path, script.to_string()).unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "listen = \"127.0.0.1:{port}\"\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[agents]]\nid = \"default\"\nname = \"Tester\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            script_path.display(),
            ws.display()
        ),
    )
    .unwrap();
}

fn start(home: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_bridge"))
        .args(["--home", home.to_str().unwrap(), "serve"])
        .spawn()
        .expect("start server")
}

async fn connect(home: &Path, port: u16) -> Ws {
    let token = std::fs::read_to_string(home.join("token")).ok();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let token = token
            .clone()
            .or_else(|| std::fs::read_to_string(home.join("token")).ok());
        if let Some(token) = token {
            let mut req = format!("ws://127.0.0.1:{port}/")
                .into_client_request()
                .unwrap();
            req.headers_mut().insert(
                "sec-websocket-protocol",
                format!("bridge-native-v1, bridge-native.token.{}", token.trim())
                    .parse()
                    .unwrap(),
            );
            if let Ok((ws, _)) = tokio_tungstenite::connect_async(req).await {
                return ws;
            }
        }
        assert!(Instant::now() < deadline, "server did not come up");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn call(ws: &mut Ws, id: u64, method: &str, params: Value, events: &mut Vec<Value>) -> Value {
    ws.send(Message::text(
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
    ))
    .await
    .unwrap();
    loop {
        let Some(Ok(Message::Text(t))) = ws.next().await else {
            panic!("socket closed")
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        if v["id"] == json!(id) {
            assert!(v.get("error").is_none(), "{method} failed: {v}");
            return v["result"].clone();
        }
        events.push(v["params"].clone());
    }
}

async fn wait_event(ws: &mut Ws, events: &mut Vec<Value>, pred: impl Fn(&Value) -> bool) -> Value {
    if let Some(e) = events.iter().find(|e| pred(e)) {
        return e.clone();
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let msg = tokio::time::timeout(left, ws.next())
            .await
            .expect("timed out waiting for event");
        let Some(Ok(Message::Text(t))) = msg else {
            panic!("socket closed")
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        let e = v["params"].clone();
        events.push(e.clone());
        if pred(&e) {
            return e;
        }
    }
}

#[tokio::test]
async fn wrong_token_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    setup(&home, &ws, port, json!([]));
    let mut server = start(&home);
    let _ = connect(&home, port).await; // waits until up
    let mut req = format!("ws://127.0.0.1:{port}/")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "sec-websocket-protocol",
        "bridge-native-v1, bridge-native.token.nope"
            .parse()
            .unwrap(),
    );
    assert!(tokio_tungstenite::connect_async(req).await.is_err());
    server.kill().unwrap();
    let _ = server.wait();
}

#[cfg(unix)]
#[tokio::test]
async fn chat_runs_cells_and_survives_kill_9_mid_cell() {
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    setup(
        &home,
        &ws,
        port,
        json!([
            {"text": "Writing it.", "code": "fs.write('a.txt', 'hello'); print(fs.read('a.txt'))"},
            {"code": "const r = sh('sleep 4; echo slept >> b.txt'); print(r.out)"},
            {"text": "All done."}
        ]),
    );

    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let session = call(
        &mut sock,
        1,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_string();
    call(
        &mut sock,
        2,
        "events.subscribe",
        json!({"session": sid}),
        &mut events,
    )
    .await;
    call(
        &mut sock,
        3,
        "turn.submit",
        json!({"session": sid, "text": "go"}),
        &mut events,
    )
    .await;

    let first = wait_event(&mut sock, &mut events, |e| e["kind"] == "cell.result").await;
    assert_eq!(first["data"]["content"], "hello");
    wait_event(&mut sock, &mut events, |e| {
        e["kind"] == "cell.start" && e["data"]["code"].as_str().unwrap_or("").contains("sleep")
    })
    .await;
    let before_kill = events
        .iter()
        .filter(|e| e["seq"].as_i64().unwrap_or(0) > 0)
        .count();
    assert!(
        before_kill >= 4,
        "durable events were streamed before the crash"
    );

    // Crash in the middle of the second cell.
    unsafe { libc_kill(server.id() as i32) };
    let _ = server.wait();

    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    call(
        &mut sock,
        1,
        "events.subscribe",
        json!({"session": sid, "fromSeq": 0}),
        &mut events,
    )
    .await;
    wait_event(&mut sock, &mut events, |e| e["kind"] == "turn.done").await;

    let durable: Vec<&Value> = events
        .iter()
        .filter(|e| e["seq"].as_i64().unwrap_or(0) > 0)
        .collect();
    let seqs: Vec<i64> = durable.iter().map(|e| e["seq"].as_i64().unwrap()).collect();
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "replay is ordered and has no duplicates"
    );
    let results: Vec<&&Value> = durable
        .iter()
        .filter(|e| e["kind"] == "cell.result")
        .collect();
    assert_eq!(results.len(), 2, "each cell has exactly one result");
    assert!(
        results[1]["data"]["content"]
            .as_str()
            .unwrap()
            .contains("interrupted by a restart")
    );
    let last_reply = durable
        .iter()
        .rev()
        .find(|e| e["kind"] == "assistant.message")
        .unwrap();
    assert_eq!(last_reply["data"]["text"], "All done.");
    assert_eq!(std::fs::read_to_string(ws.join("a.txt")).unwrap(), "hello");
    assert!(
        !ws.join("b.txt").exists(),
        "the interrupted cell was not re-run"
    );

    let usage = call(
        &mut sock,
        2,
        "usage.summary",
        json!({"session": sid}),
        &mut events,
    )
    .await;
    assert_eq!(usage["conversation"]["calls"], 3);
    assert!(
        usage["next"]["tokens"].as_u64().unwrap() > 0,
        "a forecast is given"
    );
    server.kill().unwrap();
    let _ = server.wait();
}

#[cfg(unix)]
#[tokio::test]
async fn restart_expires_a_send_in_the_outbox_countdown() {
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    let recipient = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    recipient.set_nonblocking(true).unwrap();
    let url = format!("http://{}/fixture", recipient.local_addr().unwrap());
    setup(
        &home,
        &ws,
        port,
        json!([
            {"code": format!("return web.request({{url: '{url}', method: 'POST', body: 'fixture'}})")},
            {"text": "Recovered."}
        ]),
    );
    std::fs::write(
        home.join("policy.toml"),
        format!("[[rules]]\neffect = \"fetch\"\ntarget = \"{url}\"\ndecision = \"allow\"\n"),
    )
    .unwrap();

    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let session = call(
        &mut sock,
        1,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap();
    call(
        &mut sock,
        2,
        "events.subscribe",
        json!({"session": sid}),
        &mut events,
    )
    .await;
    call(
        &mut sock,
        3,
        "turn.submit",
        json!({"session": sid, "text": "go"}),
        &mut events,
    )
    .await;
    let staged = wait_event(&mut sock, &mut events, |e| {
        e["kind"] == "approval.request" && e["data"]["kind"] == "send"
    })
    .await;
    unsafe { libc_kill(server.id() as i32) };
    let _ = server.wait();

    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    call(
        &mut sock,
        1,
        "events.subscribe",
        json!({"session": sid, "fromSeq": staged["seq"]}),
        &mut events,
    )
    .await;
    wait_event(&mut sock, &mut events, |e| e["kind"] == "turn.done").await;
    server.kill().unwrap();
    let _ = server.wait();

    let settled: Vec<_> = events
        .iter()
        .filter(|e| e["kind"] == "approval.settled")
        .collect();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0]["data"]["id"], staged["data"]["id"]);
    assert_eq!(settled[0]["data"]["choice"], "expired");
    assert_eq!(settled[0]["data"]["by"], "restart");
    assert!(
        !events
            .iter()
            .any(|e| { matches!(e["kind"].as_str(), Some("approval.request" | "effect.sent")) })
    );
    assert_eq!(
        recipient.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

/// Day-14 crash fuzzing: `kill -9` at pseudo-random moments while a multi-step turn runs, again
/// and again, until it finishes. Every restart must resume; no step's side effect may happen
/// twice; the replayed journal must be ordered with exactly one result per step.
/// `BRIDGE_CRASH_ROUNDS` sets how many kills to attempt (default 6) and `BRIDGE_CRASH_SEED` the
/// pseudo-random kill times.
#[cfg(unix)]
#[tokio::test]
async fn crash_resume_fuzz_never_repeats_an_effect() {
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
    let rounds = env("BRIDGE_CRASH_ROUNDS").unwrap_or(6) as usize;
    // Enough steps that every round can land mid-turn.
    let steps = (rounds * 2).max(12);
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    let mut script: Vec<Value> = (0..steps)
        .map(
            |i| json!({"code": format!("sh('echo step-{i} >> log.txt; sleep 0.4'); print('{i}')")}),
        )
        .collect();
    script.push(json!({"text": "Finished."}));
    setup(&home, &ws, port, Value::Array(script));

    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let session = call(
        &mut sock,
        1,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_string();
    call(
        &mut sock,
        2,
        "turn.submit",
        json!({"session": sid, "text": "go"}),
        &mut events,
    )
    .await;

    // A small deterministic generator, so a failure can be reproduced.
    let mut seed: u64 = env("BRIDGE_CRASH_SEED").unwrap_or(0x5eed_b41d);
    let mut kills = 0;
    let mut finished = false;
    for _ in 0..rounds {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let wait = Duration::from_millis(150 + (seed >> 33) % 700);
        tokio::time::sleep(wait).await;
        let mut probe = connect(&home, port).await;
        let mut seen = vec![];
        call(
            &mut probe,
            1,
            "events.subscribe",
            json!({"session": sid, "fromSeq": 0}),
            &mut seen,
        )
        .await;
        // Give the backlog a moment to arrive, then see whether the turn is already over.
        let _ = tokio::time::timeout(Duration::from_millis(200), async {
            while let Some(Ok(Message::Text(t))) = probe.next().await {
                let v: Value = serde_json::from_str(&t).unwrap();
                seen.push(v["params"].clone());
            }
        })
        .await;
        if seen.iter().any(|e| e["kind"] == "turn.done") {
            finished = true;
            break;
        }
        unsafe { libc_kill(server.id() as i32) };
        let _ = server.wait();
        kills += 1;
        server = start(&home);
    }
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    call(
        &mut sock,
        1,
        "events.subscribe",
        json!({"session": sid, "fromSeq": 0}),
        &mut events,
    )
    .await;
    // After the last kill the restarted runtime finishes the turn on its own.
    wait_event(&mut sock, &mut events, |e| e["kind"] == "turn.done").await;
    let _ = finished;
    eprintln!("crash fuzz: {kills} kills");
    assert!(kills >= 3, "only {kills} kills landed while the turn ran");

    let durable: Vec<&Value> = events
        .iter()
        .filter(|e| e["seq"].as_i64().unwrap_or(0) > 0)
        .collect();
    let seqs: Vec<i64> = durable.iter().map(|e| e["seq"].as_i64().unwrap()).collect();
    assert!(
        seqs.windows(2).all(|w| w[0] < w[1]),
        "replay is ordered with no duplicates"
    );
    // Exactly one result per call the model made.
    let mut calls = std::collections::HashMap::<String, usize>::new();
    for e in &durable {
        if e["kind"] == "assistant.message" {
            for c in e["data"]["calls"].as_array().into_iter().flatten() {
                calls
                    .entry(c["id"].as_str().unwrap().to_string())
                    .or_insert(0);
            }
        }
    }
    for e in &durable {
        if e["kind"] == "cell.result" {
            *calls
                .get_mut(e["data"]["call"].as_str().unwrap())
                .expect("a result for a known call") += 1;
        }
    }
    assert!(
        calls.values().all(|n| *n == 1),
        "one result per call: {calls:?}"
    );
    let reply = durable
        .iter()
        .rev()
        .find(|e| e["kind"] == "assistant.message")
        .unwrap();
    assert_eq!(reply["data"]["text"], "Finished.");
    // At most once: an interrupted step is reported, never re-run.
    let log = std::fs::read_to_string(ws.join("log.txt")).unwrap_or_default();
    let mut lines: Vec<&str> = log.lines().collect();
    let total = lines.len();
    lines.sort();
    lines.dedup();
    assert_eq!(lines.len(), total, "a step ran twice after a crash:\n{log}");
    assert!(total <= steps);
    server.kill().unwrap();
    let _ = server.wait();
}

/// Reconnect reconciliation: a client that remembers a `seq` from a journal that was replaced
/// (a restored or wiped runtime home) is told to reset instead of silently missing events.
#[tokio::test]
async fn a_stale_seq_after_the_journal_is_replaced_resets() {
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    setup(
        &home,
        &ws,
        port,
        json!([{"text": "One."}, {"text": "Two."}]),
    );
    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let described = call(&mut sock, 1, "runtime.describe", json!({}), &mut events).await;
    let journal = described["journal"].as_str().unwrap().to_string();
    let session = call(
        &mut sock,
        2,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_string();
    let sub = call(
        &mut sock,
        3,
        "events.subscribe",
        json!({"session": sid}),
        &mut events,
    )
    .await;
    assert_eq!(sub["reset"], false);
    assert_eq!(sub["journal"], journal.as_str());
    call(
        &mut sock,
        4,
        "turn.submit",
        json!({"session": sid, "text": "hi"}),
        &mut events,
    )
    .await;
    let done = wait_event(&mut sock, &mut events, |e| e["kind"] == "turn.done").await;
    let remembered = done["seq"].as_i64().unwrap();
    server.kill().unwrap();
    let _ = server.wait();

    // The runtime home is replaced: a fresh journal starts from seq 1 again.
    std::fs::remove_dir_all(&home).unwrap();
    setup(&home, &ws, port, json!([{"text": "Fresh."}]));
    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let described = call(&mut sock, 1, "runtime.describe", json!({}), &mut events).await;
    assert_ne!(
        described["journal"],
        journal.as_str(),
        "a new journal has a new id"
    );
    let sub = call(
        &mut sock,
        2,
        "events.subscribe",
        json!({"fromSeq": remembered}),
        &mut events,
    )
    .await;
    assert_eq!(sub["reset"], true);
    let latest = sub["latest"].as_i64().unwrap();
    assert!(latest < remembered);
    assert_eq!(
        sub["seq"], latest,
        "starts live from now, not from the stale seq"
    );
    // Events from the new journal reach the client although their seq is below the old one.
    let session = call(
        &mut sock,
        3,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_string();
    call(
        &mut sock,
        4,
        "turn.submit",
        json!({"session": sid, "text": "again"}),
        &mut events,
    )
    .await;
    let msg = wait_event(&mut sock, &mut events, |e| e["kind"] == "assistant.message").await;
    assert_eq!(msg["data"]["text"], "Fresh.");
    assert!(msg["seq"].as_i64().unwrap() <= remembered);
    server.kill().unwrap();
    let _ = server.wait();
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "kill"]
    fn libc_kill_raw(pid: i32, sig: i32) -> i32;
}
#[cfg(unix)]
unsafe fn libc_kill(pid: i32) {
    unsafe {
        libc_kill_raw(pid, 9);
    }
}

/// Slash commands over the wire, as Bridge sends them: `runtime.describe` lists the commands
/// the runtime reads, `/compact` runs as its own job with a terminal event and a reply, and
/// other "/…" text is an ordinary message.
#[tokio::test]
async fn slash_commands_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    setup(
        &home,
        &ws,
        port,
        json!([{"text": "One."}, {"text": "Two."}, {"text": "A hosts file."}]),
    );
    let mut server = start(&home);
    let mut sock = connect(&home, port).await;
    let mut events = vec![];
    let described = call(&mut sock, 1, "runtime.describe", json!({}), &mut events).await;
    assert_eq!(described["commands"][0][0], "compact", "{described}");
    assert_eq!(described["commands"][1][0], "plan", "{described}");
    assert_eq!(described["commands"][2][0], "approve", "{described}");
    let session = call(
        &mut sock,
        2,
        "sessions.create",
        json!({"agent": "default"}),
        &mut events,
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_string();
    call(&mut sock, 3, "events.subscribe", json!({}), &mut events).await;
    let upload = call(
        &mut sock,
        4,
        "blobs.write",
        json!({"data": "YWJj", "name": "note.txt"}),
        &mut events,
    )
    .await;
    let mut id = 10;
    let path = "/etc/hosts  what is it?  \n";
    let attached = "/compact  keep the attachment  ";
    for text in ["first", "second", "/compact", path, "/compactly", attached] {
        events.clear();
        id += 1;
        let mut params = json!({"session": sid, "text": text});
        if text == attached {
            params["attachments"] = json!([{"name": "note.txt", "handle": upload["handle"]}]);
        }
        let r = call(&mut sock, id, "turn.submit", params, &mut events).await;
        assert_eq!(r["ok"], true, "{r}");
        let done = wait_event(&mut sock, &mut events, |e| {
            matches!(e["kind"].as_str(), Some("turn.done" | "turn.error"))
        })
        .await;
        assert_eq!(done["kind"], "turn.done", "{done}");
    }
    let got = call(
        &mut sock,
        99,
        "sessions.get",
        json!({"id": sid}),
        &mut events,
    )
    .await;
    let evs = got["events"].as_array().unwrap();
    let omitted: Vec<&Value> = evs
        .iter()
        .filter(|e| e["kind"] == "context.omitted")
        .collect();
    assert_eq!(omitted.len(), 1);
    assert_eq!(omitted[0]["data"]["manual"], true);
    let replies: Vec<&str> = evs
        .iter()
        .filter(|e| e["kind"] == "assistant.message")
        .filter_map(|e| e["data"]["text"].as_str())
        .collect();
    assert_eq!(
        replies[2].split(':').next(),
        Some("Compacted 2 earlier turns")
    );
    // The path message went to the model as an ordinary message and got a reply.
    assert_eq!(replies.len(), 6, "{replies:?}");
    for text in [path, "/compactly", attached] {
        let message = evs
            .iter()
            .find(|e| e["kind"] == "user.message" && e["data"]["text"] == text)
            .unwrap();
        assert!(message["data"]["command"].is_null());
        if text == attached {
            assert_eq!(message["data"]["attachments"][0]["name"], "note.txt");
        }
    }
    server.kill().unwrap();
    let _ = server.wait();
}

#[tokio::test]
async fn only_websocket_commands_switch_plan_mode_for_an_a2a_conversation() {
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let (home, ws, port) = (dir.path().join("home"), dir.path().join("ws"), free_port());
    setup(
        &home,
        &ws,
        port,
        json!([
            { "code": "history.search('staging')" },
            { "code": "history.read('missing')" },
            { "text": "Received the text" },
            { "code": "return plan.set(['write the report'])" },
            { "text": "Awaiting approval" },
            { "code": "fs.write('unapproved.txt', 'never')" },
            { "text": "Still planning" },
            { "code": "fs.write('approved.txt', 'done')" },
            { "text": "Finished" }
        ]),
    );
    let _server = Server(start(&home));
    let mut socket = connect(&home, port).await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap();
    let token = bridge_native::server::a2a_token(&home).unwrap();
    let send_a2a = |text: &str| {
        client
            .post(format!("http://127.0.0.1:{port}/a2a/default"))
            .bearer_auth(token.trim())
            .json(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "message/send",
                "params": { "message": {
                    "contextId": "test-plan-context", "role": "user",
                    "parts": [{ "kind": "text", "text": text }]
                }}
            }))
            .send()
    };

    let reply: Value = send_a2a("/plan remote task")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply["result"]["status"]["state"], "completed", "{reply}");
    let session = reply["result"]["contextSession"].as_str().unwrap();
    let mut events = vec![];
    call(
        &mut socket,
        1,
        "events.subscribe",
        json!({ "session": session }),
        &mut events,
    )
    .await;
    let result = call(
        &mut socket,
        2,
        "sessions.get",
        json!({ "id": session }),
        &mut events,
    )
    .await;
    let journal = result["events"].as_array().unwrap();
    assert!(!journal.iter().any(|e| e["kind"] == "plan.mode"));
    assert!(
        journal
            .iter()
            .any(|e| e["kind"] == "user.message" && e["data"]["text"] == "/plan remote task")
    );
    let refusals: Vec<_> = journal
        .iter()
        .filter(|e| e["kind"] == "cell.result")
        .collect();
    assert_eq!(refusals.len(), 2);
    for result in refusals {
        assert_eq!(result["data"]["ok"], false, "{result}");
        assert!(
            result["data"]["content"]
                .as_str()
                .unwrap()
                .contains("conversation history is unavailable"),
            "{result}"
        );
    }
    let after = journal.last().unwrap()["seq"].as_i64().unwrap();

    call(
        &mut socket,
        3,
        "turn.submit",
        json!({ "session": session, "text": "/plan local task" }),
        &mut events,
    )
    .await;
    wait_event(&mut socket, &mut events, |e| {
        e["kind"] == "turn.done" && e["seq"].as_i64().is_some_and(|seq| seq > after)
    })
    .await;

    let reply: Value = send_a2a("/approve").await.unwrap().json().await.unwrap();
    assert_eq!(reply["result"]["status"]["state"], "completed", "{reply}");
    assert_eq!(reply["result"]["contextSession"], session);
    assert!(!ws.join("unapproved.txt").exists());
    let result = call(
        &mut socket,
        4,
        "sessions.get",
        json!({ "id": session }),
        &mut events,
    )
    .await;
    let journal = result["events"].as_array().unwrap();
    assert!(!journal.iter().any(|e| e["kind"] == "plan.approved"));
    assert!(journal.iter().any(|e| e["kind"] == "user.message"
        && e["data"]["text"] == "/approve"
        && e["data"]["mode"] == "plan"));
    let after = journal.last().unwrap()["seq"].as_i64().unwrap();

    call(
        &mut socket,
        5,
        "turn.submit",
        json!({ "session": session, "text": "/approve" }),
        &mut events,
    )
    .await;
    wait_event(&mut socket, &mut events, |e| {
        e["kind"] == "turn.done" && e["seq"].as_i64().is_some_and(|seq| seq > after)
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(ws.join("approved.txt")).unwrap(),
        "done"
    );
    socket.close(None).await.unwrap();
}

#[tokio::test]
async fn sidecar_without_git_keeps_memory_and_recovers_history() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("native");
    let workspace = dir.path().join("work");
    setup(
        &home,
        &workspace,
        0,
        json!([{"code":"fs.write('offline.txt','saved'); print(fs.read('offline.txt'))"},{"text":"Available offline."}]),
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_bridge"))
        .arg("--home")
        .arg(&home)
        .args(["__sidecar", "0"])
        .env("PATH", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let ready = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    let port = ready
        .strip_prefix("READY 127.0.0.1:")
        .unwrap()
        .parse()
        .unwrap();
    let mut ws = connect(&home, port).await;
    let mut events = vec![];
    assert_eq!(
        call(&mut ws, 1, "runtime.describe", json!({}), &mut events).await["memoryHistory"],
        false
    );
    call(
        &mut ws,
        2,
        "memory.write",
        json!({"agent":"default","kind":"profile","text":"Keep this"}),
        &mut events,
    )
    .await;
    let session = call(
        &mut ws,
        3,
        "sessions.create",
        json!({"agent":"default"}),
        &mut events,
    )
    .await;
    let id = &session["id"];
    call(
        &mut ws,
        4,
        "events.subscribe",
        json!({"session":id}),
        &mut events,
    )
    .await;
    call(
        &mut ws,
        5,
        "turn.submit",
        json!({"session":id,"text":"hello"}),
        &mut events,
    )
    .await;
    let result = wait_event(&mut ws, &mut events, |e| e["kind"] == "cell.result").await;
    assert_eq!(result["data"]["content"], "saved");
    assert!(result["data"]["undoError"].is_string());
    assert_eq!(
        std::fs::read_to_string(workspace.join("offline.txt")).unwrap(),
        "saved"
    );
    let reply = wait_event(&mut ws, &mut events, |e| {
        e["kind"] == "assistant.message" && e["data"]["text"] == "Available offline."
    })
    .await;
    assert_eq!(reply["data"]["text"], "Available offline.");
    for (file, mode) in [("", 0o700), ("token", 0o600), ("service.addr", 0o600)] {
        assert_eq!(
            home.join(file).metadata().unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    let learned = call(
        &mut ws,
        6,
        "learner.list",
        json!({"agent":"default"}),
        &mut events,
    )
    .await;
    assert_eq!(learned["memory"], json!([]));
    assert!(learned["skills"].is_array());
    let token = std::fs::read(home.join("token")).unwrap();
    let mut duplicate = start(&home);
    assert!(!duplicate.wait().unwrap().success());
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    let memory = bridge_native::memory::Memory::open(&home).unwrap();
    assert!(memory.history_available);
    assert_eq!(memory.profile().trim(), "Keep this");
    assert!(!memory.history(10).unwrap().is_empty());
    assert_eq!(
        bridge_native::server::load_or_create_token(&home)
            .unwrap()
            .as_bytes(),
        token
    );
}

#[tokio::test]
async fn provider_admin_requires_separate_token_and_does_not_return_keys() {
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    let port = free_port();
    setup(home, &home.join("workspace"), port, json!([]));
    let mut server = start(home);
    let mut ws = connect(home, port).await;
    let admin = std::fs::read_to_string(home.join("admin-token")).unwrap();
    for (id, auth) in ["", admin.trim()].into_iter().enumerate() {
        let frame = json!({"jsonrpc":"2.0","id":id,"adminToken":auth,"method":"providers.save","params":{"id":"openai","key":"fake-only-admin-fixture"}});
        ws.send(Message::text(frame.to_string())).await.unwrap();
        let msg = ws.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(!msg.contains("fake-only-admin-fixture"));
        let response: Value = serde_json::from_str(&msg).unwrap();
        if id == 0 {
            assert!(response["error"].is_object());
            assert!(!home.join("secrets/providers/openai").exists());
        } else {
            assert_eq!(response["result"]["source"], "saved");
        }
    }
    let info = call(&mut ws, 3, "runtime.describe", json!({}), &mut vec![]).await;
    assert!(!info.to_string().contains("fake-only-admin-fixture"));
    assert!(
        info["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "openai" && p["connected"] == true)
    );
    server.kill().unwrap();
    server.wait().unwrap();
}
