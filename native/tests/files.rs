//! Attachments both ways: the user attaches an image and a text file over the real WebSocket
//! (in pieces), the agent sees the image and finds both in uploads/, looks at an image with
//! fs.view, and sends a file back with fs.share. Also: A2A file parts in and out.

use base64::Engine as _;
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

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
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

#[tokio::test(flavor = "multi_thread")]
async fn users_attach_files_and_agents_send_them_back() {
    let r = rig().await;
    let mut ws = r.connect().await;
    // A 3000×2000 image in two pieces, and a small text file in one.
    let photo = png(3000, 2000);
    let (a, b) = photo.split_at(photo.len() / 2);
    let first = rpc(
        &mut ws,
        1,
        "blobs.write",
        json!({"data": b64(a), "more": true}),
    )
    .await;
    let upload = first["result"]["upload"].as_str().unwrap().to_string();
    let done = rpc(
        &mut ws,
        2,
        "blobs.write",
        json!({"data": b64(b), "upload": upload, "name": "photo.png"}),
    )
    .await;
    assert_eq!(done["result"]["size"], photo.len());
    assert_eq!(done["result"]["mime"], "image/png");
    let photo_handle = done["result"]["handle"].as_str().unwrap().to_string();
    let notes = rpc(
        &mut ws,
        3,
        "blobs.write",
        json!({"data": b64(b"milk\neggs\n"), "name": "../notes.txt"}),
    )
    .await;
    let notes_handle = notes["result"]["handle"].as_str().unwrap().to_string();
    // A finished upload can't be added to.
    let again = rpc(
        &mut ws,
        4,
        "blobs.write",
        json!({"data": b64(b"x"), "upload": upload}),
    )
    .await;
    assert!(again["error"].is_object());

    std::fs::write(
        &r.script,
        json!([
            { "text": "I can see {images} image(s).", "code": "fs.write('out/report.csv', 'a,b\\n1,2\\n'); return [fs.read('uploads/notes.txt'), fs.list('uploads'), fs.share('out/report.csv'), fs.view('uploads/photo.png').note]" },
            { "text": "Here is your report." }
        ])
        .to_string(),
    )
    .unwrap();
    let session = r.engine.journal.create_session("a").unwrap().id;
    let mut rx = r.engine.journal.subscribe();
    let sent = rpc(
        &mut ws,
        5,
        "turn.submit",
        json!({"session": session, "text": "", "attachments": [
            {"handle": photo_handle, "name": "photo.png", "mime": "image/png"},
            {"handle": notes_handle, "name": "../notes.txt"}
        ]}),
    )
    .await;
    assert_eq!(sent["result"]["ok"], true, "{sent}");
    r.wait_done(&session, &mut rx).await;

    let events = r.engine.journal.session_events(&session).unwrap();
    let user = events.iter().find(|e| e.kind == "user.message").unwrap();
    let files = user.data["attachments"].as_array().unwrap();
    assert_eq!(files[0]["path"], "uploads/photo.png");
    assert_eq!(files[1]["path"], "uploads/notes.txt");
    assert_eq!(files[1]["mime"], "text/plain");
    assert!(files[0]["view"].is_string() && files[1]["view"].is_null());
    // The original stays full size in the workspace; the model gets a smaller copy.
    assert_eq!(
        std::fs::read(r.ws_dir.join("uploads/photo.png")).unwrap(),
        photo
    );
    let view = r
        .engine
        .journal
        .get_blob(files[0]["view"].as_str().unwrap())
        .unwrap();
    let view = image::load_from_memory(&view).unwrap();
    assert!(view.width() <= 1568 && view.width() as u64 * view.height() as u64 <= 1_200_000);
    // A conversation started with only a file is named after it.
    assert_eq!(
        r.engine.journal.session(&session).unwrap().title,
        "photo.png"
    );

    let first = events
        .iter()
        .find(|e| e.kind == "assistant.message")
        .unwrap();
    assert_eq!(first.data["text"], "I can see 1 image(s).");
    let result = events.iter().find(|e| e.kind == "cell.result").unwrap();
    let content = result.data["content"].as_str().unwrap();
    assert!(content.contains("milk"), "{content}");
    assert!(content.contains("shared report.csv"), "{content}");
    assert_eq!(result.data["images"].as_array().unwrap().len(), 1);
    let shared = &result.data["files"][0];
    assert_eq!(shared["name"], "report.csv");
    assert_eq!(shared["mime"], "text/csv");

    // Bridge downloads it as a data URL.
    let read = rpc(
        &mut ws,
        6,
        "blobs.read",
        json!({"handle": shared["handle"], "mime": shared["mime"]}),
    )
    .await;
    assert_eq!(
        read["result"]["dataUrl"],
        format!("data:text/csv;base64,{}", b64(b"a,b\n1,2\n"))
    );

    // Secrets stay unshareable.
    std::fs::write(
        &r.script,
        json!([
            { "code": "try { fs.share('~/.ssh/id_rsa') } catch (e) { return e.message }" },
            { "text": "ok" }
        ])
        .to_string(),
    )
    .unwrap();
    let other = r.engine.journal.create_session("a").unwrap().id;
    r.engine.submit(&other, "send my key").unwrap();
    r.wait_done(&other, &mut rx).await;
    let events = r.engine.journal.session_events(&other).unwrap();
    let last = events
        .iter()
        .rev()
        .find(|e| e.kind == "cell.result")
        .unwrap();
    assert!(last.data["files"].is_null());
    assert!(
        last.data["content"].as_str().unwrap().contains("protected"),
        "{}",
        last.data["content"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a2a_carries_files_both_ways() {
    let r = rig().await;
    std::fs::write(
        &r.script,
        json!([
            { "code": "return fs.share('uploads/' + fs.list('uploads')[0], {name: 'echo.txt'})" },
            { "text": "Sent it back." }
        ])
        .to_string(),
    )
    .unwrap();
    let a2a_token = bridge_native::server::a2a_token(&r.engine.config.home).unwrap();
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "message/send",
        "params": {"message": {"role": "user", "messageId": "m1", "parts": [
            {"kind": "file", "file": {"name": "hello.txt", "mimeType": "text/plain", "bytes": b64(b"hello file")}}
        ]}}
    });
    let res: Value = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{}/a2a/a", r.port))
        .bearer_auth(a2a_token.trim())
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let task = &res["result"];
    assert_eq!(task["status"]["state"], "completed", "{res}");
    let parts = task["artifacts"][0]["parts"].as_array().unwrap();
    assert_eq!(parts[0]["text"], "Sent it back.");
    assert_eq!(parts[1]["file"]["name"], "echo.txt");
    assert_eq!(parts[1]["file"]["bytes"], b64(b"hello file"));
    assert_eq!(
        std::fs::read(r.ws_dir.join("uploads/hello.txt")).unwrap(),
        b"hello file"
    );
}

#[test]
fn a_failed_private_write_leaves_no_temporary_copy_of_the_bytes() {
    let d = tempfile::tempdir().unwrap();
    // Replacing a directory with a file is refused, after the temporary copy was written.
    let target = d.path().join("secret");
    std::fs::create_dir(&target).unwrap();
    assert!(bridge_native::files::write_private(&target, b"fixture-secret").is_err());
    let leftovers: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, ["secret"]);
}
