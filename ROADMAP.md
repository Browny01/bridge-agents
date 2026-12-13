# Roadmap

This is where Bridge Native, Bridge's own agent runtime, stands today: what works now, and what is still to come, listed in the order it is being built.

[docs/native/plan.md](docs/native/plan.md) has the full day-by-day plan with "done when" tests. The target is **Bridge Native 1.0 within 14 days of 2026-11-30**, complete enough to replace Hermes, OpenClaw and other runtimes for daily use.

**Legend:** ✅ works now, tested · 🚧 being built now · ⬜ not started

Last updated 2026-12-13. Plan mode, history search and per-step Undo are on `master` and unreleased. The next release is v0.3.1.

## Works now

### Runtime

- ✅ **Background service.** `bridge service install` sets up a systemd user unit (Linux) or launchd agent (macOS) that starts at login. API keys go in `~/.bridge-native/env`.
- ✅ **Crash-safe journal.** Every step is written to SQLite before it is shown. After a `kill -9`, unfinished turns resume, and a half-finished action is never run twice.
- ✅ **Code-cell actions.** The agent writes small JavaScript programs instead of making one tool call at a time. Available inside a cell:
  - files: read, write, edit, list, find, grep
  - shell commands and Python
  - web search and page fetch
  - `expand` to read a stored output
  - per-conversation `store`/`load`
- ✅ **Low token use.**
  - About 1,290 fixed tokens per model call; Hermes uses about 12,000.
  - Long outputs are stored and replaced by short receipts.
  - Old steps are folded only when that saves money.
  - A working-set cap applies: past it, the oldest turns are left out. A model-written summary of them (on the cheapest model, within budget) and a list of what you asked lead the next prompt. Long conversations no longer grow until the model's window overflows.
  - `/compact [what to keep]` does the same on demand, from Bridge or `bridge chat`.
- ✅ **Project instructions.** The workspace root's `AGENTS.md`, `CLAUDE.md` or `.cursorrules` is followed once you approve that version (approval card or `bridge project trust`); a changed file asks again.
- ✅ **Plan mode.** `/plan <task>` (or `bridge chat --plan`): the agent only looks and saves a plan; nothing changes until you `/approve`. A task list (`plan.set/add/done`) works in every mode.
- ✅ **Search past conversations.** `history.search` and `history.read` in cells, `bridge history "query"` in the terminal; each agent sees only its own conversations.
- ✅ **Steering and cancel.** A message sent mid-task steers the running task. Stop cancels it.
- ✅ **Models:**
  - OpenAI (Chat Completions and Responses)
  - Anthropic, with prompt caching
  - Gemini, OpenRouter, and any OpenAI-compatible server (Ollama, LM Studio, llama.cpp)
  - ChatGPT subscription sign-in: `bridge login chatgpt`
- ✅ **Cost accounting.** Tokens and dollars are tracked per call, conversation and day (`bridge usage`).
- ✅ **Hard budgets.**
  - Daily and per-task dollar caps, checked against the worst case before each call.
  - A per-task token cap that stops runaway loops.
