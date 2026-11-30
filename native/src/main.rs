use anyhow::{Result, bail};
use bridge_native::{config::Config, engine::Engine, server};
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "bridge-native — local-first agent runtime for Bridge

USAGE:
  bridge-native [--home DIR] serve                 Run the service (WebSocket on runtime.toml `listen`)
  bridge-native [--home DIR] chat [--agent ID] [--new] MESSAGE
                                                   Send a message and stream the reply in this terminal
  bridge-native [--home DIR] token                 Print the pairing token for Bridge
  bridge-native [--home DIR] service install      Run in the background at login (systemd / launchd)
  bridge-native service uninstall                  Stop and remove the background service
  bridge-native [--home DIR] login chatgpt         Sign in with your ChatGPT subscription (device code)
  bridge-native [--home DIR] usage                 Show total tokens and cost
  bridge-native [--home DIR] secret set NAME [--host HOST]… [--shell]
                                                   Store a secret agents can use but never see
  bridge-native [--home DIR] secret list|rm NAME   List or remove stored secrets
  bridge-native [--home DIR] policy test           Check policy.toml and its examples
  bridge-native version";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The sandbox helper restricts itself and execs the command; it must not start threads first.
    if args.first().map(String::as_str) == Some("__sandbox") {
        match bridge_native::sandbox::enter(&args[1..]) {
            Ok(never) => match never {},
            Err(e) => {
                eprintln!("sandbox: {e:#}");
                std::process::exit(126);
            }
        }
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(args))
}

async fn run(mut args: Vec<String>) -> Result<()> {
    let mut home: Option<PathBuf> = None;
    if let Some(i) = args.iter().position(|a| a == "--home") {
        home = args.get(i + 1).map(PathBuf::from);
        args.drain(i..(i + 2).min(args.len()));
    }
    let Some(cmd) = args.first().cloned() else {
        println!("{USAGE}");
        return Ok(());
    };
    if cmd == "version" || cmd == "--version" {
        println!("bridge-native {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let config = Config::load(&Config::home_dir(home.as_deref()))?;
    bridge_native::service::load_env(&config.home)?;
    match cmd.as_str() {
        "serve" => {
            let engine = Engine::open(config)?;
            let resumed = engine.resume_interrupted()?;
            if resumed > 0 {
                eprintln!("resumed {resumed} interrupted turn(s)");
            }
            server::serve(engine).await
        }
        "token" => {
            println!("{}", server::load_or_create_token(&config.home)?);
            Ok(())
        }
        "usage" => {
            let engine = Engine::open(config)?;
            println!("{}", serde_json::to_string_pretty(&engine.usage(None)?)?);
            Ok(())
        }
        "chat" => chat(config, &args[1..]).await,
        "secret" => bridge_native::secrets::cli(&config.home, &args[1..]),
        "policy" => match args.get(1).map(String::as_str) {
            Some("test") => {
                let p = bridge_native::policy::Policy::load(&config.home)?;
                let s = bridge_native::sandbox::support();
                println!(
                    "policy.toml is valid: {} rule(s), every example holds.\nShell sandbox: {}{}",
                    p.rules.len(),
                    s.kind,
                    if s.network {
                        " (can block network)"
                    } else {
                        ""
                    }
                );
                Ok(())
            }
            _ => bail!("usage: bridge-native policy test"),
        },
        "service" => match args.get(1).map(String::as_str) {
            Some("install") => bridge_native::service::install(&config.home),
            Some("uninstall") => bridge_native::service::uninstall(),
            _ => bail!("usage: bridge-native service install|uninstall"),
        },
        "login" => match args.get(1).map(String::as_str) {
            Some("chatgpt") => bridge_native::auth::login_chatgpt(&config.home).await,
            _ => bail!("usage: bridge-native login chatgpt"),
        },
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

/// One message in a terminal session. Reuses the agent's last CLI session unless `--new`.
async fn chat(config: Config, args: &[String]) -> Result<()> {
    let mut agent = config
        .agents
        .first()
        .map(|a| a.id.clone())
        .unwrap_or_else(|| "default".into());
    let mut fresh = false;
    let mut words = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--agent" => agent = it.next().cloned().unwrap_or(agent),
            "--new" => fresh = true,
            _ => words.push(a.clone()),
        }
    }
    let text = words.join(" ");
    if text.trim().is_empty() {
        bail!("give a message, for example: bridge-native chat \"what's in my workspace?\"");
    }
    let engine = Engine::open(config)?;
    engine.resume_interrupted()?;
    let key = format!("cli-session:{agent}");
    let existing = engine
        .journal
        .kv_get("cli", &key)?
        .as_str()
        .map(String::from);
    let session = match existing
        .filter(|_| !fresh)
        .and_then(|id| engine.journal.session(&id).ok())
    {
        Some(s) => s.id,
        None => {
            let s = engine.journal.create_session(&agent)?;
            engine
                .journal
                .kv_set("cli", &key, &serde_json::json!(s.id))?;
            s.id
        }
    };
    let mut rx = engine.journal.subscribe();
    engine.submit(&session, &text)?;
    let mut out = std::io::stdout();
    loop {
        let e = rx.recv().await?;
        if e.session != session {
            continue;
        }
        match e.kind.as_str() {
            "assistant.delta" => {
                print!("{}", e.data["text"].as_str().unwrap_or(""));
                out.flush()?;
            }
            "cell.start" => {
                let code = e.data["code"].as_str().unwrap_or("");
                eprintln!(
                    "\n\x1b[2m┌ run\n{}\x1b[0m",
                    code.lines()
                        .map(|l| format!("│ {l}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
            "cell.result" => eprintln!(
                "\x1b[2m└ {}\x1b[0m",
                e.data["receipt"].as_str().unwrap_or("")
            ),
            "assistant.message" => {
                if !e.data["text"].as_str().unwrap_or("").is_empty() {
                    println!();
                }
            }
            "approval.request" => {
                let d = &e.data;
                let choices: Vec<String> = d["choices"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| c.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                eprintln!(
                    "\n\x1b[1m{}\x1b[0m\n  {}{}",
                    d["title"].as_str().unwrap_or("Permission needed"),
                    d["target"].as_str().unwrap_or(""),
                    d["reason"]
                        .as_str()
                        .filter(|r| !r.is_empty())
                        .map(|r| format!("\n  {r}"))
                        .unwrap_or_default()
                );
                eprint!("  [{}] (Enter = {}): ", choices.join("/"), choices[0]);
                let _ = std::io::stderr().flush();
                let (engine, id) = (engine.clone(), d["id"].as_str().unwrap_or("").to_string());
                std::thread::spawn(move || {
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    let pick = line.trim();
                    let choice = choices
                        .iter()
                        .find(|c| !pick.is_empty() && c.starts_with(pick))
                        .unwrap_or(&choices[0]);
                    let _ = engine.approvals.answer(&id, choice);
                });
            }
            "turn.done" | "turn.cancelled" => break,
            "turn.error" => bail!("{}", e.data["message"].as_str().unwrap_or("turn failed")),
            _ => {}
        }
    }
    let u = engine.usage(Some(&session))?;
    eprintln!(
        "\x1b[2m{} calls · {} in ({} cached) · {} out · ${:.4}\x1b[0m",
        u["calls"],
        u["input"],
        u["cached"],
        u["output"],
        u["cost"].as_f64().unwrap_or(0.0)
    );
    Ok(())
}
