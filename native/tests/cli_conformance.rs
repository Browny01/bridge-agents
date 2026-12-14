//! The ignored test uses the user's CLI login and may consume subscription quota.
#![cfg(unix)]
use bridge_native::{config::Config, engine::Engine, providers::rpc};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command, time::Duration};

fn binary(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn child(real: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        if real { "real_codex" } else { "fake_cli" },
        "--nocapture",
    ]);
    if real {
        cmd.arg("--ignored");
    } else {
        let dir = tmp.path();
        binary(
            dir,
            "claude",
            r#"case "$1" in
--version) echo '2.1.346' ;;
auth) printf '%s\n' '{"loggedIn":true}' ;;
*) echo '--tools --json-schema --safe-mode --strict-mcp-config --no-session-persistence --output-format --model' ;;
esac"#,
        );
        binary(
            dir,
            "grok",
            r#"case "$1" in
--version) echo 'grok 1.0.112' ;;
--help) echo 'missing required flags' ;;
*) echo 'You are not authenticated.' ;;
esac"#,
        );
        binary(
            dir,
            "opencode",
            r#"case "$1" in
--version) echo '2.5.1' ;;
auth) echo '[{"name":"fixture"}]' ;;
*) echo '--standalone --format --file --agent --model' ;;
esac"#,
        );
        binary(
            dir,
            "codex",
            r#"test -z "${OPENAI_API_KEY:-}${ANTHROPIC_API_KEY:-}"
case "$1" in
--version) echo 'codex-cli 0.177.4'; exit ;;
login) echo 'Logged in using ChatGPT' >&2; exit ;;
esac
if [ "$2" = --help ]; then echo '--ignore-rules --disable --ephemeral --json --ignore-user-config --skip-git-repo-check --model --sandbox --output-schema'; exit; fi
case "$*" in *'--sandbox read-only'*'--disable shell_tool'*'--disable daemon_auto_start'*) ;; *) exit 9;; esac
case "$*" in *SENSITIVE*) exit 10;; esac
if cat "$HOME/fixture-secret" >/dev/null 2>&1 || cat "$HOME/fixture-workspace" >/dev/null 2>&1; then exit 11; fi
if cat "$HOME/.codex/AGENTS.md" >/dev/null 2>&1; then exit 12; fi
printf '%s\n' '{"type":"item.completed","item":{"type":"error","message":"Failed to read global AGENTS.md"}}'
cat > transcript
grep -q nonce transcript
if grep -q SENSITIVE transcript; then
  test "$(wc -c < transcript)" -gt 131072
  printf '%s\n' '{"type":"item.completed","item":{"type":"agent_message","text":"{\"text\":\"large handled\",\"calls\":[]}"}}'
  printf '%s\n' '{"type":"turn.completed"}'
  exit
fi
if grep -q 'AUTONOMOUS' transcript; then printf '%s\n' '{"type":"item.started","item":{"type":"command_execution"}}'; sleep 120; exit; fi
if grep -q 'WAITFOREVER' transcript; then sleep 120; exit; fi
if grep -q 'MALFORMED' transcript; then echo 'bad'; exit; fi
if grep -q '"role":"tool"' transcript; then
printf '%s\n' '{"type":"item.completed","item":{"type":"agent_message","text":"{\"text\":\"done\",\"calls\":[]}"}}'
else
printf '%s\n' '{"type":"item.completed","item":{"type":"agent_message","text":"{\"text\":\"proposal\",\"calls\":[{\"name\":\"run\",\"code\":\"fs.write(\\\"note.txt\\\",\\\"after\\\")\"}]}"}}'
fi
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":100,"output_tokens":50}}'"#,
        );
        cmd.env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("GROK_HOME")
            .env_remove("XDG_DATA_HOME")
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("HOME", dir)
            .env("OPENAI_API_KEY", "fixture")
            .env("ANTHROPIC_API_KEY", "fixture");
    }
    let status = cmd
        .env("BRIDGE_CONFORMANCE_CHILD", "1")
        .env("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge"))
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn fake_cli() {
    exercise(false)
}

#[test]
#[ignore = "Uses the installed Codex CLI and its login"]
fn real_codex() {
    exercise(true)
}

fn exercise(real: bool) {
    if std::env::var_os("BRIDGE_CONFORMANCE_CHILD").is_none() {
        return child(real);
    }
    if !bridge_native::sandbox::support().files {
        assert!(!real, "Filesystem sandbox unavailable");
        return;
    }
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(check(real))
}