- ✅ **Permissions** in `~/.bridge-native/policy.toml`.
  - Every action has an effect class (read, write, exec, fetch, send, secret, memory) and a decision (allow, undo, ask, deny).
  - Rules carry examples that are checked whenever the file loads, so a typo can't silently widen a rule.
  - Credential stores (`~/.ssh`, cloud keys, other agents' tokens) and the runtime's own files are always off limits.
- ✅ **Outbox.** POST, PUT, DELETE and other sends wait 60 seconds so you can undo them before they leave your computer.
- ✅ **Undo for file changes.** Undo checks all recorded paths for conflicts before restoring only that step’s file versions. Other files changed by parallel sub-agents are preserved.
- ✅ **Resilient model calls.** Rate limits, overload and dropped connections are retried with backoff; a stalled stream ends the turn instead of hanging it; steps reuse one warm connection.
- ✅ **Prompt-injection defence.** Once a conversation has read web content, sends, secret use and memory writes need your approval, and shell commands lose network access.
- ✅ **Sandboxed shell and Python.**
  - Landlock on Linux and Seatbelt on macOS.
  - Commands can't read credential stores or write outside the workspace, temp and caches.
  - They never see your API keys.
- ✅ **Memory** in a git repository at `~/.bridge-native/memory/`.
  - `user.md` holds lasting preferences shared by every agent, such as "use metric units". Tell an agent once and every later conversation follows it.
  - Saved facts are recalled automatically when a message is about them: up to three short notes, with no extra model call, and never repeated within a conversation. A note must plainly share the message's topic, so everyday words like "open" or "run" no longer pull in unrelated notes.
  - Each fact records where it came from. Saving a subject again replaces it, and the old version stays in git.
- ✅ **Skills** in the common `SKILL.md` format.
  - The runtime suggests the one or two that fit a message, so the prompt never lists them all.
  - The agent reads a skill when it needs it, and runs its scripts in the sandbox.
- ✅ **MCP servers**, local (stdio) or remote (HTTP, with a token or OAuth via `bridge mcp login NAME`).
  - Only server names are in the prompt; tool definitions load when a cell asks for them.
  - Results from untrusted servers count as untrusted content, the same as web pages.
- ✅ **Python packages on demand:** `py(code, {deps: ["pandas"]})` installs them with uv, inside the sandbox.
- ✅ **Import from Hermes and OpenClaw:** `bridge import hermes` or `bridge import openclaw`.
  - Brings in personas (each profile becomes an agent), memory, skills and MCP servers.
  - Nothing is overwritten, and the memory and skills part can be undone.
- ✅ **Routines.** Ask your agent ("every weekday at 8am, summarise my inbox"), or create one in Bridge.
  - Schedules in plain English or cron, in your time zone.
  - Optional watches that cost nothing while waiting: a web page changes, files change, a check script returns something, a webhook arrives.
  - Agent instructions, a zero-token script, or both.
  - Successful runs can be recorded and replayed without the model.
  - Your Hermes scheduled jobs import with `bridge import hermes`.
- ✅ **Browser use.** Each agent gets its own Chromium, with sign-ins that persist.
  - It reads pages as compact snapshots (a 4,500-token article becomes about 700 tokens) and, after each action, only what changed (18–30 tokens).
  - It runs several clicks and fields at once, waits for pages by itself, and recovers when a page re-renders.
  - It pulls tables and lists out as data, uploads and downloads files, and hands the browser to you for sign-ins.
  - It falls back to a small screenshot only when needed.
  - Form submissions go through the same permissions as everything else, so an injected page can't post your data without your approval.
  - Recorded browser steps can be replayed without the model, and the step-by-step decision interface can plug in specialised models.
- ✅ **Desktop use.** For apps with no API or website, each agent gets its own Linux virtual desktop (on a Mac, your main display, with permission).
  - It reads windows through accessibility as short lines (a form is about 60 tokens instead of ~1,400 for a screenshot), and apps without accessibility by OCR.
  - It runs several clicks and keystrokes at once, waits for windows by itself, recovers when an app re-draws, and reports only what changed.
  - Every click and keystroke goes through the same permissions as everything else. Irreversible-looking clicks ask once the agent has read the screen, the same action isn't repeated on an unchanged screen, and after a crash the agent is told which action may or may not have happened.
  - Claude's and OpenAI's own computer-use tools work too, through the same checks.
- ✅ **Adaptive models.** Each step uses the cheapest model and effort that should do, and steps up when something goes wrong (failed steps, failed checks, going in circles, you correcting it), with a one-line reason. Set Cheap, Balanced or Best per agent.
- ✅ **Sub-agents and agents asking each other.** An agent can split work across sub-agents that run in parallel inside one budget, and ask other agents: other Bridge Native agents, your Hermes or OpenClaw agents through Bridge, or remote agents over A2A. Every agent is also reachable over A2A (`bridge a2a`).
- ✅ **Files in and out.** Attach images and files (up to 25 MB each) to a message. The model sees attached images directly, every file is saved in the agent's `uploads/` folder for its tools, and it can read PDFs. Agents send files back with `fs.share`, and can look at any image or PDF page with `fs.view`. Files also travel over A2A, and `bridge chat --attach FILE` works in a terminal.
- ✅ **Generative UI.** Agents put metrics, tables, charts, forms and diagrams in the conversation with `ui.show`, laid out in rows, grids and tabs. Table and chart data never enters the model's context: a 10,000-row chart costs about 60 tokens. Form answers come back to the agent as a message.
- ✅ **Learner.** Every night, steps an agent repeated in two conversations become skills: the parts that changed become inputs, and each skill is tested once with read-only permissions before you see it. Approved skills run in one step. The learner also merges memory notes that say the same thing. Every change is a commit you approve, dismiss or undo.
- ✅ **Desktop apps by name.** "Open the terminal" opens whichever terminal is installed, full-size; a program that isn't installed fails at once with the apps that are.
- ✅ **Secrets the agent can use but never see.** `bridge secret set github --host api.github.com` stores a value; cells use `secret("github")` and only ever see a placeholder.

### In Bridge

- ✅ **"Bridge Native" platform** in Settings → Connections, with one-tap "Connect local Bridge Native".
- ✅ **Works on desktop, the browser site and phone.**
  - Streaming replies, history, multiple agents, new conversations, steering and stop.
  - Reconnects replay exactly what was missed.
- ✅ **Attachments both ways:** attach images and files to a message for a Bridge Native agent; files the agent sends appear under its reply, with images shown inline and a download button.
- ✅ **Charts, tables, forms and diagrams in the chat** for Bridge Native agents, sized for phone and desktop: charts with tooltips and a table view, tables you can sort, filter and page through, and forms you fill in and send.
- ✅ **Agent settings in the side panel.** The right panel has three tabs: **Agent** (name, description, instructions with a full-screen editor, model, compute, look, delete), **Screen** and **Routines**. Click the agent's name at the top of the chat to open it.
- ✅ **New agents start from a template** (Assistant, Researcher, Engineer, Writer, Data analyst, Operator, Tutor, or blank) with a live preview, then everything can be changed.
- ✅ **Avatar studio:** six shapes, six faces, letters or emoji, twelve colours plus any custom colour, gradients, Shuffle, and (Bridge Native) a photo.
- ✅ **What it learned** (right panel → Agent, Bridge Native): proposed skills with their script, test result and uses; **Approve**, **Test again**, **Dismiss**; memory tidy-ups with **Undo**; **Learn now**.
- ✅ **Delete agents** made in Bridge, with their conversations and routines. Files in the agent's workspace stay on disk.
- ✅ **Approval cards:** allow once, allow for this conversation, always allow (saved as a rule), or deny.
- ✅ **Send cards** with a countdown, **Send now** and **Undo**.
- ✅ **Undo file changes** for checkpointed `fs.write` and `fs.edit` steps.
- ✅ **Skills & tools and MCP servers screens** (Settings) work with Bridge Native: turn skills on or off; add, remove, turn on or off, re-key and test MCP servers.
- ✅ **Routines & tasks screen:**
  - write "When" in plain English, with a live preview of the next runs
  - choose what to watch, add a script, or use the steps from the last successful run
  - pause, run now, view history with tokens per run
- ✅ **"Your turn" card** when the agent needs you to sign in, and screenshots shown in the steps that took them.
- ✅ **Watch the agent's screen** live on desktop, the browser site and phone, and **Take Over** / **Hand Back**. Only the person who took over can type or click; the agent waits and then gets a summary of what you did (never what you typed).
- ✅ **Compute setting** in the agent editor, and the budget chip shows which model is answering and why.
- ✅ **Memory screen** (Settings → Memory):
  - edit "About you" and the agent's persona
  - add, edit and forget saved memories
  - browse every change with its diff, and undo any of them
- ✅ **Budget chip:** spend today, spend in this conversation, the daily cap, and a forecast of the next step.

## Coming next, in build order

| #   | Feature                                                                                                                                                                                                                                                                                     | Plan day |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| 1   | 🚧 **Arena:** harness and 24 everyday tasks built, including multi-turn ones ([packages/arena](packages/arena)), and dry-run with mock models. Not yet run against real models, so [benchmarks.md](docs/native/benchmarks.md) has no real numbers                                           | 13       |
| 2   | 🚧 **1.0 release:**<br>• ✅ crash-resume fuzzing and reconnect reconciliation<br>• ✅ permission gate review ([findings](docs/native/permission-gate-review.md))<br>• ✅ reproducible Linux and macOS binary workflow (not yet published)<br>• ⬜ a Bridge release with the Native platform | 14       |

## After 1.0

These deepen the version-1 features. Each is measured before and after with the Arena:

- Full replay of browser and desktop routines, including teach-by-takeover (takeovers are already recorded as steps).
- Live viewing and accessibility trees on macOS without Cua Driver; Windows desktops.
- Value-level taint tracking (so private data can't leave in a web address after a page is read), DNS-rebinding protection for the managed browser, and a Windows sandbox.
- A marker in Bridge where the agent's view starts (summaries of left-out turns shipped).
- The rest of the [upgrade plan](docs/native/upgrade-plan.md): hooks, background processes, fork and rewind.
- A personal replay suite for the learner.
- MCP and ACP server endpoints; Claude Code, Codex and Gemini CLI as contractors.
- Push notifications with approve and deny buttons on iPhone.
- Live dashboards bound to routines and watches, MCP Apps, and maps and timelines in generative UI.

[plan.md](docs/native/plan.md#after-release) has the full list.
