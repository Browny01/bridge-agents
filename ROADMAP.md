# Roadmap

This is where Bridge Native, Bridge's own agent runtime, stands today: what works now, and what is still to come, listed in the order it is being built.

[docs/native/plan.md](docs/native/plan.md) has the full day-by-day plan with "done when" tests. The target is **Bridge Native 1.0 within 14 days of 2026-11-30**, complete enough to replace Hermes, OpenClaw and other runtimes for daily use.

**Legend:** ✅ works now, tested · 🚧 being built now · ⬜ not started

Last updated 2026-11-30, after day 5 of 14.

## Works now

### Runtime

- ✅ **Background service.** `bridge-native service install` sets up a systemd user unit (Linux) or launchd agent (macOS) that starts at login. API keys go in `~/.bridge-native/env`.
- ✅ **Crash-safe journal.** Every step is written to SQLite before it is shown. After a `kill -9`, unfinished turns resume, and a half-finished action is never run twice.
- ✅ **Code-cell actions.** The agent writes small JavaScript programs instead of making one tool call at a time. Available inside a cell:
  - files: read, write, edit, list, find, grep
  - shell commands and Python
  - web search and page fetch
  - `expand` to read a stored output
  - per-conversation `store`/`load`
- ✅ **Low token use.**
  - About 735 fixed tokens per model call; Hermes uses about 12,000.
  - Long outputs are stored and replaced by short receipts.
  - Old steps are folded only when that saves money.
  - A working-set cap applies.
- ✅ **Steering and cancel.** A message sent mid-task steers the running task. Stop cancels it.
- ✅ **Models:**
  - OpenAI (Chat Completions and Responses)
  - Anthropic, with prompt caching
  - Gemini, OpenRouter, and any OpenAI-compatible server (Ollama, LM Studio, llama.cpp)
  - ChatGPT subscription sign-in: `bridge-native login chatgpt`
- ✅ **Cost accounting.** Tokens and dollars are tracked per call, conversation and day (`bridge-native usage`).
- ✅ **Hard budgets.**
  - Daily and per-task dollar caps, checked against the worst case before each call.
  - A per-task token cap that stops runaway loops.
- ✅ **Permissions** in `~/.bridge-native/policy.toml`.
  - Every action has an effect class (read, write, exec, fetch, send, secret, memory) and a decision (allow, undo, ask, deny).
  - Rules carry examples that are checked whenever the file loads, so a typo can't silently widen a rule.
  - Credential stores (`~/.ssh`, cloud keys, other agents' tokens) and the runtime's own files are always off limits.
- ✅ **Outbox.** POST, PUT, DELETE and other sends wait 60 seconds so you can undo them before they leave your computer.
- ✅ **Undo for file changes.** The workspace is checkpointed in a shadow git repository before each change; your own git history isn't touched.
- ✅ **Prompt-injection defence.** Once a conversation has read web content, sends, secret use and memory writes need your approval, and shell commands lose network access.
- ✅ **Sandboxed shell and Python.**
  - Landlock on Linux and Seatbelt on macOS.
  - Commands can't read credential stores or write outside the workspace, temp and caches.
  - They never see your API keys.
- ✅ **Memory** in a git repository at `~/.bridge-native/memory/`.
  - `user.md` holds lasting preferences shared by every agent, such as "use metric units". Tell an agent once and every later conversation follows it.
  - Saved facts are recalled automatically when a message is about them: up to three short notes, with no extra model call, and never repeated within a conversation.
  - Each fact records where it came from. Saving a subject again replaces it, and the old version stays in git.
- ✅ **Secrets the agent can use but never see.** `bridge-native secret set github --host api.github.com` stores a value; cells use `secret("github")` and only ever see a placeholder.

### In Bridge

- ✅ **"Bridge Native" platform** in Settings → Connections, with one-tap "Connect local Bridge Native".
- ✅ **Works on desktop, the browser site and phone.**
  - Streaming replies, history, multiple agents, new conversations, steering and stop.
  - Reconnects replay exactly what was missed.
- ✅ **Agents can be created and customized** (name, persona, model, color, shape).
- ✅ **Approval cards:** allow once, allow for this conversation, always allow (saved as a rule), or deny.
- ✅ **Send cards** with a countdown, **Send now** and **Undo**.
- ✅ **Undo file changes** under every step that changed files.
- ✅ **Memory screen** (Settings → Memory):
  - edit "About you" and the agent's persona
  - add, edit and forget saved memories
  - browse every change with its diff, and undo any of them
- ✅ **Budget chip:** spend today, spend in this conversation, the daily cap, and a forecast of the next step.

## Coming next, in build order

| #   | Feature                                                                                                                                                                                                                                       | Plan day |
| --- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| 1   | 🚧 **Skills and MCP:**<br>• skills in the common `SKILL.md` format<br>• MCP servers as on-demand namespaces<br>• Python via `uv`<br>• import of Hermes and OpenClaw memory, skills and personas                                               | 6        |
| 2   | ⬜ **Schedules and watchers:**<br>• cron, file, webhook, email, web-page and condition watchers that use no tokens while idle<br>• routines<br>• replay of recorded steps<br>• background approvals<br>• cron import from Hermes and OpenClaw | 7        |
| 3   | ⬜ **Browser use:** a managed Chromium per agent, driven by accessibility snapshots and diffs; sign-in handed to you                                                                                                                          | 8        |
| 4   | ⬜ **Desktop use:**<br>• a Linux virtual desktop you can watch and take over from your phone (Take Over / Hand Back)<br>• macOS screenshots and input                                                                                         | 9        |
| 5   | ⬜ **Adaptive models:** cheap model first, escalation on failure, a reasoning-effort dial                                                                                                                                                     | 10       |
| 6   | ⬜ **Multi-agent:** `agent.spawn`, `agent.all`, `agent.ask` across every Bridge platform, sharing one budget; an A2A server                                                                                                                   | 10       |
| 7   | ⬜ **Generative UI:** `ui.show` with metrics, tables, charts, forms and diagrams, rendered in Bridge and bound to data handles                                                                                                                | 11       |
| 8   | ⬜ **Learner:** a nightly pass that tidies memory and proposes new skills as commits you approve or revert                                                                                                                                    | 12       |
| 9   | ⬜ **Arena:** 20 everyday tasks against Hermes and OpenClaw with the same model, results published in [benchmarks.md](docs/native/benchmarks.md)                                                                                              | 13       |
| 10  | ⬜ **1.0 release:**<br>• crash and reconnect hardening<br>• a security review of the permission gate<br>• Linux and macOS binaries<br>• a Bridge release with the Native platform                                                             | 14       |

## After 1.0

These deepen the version-1 features. Each is measured before and after with the Arena:

- Full replay of browser and desktop routines, including teach-by-takeover.
- Value-level taint tracking, and a Windows sandbox.
- A personal replay suite for the learner.
- MCP and ACP server endpoints; Claude Code, Codex and Gemini CLI as contractors.
- Push notifications with approve and deny buttons on iPhone.

[plan.md](docs/native/plan.md#after-release) has the full list.
