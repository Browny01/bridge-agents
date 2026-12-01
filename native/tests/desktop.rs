//! Day 9 "done when": the agent works in its own virtual desktop, and you can watch and take
//! over its screen. Real Xvnc + AT-SPI + a GTK app (accessibility) and a Tk app (OCR only):
//! accessibility snapshots and diffs, waiting and stale-ref recovery, OCR and screenshots, the
//! permission gate, loop and irreversible-action rules, provider-native computer calls, the
//! ticketed RFB stream with server-enforced leases, takeover recording without typed text, and
//! crash-safety. Token use is measured.
//!
//! Skipped when Xvnc or PyGObject isn't installed (tesseract-only parts skip without it).
#![cfg(target_os = "linux")]

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn have_desktop() -> bool {
    let ok = bridge_native::x11::find("Xvnc").is_some()
        && std::process::Command::new("python3")
            .args([
                "-c",
                "import gi; gi.require_version('Gtk', '3.0'); from gi.repository import Gtk",
            ])
            .status()
            .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("no Xvnc or PyGObject; skipping desktop tests");
    }
    ok
}

fn have_ocr() -> bool {
    let ok = bridge_native::screen::tesseract().is_some()
        && std::process::Command::new("python3")
            .args(["-c", "import tkinter"])
            .status()
            .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("no tesseract or tkinter; skipping the OCR part");
    }
    ok
}

