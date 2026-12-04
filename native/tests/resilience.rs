//! Model calls survive a provider's bad moments: rate limits and overload are tried again
//! with backoff, a request the provider rejects fails at once, and every step reuses one
//! warm connection.

use bridge_native::config::Config;
use bridge_native::engine::Engine;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// A provider that answers the first `fail` requests with `status`, then streams "hello".
/// Returns its port, how many requests it got, and how many connections were opened.
fn provider(fail: usize, status: &'static str) -> (u16, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (requests, connections) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (r, c) = (requests.clone(), connections.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            c.fetch_add(1, Ordering::SeqCst);
            let r = r.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                // Keep-alive: serve requests on this connection until the client closes it.
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut len = 0usize;
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0u8; len];
                    let _ = reader.read_exact(&mut body);
                    let n = r.fetch_add(1, Ordering::SeqCst);
                    if n < fail {
                        let _ = write!(
                            out,
                            "HTTP/1.1 {status}\r\nretry-after: 0\r\ncontent-length: 2\r\n\r\nno"
                        );
                        continue;
                    }
                    let sse = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
                    let _ = write!(
                        out,
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\r\n{sse}",
                        sse.len()
                    );
                }
            });
        }
    });
    (port, requests, connections)
}

fn engine(port: u16) -> (Arc<Engine>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("runtime.toml"),
        format!(
            "[learner]\nenabled = false\n[[providers]]\nid = \"local\"\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n[[agents]]\nid = \"a\"\nname = \"A\"\nmodel = \"local/test\"\nworkspace = \"{}\"\n",
            dir.path().join("ws").display()
        ),
    )
    .unwrap();
    (Engine::open(Config::load(&home).unwrap()).unwrap(), dir)
}

async fn turn(e: &Arc<Engine>, session: &str, text: &str) -> (String, serde_json::Value) {
    let mut rx = e.journal.subscribe();
    e.submit(session, text).unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if ev.session == session && ev.kind.starts_with("turn.") && ev.seq > 0 {
                return (ev.kind, ev.data);
            }
        }
    })
    .await
    .expect("turn finished")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overload_is_tried_again_and_connections_are_reused() {
    let (port, requests, connections) = provider(2, "503 Service Unavailable");
    let (e, _d) = engine(port);
    let s = e.journal.create_session("a").unwrap().id;
    let (kind, data) = turn(&e, &s, "hi").await;
    assert_eq!(kind, "turn.done", "{data}");
    assert_eq!(
        requests.load(Ordering::SeqCst),
        3,
        "two 503s, then the answer"
    );
    assert_eq!(e.journal.last_reply(&s).unwrap().as_deref(), Some("hello"));
    // Two more turns: still the first connection.
    turn(&e, &s, "again").await;
    turn(&e, &s, "and again").await;
    assert_eq!(requests.load(Ordering::SeqCst), 5);
    assert_eq!(connections.load(Ordering::SeqCst), 1, "one warm connection");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rejected_request_fails_at_once() {
    let (port, requests, _) = provider(usize::MAX, "400 Bad Request");
    let (e, _d) = engine(port);
    let s = e.journal.create_session("a").unwrap().id;
    let (kind, data) = turn(&e, &s, "hi").await;
    assert_eq!(kind, "turn.error");
    assert!(data["message"].as_str().unwrap().contains("400"), "{data}");
    assert_eq!(requests.load(Ordering::SeqCst), 1, "not retried");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistent_overload_gives_up_after_four_tries() {
    let (port, requests, _) = provider(usize::MAX, "529 Overloaded");
    let (e, _d) = engine(port);
    let s = e.journal.create_session("a").unwrap().id;
    let (kind, data) = turn(&e, &s, "hi").await;
    assert_eq!(kind, "turn.error");
    assert!(
        data["message"]
            .as_str()
            .unwrap()
            .contains("gave up after 4 tries"),
        "{data}"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 4);
}
