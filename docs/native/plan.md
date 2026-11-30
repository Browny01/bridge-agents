# Bridge Native: implementation plan

**Goal:** release **Bridge Native 1.0 in 14 days**, with every main feature working well enough to replace Hermes, OpenClaw and other runtimes for daily use. After release, work continues in short cycles: deeper versions of each feature, benchmark runs and fixes.

The rule that makes 14 days possible: **each feature ships its simplest correct version first, on the final architecture.** Nothing is a throwaway prototype, and nothing is gold-plated before release. Where a feature has an "advanced" form in [architecture.md](architecture.md), version 1 ships the core of it and the rest is listed under [after release](#after-release).

The code lives in this repository under `native/`, as a single Rust crate (`bridge-native`) with modules matching the architecture. It is split into crates only when a module needs reuse elsewhere.

## Progress

| Day | Status            | Evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| --- | ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Done (2026-11-30) | `native/`: journal, OpenAI-compatible + Anthropic + mock adapters, turn engine with steering and cancel, QuickJS cells (`fs`, `sh`, `py`, `web`, `expand`, `store`), gate v1, context compiler with receipts and cost-based folding, WebSocket server with token auth and replay, CLI. 16 tests pass, including `kill -9` mid-cell resume with no re-run. Live run on a free OpenRouter model: **~735 fixed tokens per call** (Hermes measures ~12,000), a two-file task done in 2 calls                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| 2   | Done (2026-11-30) | Bridge connects through the new `native` provider (desktop via the Rust host's `open_runtime`, which reads the local token itself; browser and the personal phone site via the same allowlisted path). OpenAI Responses adapter with ChatGPT-subscription sign-in (`bridge-native login chatgpt`, device code) and reasoning replay; Gemini through its OpenAI-compatible endpoint. `bridge-native service install` (systemd/launchd), `<home>/env` for keys, owner-only runtime home. Verified live: Bridge UI → runtime → `gpt-6-luna` on phone width                                                                                                                                                                                                                                                                                                                                                                                  |
| 3   | Done (2026-11-30) | Context compiler v1 and cost accounting shipped on day 1. Hard budgets: daily and per-turn dollar caps checked against each call's worst case, plus a per-turn prompt-token cap that stops runaway loops on subscription models (tests prove no call is made past a cap). Budget chip in Bridge: spend today and in the conversation, the daily cap, and a forecast of the next step                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| 4   | Done (2026-11-30) | `policy.toml` with effect classes (read, write, exec, fetch, send, secret), first-match rules with `match`/`not_match` examples checked on load (fail closed). Approval cards in Bridge (once, conversation, always, deny; "always" writes a rule). Outbox: sends wait out a 60 s undo window with Send now / Undo. Shadow-git checkpoints before each changing cell, with Undo in Bridge. Secret placeholders substituted only for declared hosts and scrubbed from output. Session taint: after web content, sends and secrets need approval and `sh` loses the network. Landlock (Linux) and Seatbelt (macOS) for `sh`/`py`, with a clean environment. Tests: an injected page can't send without approval; writes outside scope fail; sends undo or leave on timeout; secrets never reach the journal. Verified live on phone width with `gpt-6-luna`. Not yet: seccomp, UDP/DNS blocking under taint, value-level taint (after 1.0) |

## Definition of "replaces my other runtimes"

1.0 ships when all of these work from Bridge Desktop and Bridge Mobile against a Bridge Native service running in the background on your computer:

- [ ] Chat with multiple agents: streaming, history, steering, cancel, reconnect with exact replay.
- [ ] Local and cloud models: Anthropic, OpenAI, Gemini, OpenRouter and any OpenAI-compatible server (Ollama, LM Studio, llama.cpp), each with token and cost accounting.
- [ ] Code-cell actions:
  - files, shell, web search and fetch, Python
  - asking you questions
  - MCP servers as lazy namespaces
  - skills in the common `SKILL.md` format
- [ ] Context compiler with receipts, handles, `expand`, cost-optimal folding and a working-set cap. Fixed overhead ≤ 2,000 tokens.
- [x] Permissions:
  - capabilities and policy files
  - the effect classes, with approvals in Bridge
  - an outbox with an undo window
  - git and snapshot checkpoints with undo
  - secret references
  - a Linux/macOS OS sandbox for shell
  - session-level taint
- [ ] Budgets: hard caps per task, agent and day, with the governor refusing over-budget calls.
- [ ] Memory: agent home in git, `user.md` and persona, beliefs with provenance, search, prefetch into turn notes, and a Memory screen with history and revert.
- [ ] Persistence: schedules and watchers that cost zero tokens while idle; routines; routine replay of recorded cells (muscle memory v1); background approvals.
- [ ] Computer use:
  - a browser over CDP with accessibility snapshots and diffs
  - a Linux virtual desktop streamed to Bridge's existing viewer, with Take Over and Hand Back
  - macOS screenshots and input on the main display
- [ ] Adaptive compute v1: model tiers per agent, escalation on failure signals, a reasoning-effort dial.
- [ ] Multi-agent: `agent.spawn`, `agent.all`, `agent.ask` across all Bridge platforms; an A2A server.
- [ ] Generative UI v1: `ui.show` with metric, table, chart, form and diagram, bound to data handles.
- [ ] Learner v1: a nightly batch that consolidates memory and proposes skills as git commits, which you approve or revert in Bridge.
- [ ] Import from Hermes and OpenClaw: memory, skills, scheduled jobs and agent personas.
- [ ] Installs as a background service on Linux (systemd user unit) and macOS (launchd), started and paired from Bridge Desktop.

## Day by day

| Day | Build                                                                                                                                                                                                                                                                                                                      | Done when                                                                                                                              |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | `native/` crate. Journal (SQLite WAL, blobs, handles, commit-before-show). Model adapters (OpenAI-compatible, Anthropic) with streaming and usage. Turn engine. QuickJS cells with `fs`, `sh`, `web`, `ask`, `help`. JSON-RPC WebSocket server with `subscribe(fromSeq)`. CLI: `bridge-native serve`, `bridge-native chat` | A terminal chat runs a cell that reads files and runs a shell command; `kill -9` mid-turn resumes                                      |
| 2   | Bridge `native` provider and platform card. Local pairing token. Sessions, agents, steering and cancel. Gemini and OpenAI Responses adapters. Service install (systemd/launchd) from Bridge                                                                                                                                | Chat with a native agent in Bridge Desktop and on the browser site; reconnect replays exactly                                          |
| 3   | Context compiler v1: four layers, receipts, `expand`, folding rule, working-set cap. Cost accounting. Hard budgets with pre-call worst-case check. Budget chip in Bridge                                                                                                                                                   | Fixed overhead ≤ 2,000 tokens measured; a budget cap stops a runaway loop                                                              |
| 4   | Effect gate: capabilities, policy files with tests, effect classes, approvals, outbox with undo window, git/snapshot checkpoints and undo, secret references, session-level taint. Landlock (Linux) and Seatbelt (macOS) for `sh`                                                                                          | Writes outside scope are refused; sending is staged and undoable; an injected web page can't trigger an external send without approval |
| 5   | Memory: agent home git repos, `persona.md`, `user.md`, beliefs with provenance, FTS5 search, prefetch into turn notes, situation line, management API. Bridge Memory screen (history, revert)                                                                                                                              | A preference stated on Monday is applied on Tuesday with no prompt growth beyond turn notes                                            |
| 6   | Skills (`SKILL.md`, loaded on demand), MCP client (stdio and HTTP) as lazy namespaces, `py()` effect via `uv`. Import from Hermes/OpenClaw (memory, skills, personas)                                                                                                                                                      | Your existing Hermes skills and an MCP server work unchanged                                                                           |
| 7   | Scheduler and watchers (cron, file, webhook, IMAP, web-page diff, conditions), capsule turns, routines, cell recording and replay (muscle memory v1), background approvals with expiry, Hermes/OpenClaw cron import                                                                                                        | Idle agents use 0 tokens for 24 h; a recorded routine replays with ≥ 90% fewer tokens                                                  |
| 8   | Browser: managed Chromium per agent over CDP, accessibility snapshots with indices, observation diffs, sign-in handoff                                                                                                                                                                                                     | A web task finishes using snapshot diffs, not screenshots                                                                              |
| 9   | Desktop: Linux Xvfb + accessibility + RFB server wired to Bridge's viewer and lease rules (Take Over, Hand Back). macOS screenshots and input. Provider-native computer tools per model                                                                                                                                    | You watch and take over a native agent's screen from your phone                                                                        |
| 10  | Compute governor v1 (tiers, escalation signals, effort dial, routing explanations). Multi-agent: `agent.spawn`, `agent.all`, `agent.ask` across Bridge platforms, blackboard handles. A2A server                                                                                                                           | A cheap model handles routine steps and escalates on failure; a parent fans out to two children within one budget                      |
| 11  | Generative UI v1: `ui.show` (metric, table, chart, form, Mermaid diagram, layout), handle-bound data paging, form events. Bridge renderer                                                                                                                                                                                  | A 10,000-row chart costs ≤ 100 model tokens and renders on phone width                                                                 |
| 12  | Learner v1: nightly batch consolidation, skill proposals from repeated successful cells (with a replay test), Evolution list in Bridge (approve, revert)                                                                                                                                                                   | A repeated task produces a proposed skill whose test passes                                                                            |
| 13  | Arena quick run: 20 everyday tasks against Hermes and OpenClaw with the same model; Terminal-Bench smoke subset. Fix what it finds. Performance pass                                                                                                                                                                       | Numbers recorded in [benchmarks.md](benchmarks.md); no P0 bugs                                                                         |
| 14  | Hardening: crash-resume fuzzing, reconnect tests, security review of the gate. Release workflow builds `bridge-native` for Linux and macOS. Bridge release with the Native platform. Docs                                                                                                                                  | 1.0 released and installed as your default runtime                                                                                     |

Days 1–4 are strictly ordered, because everything depends on the journal, the turn engine and the gate. From day 5 on, features are independent and can run as parallel tracks.

## After release

These deepen version-1 features. Each one is measured with [Bridge Arena](benchmarks.md) before and after.

| Area          | After 1.0                                                                                                  |
| ------------- | ---------------------------------------------------------------------------------------------------------- |
| Muscle memory | Full trajectory compilation for browser and desktop UI with assertions and self-healing; teach by takeover |
| Safety        | Value-level taint tracking in cells; Windows sandbox; AgentDojo run                                        |
| Learner       | Personal replay suite, canary rollout, auto-rollback, harness change proposals as branches                 |
| Governor      | Per-user contextual bandit and consult-at-checkpoints                                                      |
| Computer use  | Desktop accessibility on macOS and Windows; background displays on macOS; full OSWorld-Verified run        |
| UI            | More components, live bindings to watchers, MCP Apps host                                                  |
| Interop       | ACP client for Claude Code, Codex and Gemini CLI as contractors; MCP and ACP server endpoints              |
| Mobile        | Push notifications with actionable approvals (needs an APNs relay)                                         |
| Benchmarks    | Full suites in [benchmarks.md](benchmarks.md), published with raw logs                                     |

## Risks to the 14-day date

1. **Computer use on macOS** is the least predictable part. Version 1 uses the main display; background displays come after release.
2. **QuickJS integration** must be stable on day 1. The fallback is a direct-tools mode, already in the design for small models.
3. **Days 8–9** carry the most code. If they slip, browser use ships on day 9 and the Linux desktop moves to the first post-release cycle. Everything else still ships on day 14.
