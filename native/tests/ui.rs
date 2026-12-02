//! Day 11 "done when": a 10,000-row chart costs ≤ 100 model tokens (Bridge gets its points
//! from the runtime, thinned to fit). Also tables paged over the real WebSocket, forms whose
//! answers come back to the agent as a typed message, and readable errors for bad specs.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn rpc(ws: &mut Ws, id: u64, method: &str, params: Value) -> Value {
    ws.send(Message::text(
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
    ))
    .await
    .unwrap();
    loop {
        if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    }
}

struct Rig {
    engine: std::sync::Arc<Engine>,
    script: std::path::PathBuf,
    ws_dir: std::path::PathBuf,
    port: u16,
    token: String,
    _dir: tempfile::TempDir,
}

async fn rig() -> Rig {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    let ws_dir = dir.path().join("ws");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "listen = \"127.0.0.1:{port}\"\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{s}\"\n[[providers.models]]\nid = \"m\"\n[[agents]]\nid = \"a\"\nname = \"Alpha\"\nmodel = \"mock/m\"\nworkspace = \"{ws}\"\n",
            s = script.display(),
            ws = ws_dir.display()
        ),
    )
    .unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    tokio::spawn(bridge_native::server::serve(engine.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let token = std::fs::read_to_string(home.join("token"))
        .unwrap()
        .trim()
        .to_string();
    Rig {
        engine,
        script,
        ws_dir,
        port,
        token,
        _dir: dir,
    }
}

impl Rig {
    async fn connect(&self) -> Ws {
        let mut req = format!("ws://127.0.0.1:{}/", self.port)
            .into_client_request()
            .unwrap();
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            format!("bridge-native-v1, bridge-native.token.{}", self.token)
                .parse()
                .unwrap(),
        );
        tokio_tungstenite::connect_async(req).await.unwrap().0
    }

    async fn wait_done(
        &self,
        session: &str,
        rx: &mut tokio::sync::broadcast::Receiver<bridge_native::journal::Event>,
    ) {
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let e = rx.recv().await.unwrap();
                if e.session == session && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                    assert_eq!(e.kind, "turn.done", "{:?}", e.data);
                    break;
                }
            }
        })
        .await
        .expect("turn finished");
    }
}

impl Rig {
    fn script(&self, v: Value) {
        std::fs::write(&self.script, v.to_string()).unwrap();
    }

    async fn turn(&self, session: &str, text: &str) -> Vec<bridge_native::journal::Event> {
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit(session, text).unwrap();
        self.wait_done(session, &mut rx).await;
        self.engine.journal.session_events(session).unwrap()
    }
}

fn last_result(events: &[bridge_native::journal::Event]) -> &Value {
    &events
        .iter()
        .rev()
        .find(|e| e.kind == "cell.result")
        .unwrap()
        .data
}

#[tokio::test(flavor = "multi_thread")]
async fn a_10000_row_chart_costs_under_100_tokens() {
    let r = rig().await;
    std::fs::create_dir_all(&r.ws_dir).unwrap();
    let mut csv = String::from("date,revenue,cost\n");
    let start = jiff::civil::date(2000, 1, 1);
    for i in 0..10_000i64 {
        let d = start.checked_add(jiff::Span::new().days(i)).unwrap();
        let revenue = if i == 7_777 {
            99_999.0
        } else {
            1000.0 + (i % 30) as f64 * 10.0
        };
        csv.push_str(&format!("{d},{revenue},{}\n", 500 + i % 11));
    }
    std::fs::write(r.ws_dir.join("sales.csv"), &csv).unwrap();
    let code = "return ui.show({kind: 'chart', type: 'line', data: 'sales.csv', x: 'date', y: 'revenue', title: 'Revenue'})";
    r.script(json!([{ "code": code }, { "text": "Here is the chart." }]));
    let session = r.engine.journal.create_session("a").unwrap().id;
    let events = r.turn(&session, "chart my sales").await;
    let result = last_result(&events);
    let content = result["content"].as_str().unwrap();
    assert!(
        content.contains("chart of 10,000 rows from sales.csv"),
        "{content}"
    );
    // What the model writes (the call) and reads back (the result) for the whole chart.
    let call = events
        .iter()
        .find(|e| e.kind == "assistant.message")
        .unwrap()
        .data["calls"][0]["args"]
        .as_str()
        .unwrap()
        .to_string();
    let cost = bridge_native::context::tokens(&call) + bridge_native::context::tokens(content);
    eprintln!("TOKENS 10,000-row chart: {cost} (call {call:?}, result {content:?})");
    assert!(cost <= 100, "{cost} tokens");

    // Bridge gets the spec with a handle, and the points from the runtime.
    let ui = &result["ui"][0];
    assert!(ui["id"].as_str().unwrap().starts_with('u'));
    assert_eq!(ui["spec"]["rows"], 10_000);
    let handle = ui["spec"]["data"].as_str().unwrap().to_string();
    let mut ws = r.connect().await;
    let pts = rpc(
        &mut ws,
        1,
        "ui.data",
        json!({"handle": handle, "chart": "line", "x": "date", "y": ["revenue"], "points": 400}),
    )
    .await;
    let rows = pts["result"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 400);
    assert_eq!(rows[0][0], "2000-01-01");
    assert_eq!(
        rows[399][0],
        csv.lines().last().unwrap().split(',').next().unwrap()
    );
    assert!(rows.iter().any(|p| p[1] == 99_999), "the spike is kept");
    assert_eq!(pts["result"]["xKind"], "date");
    let bytes = serde_json::to_string(&pts["result"]).unwrap().len();
    assert!(bytes < 20_000, "{bytes} bytes for the phone");
    // A page of the table view, sorted and filtered.
    let page = rpc(
        &mut ws,
        2,
        "ui.data",
        json!({"handle": handle, "offset": 0, "limit": 3, "sort": "revenue", "desc": true}),
    )
    .await;
    assert_eq!(page["result"]["total"], 10_000);
    assert_eq!(page["result"]["rows"][0][1], 99_999);
    let found = rpc(
        &mut ws,
        3,
        "ui.data",
        json!({"handle": handle, "filter": "2027-04-0"}),
    )
    .await;
    assert_eq!(found["result"]["total"], 9);
}

