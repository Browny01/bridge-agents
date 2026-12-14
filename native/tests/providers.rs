use bridge_native::{
    config::{Config, ProviderKind},
    engine::Engine,
    model::{Request, complete},
    providers::{credential, rpc},
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn saved_keys_are_private_write_only_and_bound_to_official_endpoints() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Config::load(d.path()).unwrap();
    let p = &mut c.providers[0];
    p.api_key_env = Some("BRIDGE_FIXTURE_LEGACY".into());
    std::fs::write(
        d.path().join("env"),
        "export BRIDGE_FIXTURE_LEGACY='legacy-key'",
    )
    .unwrap();
    let engine = Engine::open(c).unwrap();
    let p = &engine.config.providers[0];
    assert_eq!(credential(d.path(), p).unwrap().0.unwrap(), "legacy-key");
    for key in ["first-key", "replacement-key"] {
        let row = rpc(
            &engine,
            "providers.save",
            &json!({"id":"openrouter","key":key}),
        )
        .await
        .unwrap();
        assert_eq!(row["source"], "saved");
        assert!(!row.to_string().contains(key));
        assert_eq!(credential(d.path(), p).unwrap().0.unwrap(), key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = d.path().join("secrets/providers/openrouter");
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(
                path.parent()
                    .unwrap()
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
    }
    let mut custom = p.clone();
    custom.base_url = Some("https://example.org".into());
    assert_eq!(
        credential(d.path(), &custom).unwrap().0.unwrap(),
        "legacy-key"
    );
    rpc(&engine, "providers.remove", &json!({"id":"openrouter"}))
        .await
        .unwrap();
    assert_eq!(credential(d.path(), p).unwrap().0.unwrap(), "legacy-key");
    assert!(
        rpc(&engine, "providers.save", &json!({"id":"../env","key":"x"}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn all_api_profiles_decode_streamed_native_calls() {
    let d = tempfile::tempdir().unwrap();
    let c = Config::load(d.path()).unwrap();
    for id in ["openrouter", "openai", "anthropic", "xai"] {
        let (mut p, _) = c.resolve(&format!("{id}/vendor/nested")).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        p.base_url = Some(format!("http://{}", listener.local_addr().unwrap()));
        p.api_key_env = None;
        let events = match p.kind {
            ProviderKind::Anthropic => vec![
                json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","name":"run","id":"a"}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"code\":\"1\"}"}}),
                json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
            ],
            ProviderKind::Responses => vec![
                json!({"type":"response.output_item.done","item":{"type":"function_call","call_id":"a","name":"run","arguments":"{\"code\":\"1\"}"}}),
                json!({"type":"response.completed","response":{"status":"completed"}}),
            ],
            _ => vec![
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"run","arguments":"{\"code\":"}}]}}]}),
                json!({"choices":[{"finish_reason":"tool_calls","delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"1\"}"}}]}}]}),
            ],
        };
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.read_exact(&mut [0; 32]).await.unwrap();
            let stream = events
                .iter()
                .map(|v| format!("data: {v}\n\n"))
                .collect::<String>();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{stream}",stream.len()).as_bytes()).await.unwrap();
        });
        let out = complete(
            &p,
            Request {
                home: d.path(),
                system: &[],
                messages: &[],
                tools: &[],
                model: "vendor/nested",
                max_tokens: 50,
                cache_key: "fixture",
                effort: None,
                computer: None,
            },
            &mut |_| {},
        )
        .await
        .unwrap();
        assert_eq!(out.calls[0].args, r#"{"code":"1"}"#, "{id}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn symlinked_store_fails_closed() {
    let d = tempfile::tempdir().unwrap();
    let e = Engine::open(Config::load(d.path()).unwrap()).unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("secrets")).unwrap();
    std::os::unix::fs::symlink(other.path(), d.path().join("secrets/providers")).unwrap();
    assert!(
        rpc(&e, "providers.save", &json!({"id":"openai","key":"fake"}))
            .await
            .is_err()
    );
    assert!(!other.path().join("openai").exists());
}

/// A tool call cut off by the output limit, or with malformed arguments, must reach the engine,
/// which returns it to the model as a tool error. Failing the whole turn would be a regression
/// for existing OpenRouter users.
#[tokio::test]
async fn cut_off_tool_calls_are_left_to_the_engine_to_report() {
    let d = tempfile::tempdir().unwrap();
    let c = Config::load(d.path()).unwrap();
    let (mut p, _) = c.resolve("openrouter/vendor/nested").unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    p.base_url = Some(format!("http://{}", listener.local_addr().unwrap()));
    p.api_key_env = None;
    let events = [
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"run","arguments":"{\"code\":\"fs.wri"}}]}}]}),
        json!({"choices":[{"finish_reason":"length","delta":{}}]}),
    ];
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket.read_exact(&mut [0; 32]).await.unwrap();
        let stream = events
            .iter()
            .map(|v| format!("data: {v}\n\n"))
            .collect::<String>();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{stream}", stream.len()).as_bytes()).await.unwrap();
    });
    let out = complete(
        &p,
        Request {
            home: d.path(),
            system: &[],
            messages: &[],
            tools: &[],
            model: "vendor/nested",
            max_tokens: 50,
            cache_key: "fixture",
            effort: None,
            computer: None,
        },
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(out.stop, "length");
    assert_eq!(out.calls.len(), 1);
    assert!(serde_json::from_str::<serde_json::Value>(&out.calls[0].args).is_err());
}

#[tokio::test]
async fn migrating_a_legacy_env_key_copies_it_without_returning_it() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Config::load(d.path()).unwrap();
    c.providers[0].api_key_env = Some("BRIDGE_FIXTURE_MIGRATE".into());
    std::fs::write(
        d.path().join("env"),
        "BRIDGE_FIXTURE_MIGRATE=legacy-secret\n",
    )
    .unwrap();
    let engine = Engine::open(c).unwrap();
    let row = rpc(
        &engine,
        "providers.save",
        &json!({"id":"openrouter","migrate":true}),
    )
    .await
    .unwrap();
    assert_eq!(row["source"], "saved");
    assert!(!row.to_string().contains("legacy-secret"));
    // The copy outlives the legacy line; the legacy file itself is left alone.
    std::fs::write(d.path().join("env"), "").unwrap();
    let p = &engine.config.providers[0];
    assert_eq!(credential(d.path(), p).unwrap().0.unwrap(), "legacy-secret");
    // Nothing to migrate: no key, no file.
    let other = rpc(
        &engine,
        "providers.save",
        &json!({"id":"xai","migrate":true}),
    )
    .await;
    if std::env::var_os("XAI_API_KEY").is_none() {
        assert!(other.is_err());
        assert!(!d.path().join("secrets/providers/xai").exists());
    }
}
