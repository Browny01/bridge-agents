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
