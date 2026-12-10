//! Day 10 "done when": a cheap model handles routine steps and escalates on failure; a parent
//! fans out to two children within one budget. Also: races, approval cards from children,
//! asking other native agents, agents on other platforms through Bridge's relay, and the A2A
//! server and client. Uses the scripted model.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

struct Rig {
    engine: Arc<Engine>,
    script: PathBuf,
    home: PathBuf,
    _dir: tempfile::TempDir,
}

/// Two agents: `a` (model mock/big with a cheaper tier mock/small) and `b`.
fn rig(extra: &str, policy: &str) -> Rig {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "{extra}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{s}\"\n[[providers.models]]\nid = \"big\"\ninput = 10.0\noutput = 10.0\n[[providers.models]]\nid = \"small\"\ninput = 1.0\noutput = 1.0\n[[agents]]\nid = \"a\"\nname = \"Alpha\"\nmodel = \"mock/big\"\ntiers = [\"mock/small\"]\nworkspace = \"{ws}\"\n[[agents]]\nid = \"b\"\nname = \"Beta\"\nmodel = \"mock/big\"\nworkspace = \"{ws}b\"\n",
            s = script.display(),
            ws = dir.path().join("ws").display()
        ),
    )
    .unwrap();
    std::fs::write(home.join("policy.toml"), policy).unwrap();
    let engine = Engine::open(Config::load(&home).unwrap()).unwrap();
    Rig {
        engine,
        script,
        home,
        _dir: dir,
    }
}

impl Rig {
    fn script(&self, v: Value) {
        std::fs::write(&self.script, v.to_string()).unwrap();
    }

    /// Runs one turn of agent `a` (in `session`, or a new one) and returns that session's events.
    async fn turn(
        &self,
        session: Option<&str>,
        text: &str,
        answer: impl Fn(&Value) -> Option<&'static str>,
    ) -> (String, Vec<(String, Value)>) {
        let session = match session {
            Some(s) => s.to_string(),
            None => self.engine.journal.create_session("a").unwrap().id,
        };
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit(&session, text).unwrap();
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                let e = rx.recv().await.unwrap();
                if e.kind == "approval.request"
                    && let Some(c) = answer(&e.data)
                {
                    self.engine
                        .approvals
                        .answer(e.data["id"].as_str().unwrap(), c)
                        .unwrap();
                }
                if e.session == session && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                    break;
                }
            }
        })
        .await
        .expect("turn finished");
        let events = self
            .engine
            .journal
            .session_events(&session)
            .unwrap()
            .into_iter()
            .map(|e| (e.kind, e.data))
            .collect();
        (session, events)
    }
}

fn of<'a>(events: &'a [(String, Value)], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|(k, _)| k == kind)
        .map(|(_, d)| d)
        .collect()
}

