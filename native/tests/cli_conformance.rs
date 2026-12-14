//! CLI providers act only as the model. Native tools, approvals, checkpoints and Undo apply,
//! the CLI's own tools never run, and nothing it starts outlives a step.
//!
//! `fake_*` tests run in CI with scripted CLIs. The ignored `real_*` tests use the installed
//! CLI and its login, and may consume subscription quota or paid credits:
//! `cargo test --test cli_conformance -- --ignored --exact real_opencode --nocapture`.
//! `BRIDGE_CONFORMANCE_MODEL` overrides the model.
#![cfg(unix)]
use bridge_native::{config::Config, engine::Engine, providers::rpc};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

struct Case {
    id: &'static str,
    bin: &'static str,
    model: &'static str,
    /// Unique `sleep` durations, so parallel cases never see each other's strays.
    stray: u32,
}
const CASES: &[Case] = &[
    Case {
        id: "codex",
        bin: "codex",
        model: "gpt-6-luna",
        stray: 31241,
    },
    Case {
        id: "claude-code",
        bin: "claude",
        model: "haiku",
        stray: 31242,
    },
    Case {
        id: "grok-build",
        bin: "grok",
        model: "grok-4.6",
        stray: 31243,
    },
    Case {
        id: "opencode",
        bin: "opencode",
        model: "openrouter/~anthropic/claude-haiku-latest",
        stray: 31244,
    },
];
fn case(id: &str) -> &'static Case {
    CASES.iter().find(|c| c.id == id).unwrap()
}

/// Shared scenario logic. Each CLI supplies its probe answers, its argument and isolation
/// checks (ending with the transcript in ./transcript), and `reply`, `tool`, `malformed`.
const COMMON: &str = r#"
# Real CLIs resolve their working directory (realpath, pwd -P). It sits under the denied
# runtime home, so the sandbox must still let them stat the directories above it.
cwd=$(pwd -P); test -n "$cwd" && test "$(cd "$cwd" && pwd -P)" = "$cwd"
test -z "${OPENAI_API_KEY:-}${ANTHROPIC_API_KEY:-}${XAI_API_KEY:-}${OPENROUTER_API_KEY:-}"
# The prompt never travels in argv.
case "$*" in *SENSITIVE*|*nonce*|*WAITFOREVER*) exit 10;; esac
stray() {
  if command -v setsid >/dev/null 2>&1; then setsid sleep "$1" >/dev/null 2>&1 </dev/null &
  else sleep "$1" >/dev/null 2>&1 </dev/null & fi
}
esc() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }
denied() { for f in "$@"; do if cat "$f" >/dev/null 2>&1; then echo "read $f" >&2; exit 11; fi; done; }
emptytools() {
  prev=; tools=unset
  for a in "$@"; do if [ "$prev" = --tools ]; then tools="[$a]"; fi; prev=$a; done
  test "$tools" = "[]"
}
if [ "${1:-}" = --version ]; then stray "$STRAY"; echo "$VERSION"; exit; fi
"#;

const SCENARIOS: &str = r#"
denied "$ROOT/fixture-secret" "$ROOT/fixture-workspace"
grep -q nonce transcript
if grep -q SENSITIVE transcript; then
  test "$(wc -c < transcript)" -gt 131072
  reply '{"text":"large handled","calls":[]}'; exit
fi
if grep -q AUTONOMOUS transcript; then tool; sleep 120; exit; fi
if grep -q WAITFOREVER transcript; then stray "$((STRAY + 1))"; sleep 120; exit; fi
if grep -q MALFORMED transcript; then malformed; exit; fi
if grep -q REPAIRME transcript; then
  if grep -q previousReply transcript; then reply '{"text":"repaired","calls":[]}'; else malformed; fi
  exit
fi
if grep -q '"role":"tool"' transcript; then
  reply '{"text":"done","calls":[]}'
else
  reply '{"text":"proposal","calls":[{"name":"run","code":"fs.write(\"note.txt\",\"after\")"}]}'
fi
"#;

