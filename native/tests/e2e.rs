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
    Command::new(env!("CARGO_BIN_EXE_bridge-native"))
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