struct Rig {
    engine: Arc<Engine>,
    script: PathBuf,
    home: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig(extra_config: &str, policy: &str) -> Rig {
    unsafe { std::env::set_var("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge")) };
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = home.join("script.json");
    std::fs::write(&script, "[]").unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "{extra_config}\n[[providers]]\nid = \"mock\"\nkind = \"mock\"\nbase_url = \"{}\"\n[[providers.models]]\nid = \"scripted\"\ncomputer = true\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"mock/scripted\"\nworkspace = \"{}\"\n",
            script.display(),
            dir.path().join("ws").display()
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
    /// Runs scripted steps in one conversation; `answer` replies to approval cards.
    async fn steps(
        &self,
        steps: Vec<Value>,
        answer: impl Fn(&Value) -> Option<&'static str>,
    ) -> (Vec<Value>, Vec<(String, Value)>) {
        std::fs::write(&self.script, json!(steps).to_string()).unwrap();
        let session = self.engine.journal.create_session("a").unwrap().id;
        let mut rx = self.engine.journal.subscribe();
        self.engine.submit(&session, "go").unwrap();
        tokio::time::timeout(Duration::from_secs(180), async {
            loop {
                let e = rx.recv().await.unwrap();
                if e.session != session {
                    continue;
                }
                if e.kind == "approval.request"
                    && let Some(c) = answer(&e.data)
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
        let events: Vec<(String, Value)> = self
            .engine
            .journal
            .session_events(&session)
            .unwrap()
            .into_iter()
            .map(|e| (e.kind, e.data))
            .collect();
        let results = events
            .iter()
            .filter(|(k, _)| k == "cell.result")
            .map(|(_, d)| d.clone())
            .collect();
        (results, events)
    }

    async fn cells(
        &self,
        cells: &[String],
        answer: impl Fn(&Value) -> Option<&'static str>,
    ) -> (Vec<Value>, Vec<(String, Value)>) {
        self.steps(cells.iter().map(|c| json!({ "code": c })).collect(), answer)
            .await
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.engine.desktops.stop("a", true);
        if std::thread::panicking() {
            let log = std::fs::read_to_string(self.home.join("desktop/a/apps.log"));
            eprintln!("APPS.LOG: {log:?}");
        }
    }
}

fn content(r: &Value) -> String {
    r["content"].as_str().unwrap_or("").to_string()
}

fn returned(r: &Value) -> Value {
    let c = content(r);
    let i = c.find("[returned] ").map(|i| i + 11).unwrap_or(0);
    serde_json::from_str(&c[i..]).unwrap_or(Value::Null)
}

fn tokens(s: &str) -> u64 {
    bridge_native::context::tokens(s)
}

fn launch_form(extra_env: &str) -> String {
    format!(
        "const l = desktop.launch('{extra_env}python3 {}'); if (!l.window) throw new Error('LAUNCH FAILED: ' + l.note); return l.view",
        fixture("form.py")
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desktop_task_uses_accessibility_and_diffs() {
    if !have_desktop() {
        return;
    }
    let r = rig("", "");
    let (res, events) = r
        .cells(
            &[
                launch_form(""),
                // Fill the form by name and save: one batch, verified by an expectation.
                "return desktop.act([{type: [{text: 'Name'}, 'Ada']}, {click: {text: 'Save'}}], {expect: {text: 'Saved: Ada'}})".into(),
                // Refs are stable: the same element keeps its ref in a later snapshot.
                "const v = desktop.snapshot().view; const ref = v.match(/\\[(d\\d+)\\] button \"Refresh\"/)[1]; const w = desktop.snapshot().view; return [ref, w.includes('[' + ref + '] button \"Refresh\"')]".into(),
                "return desktop.windows()".into(),
                "return desktop.find('Delete')".into(),
            ],
            |_| None,
        )
        .await;
    let view = returned(&res[0]);
    let view = view.as_str().unwrap_or_default();
    eprintln!("{view}");
    assert!(view.starts_with("desktop 1280×800"), "{view}");
    assert!(view.contains("window \"Order Form\""), "{view}");
    assert!(
        view.contains("] text \"Name\""),
        "unnamed fields take their label: {view}"
    );
    assert!(view.contains("] password text \"Password\""), "{view}");
    assert!(view.contains("] button \"Save\""), "{view}");
    let act = returned(&res[1]);
    assert_eq!(act["ok"], true, "{act}");
    let diff = act["view"].as_str().unwrap();
    assert!(diff.contains("+ text: Saved: Ada"), "{diff}");
    assert!(diff.contains("- text: Not saved"), "{diff}");
    assert!(diff.contains("= \"Ada\""), "field values show: {diff}");
    assert_eq!(returned(&res[2])[1], true, "{}", content(&res[2]));
    let windows = returned(&res[3]);
    assert_eq!(windows[0]["name"], "Order Form", "{windows}");
    let found = returned(&res[4]);
    assert_eq!(found[0]["role"], "button", "{found}");
    // Every action is journaled before and after it runs, with its target.
    let steps: Vec<&Value> = events
        .iter()
        .filter(|(k, _)| k == "desktop.step")
        .map(|(_, d)| d)
        .collect();
    assert_eq!(steps.len(), 4, "start + done for each of the two actions");
    assert_eq!(steps[0]["phase"], "start");
    assert_eq!(steps[3]["target"]["name"], "Save");
    assert!(
        events
            .iter()
            .any(|(k, d)| k == "session.tainted" && d["source"] == "desktop"),
        "screen content counts as untrusted"
    );
    // Token measurements.
    let snap_tokens = tokens(view);
    let diff_tokens = tokens(diff);
    eprintln!(
        "TOKENS desktop snapshot {snap_tokens}, diff after 2 actions {diff_tokens}, a 1280×800 screenshot ≈ {}",
        1280 * 800 / 750
    );
    assert!(snap_tokens < 200, "{snap_tokens}");
    assert!(diff_tokens < 120, "{diff_tokens}");
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_for_elements_and_recovers_stale_refs() {
    if !have_desktop() {
        return;
    }
    let r = rig("", "");
    let (res, _) = r
        .cells(
            &[
                // The Save button is re-created every 1.5 s.
                launch_form("FORM_REBUILD=1 "),
                "const v = desktop.snapshot().view; const ref = v.match(/\\[(d\\d+)\\] button \"Save\"/)[1]; desktop.act([{wait: 3200}]); return desktop.act([{type: [{text: 'Name'}, 'Grace']}, {click: ref}], {expect: {text: 'Saved: Grace'}})".into(),
                // Waiting for text that never comes fails cleanly, with nothing sent.
                "return desktop.act([{waitFor: 'Never shows up', timeout: 1200}])".into(),
                "return desktop.act([{click: {text: 'No such button'}, timeout: 900}])".into(),
            ],
            |_| None,
        )
        .await;
    let a = returned(&res[1]);
    assert_eq!(
        a["ok"], true,
        "a stale ref is found again by role and name: {a}"
    );
    let w = returned(&res[2]);
    assert_eq!(w["ok"], false);
    assert!(
        w["error"].as_str().unwrap().contains("didn't appear"),
        "{w}"
    );
    let m = returned(&res[3]);
    assert_eq!(m["ok"], false);
    assert!(
        m["error"]
            .as_str()
            .unwrap()
            .contains("nothing called \"No such button\""),
        "{m}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn apps_without_accessibility_use_ocr_and_screenshots() {
    if !have_desktop() || !have_ocr() {
        return;
    }
    let r = rig("", "");
    let (res, events) = r
        .cells(
            &[
                format!(
                    "return desktop.launch('python3 {}').view",
                    fixture("canvas.py")
                ),
                "desktop.act([{wait: 1500}]); return desktop.snapshot().view".into(),
                "return desktop.act([{click: {text: 'Continue'}}], {expect: {text: 'Level 2'}})"
                    .into(),
                "return desktop.screenshot()".into(),
                "return desktop.screenshot({window: 'Pixel Game'})".into(),
                "return desktop.read({window: 'Pixel Game'})".into(),
            ],
            |_| None,
        )
        .await;
    eprintln!("{}", returned(&res[0]));
    let view = returned(&res[1]);
    let view = view.as_str().unwrap_or_default();
    eprintln!("{view}");
    assert!(view.contains("no accessibility; text by OCR"), "{view}");
    assert!(view.contains("Level 1 Ready"), "{view}");
    assert!(view.contains("~ \"Continue\" @"), "{view}");
    let act = returned(&res[2]);
    assert_eq!(act["ok"], true, "{act}");
    assert!(
        act["view"].as_str().unwrap().contains("screen changed:"),
        "changed regions are reported: {act}"
    );
    let shot = returned(&res[3]);
    assert_eq!(
        (shot["width"].as_u64(), shot["height"].as_u64()),
        (Some(1280), Some(800))
    );
    assert!(res[3]["images"].as_array().is_some_and(|i| i.len() == 1));
    let crop = returned(&res[4]);
    assert!(
        crop["note"].as_str().unwrap().contains("screen ("),
        "{crop}"
    );
    let text = returned(&res[5]);
    assert!(text.to_string().contains("Level 2 Started"), "{text}");
    let bytes = r
        .engine
        .journal
        .get_blob(res[3]["images"][0].as_str().unwrap())
        .unwrap();
    eprintln!(
        "TOKENS screenshot jpeg {} KB; ocr view {} tokens",
        bytes.len() / 1024,
        tokens(view)
    );
    assert!(bytes.starts_with(&[0xFF, 0xD8]));
    let _ = events;
}

#[tokio::test(flavor = "multi_thread")]
async fn desktop_actions_go_through_the_gate() {
    if !have_desktop() {
        return;
    }
    let policy = "[[rules]]\neffect = \"computer\"\ntarget = \"desktop *: click \\\"Refresh\\\"\"\ndecision = \"deny\"\n[[rules]]\neffect = \"exec\"\ntarget = \"**canvas.py**\"\ndecision = \"deny\"\n";
    let r = rig("", policy);
    let mut vault = bridge_native::secrets::Vault::new();
    vault.insert(
        "site".into(),
        bridge_native::secrets::Secret {
            value: "s3cret-value".into(),
            hosts: vec!["example.com".into()],
            shell: false,
        },
    );
    vault.insert(
        "app".into(),
        bridge_native::secrets::Secret {
            value: "app-pass-123".into(),
            hosts: vec!["desktop".into()],
            shell: false,
        },
    );
    bridge_native::secrets::save(&r.home, &vault).unwrap();
    let (res, events) = r
        .cells(
            &[
                launch_form(""),
                "try { return desktop.act([{click: {text: 'Refresh'}}]) } catch (e) { return e.message }".into(),
                format!("try {{ return desktop.launch('python3 {}') }} catch (e) {{ return e.message }}", fixture("canvas.py")),
                "try { return desktop.act([{type: [{text: 'Password'}, secret('site')]}]) } catch (e) { return e.message }".into(),
                "return desktop.act([{type: [{text: 'Password'}, secret('app')]}])".into(),
                // An irreversible-looking click after the conversation read the screen: asks.
                "try { return desktop.act([{click: {text: 'Delete record'}}]) } catch (e) { return e.message }".into(),
            ],
            |card| match card["effect"].as_str() {
                Some("computer") => Some("deny"),
                Some("secret") => Some("session"),
                _ => None,
            },
        )
        .await;
    assert!(
        !content(&res[0]).contains("LAUNCH FAILED"),
        "{}",
        content(&res[0])
    );
    let refused = returned(&res[1]);
    assert!(
        refused.to_string().contains("refused by policy.toml"),
        "{refused}"
    );
    assert!(
        content(&res[2]).contains("refused by policy.toml: exec"),
        "{}",
        content(&res[2])
    );
    assert!(
        content(&res[3]).contains("may only be sent to example.com"),
        "{}",
        content(&res[3])
    );
    assert_eq!(returned(&res[4])["ok"], true, "{}", content(&res[4]));
    let declined = returned(&res[5]);
    assert!(declined.to_string().contains("declined"), "{declined}");
    let cards: Vec<&Value> = events
        .iter()
        .filter(|(k, d)| k == "approval.request" && d["effect"] == "computer")
        .map(|(_, d)| d)
        .collect();
    assert_eq!(cards.len(), 1, "only the risky click asked");
    assert!(
        events
            .iter()
            .any(|(k, d)| k == "approval.request" && d["effect"] == "secret"),
        "after reading the screen, using a secret asks"
    );
    assert_eq!(cards[0]["title"], "Click \"Delete record\" in Order Form");
    assert!(
        cards[0]["reason"]
            .as_str()
            .unwrap()
            .contains("can't be undone")
    );
    // The secret was typed but never recorded.
    let journal = serde_json::to_string(&events).unwrap();
    assert!(
        !journal.contains("app-pass-123"),
        "secret leaked into the journal"
    );
    assert!(journal.contains("•••"));
}

#[tokio::test(flavor = "multi_thread")]
async fn loops_and_irreversible_actions_are_not_repeated_blindly() {
    if !have_desktop() {
        return;
    }
    let r = rig("", "");
    let (res, _) = r
        .cells(
            &[
                launch_form(""),
                // Refresh does nothing: after two fruitless tries on the same screen, a third is refused.
                "const out = []; for (let i = 0; i < 4; i++) out.push(desktop.act([{click: {text: 'Refresh'}}])); return out".into(),
                // Delete looks irreversible: once it shows no visible effect, it isn't repeated on
                // the same screen without again: true. (The first click only moves focus.)
                "return [desktop.act([{click: {text: 'Delete record'}}]), desktop.act([{click: {text: 'Delete record'}}]), desktop.act([{click: {text: 'Delete record'}}]), desktop.act([{click: {text: 'Delete record'}, again: true}])]".into(),
            ],
            |_| Some("session"),
        )
        .await;
    let tries = returned(&res[1]);
    let oks: Vec<bool> = tries
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["ok"] == true)
        .collect();
    assert!(oks[0] && !oks[3], "{tries}");
    assert!(
        tries[3]["error"]
            .as_str()
            .unwrap()
            .contains("tried twice on this same screen"),
        "{tries}"
    );
    let del = returned(&res[2]);
    assert_eq!(del[0]["ok"], true, "{del}");
    assert_eq!(del[1]["ok"], true, "{del}");
    assert_eq!(del[1]["uncertain"], true, "{del}");
    assert!(
        del[1]["view"]
            .as_str()
            .unwrap()
            .contains("may or may not have worked")
    );
    assert_eq!(del[2]["ok"], false);
    assert!(
        del[2]["error"]
            .as_str()
            .unwrap()
            .contains("pass again: true"),
        "{del}"
    );
    assert_eq!(del[3]["ok"], true, "{del}");
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_native_computer_calls_use_the_same_desktop() {
    if !have_desktop() {
        return;
    }
    let r = rig("", "");
    let (res, events) = r
        .steps(
            vec![
                json!({ "code": launch_form("") }),
                // Claude computer toolset calls, as one batch.
                json!({ "computer": [
                    { "name": "screenshot", "input": {} },
                    { "name": "type", "input": { "text": "Bob" } },
                    { "name": "key", "input": { "text": "Tab", "repeat": 2 } },
                    { "name": "key", "input": { "text": "space" } },
                    { "name": "cursor_position", "input": {} },
                ]}),
                // A failing call stops the rest of its batch.
                json!({ "computer": [
                    { "name": "zoom", "input": {} },
                    { "name": "left_click", "input": { "coordinate": [10, 10] } },
                ]}),
                json!({ "code": "return desktop.snapshot().view" }),
            ],
            |_| None,
        )
        .await;
    let shot = &res[1];
    assert_eq!(shot["toolset"], "computer");
    assert_eq!(shot["ok"], true, "{shot}");
    assert_eq!(shot["images"].as_array().map(|i| i.len()), Some(1));
    assert!(content(&res[2]).starts_with("OK."), "{}", content(&res[2]));
    assert!(content(&res[5]).starts_with("X="), "{}", content(&res[5]));
    assert_eq!(res[6]["ok"], false);
    assert!(
        content(&res[6]).contains("zoom needs region"),
        "{}",
        content(&res[6])
    );
    assert_eq!(
        content(&res[7]),
        "Not executed: an earlier computer action in this turn failed."
    );
    let view = returned(&res[8]);
    assert!(
        view.as_str().unwrap().contains("text: Saved: Bob"),
        "{view}"
    );
    // The same journal of steps as code cells produce.
    let typed = events
        .iter()
        .filter(|(k, d)| k == "desktop.step" && d["verb"] == "type")
        .count();
    assert_eq!(typed, 2, "start and done");
}

/// Connects to the runtime's RPC socket.
async fn rpc_socket(port: u16, token: &str) -> Ws {
    let mut req = format!("ws://127.0.0.1:{port}/")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("bridge-native-v1, bridge-native.token.{token}")
            .parse()
            .unwrap(),
    );
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

async fn call(ws: &mut Ws, id: u64, method: &str, params: Value) -> Value {
    ws.send(Message::text(
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
    ))
    .await
    .unwrap();
    loop {
        let m = ws.next().await.unwrap().unwrap();
        if let Message::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    }
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn read_n(ws: &mut Ws, buf: &mut Vec<u8>, n: usize) -> Vec<u8> {
    while buf.len() < n {
        if let Message::Binary(b) = ws.next().await.unwrap().unwrap() {
            buf.extend_from_slice(&b);
        }
    }
    buf.drain(..n).collect()
}

/// RFB handshake as noVNC does it; returns the screen size.
async fn rfb_handshake(ws: &mut Ws) -> (u16, u16) {
    let mut buf = Vec::new();
    assert_eq!(read_n(ws, &mut buf, 12).await, b"RFB 003.008\n");
    ws.send(Message::binary(b"RFB 003.008\n".to_vec()))
        .await
        .unwrap();
    let count = read_n(ws, &mut buf, 1).await[0] as usize;
    let types = read_n(ws, &mut buf, count).await;
    assert!(types.contains(&1), "security type None");
    ws.send(Message::binary(vec![1])).await.unwrap();
    assert_eq!(
        read_n(ws, &mut buf, 4).await,
        vec![0, 0, 0, 0],
        "security ok"
    );
    ws.send(Message::binary(vec![0])).await.unwrap(); // ClientInit (made shared)
    let init = read_n(ws, &mut buf, 24).await;
    let w = u16::from_be_bytes([init[0], init[1]]);
    let h = u16::from_be_bytes([init[2], init[3]]);
    let name_len = u32::from_be_bytes([init[20], init[21], init[22], init[23]]) as usize;
    read_n(ws, &mut buf, name_len).await;
    (w, h)
}

fn pointer(x: u16, y: u16, mask: u8) -> Message {
    let mut m = vec![5, mask];
    m.extend_from_slice(&x.to_be_bytes());
    m.extend_from_slice(&y.to_be_bytes());
    Message::binary(m)
}

fn key(keysym: u32, down: bool) -> Message {
    let mut m = vec![4, down as u8, 0, 0];
    m.extend_from_slice(&keysym.to_be_bytes());
    Message::binary(m)
}

#[tokio::test(flavor = "multi_thread")]
async fn take_over_and_hand_back_are_enforced_by_the_server() {
    if !have_desktop() {
        return;
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let r = rig(&format!("listen = \"127.0.0.1:{port}\""), "");
    tokio::spawn(bridge_native::server::serve(r.engine.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let token = std::fs::read_to_string(r.home.join("token"))
        .unwrap()
        .trim()
        .to_string();
    let mut a = rpc_socket(port, &token).await;
    let status = call(&mut a, 1, "display.status", json!({"profile": "a"})).await;
    assert_eq!(status["result"]["running"], false, "{status}");
    let started = call(&mut a, 2, "display.start", json!({"profile": "a"})).await;
    assert_eq!(started["result"]["running"], true, "{started}");
    assert_eq!(started["result"]["lease"]["holder"], "agent");
    // Put the form on the desktop through the agent (exec permission, sandbox).
    let (res, _) = r.cells(&[launch_form("")], |_| None).await;
    assert!(returned(&res[0]).as_str().unwrap().contains("Order Form"));
    let d = r.engine.desktops.existing("a").unwrap();

    // Where the password field is (looked up before the person takes over).
    let field = tokio::task::block_in_place(|| {
        let ok = |_: &bridge_native::desktop::StepInfo| -> anyhow::Result<()> { Ok(()) };
        let log = |_: Value| {};
        let never = || false;
        let quiet = |_: &str| {};
        let hooks = bridge_native::desktop::Hooks {
            authorize: &ok,
            journal: &log,
            cancelled: &never,
            status: &quiet,
        };
        d.locate(&json!({"role": "password text"}), &hooks).unwrap()
    });
    let (px, py) = field.center();

    let observed = call(&mut a, 3, "display.observe", json!({"profile": "a"})).await;
    let ticket = observed["result"]["ticket"].as_str().unwrap().to_string();
    let viewer = observed["result"]["viewer_id"]
        .as_str()
        .unwrap()
        .to_string();
    let url = format!("ws://127.0.0.1:{port}/api/display/ws?display_ticket={ticket}");
    let mut screen = tokio_tungstenite::connect_async(&url).await.unwrap().0;
    assert_eq!(rfb_handshake(&mut screen).await, (1280, 800));
    // Tickets work once.
    assert!(tokio_tungstenite::connect_async(&url).await.is_err());

    // Watching never grants control: pointer input is dropped.
    screen.send(pointer(333, 222, 0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_ne!(
        d.pointer(),
        (333, 222),
        "view-only input reached the screen"
    );

    // Another connection can't use (or release) this viewer's lease.
    let mut b = rpc_socket(port, &token).await;
    let foreign = call(
        &mut b,
        1,
        "display.lease.acquire",
        json!({"profile": "a", "viewer_id": viewer}),
    )
    .await;
    assert!(
        foreign["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not issued to this connection")
    );

    // Take over: input now reaches the screen, and the agent's tools wait.
    let lease = call(
        &mut a,
        4,
        "display.lease.acquire",
        json!({"profile": "a", "viewer_id": viewer, "reason": "test"}),
    )
    .await;
    assert_eq!(lease["result"]["lease"]["holder"], "human", "{lease}");
    screen.send(pointer(333, 222, 0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(d.pointer(), (333, 222));
    let theirs = call(
        &mut b,
        2,
        "display.lease.release",
        json!({"profile": "a", "viewer_id": viewer}),
    )
    .await;
    assert!(
        theirs.get("error").is_some(),
        "a foreign connection can't hand back: {theirs}"
    );

    // While the person has control, the agent's next action waits.
    std::fs::write(
        &r.script,
        json!([{ "code": "return desktop.act([{key: 'Escape'}])" }]).to_string(),
    )
    .unwrap();
    let session = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    r.engine.submit(&session, "go").unwrap();
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == session && e.kind == "turn.state" && e.data["state"] == "waiting" {
                return e.data["detail"].as_str().unwrap_or("").to_string();
            }
        }
    })
    .await
    .expect("the agent waited for the person");
    assert!(waited.contains("hand back"), "{waited}");

    // The person clicks the password field, types, and presses Enter.
    screen.send(pointer(px as u16, py as u16, 1)).await.unwrap();
    screen.send(pointer(px as u16, py as u16, 0)).await.unwrap();
    // People don't type within a millisecond of clicking; GTK moves focus on its next frame.
    tokio::time::sleep(Duration::from_millis(300)).await;
    for c in "hunter2".chars() {
        screen.send(key(c as u32, true)).await.unwrap();
        screen.send(key(c as u32, false)).await.unwrap();
    }
    screen.send(key(0xff0d, true)).await.unwrap();
    screen.send(key(0xff0d, false)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    let back = call(
        &mut a,
        5,
        "display.lease.release",
        json!({"profile": "a", "viewer_id": viewer}),
    )
    .await;
    assert_eq!(back["result"]["lease"]["holder"], "agent", "{back}");
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == session && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    })
    .await
    .unwrap();
    let events = r.engine.journal.session_events(&session).unwrap();
    let result = events.iter().find(|e| e.kind == "cell.result").unwrap();
    let out = returned(&result.data);
    assert_eq!(
        out["ok"], false,
        "the batch stopped: the screen may have changed"
    );
    assert!(
        out["error"].as_str().unwrap().contains("you took over"),
        "{out}"
    );
    let human: Vec<&str> = out["human"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .collect();
    assert!(human.iter().any(|s| s.starts_with("clicked")), "{human:?}");
    assert!(
        human.iter().any(|s| s.contains("typed 7 characters")),
        "{human:?}"
    );
    assert!(human.iter().any(|s| s == &"pressed Enter"), "{human:?}");
    let all = serde_json::to_string(&events.iter().map(|e| &e.data).collect::<Vec<_>>()).unwrap();
    assert!(!all.contains("hunter2"), "typed text was recorded");
    assert!(
        events
            .iter()
            .any(|e| e.kind == "desktop.step" && e.data["by"] == "human"),
        "the takeover is part of the trajectory"
    );
    // After hand back, viewer input is dropped again.
    screen.send(pointer(50, 50, 0)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_ne!(d.pointer(), (50, 50));
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_screen_actions_are_never_retried_blindly() {
    let r = rig("", "");
    let j = &r.engine.journal;
    let s = j.create_session("a").unwrap().id;
    j.append(&s, "user.message", json!({"text": "send it"}))
        .unwrap();
    j.append(
        &s,
        "assistant.message",
        json!({"text": "", "calls": [{"id": "c1", "name": "run", "args": "{\"code\":\"desktop.click({text:'Send'})\"}"}]}),
    )
    .unwrap();
    j.append(
        &s,
        "desktop.step",
        json!({"call": "c1", "phase": "start", "verb": "click", "action": {"click": {"name": "Send"}}, "target": {"role": "button", "name": "Send"}, "window": "Mail"}),
    )
    .unwrap();
    // The runtime "crashed" here. Resuming must not click again, and must say so.
    std::fs::write(
        &r.script,
        json!([{ "text": "I'll check first." }]).to_string(),
    )
    .unwrap();
    let resumed = r.engine.resume_interrupted().unwrap();
    assert_eq!(resumed, 1);
    let mut rx = j.subscribe();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = rx.recv().await.unwrap();
            if e.session == s && matches!(e.kind.as_str(), "turn.done" | "turn.error") {
                break;
            }
        }
    })
    .await
    .ok();
    let events = j.session_events(&s).unwrap();
    let result = events.iter().find(|e| e.kind == "cell.result").unwrap();
    let text = result.data["content"].as_str().unwrap();
    assert!(text.contains("click \"Send\" in Mail"), "{text}");
    assert!(text.contains("never repeat it blindly"), "{text}");
    assert_eq!(
        events.iter().filter(|e| e.kind == "desktop.step").count(),
        1,
        "nothing was re-run"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn desktop_help_stays_out_of_the_prompt() {
    let r = rig("", "");
    let agent = r.engine.agent("a").unwrap();
    let system = bridge_native::context::system(&agent, "", &[]);
    let total: u64 = system.iter().map(|s| tokens(s)).sum();
    eprintln!("TOKENS fixed overhead (system prompt) {total}");
    assert!(total < 1_200, "{total}");
    assert!(system[0].contains("help(\"desktop\")"));
    assert!(
        !system[0].contains("desktop.replay"),
        "details live in help(\"desktop\")"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn performance_is_measured() {
    if !have_desktop() {
        return;
    }
    let r = rig("", "");
    let ds = r.engine.desktops.clone();
    let report = tokio::task::spawn_blocking(move || {
        let t = std::time::Instant::now();
        let d = ds.get("a").unwrap();
        let start_ms = t.elapsed().as_millis();
        let mut cmd = std::process::Command::new("python3");
        cmd.arg(fixture("form.py"))
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap());
        for (k, v) in d.app_env() {
            cmd.env(k, v);
        }
        bridge_native::x11::launch_app(d.display().unwrap(), cmd).unwrap();
        let ok = |_: &bridge_native::desktop::StepInfo| -> anyhow::Result<()> { Ok(()) };
        let log = |_: Value| {};
        let never = || false;
        let quiet = |_: &str| {};
        let hooks = bridge_native::desktop::Hooks {
            authorize: &ok,
            journal: &log,
            cancelled: &never,
            status: &quiet,
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while d.windows().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        d.wait_quiet(Duration::from_secs(3));
        let time = |f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            t.elapsed().as_millis()
        };
        let mut view = String::new();
        let snap_ms = time(&mut || view = d.snapshot(&hooks).unwrap());
        let snap2_ms = time(&mut || view = d.snapshot(&hooks).unwrap());
        let mut act = Value::Null;
        let act_ms = time(&mut || {
            act = d
                .act(&[json!({"click": {"text": "Refresh"}})], &json!({}), &hooks)
                .unwrap()
        });
        let mut shot = (Vec::new(), 0, 0, 1.0, (0, 0));
        let shot_ms = time(&mut || shot = d.screenshot(None, true, (1280, 800), &hooks).unwrap());
        let ocr_ms = if bridge_native::screen::tesseract().is_some() {
            time(&mut || {
                d.read(None, &hooks).unwrap();
            })
        } else {
            0
        };
        format!(
            "PERF desktop start {start_ms} ms | snapshot {snap_ms} ms (again {snap2_ms} ms, {} tokens) | click+settle+diff {act_ms} ms ({} tokens) | screenshot {shot_ms} ms, {} KB JPEG | full-screen OCR {ocr_ms} ms",
            tokens(&view),
            tokens(act["view"].as_str().unwrap_or("")),
            shot.0.len() / 1024
        )
    })
    .await
    .unwrap();
    eprintln!("{report}");
}