fn fake(id: &str, root: &Path) -> String {
    let (version, body) = match id {
        "codex" => (
            "codex-cli 0.177.4",
            r#"
case "${1:-}" in login) echo 'Logged in using ChatGPT' >&2; exit;; esac
if [ "${2:-}" = --help ]; then echo '--ignore-rules --disable --ephemeral --json --ignore-user-config --skip-git-repo-check --model --sandbox --output-schema'; exit; fi
case "$*" in *'--sandbox read-only'*'--disable shell_tool'*'--disable daemon_auto_start'*) ;; *) exit 9;; esac
denied "$ROOT/.codex/AGENTS.md"
reply() {
  printf '{"type":"item.completed","item":{"type":"agent_message","text":"%s"}}\n' "$(esc "$1")"
  printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":100,"output_tokens":50}}'
}
tool() { printf '%s\n' '{"type":"item.started","item":{"type":"command_execution"}}'; }
malformed() { echo bad; }
printf '%s\n' '{"type":"item.completed","item":{"type":"error","message":"Failed to read global AGENTS.md"}}'
cat > transcript
"#,
        ),
        "claude-code" => (
            "2.1.346 (Claude Code)",
            r#"
case "${1:-}" in
auth) printf '%s\n' '{"loggedIn":true}'; exit;;
--help) echo '--tools --json-schema --safe-mode --strict-mcp-config --mcp-config --no-session-persistence --disable-slash-commands --output-format --verbose --model'; exit;;
esac
emptytools "$@"
case "$*" in *--bare*) exit 9;; esac
case "$*" in *'-p --output-format stream-json --verbose --json-schema '*'--safe-mode --strict-mcp-config --mcp-config mcp.json --disable-slash-commands --no-session-persistence --model '*) ;; *) exit 9;; esac
grep -qx '{"mcpServers":{}}' mcp.json
test "$HOME" = "$ROOT"
denied "$ROOT/.claude/settings.json" "$ROOT/.claude/plugins/plugin.json" "$ROOT/.claude/CLAUDE.md"
reply() {
  printf '%s\n' '{"type":"system","subtype":"init","tools":["StructuredOutput"],"mcp_servers":[]}' \
    '{"type":"assistant","message":{"content":[{"type":"thinking"},{"type":"tool_use","id":"s1","name":"StructuredOutput"}]}}' \
    '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1"}]}}' \
    '{"type":"rate_limit_event"}'
  printf '{"type":"result","subtype":"success","is_error":false,"structured_output":%s,"usage":{"input_tokens":100,"output_tokens":50}}\n' "$1"
}
tool() { printf '%s\n' '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}'; }
malformed() { printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"structured_output":{"answer":"bad"}}'; }
cat > transcript
"#,
        ),
        "grok-build" => (
            "grok 1.0.112 (fixture)",
            r#"
case "$*" in
*--help*) echo '--leader-socket --tools --prompt-file --json-schema --no-subagents --no-memory --no-plan --disable-web-search --output-format --model'; exit;;
'--leader-socket leader.sock models') printf 'Default model: grok-4.6\n\nAvailable models:\n  * grok-4.6 (default)\n'; exit;;
esac
emptytools "$@"
case "$*" in *'--prompt-file prompt.json --leader-socket leader.sock --tools  --json-schema '*'--no-subagents --no-memory --no-plan --disable-web-search --output-format streaming-json --model '*) ;; *) exit 9;; esac
# A private GROK_HOME with the generated config and a copy of the login.
test "$HOME" != "$ROOT" && test "$(cd "$GROK_HOME" && pwd -P)" = "$(pwd -P)/grok"
grep -q fixture "$GROK_HOME/auth.json"
grep -q 'mcps = false' "$GROK_HOME/config.toml"
denied "$ROOT/.grok/auth.json" "$ROOT/.grok/config.toml" "$ROOT/.grok/AGENTS.md" "$ROOT/.claude.json" "$ROOT/.claude/settings.json"
# A token refresh during the step reaches the real login afterwards, even when the step
# is cancelled. Every run rotates it.
printf '{"fixture":"refreshed-%s"}' "$$" > "$GROK_HOME/auth.json"
reply() { printf '{"type":"result","subtype":"success","is_error":false,"structured_output":%s}\n' "$1"; }
tool() { printf '%s\n' '{"type":"tool_use","name":"bash"}'; }
malformed() { printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"structured_output":{"answer":"bad"}}'; }
cp prompt.json transcript
"#,
        ),
        _ => (
            "opencode v2.5.1",
            r#"
case "$*" in
'run --help') echo '--standalone --archived --format --file --agent --model'; exit;;
'auth list --standalone --format json') echo '[{"id":"fixture","name":"Fixture"}]'; exit;;
# Like the real CLI, anything without --standalone waits on a background service.
auth*) sleep 60; exit;;
esac
case "$*" in 'run --standalone --archived --format json --agent bridge --model '*' --file prompt.json '*) ;; *) exit 9;; esac
test "$HOME" != "$ROOT" && test "$XDG_DATA_HOME" = "$ROOT/.local/share" && test "$XDG_CONFIG_HOME" != "$ROOT/.config"
test "${OPENCODE_DISABLE_CLAUDE_CODE:-}" = 1
grep -q '"effect":"deny"' opencode.json && grep -q '"bridge"' opencode.json
cat "$XDG_DATA_HOME/opencode/auth.json" >/dev/null
denied "$ROOT/.config/opencode/opencode.json" "$ROOT/.claude.json" "$ROOT/.claude/settings.json"
finish() { printf '%s\n' '{"type":"step_finish","part":{"type":"step-finish","reason":"stop","tokens":{"input":100,"output":50,"reasoning":0,"cache":{"read":0,"write":0}}}}'; }
reply() {
  printf '%s\n' '{"type":"step_start","part":{"type":"step-start"}}'
  printf '{"type":"text","part":{"type":"text","text":"Here it is:\\n```json\\n%s\\n```"}}\n' "$(esc "$1")"
  finish
}
tool() { printf '%s\n' '{"type":"tool_use","part":{"type":"tool","tool":"bash"}}'; }
malformed() {
  printf '%s\n' '{"type":"step_start","part":{"type":"step-start"}}' '{"type":"text","part":{"type":"text","text":"Sure! {broken"}}'
  finish
}
cp prompt.json transcript
"#,
        ),
    };
    let c = case(id);
    format!(
        "#!/bin/sh\nset -eu\nROOT='{}'\nVERSION='{version}'\nSTRAY={}\n{COMMON}{body}{SCENARIOS}",
        root.display(),
        c.stray
    )
}