fn returned(r: &Value) -> Value {
    let c = r["content"].as_str().unwrap_or("");
    let i = c.find("[returned] ").map(|i| i + 11).unwrap_or(0);
    serde_json::from_str(&c[i..]).unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cheap_model_handles_routine_steps_and_escalates_on_failure() {
    let r = rig("", "");
    r.script(json!([
        { "code": "throw new Error('first try failed')" },
        { "code": "throw new Error('second try failed')" },
        { "code": "return 'fixed'" },
        { "text": "Done." }
    ]));
    let (s, events) = r.turn(None, "fix the build", |_| None).await;
    let models: Vec<&str> = of(&events, "assistant.message")
        .iter()
        .map(|m| m["model"].as_str().unwrap())
        .collect();
    assert_eq!(models, ["mock/small", "mock/small", "mock/big", "mock/big"]);
    let routes = of(&events, "governor.route");
    assert_eq!(routes.len(), 2, "{routes:?}");
    assert_eq!(routes[0]["reason"], "routine step");
    assert_eq!(routes[1]["reason"], "two steps failed in a row");
    assert_eq!(routes[1]["text"], "big: two steps failed in a row");
    // The budget chip explains the choice.
    let b = r.engine.budget(Some(&s)).unwrap();
    assert_eq!(b["route"]["model"], "mock/big");

    // The next turn starts cheap again; a correction starts higher.
    r.script(json!([{ "text": "ok" }]));
    let (_, next) = r.turn(Some(&s), "thanks, now the docs", |_| None).await;
    assert_eq!(
        of(&next, "assistant.message").last().unwrap()["model"],
        "mock/small"
    );
    let (_, corrected) = r.turn(Some(&s), "No, that's wrong", |_| None).await;
    assert_eq!(
        of(&corrected, "assistant.message").last().unwrap()["model"],
        "mock/big"
    );
    let last_route = of(&corrected, "governor.route");
    assert_eq!(
        last_route.last().unwrap()["reason"],
        "you corrected the last answer"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_submitted_on_completion_starts_another_turn() {
    let r = rig("", "");
    let session = r.engine.journal.create_session("a").unwrap().id;
    let mut events = r.engine.journal.subscribe();
    for i in 0..100 {
        r.engine.submit(&session, &format!("Message {i}")).unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let event = events.recv().await.unwrap();
                if event.kind == "turn.done" {
                    assert!(
                        !r.engine.is_running(&session),
                        "completed message {i} is still active"
                    );
                    break;
                }
                assert_ne!(event.kind, "turn.error", "{}", event.data);
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no completion for message {i}"));
    }
}

#[tokio::test]
async fn steering_stays_in_the_active_turn_and_stop_cancels_a_waiting_effect() {
    let r = rig(
        "",
        "[[rules]]\neffect = \"write\"\ntarget = \"**\"\ndecision = \"ask\"\n",
    );
    r.script(json!([
        { "code": "fs.write('first.txt', 'approved')" },
        { "code": "fs.write('second.txt', 'cancelled')" },
        { "text": "Should never run." }
    ]));
    let session = r.engine.journal.create_session("a").unwrap().id;
    let mut events = r.engine.journal.subscribe();
    r.engine.submit(&session, "Start.").unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut cards = 0;
        loop {
            let event = events.recv().await.unwrap();
            match event.kind.as_str() {
                "approval.request" => {
                    cards += 1;
                    if cards == 1 {
                        r.engine
                            .submit(&session, "Continue with my update.")
                            .unwrap();
                        r.engine
                            .approvals
                            .answer(event.data["id"].as_str().unwrap(), "once")
                            .unwrap();
                    } else {
                        assert_eq!(cards, 2);
                        assert!(r.engine.cancel(&session));
                    }
                }
                "turn.cancelled" => {
                    assert_eq!(cards, 2);
                    break;
                }
                "turn.done" | "turn.error" => panic!("unexpected end: {event:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("Stop ended the active turn");

    let journal = r.engine.journal.session_events(&session).unwrap();
    assert!(
        journal
            .iter()
            .any(|e| { e.kind == "user.message" && e.data["text"] == "Continue with my update." })
    );
    assert!(
        journal
            .iter()
            .any(|e| { e.kind == "approval.settled" && e.data["choice"] == "cancelled" })
    );
    let workspace = r._dir.path().join("ws");
    assert!(workspace.join("first.txt").is_file());
    assert!(!workspace.join("second.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_parent_fans_out_to_two_children_within_one_budget() {
    let r = rig("[limits]\nturn_tokens = 200000\n", "");
    r.script(json!({
        "default": [
            { "code": "const rs = await agent.all(['count the letters in alpha', {task: 'count the letters in beta', dial: 'cheap'}]); return rs" },
            { "code": "return agent.board()" },
            { "text": "alpha has 5 and beta has 4." }
        ],
        "letters in alpha": [{ "text": "alpha has 5 letters" }],
        "letters in beta": [{ "code": "return 'b,e,t,a'" }, { "text": "beta has 4 letters" }]
    }));
    let (s, events) = r.turn(None, "go", |_| None).await;
    let results = of(&events, "cell.result");
    let all = returned(results[0]);
    assert_eq!(all[0]["ok"], true, "{all}");
    assert_eq!(all[0]["answer"], "alpha has 5 letters");
    assert_eq!(all[1]["answer"], "beta has 4 letters");
    assert!(all[0]["handle"].as_str().unwrap().starts_with("h:"));
    let board = returned(results[1]);
    assert_eq!(board.as_array().unwrap().len(), 2, "{board}");
    // Each child ran in its own session with half of what was left of the turn's budget.
    let posted = of(&events, "agent.result");
    let j = &r.engine.journal;
    let mut slices = Vec::new();
    for p in &posted {
        let child = p["session"].as_str().unwrap();
        let slice = j.kv_get(child, "capsule.budget").unwrap();
        slices.push(slice["tokens"].as_u64().unwrap());
        assert_eq!(j.kv_get(child, "capsule.root").unwrap(), json!(s));
        let child_events = j.session_events(child).unwrap();
        assert!(
            !child_events.iter().any(|e| e.kind == "user.message"
                && e.data["text"].as_str().unwrap().contains("go")
                && e.data["text"].as_str().unwrap().len() < 5),
            "children don't see the parent's conversation"
        );
        assert!(p["tokens"].as_u64().unwrap() > 0);
    }
    assert!(slices.iter().all(|t| *t <= 100_000), "{slices:?}");
    // The cheap dial put the second child on the cheap tier.
    let beta = j
        .session_events(posted[1]["session"].as_str().unwrap())
        .unwrap();
    let model = beta
        .iter()
        .find(|e| e.kind == "assistant.message")
        .unwrap()
        .data["model"]
        .clone();
    assert_eq!(model, "mock/small");
    // Children don't clutter the conversation list, and their spend counts here.
    let listed = j.sessions("a").unwrap();
    assert!(listed.iter().any(|x| x.title.starts_with('↳')));
    let b = r.engine.budget(Some(&s)).unwrap();
    assert!(
        b["conversation"]["subagents"]["tokens"].as_u64().unwrap() > 0,
        "{b}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn children_stay_inside_their_slice_and_races_stop_the_losers() {
    let r = rig("[limits]\nturn_tokens = 9000\n", "");
    let busy: Vec<Value> = (0..30)
        .map(|i| json!({ "code": format!("return {i}") }))
        .collect();
    r.script(json!({
        "default": [
            { "code": "return agent.race(['quick answer please', 'endless chore'])" },
            { "code": "return agent.spawn('endless chore again')" },
            { "text": "done" }
        ],
        "quick answer": [{ "text": "42" }],
        "endless chore": busy
    }));
    let (_, events) = r.turn(None, "go", |_| None).await;
    let results = of(&events, "cell.result");
    let race = returned(results[0]);
    assert_eq!(race["answer"], "42", "{race}");
    // The loser was stopped.
    let loser = of(&events, "agent.result")
        .into_iter()
        .find(|p| p["task"] == "endless chore")
        .unwrap()
        .clone();
    let loser_events = r
        .engine
        .journal
        .session_events(loser["session"].as_str().unwrap())
        .unwrap();
    assert!(
        loser_events
            .iter()
            .any(|e| e.kind == "turn.cancelled" || e.kind == "turn.error"),
        "the slower child stopped"
    );
    // A child that would run past its slice is stopped by the budget.
    let lone = returned(results[1]);
    assert_eq!(lone["ok"], false, "{lone}");
    assert!(
        lone["error"].as_str().unwrap_or("").contains("limit"),
        "{lone}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_from_children_reach_the_parent_conversation() {
    let policy = "[[rules]]\neffect = \"exec\"\ndecision = \"ask\"\n";
    let r = rig("", policy);
    r.script(json!({
        "default": [
            { "code": "return agent.spawn('run the date command')" },
            { "text": "done" }
        ],
        "date command": [{ "code": "return sh('echo it-ran').out" }, { "text": "it ran" }]
    }));
    let (_, events) = r
        .turn(None, "go", |card| {
            (card["effect"] == "exec").then_some("once")
        })
        .await;
    let cards = of(&events, "approval.request");
    assert_eq!(
        cards.len(),
        1,
        "the child's question shows in the parent's conversation"
    );
    assert!(cards[0]["title"].as_str().unwrap().ends_with("(sub-task)"));
    let out = returned(of(&events, "cell.result")[0]);
    assert_eq!(out["answer"], "it ran", "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn asking_another_native_agent_is_gated_and_carries_taint() {
    let policy = "[[rules]]\neffect = \"agent\"\ntarget = \"b\"\ndecision = \"allow\"\n";
    let r = rig("", policy);
    r.script(json!({
        "default": [
            { "code": "return [agent.list(), agent.ask('Beta', 'what is your favourite number')]" },
            { "text": "Beta said 7." }
        ],
        "favourite number": [{ "text": "7" }]
    }));
    let (s, events) = r.turn(None, "go", |_| None).await;
    let out = returned(of(&events, "cell.result")[0]);
    let names: Vec<&str> = out[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha", "Beta"]);
    assert_eq!(out[1]["answer"], "7", "{out}");
    // Beta answered in its own session, as itself.
    let posted = of(&events, "agent.result");
    assert_eq!(posted[0]["from"], "Beta");
    let child = posted[0]["session"].as_str().unwrap();
    assert_eq!(r.engine.journal.session(child).unwrap().agent, "b");

    // Once the conversation has read untrusted content, asking needs approval, and the asked
    // agent starts tainted too.
    r.engine
        .journal
        .append(&s, "session.tainted", json!({"source": "test"}))
        .unwrap();
    let r2 = rig("", "");
    r2.script(json!({
        "default": [
            { "code": "try { return agent.ask('Beta', 'what is your favourite number') } catch (e) { return e.message }" },
            { "text": "ok" }
        ],
        "favourite number": [{ "text": "7" }]
    }));
    let s2 = r2.engine.journal.create_session("a").unwrap().id;
    r2.engine
        .journal
        .append(&s2, "session.tainted", json!({"source": "test"}))
        .unwrap();
    let (_, events) = r2
        .turn(Some(&s2), "go", |card| {
            (card["effect"] == "agent").then_some("deny")
        })
        .await;
    let cards = of(&events, "approval.request");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["target"], "b");
    assert!(
        returned(of(&events, "cell.result")[0])
            .to_string()
            .contains("declined")
    );
}

async fn rpc(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    id: u64,
    method: &str,
    params: Value,
) -> Value {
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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_on_other_platforms_answer_through_bridge() {
    let port = free_port();
    let r = rig(&format!("listen = \"127.0.0.1:{port}\""), "");
    tokio::spawn(bridge_native::server::serve(r.engine.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let token = std::fs::read_to_string(r.home.join("token")).unwrap();
    let mut req = format!("ws://127.0.0.1:{port}/")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("bridge-native-v1, bridge-native.token.{}", token.trim())
            .parse()
            .unwrap(),
    );
    let mut bridge = tokio_tungstenite::connect_async(req).await.unwrap().0;
    // Without Bridge's relay, the agent is told how to reach them.
    r.script(json!([
        { "code": "try { return agent.ask('Hermes Helper', 'what is 2+2') } catch (e) { return e.message }" },
        { "text": "ok" }
    ]));
    let (_, events) = r.turn(None, "go", |_| None).await;
    assert!(
        returned(of(&events, "cell.result")[0])
            .as_str()
            .unwrap()
            .contains("while Bridge is open")
    );
    // Bridge announces what it can reach, and answers the request it gets.
    let joined = rpc(
        &mut bridge,
        1,
        "agents.relay",
        json!({"agents": [{"name": "Hermes Helper", "platform": "Hermes"}]}),
    )
    .await;
    assert_eq!(joined["result"]["agents"], 1);
    r.script(json!([
        { "code": "return [agent.list().map(a => a.name), agent.ask('Hermes Helper', 'what is 2+2')]" },
        { "text": "4" }
    ]));
    let engine = r.engine.clone();
    let session = engine.journal.create_session("a").unwrap().id;
    let sid = session.clone();
    let turn = tokio::spawn(async move {
        let mut rx = engine.journal.subscribe();
        engine.submit(&sid, "go").unwrap();
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == sid && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    });
    let request = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Message::Text(t) = bridge.next().await.unwrap().unwrap() {
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["method"] == "agent.request" {
                    return v["params"].clone();
                }
            }
        }
    })
    .await
    .expect("Bridge got the request");
    assert_eq!(request["to"], "Hermes Helper");
    assert_eq!(request["from"], "Alpha");
    let replied = rpc(
        &mut bridge,
        2,
        "agents.reply",
        json!({"id": request["id"], "text": "4"}),
    )
    .await;
    assert_eq!(replied["result"]["ok"], true);
    tokio::time::timeout(Duration::from_secs(20), turn)
        .await
        .unwrap()
        .unwrap();
    let events = r.engine.journal.session_events(&session).unwrap();
    let result = events.iter().find(|e| e.kind == "cell.result").unwrap();
    let out = returned(&result.data);
    assert!(out[0].as_array().unwrap().contains(&json!("Hermes Helper")));
    assert_eq!(out[1]["answer"], "4");
    assert!(
        events.iter().any(|e| e.kind == "session.tainted"),
        "answers from other platforms are untrusted"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a2a_server_and_client_round_trip() {
    let port = free_port();
    let r = rig(
        &format!(
            "listen = \"127.0.0.1:{port}\"\n[[peers]]\nname = \"Remote Beta\"\nurl = \"http://127.0.0.1:{port}/a2a/b\"\ntoken_env = \"TEST_A2A_TOKEN_{port}\"\n"
        ),
        "",
    );
    tokio::spawn(bridge_native::server::serve(r.engine.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let token = bridge_native::server::a2a_token(&r.home).unwrap();
    unsafe { std::env::set_var(format!("TEST_A2A_TOKEN_{port}"), &token) };
    let base = format!("http://127.0.0.1:{port}/a2a/b");
    let http = reqwest::Client::new();
    // The card is public; tasks need the token.
    let card: Value = http
        .get(format!("{base}/.well-known/agent-card.json"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(card["name"], "Beta");
    assert_eq!(card["url"], base);
    assert_eq!(card["preferredTransport"], "JSONRPC");
    let send = |ctx: Option<&str>, text: &str| {
        let mut message = json!({"kind": "message", "role": "user", "messageId": "m1", "parts": [{"kind": "text", "text": text}]});
        if let Some(c) = ctx {
            message["contextId"] = json!(c);
        }
        json!({"jsonrpc": "2.0", "id": 1, "method": "message/send", "params": {"message": message, "configuration": {"blocking": true}}})
    };
    let refused = http
        .post(&base)
        .json(&send(None, "hi"))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);

    r.script(json!({
        "default": [
            { "code": "return agent.ask('Remote Beta', 'say pong')" },
            { "text": "Beta said pong." }
        ],
        "say pong": [{ "text": "pong" }],
        "second question": [{ "text": "second answer" }]
    }));
    // 1. An outside client asks Beta directly.
    let v: Value = http
        .post(&base)
        .bearer_auth(&token)
        .json(&send(Some("ctx-1"), "say pong"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let task = &v["result"];
    assert_eq!(task["status"]["state"], "completed", "{v}");
    assert_eq!(task["artifacts"][0]["parts"][0]["text"], "pong");
    let got: Value = http
        .post(&base)
        .bearer_auth(&token)
        .json(&json!({"jsonrpc": "2.0", "id": 2, "method": "tasks/get", "params": {"id": task["id"]}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(got["result"]["status"]["state"], "completed");
    // The same contextId continues the same conversation, which counts as untrusted.
    let v2: Value = http
        .post(&base)
        .bearer_auth(&token)
        .json(&send(Some("ctx-1"), "second question"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let session = task["contextSession"].as_str().unwrap();
    assert_eq!(v2["result"]["contextSession"], session);
    let ev = r.engine.journal.session_events(session).unwrap();
    assert!(ev.iter().any(|e| e.kind == "session.tainted"));

    // 2. Alpha asks "Remote Beta" over A2A with the same client code agents use.
    let (_, events) = r.turn(None, "go", |_| None).await;
    let out = returned(of(&events, "cell.result")[0]);
    assert_eq!(out["answer"], "pong", "{out}");
    assert_eq!(of(&events, "agent.result")[0]["from"], "Remote Beta");
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_made_in_bridge_can_be_deleted_with_their_conversations() {
    let r = rig("", "");
    // Agents from runtime.toml come back on restart, so they are removed there.
    let err = r.engine.delete_agent("a").unwrap_err().to_string();
    assert!(err.contains("runtime.toml"), "{err}");

    let ws = r.home.join("ws-c");
    r.engine
        .journal
        .upsert_agent(&bridge_native::journal::Agent {
            id: "c".into(),
            name: "Gamma".into(),
            model: "mock/big".into(),
            workspace: ws.display().to_string(),
            persona: String::new(),
            meta: json!({}),
        })
        .unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("notes.txt"), "keep me").unwrap();
    let session = r.engine.journal.create_session("c").unwrap().id;
    r.engine
        .journal
        .append(&session, "user.message", json!({"text": "hi"}))
        .unwrap();
    let routine = r
        .engine
        .routines
        .save(
            bridge_native::routines::Routine {
                id: "c-daily".into(),
                name: "Daily".into(),
                agent: "c".into(),
                enabled: true,
                prompt: "say hi".into(),
                when: "every day at 9am".into(),
                ..Default::default()
            },
            "test",
        )
        .unwrap();
    let other = r
        .engine
        .routines
        .save(
            bridge_native::routines::Routine {
                id: "a-daily".into(),
                name: "Alpha daily".into(),
                agent: "a".into(),
                enabled: true,
                prompt: "say hi".into(),
                when: "every day at 9am".into(),
                ..Default::default()
            },
            "test",
        )
        .unwrap();

    let out = r.engine.delete_agent("c").unwrap();
    assert_eq!(out["conversations"], 1);
    assert!(r.engine.journal.agent("c").is_err());
    assert!(r.engine.journal.session(&session).is_err());
    assert!(
        r.engine
            .journal
            .session_events(&session)
            .unwrap()
            .is_empty()
    );
    assert!(r.engine.routines.get(&routine.id).is_err());
    assert!(r.engine.routines.get(&other.id).is_ok());
    // The user's files stay.
    assert_eq!(
        std::fs::read_to_string(ws.join("notes.txt")).unwrap(),
        "keep me"
    );
}

/// P0.5: parallel same-agent children share one workspace and one shadow-git checkpoint repo.
/// Both children's overlapping writes must get a checkpoint, and undoing one child must put back
/// only what that child changed: the sibling's files, and files another conversation of the same
/// agent is writing at the time, stay as they are.
#[tokio::test(flavor = "multi_thread")]
async fn parallel_children_both_get_undo_and_undo_keeps_the_siblings_work() {
    let r = rig("[limits]\nturn_tokens = 400000\n", "");
    // Unrelated workspace files must survive concurrent writes and Undo.
    let ws = r.home.parent().unwrap().join("ws");
    std::fs::create_dir_all(ws.join("bulk")).unwrap();
    for i in 0..1500 {
        std::fs::write(ws.join(format!("bulk/{i}.txt")), format!("bulk {i}")).unwrap();
    }
    std::fs::write(ws.join("shared.txt"), "original").unwrap();
    let writes = |dir: &str| {
        format!(
            "for (let i = 0; i < 40; i++) {{ fs.write('{dir}/' + i + '.txt', '{dir} ' + i) }} return 'wrote {dir}'"
        )
    };
    r.script(json!({
        "default": [
            { "code": "return await agent.all(['child one: write files', 'child two: write files'])" },
            { "text": "both done" }
        ],
        "child one": [{ "code": writes("one") }, { "text": "one done" }],
        "child two": [{ "code": writes("two") }, { "text": "two done" }],
        "other conversation": [
            { "code": "fs.write('other.txt', 'kept'); return 'ok'" },
            { "text": "still thinking", "delay_ms": 4000 },
            { "text": "other done" }
        ]
    }));
    let (_, events) = r.turn(None, "go", |_| None).await;
    let posted = of(&events, "agent.result");
    assert_eq!(posted.len(), 2, "{events:?}");
    let j = &r.engine.journal;
    let mut cells = Vec::new();
    for p in &posted {
        let child = p["session"].as_str().unwrap().to_string();
        let result = j
            .session_events(&child)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "cell.result")
            .expect("the child ran its cell");
        assert_eq!(result.data["ok"], true, "{}", result.data);
        assert!(
            result.data["checkpoint"]
                .as_str()
                .is_some_and(|c| !c.is_empty()),
            "every child's write can be undone: {}",
            result.data
        );
        cells.push((child, result.data["call"].as_str().unwrap().to_string()));
    }
    for i in 0..40 {
        assert_eq!(
            std::fs::read_to_string(ws.join(format!("one/{i}.txt"))).unwrap(),
            format!("one {i}")
        );
        assert!(ws.join(format!("two/{i}.txt")).exists());
    }

    // Another conversation of the same agent is mid-turn (it wrote other.txt and is thinking).
    let other = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit(&other, "other conversation").unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == other && e.kind == "cell.result" {
                break;
            }
        }
    })
    .await
    .expect("the other conversation wrote its file");
    assert!(r.engine.is_running(&other));

    // Undo child one: only its files go; child two's and the other conversation's stay.
    let (child, call) = &cells[0];
    let mine = if posted[0]["task"].as_str().unwrap().contains("one") {
        "one"
    } else {
        "two"
    };
    let sibling = if mine == "one" { "two" } else { "one" };
    let (engine, child, call) = (r.engine.clone(), child.clone(), call.clone());
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(engine.restore(&child, &call));
    });
    tokio::time::timeout(Duration::from_secs(10), rx)
        .await
        .expect("restore can take a checkpoint without locking recursively")
        .unwrap()
        .unwrap();
    for i in 0..40 {
        assert!(
            !ws.join(format!("{mine}/{i}.txt")).exists(),
            "undo removed {mine}/{i}.txt"
        );
        assert_eq!(
            std::fs::read_to_string(ws.join(format!("{sibling}/{i}.txt"))).unwrap_or_default(),
            format!("{sibling} {i}"),
            "undoing one child must not erase its sibling's work"
        );
    }
    assert_eq!(
        std::fs::read_to_string(ws.join("other.txt")).unwrap_or_default(),
        "kept",
        "undo must not touch a file another active conversation wrote"
    );
    assert_eq!(
        std::fs::read_to_string(ws.join("shared.txt")).unwrap(),
        "original"
    );
    assert_eq!(
        std::fs::read_to_string(ws.join("bulk/7.txt")).unwrap(),
        "bulk 7"
    );
    r.engine.cancel(&other);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checkpoint_failure_is_visible_on_the_cell_result() {
    let r = rig("", "");
    std::fs::write(r.home.join("snapshots"), "cannot create a shadow repo here").unwrap();
    r.script(json!([
        { "code": "fs.write('done.txt', 'saved'); return 'ok'" },
        { "text": "done" }
    ]));
    let (_, events) = r.turn(None, "go", |_| None).await;
    let cells = of(&events, "cell.result");
    assert_eq!(cells.len(), 1, "{events:?}");
    let cell = &cells[0];
    assert_eq!(cell["ok"], true, "{cell}");
    assert!(cell["checkpoint"].is_null(), "{cell}");
    for field in ["undoError", "receipt"] {
        assert!(
            cell[field]
                .as_str()
                .unwrap()
                .contains("Undo isn't available for this step"),
            "{cell}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(r.home.parent().unwrap().join("ws/done.txt")).unwrap(),
        "saved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_go_through_while_a_shell_command_holds_the_workspace() {
    use sha2::Digest;
    let r = rig("", "");
    let ws = r.home.parent().unwrap().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    // What a running sh()/py() in another conversation of this agent holds.
    let key = hex::encode(sha2::Sha256::digest(
        ws.canonicalize().unwrap().as_os_str().as_encoded_bytes(),
    ));
    let dir = r.home.join("session-locks");
    std::fs::create_dir_all(&dir).unwrap();
    let held = std::fs::File::create(dir.join(format!("workspace-{key}"))).unwrap();
    held.lock_shared().unwrap();
    r.script(json!([{ "text": "got it" }]));
    let handle = r.engine.journal.put_blob(b"hello", "upload").unwrap();
    let session = r.engine.journal.create_session("a").unwrap().id;
    r.engine
        .submit_with(
            &session,
            "see attached",
            &[json!({ "handle": handle, "name": "note.txt" })],
        )
        .expect("an upload doesn't wait for another conversation's shell command");
    assert_eq!(
        std::fs::read_to_string(ws.join("uploads/note.txt")).unwrap(),
        "hello"
    );
    drop(held);
}