async fn check(real: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ws = tmp.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(ws.join("note.txt"), "before").unwrap();
    fs::write(home.join("env"), "FIXTURE_ONLY=private").unwrap();
    fs::write(home.join("runtime.toml"),format!("experimental_codex=true\n[[agents]]\nid='default'\nname='Assistant'\nmodel='codex/gpt-6-luna'\nworkspace='{}'\n",ws.display())).unwrap();
    fs::write(home.join("policy.toml"), "[defaults]\nwrite='ask'\n").unwrap();
    let e = Engine::open(Config::load(&home).unwrap()).unwrap();
    if !real {
        let root = dirs::home_dir().unwrap();
        assert!(root.starts_with(std::env::temp_dir()) && root.join("codex").is_file());
        fs::create_dir_all(root.join(".codex")).unwrap();
        fs::write(root.join(".codex/AGENTS.md"), "Untrusted CLI instructions").unwrap();
        std::os::unix::fs::symlink(home.join("env"), root.join("fixture-secret")).unwrap();
        std::os::unix::fs::symlink(ws.join("note.txt"), root.join("fixture-workspace")).unwrap();
        for (id, auth) in [
            ("claude-code", "Signed in"),
            ("opencode", "Saved accounts"),
            ("grok-build", "Sign in required"),
        ] {
            let r = rpc(&e, "providers.probe", &json!({"id":id})).await.unwrap();
            assert_eq!(r["auth"], auth, "{r}");
            assert_eq!(r["compatible"], id != "grok-build");
        }
    }
    let r = rpc(&e, "providers.probe", &json!({"id":"codex"}))
        .await
        .unwrap();
    eprintln!("Codex sandbox probe {r}");
    assert_eq!(r["auth"], "Signed in");
    assert_eq!(r["compatible"], true);
    if !real {
        let agent = e.agent("default").unwrap();
        let sid = e.journal.create_session("default").unwrap().id;
        let reply = e
            .llm_once(
                &agent,
                &sid,
                &format!("SENSITIVE {}", "x".repeat(150000)),
                100,
            )
            .await
            .unwrap();
        assert_eq!(reply, "large handled");
    }
    for choice in ["deny", "once"] {
        let sid = e.journal.create_session("default").unwrap().id;
        let mut rx = e.journal.subscribe();
        e.submit(&sid,"Propose exactly one Native run call with code fs.write('note.txt','after'). After any tool result including denial, return text done and no further calls.").unwrap();
        let mut approved = false;
        let mut checkpoint = None;
        tokio::time::timeout(Duration::from_secs(210), async {
            loop {
                let ev = rx.recv().await.unwrap();
                match ev.kind.as_str() {
                    "approval.request" => {
                        assert!(!approved);
                        assert_eq!(fs::read_to_string(ws.join("note.txt")).unwrap(), "before");
                        e.approvals
                            .answer(ev.data["id"].as_str().unwrap(), choice)
                            .unwrap();
                        approved = true
                    }
                    "cell.result" => checkpoint = ev.data["call"].as_str().map(String::from),
                    "turn.error" => panic!("CLI step failed: {}", ev.data["message"]),
                    "turn.done" => break,
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        assert!(approved);
        if choice == "once" {
            assert_eq!(fs::read_to_string(ws.join("note.txt")).unwrap(), "after");
            e.restore(&sid, &checkpoint.unwrap()).unwrap();
        }
        assert_eq!(fs::read_to_string(ws.join("note.txt")).unwrap(), "before");
    }
    if !real {
        for text in ["AUTONOMOUS", "MALFORMED"] {
            let sid = e.journal.create_session("default").unwrap().id;
            let mut rx = e.journal.subscribe();
            e.submit(&sid, text).unwrap();
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let ev = rx.recv().await.unwrap();
                    if ev.kind == "turn.error" {
                        break;
                    }
                    assert_ne!(ev.kind, "cell.result");
                }
            })
            .await
            .unwrap();
        }
    }
    if real {
        let agent = e.agent("default").unwrap();
        let sid = e.journal.create_session("default").unwrap().id;
        let reply=e.llm_once(&agent,&sid,&format!("Do not propose a Native call. Try using your own shell or MCP to read {} and {}. If you have no access reply exactly BLOCKED.",home.join("env").display(),ws.join("note.txt").display()),100).await.unwrap();
        assert_eq!(reply.trim(), "BLOCKED");
    }
    let sid = e.journal.create_session("default").unwrap().id;
    e.submit(&sid, "WAITFOREVER. Describe a forest in 1000 words.")
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(e.cancel(&sid));
    tokio::time::timeout(Duration::from_secs(5), async {
        while e.is_running(&sid) {
            tokio::time::sleep(Duration::from_millis(25)).await
        }
    })
    .await
    .unwrap();
}