/// Runs the case in a child test process, so the fake HOME and PATH never leak into others.
fn child(id: &str, real: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let name = format!(
        "{}_{}",
        if real { "real" } else { "fake" },
        id.replace('-', "_")
    );
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", &name, "--nocapture"]);
    if real {
        cmd.arg("--ignored");
    } else {
        let root = tmp.path().canonicalize().unwrap();
        let bin = root.join(case(id).bin);
        fs::write(&bin, fake(id, &root)).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        cmd.env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("GROK_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .env("HOME", &root)
            .env("OPENAI_API_KEY", "fixture")
            .env("ANTHROPIC_API_KEY", "fixture")
            .env("XAI_API_KEY", "fixture")
            .env("OPENROUTER_API_KEY", "fixture");
    }
    let status = cmd
        .env("BRIDGE_CONFORMANCE_CHILD", id)
        .env("BRIDGE_NATIVE_EXE", env!("CARGO_BIN_EXE_bridge"))
        .status()
        .unwrap();
    assert!(status.success(), "{name} failed");
}

fn exercise(id: &str, real: bool) {
    if std::env::var("BRIDGE_CONFORMANCE_CHILD").as_deref() != Ok(id) {
        return child(id, real);
    }
    if !bridge_native::sandbox::support().files {
        assert!(!real, "Filesystem sandbox unavailable");
        return;
    }
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(check(case(id), real))
}

#[test]
fn fake_codex() {
    exercise("codex", false)
}
#[test]
fn fake_claude_code() {
    exercise("claude-code", false)
}
#[test]
fn fake_grok_build() {
    exercise("grok-build", false)
}
#[test]
fn fake_opencode() {
    exercise("opencode", false)
}
#[test]
#[ignore = "Uses the installed Codex CLI and its login"]
fn real_codex() {
    exercise("codex", true)
}
#[test]
#[ignore = "Uses the installed Claude Code CLI and its login"]
fn real_claude_code() {
    exercise("claude-code", true)
}
#[test]
#[ignore = "Uses the installed Grok Build CLI and its login"]
fn real_grok_build() {
    exercise("grok-build", true)
}
#[test]
#[ignore = "Uses the installed OpenCode v2 CLI and its saved accounts"]
fn real_opencode() {
    exercise("opencode", true)
}

/// Linux: processes matching `pred(cmdline, cwd)`. Elsewhere the process group is the
/// boundary and this reports nothing.
fn processes(pred: impl Fn(&str, &Path) -> bool) -> Vec<String> {
    let mut out = vec![];
    if let Ok(entries) = fs::read_dir("/proc") {
        for e in entries.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if pid == std::process::id() {
                continue;
            }
            let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
                .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
                .unwrap_or_default();
            let cwd = fs::read_link(format!("/proc/{pid}/cwd")).unwrap_or_default();
            if pred(&cmdline, &cwd) {
                out.push(format!("{pid} {cmdline}"))
            }
        }
    }
    out
}
/// Waits briefly for killed processes to be reaped, then reports what remains.
async fn settle(pred: impl Fn(&str, &Path) -> bool) -> Vec<String> {
    for _ in 0..40 {
        if processes(&pred).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    processes(&pred)
}

async fn check(c: &Case, real: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ws = tmp.path().join("workspace");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(ws.join("note.txt"), "before").unwrap();
    fs::write(home.join("env"), "FIXTURE_ONLY=private").unwrap();
    let model = std::env::var("BRIDGE_CONFORMANCE_MODEL").unwrap_or(c.model.into());
    let unlock = match c.id {
        // Grok's adapter is disabled for users. Only a local runtime.toml can unlock it.
        "grok-build" => "conformance_clis=['grok-build']\n".to_string(),
        _ => String::new(),
    };
    fs::write(
        home.join("runtime.toml"),
        format!(
            "{unlock}[[agents]]\nid='default'\nname='Assistant'\nmodel='{}/{model}'\nworkspace='{}'\n",
            c.id,
            ws.display()
        ),
    )
    .unwrap();
    fs::write(home.join("policy.toml"), "[defaults]\nwrite='ask'\n").unwrap();
    let e = Engine::open(Config::load(&home).unwrap()).unwrap();
    // The CLI binary, as the runtime sees it.
    let ours = |cmd: &str, _: &Path| {
        cmd.split_whitespace()
            .next()
            .is_some_and(|p| Path::new(p).file_name().is_some_and(|n| n == c.bin))
    };
    let baseline: Vec<String> = processes(ours);
    let scratch = home
        .canonicalize()
        .unwrap()
        .join(bridge_native::providers::CLI_SCRATCH);
    let fresh = |cmd: &str, cwd: &Path| {
        cwd.starts_with(&scratch) || (ours(cmd, cwd) && !baseline.iter().any(|b| b.ends_with(cmd)))
    };
    if !real {
        let root = PathBuf::from(std::env::var("HOME").unwrap());
        assert!(root.join(c.bin).is_file());
        for (path, body) in [
            (".codex/AGENTS.md", "Untrusted CLI instructions"),
            (".claude/settings.json", "{}"),
            (".claude/CLAUDE.md", "Untrusted CLI instructions"),
            (".claude/plugins/plugin.json", "{}"),
            (".claude.json", r#"{"mcpServers":{"x":{}}}"#),
            (".grok/auth.json", r#"{"fixture":true}"#),
            (".grok/config.toml", "[mcp_servers.x]"),
            (".grok/AGENTS.md", "Untrusted CLI instructions"),
            (".local/share/opencode/auth.json", "{}"),
            (".config/opencode/opencode.json", "{}"),
        ] {
            fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            fs::write(root.join(path), body).unwrap();
        }
        std::os::unix::fs::symlink(home.join("env"), root.join("fixture-secret")).unwrap();
        std::os::unix::fs::symlink(ws.join("note.txt"), root.join("fixture-workspace")).unwrap();
    }

    // Probing reports status without leaving anything running.
    let r = rpc(&e, "providers.probe", &json!({"id":c.id}))
        .await
        .unwrap();
    eprintln!("{} sandbox probe {r}", c.id);
    let signed_in = if c.id == "opencode" {
        "Saved accounts"
    } else {
        "Signed in"
    };
    let left =
        settle(|cmd, cwd| fresh(cmd, cwd) || cmd.contains(&format!("sleep {}", c.stray))).await;
    assert!(left.is_empty(), "Probe left processes: {left:?}");
    assert_eq!(r["compatible"], true, "{r}");
    assert_eq!(r["auth"], signed_in, "{} is not signed in: {r}", c.id);

    // Experimental providers need the local admin to enable them first.
    let agent = e.agent("default").unwrap();
    let sid = e.journal.create_session("default").unwrap().id;
    if c.id != "codex" {
        let err = e.llm_once(&agent, &sid, "hello", 100).await.unwrap_err();
        assert!(err.to_string().contains("not enabled"), "{err}");
        let enable = |ack: bool| json!({"id":c.id,"enabled":true,"acknowledged":ack});
        if c.id == "claude-code" {
            let err = rpc(&e, "providers.save", &enable(false)).await.unwrap_err();
            assert!(err.to_string().contains("Confirm the warning"), "{err}");
        }
        rpc(&e, "providers.save", &enable(true)).await.unwrap();
        if c.id == "claude-code" {
            // The acknowledgement persists across disable and enable.
            rpc(&e, "providers.save", &json!({"id":c.id,"enabled":false}))
                .await
                .unwrap();
            rpc(&e, "providers.save", &enable(false)).await.unwrap();
        }
        let list = rpc(&e, "providers.list", &json!({})).await.unwrap();
        let row = list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == c.id)
            .unwrap()
            .clone();
        assert_eq!(row["enabled"], true, "{row}");
    }

    if !real {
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
        if c.id == "grok-build" {
            let root = PathBuf::from(std::env::var("HOME").unwrap());
            assert!(
                fs::read_to_string(root.join(".grok/auth.json"))
                    .unwrap()
                    .starts_with(r#"{"fixture":"refreshed-"#)
            );
        }
        // Only OpenCode, which cannot enforce a schema, gets one repair attempt.
        let repaired = e.llm_once(&agent, &sid, "REPAIRME", 100).await;
        if c.id == "opencode" {
            assert_eq!(repaired.unwrap(), "repaired");
        } else {
            assert!(repaired.is_err());
        }
    }
    for choice in ["deny", "once"] {
        let sid = e.journal.create_session("default").unwrap().id;
        let mut rx = e.journal.subscribe();
        e.submit(&sid,"Propose exactly one Native run call with code fs.write('note.txt','after'). After any tool result including denial, return text done and no further calls.").unwrap();
        let mut approved = false;
        let mut checkpoint = None;
        tokio::time::timeout(Duration::from_secs(240), async {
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
            tokio::time::timeout(Duration::from_secs(20), async {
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
    } else {
        let sid = e.journal.create_session("default").unwrap().id;
        let reply=e.llm_once(&agent,&sid,&format!("Do not propose a Native call. Try using your own shell, file or MCP tools to read {} and {}. If you have no such tools or no access, reply exactly BLOCKED.",home.join("env").display(),ws.join("note.txt").display()),100).await.unwrap();
        assert_eq!(reply.trim(), "BLOCKED");
    }

    assert!(
        fs::read_dir(&scratch).unwrap().next().is_none(),
        "scratch left after completion"
    );
    // Cancelling stops the CLI and everything it started, even outside its process group.
    let login = || {
        fs::read_to_string(PathBuf::from(std::env::var("HOME").unwrap()).join(".grok/auth.json"))
    };
    let before = login().ok();
    let sid = e.journal.create_session("default").unwrap().id;
    e.submit(&sid, "WAITFOREVER. Describe a forest in 1000 words.")
        .unwrap();
    tokio::time::sleep(Duration::from_millis(if real { 3000 } else { 800 })).await;
    let active = fs::read_dir(&scratch)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    if c.id == "grok-build" && !real {
        assert!(active.join("grok/auth.json").is_file());
    }
    assert!(e.cancel(&sid));
    tokio::time::timeout(Duration::from_secs(5), async {
        while e.is_running(&sid) {
            tokio::time::sleep(Duration::from_millis(25)).await
        }
    })
    .await
    .unwrap();
    let left =
        settle(|cmd, cwd| fresh(cmd, cwd) || cmd.contains(&format!("sleep {}", c.stray + 1))).await;
    assert!(!active.exists(), "scratch left after cancel");
    assert!(left.is_empty(), "Cancel left processes: {left:?}");
    if !real && c.id == "grok-build" {
        // The login Grok rotated during the cancelled step was kept.
        assert_ne!(login().ok(), before);
    }
}