#[tokio::test(flavor = "multi_thread")]
async fn forms_send_typed_answers_back_to_the_agent() {
    let r = rig().await;
    r.script(json!([
        { "code": "return ui.show([{kind: 'metric', label: 'Budget', value: 1200, delta: '+5%'}, {kind: 'form', title: 'Trip', fields: [{name: 'city', required: true}, {name: 'nights', type: 'number', min: 1}, {name: 'class', type: 'select', options: ['economy', 'business']}]}])" },
        { "text": "Tell me about your trip." },
        { "text": "Booked." }
    ]));
    let session = r.engine.journal.create_session("a").unwrap().id;
    let events = r.turn(&session, "plan a trip").await;
    let result = last_result(&events);
    assert!(
        result["content"]
            .as_str()
            .unwrap()
            .contains("answers come back as a message")
    );
    let ui = result["ui"][0]["id"].as_str().unwrap().to_string();
    let mut ws = r.connect().await;
    let bad = rpc(
        &mut ws,
        1,
        "ui.submit",
        json!({"session": session, "ui": ui, "values": {"nights": 2}}),
    )
    .await;
    assert!(
        bad["error"]["message"]
            .as_str()
            .unwrap()
            .contains("city is required")
    );
    let mut rx = r.engine.journal.subscribe();
    let ok = rpc(&mut ws, 2, "ui.submit", json!({"session": session, "ui": ui, "values": {"city": "Paris", "nights": "3", "class": "business"}})).await;
    assert_eq!(
        ok["result"]["values"],
        json!({"city": "Paris", "nights": 3, "class": "business"})
    );
    r.wait_done(&session, &mut rx).await;
    let again = rpc(
        &mut ws,
        3,
        "ui.submit",
        json!({"session": session, "ui": ui, "values": {"city": "Rome"}}),
    )
    .await;
    assert!(
        again["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already sent")
    );
    let events = r.engine.journal.session_events(&session).unwrap();
    let user = events
        .iter()
        .rev()
        .find(|e| e.kind == "user.message")
        .unwrap();
    assert_eq!(
        user.data["text"],
        "Trip — city: Paris · nights: 3 · class: business"
    );
    assert_eq!(user.data["form"]["values"]["nights"], 3);
    // The agent reads the values as JSON.
    let msgs = bridge_native::context::messages_for(&events, 0, None);
    let seen = msgs.iter().rev().find_map(|m| match m {
        bridge_native::model::Msg::User { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(
        seen.unwrap(),
        format!(
            r#"[Form "Trip" sent from ui {ui}] {{"city":"Paris","class":"business","nights":3}}"#
        )
    );
    assert_eq!(
        events
            .iter()
            .rev()
            .find(|e| e.kind == "assistant.message")
            .unwrap()
            .data["text"],
        "Booked."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_specs_get_readable_errors_and_rows_from_code_work() {
    let r = rig().await;
    r.script(json!([
        { "code": "try { ui.show({kind: 'chart', data: [{m: 'Jan', n: 3}], x: 'm', y: 'sales'}) } catch (e) { print(e.message) } try { ui.show({kind: 'chart', data: '../../etc/passwd', x: 'a', y: 'b'}) } catch (e) { print(e.message) } return ui.show({kind: 'tabs', children: [{label: 'Chart', kind: 'chart', type: 'bar', data: [{m: 'Jan', n: 3}, {m: 'Feb', n: 5}], x: 'm', y: 'n'}, {label: 'Flow', kind: 'diagram', mermaid: 'flowchart LR; A-->B'}]})" },
        { "text": "ok" }
    ]));
    let session = r.engine.journal.create_session("a").unwrap().id;
    let events = r.turn(&session, "go").await;
    let result = last_result(&events);
    let content = result["content"].as_str().unwrap();
    assert!(
        content.contains("no column `sales`; the columns are m, n"),
        "{content}"
    );
    assert!(
        content.contains("outside this agent's workspace"),
        "{content}"
    );
    assert!(content.contains("chart of 2 rows from rows"), "{content}");
    assert_eq!(result["ui"].as_array().unwrap().len(), 1);
    assert_eq!(result["ui"][0]["spec"]["children"][1]["kind"], "diagram");
}
