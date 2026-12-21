use anyhow::{Context, Result, bail};
use bridge_native::{config::Config, engine::Engine, server};
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "bridge — Bridge Native, the local-first agent runtime for Bridge

USAGE:
  bridge [--home DIR] serve                 Run the service (WebSocket on runtime.toml `listen`)
  bridge [--home DIR] chat [--agent ID] [--new] [--plan] [--attach FILE]... MESSAGE
                                            --plan: plan only, change nothing until /approve
                                                   Send a message and stream the reply in this terminal
  bridge [--home DIR] token                 Print the pairing token for Bridge
  bridge [--home DIR] service install      Run in the background at login (systemd / launchd)
  bridge service uninstall                  Stop and remove the background service
  bridge [--home DIR] login chatgpt         Sign in with your ChatGPT subscription (device code)
  bridge [--home DIR] usage                 Show total tokens and cost
  bridge [--home DIR] history [--agent ID] [--limit N] QUERY
                                            Search what was said in past conversations
  bridge [--home DIR] secret set NAME [--host HOST]… [--shell]
                                                   Store a secret agents can use but never see
  bridge [--home DIR] secret list|rm NAME   List or remove stored secrets
  bridge [--home DIR] policy test           Check policy.toml and its examples
  bridge [--home DIR] import hermes|openclaw [DIR]
                                                   Bring in personas, memory, skills and MCP servers
  bridge [--home DIR] routines [list]       Scheduled routines and when they run next
  bridge [--home DIR] routines run ID       Run a routine now and print the result
  bridge [--home DIR] routines when TEXT    Check a schedule, such as 'every weekday at 9am'
  bridge [--home DIR] browser status|forget AGENT
  bridge [--home DIR] desktop status|forget AGENT
  bridge [--home DIR] link status|on|off|token PLATFORM|revoke PLATFORM
                                                   Agent Link for grok-bot, openai-dots, muse-app (the app does this itself)
  bridge [--home DIR] a2a                   A2A addresses of your agents and their token
                                                   The managed browser; forget signs an agent out everywhere
  bridge [--home DIR] project [status|trust|deny|forget] [--agent ID]
                                                   The workspace's AGENTS.md / CLAUDE.md / .cursorrules
                                                   and whether you approved this version
  bridge [--home DIR] skills list           Installed skills
  bridge [--home DIR] mcp list|tools NAME|login NAME
                                                   MCP servers: list, show tools, sign in (OAuth)
  bridge version";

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
        println!("bridge {} (Bridge Native)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let home = Config::home_dir(home.as_deref());
    let sidecar = cmd == "__sidecar";
    // Lock before even initializing runtime.toml. A losing launcher must never run recovery.
    let _service_lock = if sidecar || cmd == "serve" {
        std::fs::create_dir_all(&home)?;
        let mut options = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let lock = options
            .create(true)
            .append(true)
            .open(home.join("service.lock"))?;
        if let Err(err) = lock.try_lock() {
            if sidecar && matches!(err, std::fs::TryLockError::WouldBlock) {
                println!("BUSY");
            }
            bail!("cannot lock Bridge Native home: {err}");
        }
        let _ = std::fs::remove_file(home.join("service.addr"));
        // Keep the lock inode stable. A new desktop can detect a dead parent even
        // before the watchdog thread has had a chance to process EOF.
        lock.set_len(0)?;
        #[cfg(unix)]
        if sidecar {
            writeln!(&lock, "{}", unsafe { libc::getppid() })?;
        }
        Some(lock)
    } else {
        None
    };
    let mut config = Config::load(&home)?;
    bridge_native::service::load_env(&config.home)?;
    match cmd.as_str() {
        "serve" | "__sidecar" => {
            let listener = if sidecar {
                let port: u16 = args.get(1).context("missing port")?.parse()?;
                match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                    // Another process may have taken the configured port since discovery.
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                        tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?
                    }
                    other => other?,
                }
            } else {
                server::bind(&config.listen).await?
            };
            let addr = listener.local_addr()?;
            bridge_native::gate::set_runtime_port(addr.port());
            config.listen = addr.to_string();
            let discovery = home.join("service.addr");
            bridge_native::files::write_private(&discovery, config.listen.as_bytes())?;
            let (tx, rx) = tokio::sync::oneshot::channel();
            if sidecar {
                let advertised = discovery.clone();
                std::thread::spawn(move || {
                    // No data travels over stdin. EOF also covers parent SIGKILL.
                    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
                    // Withdraw discovery before cleanup, even if the async runtime is busy.
                    let _ = std::fs::remove_file(advertised);
                    let _ = tx.send(());
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    // Bound shutdown even when engine initialization or a browser hangs.
                    terminate_group();
                    std::process::exit(0);
                });
            }
            let engine = Engine::open(config)?;
            engine.spawn_scheduler();
            engine.browsers.spawn_reaper();
            engine.desktops.spawn_reaper();
            let resumed = engine.resume_interrupted()?;
            if resumed > 0 {
                eprintln!("resumed {resumed} interrupted turn(s)");
            }
            // Drop the serving future (and listener) before any potentially slow cleanup.
            let result = tokio::select! {
                biased;
                _ = rx, if sidecar => Ok(()),
                result = server::serve_bound(engine.clone(), listener, sidecar) => result,
            };
            let _ = std::fs::remove_file(discovery);
            if sidecar {
                for row in engine.desktops.list() {
                    if let Some(id) = row["agent"].as_str() {
                        let _ = engine.desktops.stop(id, true);
                    }
                }
                for row in engine.browsers.status().await {
                    if let Some(id) = row["agent"].as_str() {
                        engine.browsers.close(id).await;
                    }
                }
                terminate_group();
            }
            result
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
        "history" => {
            let (mut agent, mut limit, mut words) = (None, 10usize, Vec::new());
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--agent" => agent = it.next().cloned(),
                    "--limit" => limit = it.next().and_then(|n| n.parse().ok()).unwrap_or(limit),
                    w => words.push(w.to_string()),
                }
            }
            let query = words.join(" ");
            if query.trim().is_empty() {
                bail!("give words to search for, for example: bridge history \"staging server\"");
            }
            let journal = bridge_native::journal::Journal::open(&config.home)?;
            let hits =
                journal.search_history(agent.as_deref(), &query, None, limit.clamp(1, 100))?;
            if hits.is_empty() {
                println!("Nothing found for \"{query}\"");
            }
            for h in hits {
                println!(
                    "{}  {} · {}  [{} #{}]\n  {}: {}",
                    &bridge_native::context::civil_date(h.when)[..10],
                    h.agent,
                    if h.title.is_empty() {
                        "(untitled)"
                    } else {
                        &h.title
                    },
                    h.session,
                    h.seq,
                    h.role,
                    h.snippet.replace('\n', " ")
                );
            }
            Ok(())
        }
        "secret" => bridge_native::secrets::cli(&config.home, &args[1..]),
        "link" => {
            bridge_native::agent_link::cli(&config.home, config.agent_link.clone(), &args[1..])
        }
        "import" => {
            let engine = Engine::open(config)?;
            let dir = args.get(2).map(PathBuf::from);
            let report = match args.get(1).map(String::as_str) {
                Some("hermes") => bridge_native::import::hermes(&engine, dir)?,
                Some("openclaw") => bridge_native::import::openclaw(&engine, dir)?,
                _ => bail!("usage: bridge import hermes|openclaw [DIR]"),
            };
            print!("{report}");
            println!("Undo the memory and skills part from Bridge: Settings → Memory → History.");
            Ok(())
        }
        "routines" => {
            let engine = Engine::open(config)?;
            match args.get(1).map(String::as_str) {
                Some("list") | None => {
                    for r in engine.routine_rows(None)? {
                        println!(
                            "{}\t{}{}\tnext: {}",
                            r["id"].as_str().unwrap_or(""),
                            r["description"].as_str().unwrap_or(""),
                            if r["enabled"] == false {
                                " (paused)"
                            } else {
                                ""
                            },
                            r["nextLocal"].as_str().unwrap_or("-")
                        );
                    }
                    Ok(())
                }
                Some("run") => {
                    let id = args.get(2).cloned().unwrap_or_default();
                    let run = engine
                        .fire(&id, serde_json::json!({ "kind": "manual" }))
                        .await?;
                    let r = engine.journal.runs(&id, 1)?.into_iter().next();
                    match r.filter(|r| r.run == run) {
                        Some(r) => println!(
                            "{} ({}, {} tokens): {}",
                            r.status, r.mode, r.tokens, r.summary
                        ),
                        None => println!("nothing to do"),
                    }
                    Ok(())
                }
                Some("when") => {
                    let text = args[2..].join(" ");
                    let p = engine.preview(&text, None)?;
                    println!("{}", p["description"].as_str().unwrap_or(""));
                    for n in p["next"].as_array().into_iter().flatten() {
                        println!("  {}", n.as_str().unwrap_or(""));
                    }
                    Ok(())
                }
                _ => bail!("usage: bridge routines list | run ID | when TEXT"),
            }
        }
        "browser" => {
            let engine = Engine::open(config)?;
            match args.get(1).map(String::as_str) {
                Some("status") | None => {
                    let found = bridge_native::browser::find_chromium(
                        engine.config.browser.path.as_deref(),
                    );
                    println!(
                        "Browser: {}",
                        found.map(|p| p.display().to_string()).unwrap_or_else(|| {
                            "none found (install Chromium or Chrome, or set [browser] path)".into()
                        })
                    );
                    for a in engine.journal.agents()? {
                        let p = engine.browsers.profile_dir(&a.id);
                        println!(
                            "{}\t{}",
                            a.id,
                            if p.exists() {
                                "has a profile (sign-ins kept)"
                            } else {
                                "no profile yet"
                            }
                        );
                    }
                    Ok(())
                }
                Some("forget") => {
                    let agent = args.get(2).cloned().unwrap_or_default();
                    engine.journal.agent(&agent)?;
                    let dir = engine.browsers.profile_dir(&agent);
                    if dir.exists() {
                        std::fs::remove_dir_all(&dir)?;
                    }
                    println!(
                        "Signed {agent} out of every site (its browser profile is gone). Restart the service if its browser was open: systemctl --user restart bridge-native"
                    );
                    Ok(())
                }
                _ => bail!("usage: bridge browser status | forget AGENT"),
            }
        }
        "a2a" => {
            let engine = Engine::open(config)?;
            let token = bridge_native::server::a2a_token(&engine.config.home)?;
            println!(
                "Other agents and apps can give your agents tasks over A2A (JSON-RPC, protocol 0.3):"
            );
            for a in engine.journal.agents()? {
                println!("  {}\thttp://{}/a2a/{}", a.name, engine.config.listen, a.id);
            }
            println!(
                "Send this as a bearer token (it can only give tasks; keep it private):\n{token}"
            );
            println!("To reach them from elsewhere, put the address behind Tailscale or a tunnel.");
            Ok(())
        }
        "desktop" => {
            let engine = Engine::open(config)?;
            match args.get(1).map(String::as_str) {
                Some("status") | None => {
                    let s = bridge_native::desktop::support();
                    println!(
                        "Desktop: {} ({})",
                        if s["installed"] == true {
                            "ready"
                        } else {
                            "not installed"
                        },
                        s["backend"].as_str().unwrap_or("unsupported")
                    );
                    if let Some(b) = s["blocker"].as_str() {
                        println!("{b}");
                    }
                    let missing: Vec<&str> = s["missing"]
                        .as_array()
                        .map(|m| m.iter().filter_map(|x| x.as_str()).collect())
                        .unwrap_or_default();
                    if !missing.is_empty() {
                        println!("Missing: {}", missing.join(", "));
                    }
                    for a in engine.journal.agents()? {
                        let p = engine.desktops.dir(&a.id);
                        println!(
                            "{}\t{}",
                            a.id,
                            if p.join("home").exists() {
                                "has a desktop home (app settings and sign-ins kept)"
                            } else {
                                "no desktop yet"
                            }
                        );
                    }
                    Ok(())
                }
                Some("forget") => {
                    let agent = args.get(2).cloned().unwrap_or_default();
                    engine.journal.agent(&agent)?;
                    let dir = engine.desktops.dir(&agent);
                    if dir.exists() {
                        std::fs::remove_dir_all(&dir)?;
                    }
                    println!(
                        "Cleared {agent}'s desktop (its apps' settings and sign-ins are gone). Restart the service if its desktop was running: systemctl --user restart bridge-native"
                    );
                    Ok(())
                }
                _ => bail!("usage: bridge desktop status | forget AGENT"),
            }
        }
        "skills" => {
            let engine = Engine::open(config)?;
            for s in engine.skills.list() {
                let d: String = s.description.chars().take(90).collect();
                println!("{}{}\t{d}", s.name, if s.enabled { "" } else { " (off)" });
            }
            Ok(())
        }
        "mcp" => {
            let home = config.home.clone();
            let name = args.get(2).cloned().unwrap_or_default();
            let cfg = bridge_native::mcp::load(&home)?;
            match args.get(1).map(String::as_str) {
                Some("list") => {
                    for (n, s) in &cfg.servers {
                        let auth = if s.auth.as_deref() == Some("oauth") {
                            if bridge_native::mcp_auth::signed_in(&home, n) {
                                " · signed in"
                            } else {
                                " · needs `mcp login`"
                            }
                        } else {
                            ""
                        };
                        println!(
                            "{n}\t{}{}{auth}",
                            s.url.clone().or(s.command.clone()).unwrap_or_default(),
                            if s.enabled { "" } else { " (off)" }
                        );
                    }
                    Ok(())
                }
                Some("tools") => {
                    let hub = bridge_native::mcp::Hub::default();
                    let tools =
                        tokio::task::spawn_blocking(move || hub.tools(&home, &name)).await??;
                    for t in tools {
                        println!("{} {}\n    {}", t.name, t.params, t.description);
                    }
                    Ok(())
                }
                Some("login") => {
                    let s = cfg.servers.get(&name).cloned().ok_or_else(|| {
                        anyhow::anyhow!("no MCP server named `{name}` in mcp.toml")
                    })?;
                    let url = s.url.clone().ok_or_else(|| {
                        anyhow::anyhow!("`{name}` is a local server; it doesn't sign in")
                    })?;
                    tokio::task::spawn_blocking(move || {
                        bridge_native::mcp_auth::login(&home, &name, &url, s.redirect_port)
                    })
                    .await?
                }
                _ => bail!("usage: bridge mcp list | tools NAME | login NAME"),
            }
        }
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
            _ => bail!("usage: bridge policy test"),
        },
        "service" => match args.get(1).map(String::as_str) {
            Some("install") => bridge_native::service::install(&config.home),
            Some("uninstall") => bridge_native::service::uninstall(),
            _ => bail!("usage: bridge service install|uninstall"),
        },
        "login" => match args.get(1).map(String::as_str) {
            Some("chatgpt") => bridge_native::auth::login_chatgpt(&config.home).await,
            _ => bail!("usage: bridge login chatgpt"),
        },
        "project" => {
            let mut agent = config.agents.first().map(|a| a.id.clone());
            let mut verb = "status".to_string();
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--agent" => agent = it.next().cloned(),
                    v => verb = v.to_string(),
                }
            }
            let agent = agent.context("no agent; pass --agent ID")?;
            let engine = Engine::open(config)?;
            let status = match verb.as_str() {
                "status" => engine.project_status(&agent)?,
                "trust" => engine.project_decide(&agent, "trusted")?,
                "deny" => engine.project_decide(&agent, "declined")?,
                "forget" => engine.project_decide(&agent, "forget")?,
                other => bail!("unknown `project {other}`; use status, trust, deny or forget"),
            };
            match status["file"].as_str() {
                None => println!(
                    "No project instruction file at the root of {}",
                    status["workspace"].as_str().unwrap_or("")
                ),
                Some(file) => println!(
                    "{file}
  {} characters, sha256 {}
  {}",
                    status["chars"],
                    &status["hash"].as_str().unwrap_or("")
                        [..12.min(status["hash"].as_str().unwrap_or("").len())],
                    status["status"].as_str().unwrap_or("")
                ),
            }
            Ok(())
        }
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
    let mut plan = false;
    let mut words = Vec::new();
    let mut attach = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--agent" => agent = it.next().cloned().unwrap_or(agent),
            "--new" => fresh = true,
            "--plan" => plan = true,
            "--attach" => attach.extend(it.next().cloned()),
            _ => words.push(a.clone()),
        }
    }
    let mut text = words.join(" ");
    if plan {
        text = format!("/plan {text}");
    }
    if text.trim().is_empty() && attach.is_empty() {
        bail!("give a message, for example: bridge chat \"what's in my workspace?\"");
    }
    let engine = Engine::open(config)?;
    let mut files = Vec::new();
    for path in &attach {
        let bytes = std::fs::read(path).with_context(|| format!("read {path}"))?;
        if bytes.len() > bridge_native::files::MAX_BYTES {
            bail!(
                "{path} is larger than {} MB",
                bridge_native::files::MAX_BYTES / 1024 / 1024
            );
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        files.push(serde_json::json!({ "handle": engine.journal.put_blob(&bytes, "upload")?, "name": name }));
    }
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
    engine.submit_interactive(&session, &text, &files)?;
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
            "cell.result" => {
                eprintln!(
                    "\x1b[2m└ {}\x1b[0m",
                    e.data["receipt"].as_str().unwrap_or("")
                );
                for f in e.data["files"].as_array().into_iter().flatten() {
                    eprintln!(
                        "📎 {}  {}",
                        f["name"].as_str().unwrap_or(""),
                        f["path"].as_str().unwrap_or("")
                    );
                }
            }
            "context.omitted" => eprintln!(
                "\x1b[2m⇣ {} earlier turns left out of the prompt ({})\x1b[0m",
                e.data["turns"],
                if e.data["summary"].is_string() {
                    "summarised"
                } else {
                    "listed by request"
                }
            ),
            "plan.updated" => {
                eprintln!("\x1b[2m{}\x1b[0m", bridge_native::plan::checklist(&e.data))
            }
            "plan.mode" if e.data["on"] == true => eprintln!(
                "\x1b[2m◇ plan mode: the agent only looks; send /approve to let it carry out the plan\x1b[0m"
            ),
            "plan.approved" => eprintln!("\x1b[2m◆ plan v{} approved\x1b[0m", e.data["v"]),
            "governor.route" => {
                eprintln!("\x1b[2m⇅ {}\x1b[0m", e.data["text"].as_str().unwrap_or(""))
            }
            "agent.result" => eprintln!(
                "\x1b[2m↳ {} answered ({} tokens) [{}]\x1b[0m",
                e.data["from"].as_str().unwrap_or("agent"),
                e.data["tokens"],
                e.data["handle"].as_str().unwrap_or("")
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

fn terminate_group() {
    // Only a desktop-launched group leader may signal its own group.
    #[cfg(unix)]
    unsafe {
        if libc::getpgrp() == libc::getpid() {
            libc::kill(0, libc::SIGTERM);
        }
    }
}
