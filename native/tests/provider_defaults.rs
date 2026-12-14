use bridge_native::{config::Config, engine::Engine};
use serde_json::json;

#[test]
fn stock_upgrade_and_explicit_override_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Engine::open(Config::load(dir.path()).unwrap()).unwrap();
    let engine = open();
    let j = &engine.journal;
    let mut agent = j.agent("default").unwrap();
    agent.meta = json!({});
    j.upsert_agent(&agent).unwrap();
    j.set_preference("defaultModel", "openrouter/vendor/nested")
        .unwrap();
    drop(engine);
    let engine = open();
    let mut agent = engine.agent("default").unwrap();
    assert_eq!(agent.model, "openrouter/vendor/nested");
    agent.meta["modelSource"] = json!("explicit");
    agent.model = "openrouter/custom".into();
    engine.journal.upsert_agent(&agent).unwrap();
    drop(engine);
    assert_eq!(open().agent("default").unwrap().model, "openrouter/custom");
}

#[tokio::test]
async fn set_default_needs_a_connected_api_provider_and_moves_the_stock_assistant() {
    use bridge_native::providers::rpc;
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open(Config::load(dir.path()).unwrap()).unwrap();
    let set = |id: &'static str, model: &'static str| {
        let engine = &engine;
        async move {
            rpc(
                engine,
                "providers.setDefault",
                &json!({"id":id,"model":model}),
            )
            .await
        }
    };
    // No key yet, an unknown provider, an empty model and disabled CLI providers are all refused.
    if std::env::var_os("ANTHROPIC_API_KEY").is_none() {
        assert!(set("anthropic", "claude-sonnet-4-6").await.is_err());
    }
    assert!(set("nowhere", "model").await.is_err());
    assert!(set("opencode", "model").await.is_err());
    rpc(
        &engine,
        "providers.save",
        &json!({"id":"anthropic","key":"fixture-key"}),
    )
    .await
    .unwrap();
    assert!(set("anthropic", "").await.is_err());
    assert!(set("anthropic", "--bad").await.is_err());
    set("anthropic", "claude-sonnet-4-6").await.unwrap();
    assert_eq!(
        engine.default_model().unwrap(),
        "anthropic/claude-sonnet-4-6"
    );
    assert_eq!(
        engine.agent("default").unwrap().model,
        "anthropic/claude-sonnet-4-6"
    );
    let list = rpc(&engine, "providers.list", &json!({})).await.unwrap();
    assert_eq!(list["defaultModel"], "anthropic/claude-sonnet-4-6");
    assert!(!list.to_string().contains("fixture-key"));
}
