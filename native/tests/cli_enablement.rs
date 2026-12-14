//! Who may turn a CLI provider on, and that a turn never starts one that is not on.
use bridge_native::{config::Config, engine::Engine, providers::rpc};
use serde_json::{Value, json};

fn engine(runtime_toml: &str) -> (tempfile::TempDir, std::sync::Arc<Engine>) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let agents = ["claude-code/haiku", "grok-build/grok-4.6", "opencode/model"]
        .iter()
        .enumerate()
        .map(|(i, m)| {
            format!(
                "[[agents]]\nid='a{i}'\nname='A{i}'\nmodel='{m}'\nworkspace='{}'\n",
                ws.display()
            )
        })
        .collect::<String>();
    std::fs::write(
        dir.path().join("runtime.toml"),
        format!("{runtime_toml}\n{agents}"),
    )
    .unwrap();
    let engine = Engine::open(Config::load(dir.path()).unwrap()).unwrap();
    (dir, engine)
}

async fn row(e: &Engine, id: &str) -> Value {
    let list = rpc(e, "providers.list", &json!({})).await.unwrap();
    list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap()
        .clone()
}

async fn turn_error(e: &Engine, agent: &str) -> String {
    let agent = e.agent(agent).unwrap();
    let sid = e.journal.create_session(&agent.id).unwrap().id;
    e.llm_once(&agent, &sid, "hello", 100)
        .await
        .unwrap_err()
        .to_string()
}

#[tokio::test]
async fn codex_is_supported_by_default_and_remembers_opt_out() {
    let (dir, e) = engine("");
    let codex = row(&e, "codex").await;
    assert_eq!(codex["status"], "supported");
    assert_eq!(codex["experimental"], false);
    assert_eq!(codex["enabled"], true);
    let selection = json!({"id":"codex","model":"gpt-6-luna"});
    rpc(&e, "providers.setDefault", &selection).await.unwrap();
    rpc(&e, "providers.save", &json!({"id":"codex","enabled":false}))
        .await
        .unwrap();
    drop(e);
    let e = Engine::open(Config::load(dir.path()).unwrap()).unwrap();
    assert_eq!(row(&e, "codex").await["enabled"], false);
    assert!(rpc(&e, "providers.setDefault", &selection).await.is_err());
    for config in ["codex_enabled=false", "experimental_codex=false"] {
        let (_d, e) = engine(config);
        assert_eq!(row(&e, "codex").await["enabled"], false);
    }
}

#[tokio::test]
async fn a_disabled_cli_cannot_be_enabled_without_the_local_config_unlock() {
    let (_d, e) = engine("");
    let grok = row(&e, "grok-build").await;
    assert_eq!(
        (grok["status"].as_str(), grok["enabled"].as_bool()),
        (Some("disabled"), Some(false))
    );
    for ack in [false, true] {
        let err = rpc(
            &e,
            "providers.save",
            &json!({"id":"grok-build","enabled":true,"acknowledged":ack}),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("disabled"), "{err}");
    }
    // Nothing the RPC can write makes it usable, and a model preference does not enable it.
    rpc(
        &e,
        "providers.save",
        &json!({"id":"grok-build","model":"grok-4.6"}),
    )
    .await
    .unwrap();
    assert!(
        rpc(
            &e,
            "providers.setDefault",
            &json!({"id":"grok-build","model":"grok-4.6"})
        )
        .await
        .is_err()
    );
    assert!(turn_error(&e, "a1").await.contains("not enabled"));
    assert_eq!(row(&e, "grok-build").await["enabled"], false);

    // Only runtime.toml, which agents and remote clients cannot write, unlocks it. Enabling is
    // still a separate local action.
    let (_d, e) = engine("conformance_clis=['grok-build']");
    assert_eq!(row(&e, "grok-build").await["status"], "experimental");
    assert_eq!(row(&e, "grok-build").await["enabled"], false);
    assert!(turn_error(&e, "a1").await.contains("not enabled"));
    rpc(
        &e,
        "providers.save",
        &json!({"id":"grok-build","enabled":true}),
    )
    .await
    .unwrap();
    assert_eq!(row(&e, "grok-build").await["enabled"], true);
}

#[tokio::test]
async fn claude_code_needs_the_warning_confirmed_and_remembered() {
    let (_d, e) = engine("");
    let claude = row(&e, "claude-code").await;
    assert!(claude["warning"].as_str().unwrap().contains("Pro or Max"));
    assert_eq!(
        (claude["enabled"].clone(), claude["acknowledged"].clone()),
        (json!(false), json!(false))
    );
    assert!(turn_error(&e, "a0").await.contains("not enabled"));
    // Every spelling of "not confirmed" is refused.
    for save in [
        json!({"id":"claude-code","enabled":true}),
        json!({"id":"claude-code","enabled":true,"acknowledged":false}),
        json!({"id":"claude-code","enabled":true,"acknowledged":"true"}),
        json!({"id":"claude-code","enabled":true,"acknowledged":1}),
    ] {
        let err = rpc(&e, "providers.save", &save).await.unwrap_err();
        assert!(
            err.to_string().contains("Confirm the warning"),
            "{save}: {err}"
        );
    }
    assert!(
        rpc(
            &e,
            "providers.setDefault",
            &json!({"id":"claude-code","model":"haiku"})
        )
        .await
        .is_err()
    );
    assert_eq!(row(&e, "claude-code").await["enabled"], false);

    // A stored "enabled" without the acknowledgement still does not run a turn.
    e.journal
        .set_preference("provider.claude-code.enabled", "1")
        .unwrap();
    assert_eq!(row(&e, "claude-code").await["enabled"], false);
    assert!(turn_error(&e, "a0").await.contains("not enabled"));
    e.journal
        .set_preference("provider.claude-code.enabled", "0")
        .unwrap();

    rpc(
        &e,
        "providers.save",
        &json!({"id":"claude-code","enabled":true,"acknowledged":true}),
    )
    .await
    .unwrap();
    let on = row(&e, "claude-code").await;
    assert_eq!(
        (on["enabled"].clone(), on["acknowledged"].clone()),
        (json!(true), json!(true))
    );
    // Disabling keeps the acknowledgement, and turns are refused again.
    rpc(
        &e,
        "providers.save",
        &json!({"id":"claude-code","enabled":false}),
    )
    .await
    .unwrap();
    let off = row(&e, "claude-code").await;
    assert_eq!(
        (off["enabled"].clone(), off["acknowledged"].clone()),
        (json!(false), json!(true))
    );
    assert!(turn_error(&e, "a0").await.contains("not enabled"));
    rpc(
        &e,
        "providers.save",
        &json!({"id":"claude-code","enabled":true}),
    )
    .await
    .unwrap();
    assert_eq!(row(&e, "claude-code").await["enabled"], true);
}

#[tokio::test]
async fn an_experimental_cli_without_a_warning_still_needs_the_click() {
    let (_d, e) = engine("");
    assert_eq!(row(&e, "opencode").await["enabled"], false);
    assert!(turn_error(&e, "a2").await.contains("not enabled"));
    rpc(
        &e,
        "providers.save",
        &json!({"id":"opencode","enabled":true}),
    )
    .await
    .unwrap();
    assert_eq!(row(&e, "opencode").await["enabled"], true);
}
