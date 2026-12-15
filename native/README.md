# Bridge Native

Bridge's own agent runtime: one local-first service that Bridge Desktop, Bridge Mobile and the browser site connect to. Design: [docs/native](../docs/native/README.md). What works today: [ROADMAP.md](../ROADMAP.md).

## Run it

```sh
cargo build --release
./target/release/bridge service install   # run in the background at login (systemd / launchd)
./target/release/bridge chat "what is in my workspace?"
./target/release/bridge token             # pairing token for Bridge
```

## Model providers

Connect to local Native in Bridge Desktop and open **Settings → Providers**. Paste your API key, pick a model from the list, and click **Test** and **Save**. Once a provider is connected, Bridge reads its model list (OpenRouter, OpenAI, Anthropic and xAI model APIs; `codex app-server` for Codex; **Refresh models** reads it again). Other CLIs keep a built-in list. **Custom…** at the end of each list takes a model ID the provider did not list. **Test** checks the key without generating text. A successful check does not guarantee access to every model. Under **Default model**, choose a connected provider and model, then click **Set default**.

The stock Assistant starts on OpenRouter Auto. It and new agents with no override inherit changes on their next turn. Use **Use default** in the agent editor to clear an override. An unchanged `runtime.toml` seed keeps your edits. Changing its model deliberately reapplies that seed. IDs can contain slashes, for example `openrouter/anthropic/claude-sonnet-4.5`.

| API        | Legacy variable      | Protocol         |
| ---------- | -------------------- | ---------------- |
| OpenRouter | `OPENROUTER_API_KEY` | Chat Completions |
| OpenAI     | `OPENAI_API_KEY`     | Responses        |
| Anthropic  | `ANTHROPIC_API_KEY`  | Messages         |
| xAI        | `XAI_API_KEY`        | Chat Completions |

Native looks first in `<home>/secrets/providers/<id>`, then the service environment, then `<home>/env` (KEY=value lines). The default home is `~/.bridge-native`. Saved keys are plaintext in owner-only files (0600 on Unix) and are never sent back to the UI. **Save to Bridge** copies a detected environment key. **Remove** deletes the saved key and reveals any fallback. Existing environment files stay in place. Changes to saved keys apply immediately. Restart the service after editing its startup environment.

Every agent's model picker (the agent panel in chat) lists each connected API provider and each enabled CLI with its models. An agent's choice is saved on the agent and used from its next turn.

**Settings → Usage** shows the tokens Bridge counted per provider and model over 30 days, and the limits a provider really reports: Codex's 5-hour and weekly windows (`account/rateLimits/read` on `codex app-server`), Claude Code's windows from the `rate_limit_event` lines of its last reply in Bridge, and the OpenRouter key's credit limit and spend (`GET /api/v1/key`). The OpenAI, Anthropic and xAI APIs, Grok Build and OpenCode report no limits to the credentials Bridge holds, so they show "Not reported by provider". Reading limits and model lists sends no prompt.

Use `runtime.toml` for custom endpoints, model prices, compute tiers and hard budgets. A custom endpoint must supply its own `api_key_env`. For the separate legacy ChatGPT provider, use `bridge login chatgpt`. Local administration requires the runtime's private `admin-token` as well as the normal WebSocket token. Keep both private.

### CLI setup

**Install** runs the displayed npm command or the official Grok HTTPS script as your user. Review the command first. It can change executable links or shell configuration. If installation fails, use the displayed command in your terminal. Copy the login command, sign in there, then **Refresh status**. Each CLI owns its credentials.

| CLI         | Login                 | Availability                                                                     |
| ----------- | --------------------- | -------------------------------------------------------------------------------- |
| Codex       | `codex login`         | Supported, on by default                                                         |
| Claude Code | `claude auth login`   | Experimental, off by default. Enabling needs a confirmed warning (below)         |
| OpenCode v2 | `opencode auth login` | Experimental, off by default                                                     |
| Grok Build  | `grok login`          | Disabled until a signed-in conformance run verifies its reply events (see below) |

Codex uses your existing login and can be turned off with **Disable**. Enabling it does not change your default model. An experimental CLI is used only after you click **Enable** on its row, on this computer. Enabled CLIs can be chosen under **Default model** or as an agent's model, such as `opencode/openrouter/~anthropic/claude-haiku-latest`. Disabled CLIs are not started when the page opens; **Check status** probes them on request.

**Claude Code warning.** Anthropic's terms don't allow using a Claude Pro or Max subscription login in third-party apps. Using it in Bridge could get your Anthropic account limited, and you take that risk. The Anthropic API provider with an API key is the safe option. Bridge shows this before enabling and requires a ticked confirmation, which it remembers. Enabling, like all provider administration, works only over the local admin connection, and the runtime refuses Claude Code steps unless it is enabled and acknowledged. API keys are never passed to the CLI, so billing cannot silently switch to an API account.

**How a CLI step runs.** The CLI acts only as the model. Native sends the folded transcript on each step, through stdin or an owner-only file and never on the command line, and accepts only a structured reply whose calls are proposals under Native's usual approval, checkpoint and Undo policies. Each step runs under the OS sandbox with a cleared environment in a fresh private directory. The CLI's own tools, MCP servers, plugins, skills, hooks, memory, sub-agents and web search are off, and any CLI tool event, unexpected event or malformed reply fails the step:

- **Claude Code:** `claude -p --tools "" --json-schema …` with `--safe-mode`, `--strict-mcp-config` and an empty MCP config, no session persistence and stream-JSON events. The step fails unless the session's only tool is the schema tool and it has no MCP servers. Its plugins, skills, agents, commands, hooks, settings and `CLAUDE.md` are unreadable. On macOS it may use its own keychain login.
- **OpenCode v2:** always `--standalone`, so no background service is used or started, with a private config directory (your global plugins and MCP servers do not load) and its data directory left in place for its saved accounts. A generated primary agent denies every permission, so the model is offered no tools. OpenCode cannot enforce a schema, so Native extracts and validates the JSON reply and asks once for a repair before failing the step.
- **Grok Build:** a private `GROK_HOME` with a generated config that turns off every Claude Code, Cursor and Codex import, a private leader socket and `--tools ""`, `--no-subagents`, `--no-memory`, `--no-plan`, `--disable-web-search`. The cached login is copied in and written back only if Grok refreshed it, the refreshed file is a regular file that keeps the original's fields, and the saved login has not changed since (so a login you renewed meanwhile is kept). Grok's `models` command exits 0 when signed out, so status reads its output and the saved login instead.

Native creates a unique directory under `<Native home>/cli/` for each step (0700, with Native-written files at 0600). Each CLI sandbox can access only its own directory there. Agent shells and file tools cannot access the scratch tree. Dropping the step removes the directory and login copies on completion or cancellation. After a crash, the next CLI run clears step directories untouched for six hours. Unsandboxed programs running as the same user are outside this boundary.

Anything a step starts, including processes that leave its process group, is stopped when the step ends or is cancelled: Linux and macOS match processes by their private working directory. A daemon that moves to another directory before it detaches is not found that way.

CLI dollar costs are unknown, so hard dollar limits block these requests.

**Conformance tests.** `cargo test --locked --test cli_conformance` runs scripted CLIs through deny, approve, Undo, OS-denied reads, malformed replies, tool events, cancellation with no leftover processes, and a prompt over 128 KiB. The real-binary tests are ignored by default and use your login and quota or credits: `cargo test --locked --test cli_conformance -- --ignored --exact real_opencode` (also `real_claude_code`, `real_grok_build`, `real_codex`). `BRIDGE_CONFORMANCE_MODEL` overrides the model. Results on 2026-12-14:

- OpenCode 2.5.1: passed 3 of 3 runs with `openrouter/~anthropic/claude-haiku-latest`. With `openrouter/~openai/gpt-mini-latest` it passed 1 of 4: that model often answers in text instead of proposing the Native call.
- Grok Build 1.0.112: the probe reports **Sign in required** on the test machine, so no step could run. Grok stays disabled until a signed-in run passes. `conformance_clis = ["grok-build"]` in `runtime.toml` unlocks it for that run only.
- Claude Code 2.1.346: not yet run with the real binary. A manual sandbox-equivalent check confirmed that `--tools ""` with `--json-schema` leaves only the schema tool and returns `structured_output`. It stays experimental regardless.
- Codex 0.177.4: passed with `gpt-6-luna`, including denial, approval and Undo, forbidden reads, and cancellation without leftover processes.

## Runtime settings

**Long conversations.** The prompt stays under `working_set_tokens` (48,000 by default, in `[limits]`). Past it, the oldest turns are left out of what the agent sees. One extra model call summarises them (goals, decisions, files and handles, open threads, your preferences), and the summary leads the next prompt with a list of what you asked then. Bridge still shows the whole conversation.

- The summary goes to the cheapest of the agent's models by configured price, at low effort, and counts in usage and budgets (`llm.call` with `purpose: "summary"`).
- It runs only if the turn's dollar and token budgets, and the daily cap, still have room for it and for the step after it. Otherwise, or if the call fails, the previous summary and the list of requests are kept, and the reply goes ahead. Less than about 2,000 tokens left out gets no summary.
- The summary is shown to the agent as notes about the past, not instructions.
- `summarise_omitted = false` in `[limits]` turns it off.

**`/compact [what to keep]`.** Leaves out every earlier turn now, with a summary, and replies with what it saved ("Compacted 14 earlier turns: ~31.0k → ~600 tokens."). No model turn runs. It works from Bridge's message box and `bridge chat`, and Bridge's slash menu lists it. It never overlaps a reply: while one is running, it is refused; a message sent while it runs is answered when it ends. Any other message starting with `/` (such as `/etc/hosts is …`) is an ordinary message.

**Plan mode: `/plan <task>`.** The agent only looks and writes a plan; nothing changes until you send **`/approve`**. Works from Bridge's message box (the slash menu lists both) and `bridge chat --plan "…"`.

- While planning, cells may only read: `fs.read/list/find/grep/view`, `web.fetch/search`, memory, skills and history reads, and the task list. Writes, `sh`, `py`, sends, sub-agents, routines, the browser, the desktop (including provider-native computer calls), MCP tools and `store` are refused with "plan mode: … add this step to the plan".
- The mode is stored as journal events, so it holds through messages sent meanwhile, Stop and a restart. An ordinary follow-up ("what about tests?") stays in plan mode; only `/approve` ends it.
- `/approve [notes]` approves the plan as saved at that moment (`plan.approved` records its version). Wait for the current turn to finish or stop it before entering plan mode or approving. Approval requires a saved checklist with at least one step. The next message shows the agent the approved checklist.
- Only you can start or approve a plan: `/plan` and `/approve` are read from Bridge and `bridge chat`, never from other agents (A2A), routines or sub-agents, for which they are plain text.
- `plan.set([steps])`, `plan.add(text)`, `plan.done(n | text)` and `plan.get()` keep a task list in every mode (`plan.updated` events, printed by `bridge chat`). It survives the working-set cut, and a plan that grows past 1.5× its first size (and by 3+ steps) makes the governor step up a rung.

**Past conversations.** `history.search(query)` finds what you and the agent said in its earlier conversations (title, date, snippet); `history.read(session, {seq?, around?})` reads a stretch of one. `bridge history "staging server" [--agent ID]` does the same from the terminal, across all agents.

- Search returns the agent’s earlier owner conversations. Try a short identifier such as `Q7` or a dotted number such as `10.4.7.21`. Peer conversations, delegated tasks and routine runs are excluded as readers and sources. Cell output handles work within the conversation that produced them.
- Only message text is indexed (SQLite FTS5), not code or tool output. Older messages are indexed once when the runtime starts.
- Text from a conversation that had read web content marks the reader as having read it too, so later sends require approval in that tainted conversation.

**Project instructions.** The first of `AGENTS.md`, `CLAUDE.md` or `.cursorrules` at the root of the agent's workspace gives it instructions for the project, once you approve that exact version.

- The first turn that finds a new or changed version shows an approval card with the text (Always / Deny). Until you approve it, it isn't used. A changed file asks again; a denied version isn't asked about again.
- Routines, sub-agents and A2A conversations never ask; they use a version you already approved.
- `bridge project [status|trust|deny|forget] [--agent ID]` does the same from the terminal.
- Discovery starts at the workspace root. Symlinks must stay inside the workspace. Protected paths, files over 256 KB, and hardlinked files on Unix are ignored. The approval preview and the agent see the first 6,000 characters. The instructions go in their own block after Bridge Native's rules, leaving the cached prefix and approval and budget rules intact.
- `[context] project_files` in `runtime.toml` changes the names; an empty list turns this off.

**Provider hiccups.** Rate limits, overload and dropped connections are retried up to three times with backoff, and steps reuse one warm connection. A stream that goes quiet for three minutes ends the turn with an error instead of hanging it. The agent sees today's date in your time zone (`timezone` in `runtime.toml`, else this computer's).

**Agents.** Make, edit and delete agents in Bridge (right panel → Agent), or list them under `[[agents]]` in `runtime.toml`. Agents from `runtime.toml` are re-created at start, so delete those there. Deleting an agent removes its conversations and routines; its workspace folder stays on disk.

## Permissions

Every action a cell takes is checked against `~/.bridge-native/policy.toml`. Edits apply immediately. `bridge policy test` checks the file and its examples.

| Effect     | What it covers                                                            | Default                                               |
| ---------- | ------------------------------------------------------------------------- | ----------------------------------------------------- |
| `read`     | reading local files (credential stores are always off limits)             | allow                                                 |
| `write`    | changing files in the agent's workspace                                   | allow, with undo in Bridge                            |
| `exec`     | `sh` and `py`, inside the OS sandbox                                      | allow                                                 |
| `fetch`    | web search, page fetch, GET requests                                      | allow; asks for addresses on this computer or network |
| `send`     | POST, PUT, DELETE and anything else that leaves your computer             | wait 60 s for undo, then send                         |
| `secret`   | using a stored secret in a request or command                             | allow, to its declared hosts                          |
| `computer` | clicking and typing on the agent's desktop (your real screen always asks) | allow                                                 |
| `agent`    | asking another agent (native, in Bridge, or over A2A)                     | allow                                                 |

**Decisions.**

- Each effect can be `allow`, `undo` (sends wait out the undo window), `ask` (a card in Bridge: allow once, for this conversation, always, or deny) or `deny`.
- "Always allow" writes a rule into `policy.toml` that you can read and remove.
- A policy whose examples don't hold is rejected as a whole. Until it's fixed, only reads are allowed.

**Your computer and network are opt-in.** Fetching `localhost`, a private or link-local address (including cloud metadata) or a `.local` name asks first, unless a `fetch` rule allows it. That holds when a public page redirects there, when a public name resolves there (checked again at connect time, against DNS rebinding), and for routine page watches, which need a rule because no one is there to ask. Requests that carry secrets don't follow redirects.

**Undo.** Bridge shows **Undo file changes** for checkpointed `fs.write` and `fs.edit` steps. Native stores both versions of each changed file in a shadow Git repository under `~/.bridge-native/snapshots/`. Undo checks all recorded paths before it restores any, and reports a conflict if a later edit changed one. Shell, Python and browser downloads can write outside those tracked paths, so their steps report why Undo is unavailable. Checkpoints from before file versions were recorded also report this limit when selected.

**Prompt injection.** Once a conversation has read web content:

- sends and secret use need your approval, whatever the policy says;
- shell commands run with no network access.

**Sandbox.** `sh` and `py` run under Landlock on Linux (ABI 3+, normally Linux 6.2 or newer, with TCP blocking from 6.7) and Seatbelt on macOS.

- They can read everything except credential stores and the runtime's own files.
- They can write only to the workspace, temp folders and package caches. Add more with `[sandbox] writable` in `policy.toml`.
- They never see the runtime's environment, so model API keys stay out of reach.

Linux refuses sandboxed commands if it cannot enforce file protection, including protection against truncation. When a writable folder contains a protected path, Native grants access to existing siblings along the path. The shell cannot list those parent folders or create, remove or rename entries directly in them, even if the protected file does not exist yet. Existing sibling files remain editable and unprotected subfolders still allow new files. Keep the workspace separate from the runtime home for full access at the workspace root.

**Secrets.** `bridge secret set github --host api.github.com` stores a value that cells use as `secret("github")`.

- The cell only ever sees a placeholder.
- The real value is inserted into requests to the hosts you named, and into shell environments only with `--shell`.
- The value is scrubbed from all output.

## Memory

Memory is a git repository at `~/.bridge-native/memory/`, so every change has history and can be undone. You can edit it from Bridge (Settings → Memory) or by hand.

| Path                              | What it holds                                                      |
| --------------------------------- | ------------------------------------------------------------------ |
| `user.md`                         | Lasting preferences about you, shared by all agents (≤ 600 tokens) |
| `agents/<id>/persona.md`          | Who each agent is                                                  |
| `shared/<subject>.md`             | Facts every agent can recall                                       |
| `agents/<id>/memory/<subject>.md` | Facts only that agent recalls                                      |

- `user.md` and the persona are part of the cached prompt prefix.
- Saved facts are recalled automatically. Before each model call the runtime searches them (SQLite FTS5) for the newest message and attaches up to three as notes to that message. Recall costs no model call, and a fact isn't repeated within one conversation.
- A note is recalled only when it plainly shares the message's topic: it has at least half of the message's meaningful words, or the message has at least half of the note's subject. Everyday words ("open", "run", "check") don't count. `memory.search` still finds anything that matches.
- Each saved fact records where it came from: you, the agent, or the agent with your approval.
- Saving a subject again replaces it; the old text stays in git.
- Once a conversation has read web content, saving to memory needs your approval.

Cells use `memory.profile()`, `memory.save(subject, text, {shared})`, `memory.search(query)`, `memory.read(subject)` and `memory.forget(subject)`.

## Skills and MCP

**Skills.** Skills use the common `SKILL.md` format (front matter plus instructions, with optional `scripts/`, `references/` and `templates/`). They live in `~/.bridge-native/memory/skills/`, so every change has history.

- The prompt never lists all of them. Before each model call, the runtime suggests up to two skills that match the message, by name, description and tags. A skill must share the message's topic (half its meaningful words, or half the skill's name), as for memory; `skills.search` finds the rest.
- The agent reads one with `skills.read(name)`, which returns the instructions, the folder and its files, and runs its scripts from that folder. Skills with a `skill.js` (the learner's) run in one step with `skills.run(name, args)`.
- Skills for another operating system, and skills you turn off in Bridge (Settings → Skills & tools), are never suggested.

**MCP servers.** These are configured in `~/.bridge-native/mcp.toml`, which is owner-only and unreadable from cells. Edits apply on next use.

```toml
[servers.files]                      # a local (stdio) server
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/home/me/notes"]
trusted = true                       # its results don't count as untrusted content

[servers.vercel]                     # a remote (Streamable HTTP) server
url = "https://mcp.vercel.com"
auth = "oauth"                       # then: bridge mcp login vercel
```

- The prompt names each enabled server in one line. Tool definitions stay out of the prompt until a cell asks for them.
- A cell lists a server's tools with `mcp.tools(server)`, as compact signatures such as `{query: string, limit?: number}`.
- A cell calls a tool with `use(server).tool_name({...})` or `mcp.call(server, tool, args)`.
- Connections start on first use and stay open.
- HTTP servers can use a bearer token (`headers`) or OAuth. `bridge mcp login NAME` opens a browser sign-in on this computer, and tokens refresh on their own.
- Tool calls are the `tool` effect class (`server.tool` targets in `policy.toml`).
- Results from servers that aren't `trusted` count as untrusted content, so later sends and tool calls in that conversation need your approval.
- Bridge's Settings → MCP servers screen adds, removes, turns on or off, re-keys and tests servers.

**Python packages.** `py(code, {deps: ["pandas"]})` runs inside the sandbox with those packages installed by [uv](https://docs.astral.sh/uv/).

## Routines

The simplest way to set one up is to ask your agent: "every weekday at 8am, summarise my inbox". You can also create one in Bridge (Settings → Routines & tasks), or write `~/.bridge-native/memory/routines/<id>.toml`. Each routine has three parts.

**When.** Plain English or cron, in your time zone (`timezone` in `runtime.toml`, else this computer's). Local times hold across daylight-saving changes.

```text
every 30 minutes               every day at 9am and 5pm       every mon, wed and fri at 6pm
every 15 minutes from 9am to 5pm on weekdays                  every month on the 1st at 9am
tomorrow at 3pm                in 2 hours                     30 7 * * *
```

`bridge routines when "every weekday at 9am"` reads a schedule back with its next three times.

**Only when** (optional). These checks run on the schedule without the model, so an idle routine spends nothing:

| Watch            | Fires when                                                                                                                    |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `url`            | the page's text changes; the agent gets the added and removed lines (a page on this computer or network needs a `fetch` rule) |
| `file`           | a file, or anything in a folder, changes                                                                                      |
| `check = "…"`    | a JavaScript check returns something; the agent gets what it returned                                                         |
| `webhook = true` | something POSTs to `http://127.0.0.1:9150/hooks/<id>?key=…`                                                                   |

**Do.**

| What you give | What happens                                                                                                                                                |
| ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `prompt`      | The agent does it in a fresh capsule turn that sees only this run, with full tools, skills and MCP. A reply of "Nothing to report" is quiet.                |
| `script`      | Code runs with no model calls. Non-empty output is the result; empty output is quiet. `llm(prompt)` makes one model call when the script needs a judgement. |
| both          | The script runs first; if it fails, the agent takes over with the error.                                                                                    |

**Results.** Each routine has one conversation in Bridge ("⏰ Name"). Every run that produces something appears there, and you can reply to follow up. Run history, with tokens and cost, is under Settings → Routines & tasks.

**Recorded steps.** After a successful agent run, "Use the steps from the last successful run" turns what the agent did into the routine's script (`routines.compile`). Later runs replay it without the model, and the agent takes over only if the steps fail.

**Background approvals.** If a run needs your approval, the card waits in the routine's conversation and expires per `policy.toml` (30 minutes by default). The run then stops safely.

**Trusted scripts.** A script you wrote can be marked `trusted = true` (in Bridge or the file) so its shell commands run outside the OS sandbox, for example for `sudo` or `docker`. Agents can't set this, and can't change a trusted script.

Missed runs (the computer was off) are made up if they were due within the last 12 hours.

## Browser

Each agent has its own Chromium profile in `~/.bridge-native/browser/<agent>/`, driven over the DevTools protocol with no Node or Playwright in between.

- Sign-ins persist across restarts.
- Agents never share logins, and cells can't read the profile.
- The browser starts on first use, closes after 15 idle minutes (`[browser] idle_minutes`), and exits with the runtime.
- Any Chromium-based browser works: Chromium, Chrome, Brave or Edge. Set `[browser] path` if it isn't found automatically.

**What the model sees.** A snapshot is the page as short lines: interactive elements carry refs, plus headings, short text and table previews. Long lists of look-alike items collapse after 12. After an action the model gets only what changed:

```text
page: Corner Shop — https://shop.example/
[e4] textbox "Search"
text: Product 1
[e6] button "Add to cart"
…
✓ 1 action
changes on https://shop.example/:
+ text: Cart: 1 items
+ [e18] button "Checkout"
- text: Cart: 0 items
```

**Acting.** `browser.act([...], {expect})` runs several actions in one step. Each one:

1. waits until its element is attached, visible, enabled, steady and not covered;
2. acts with real input events;
3. waits for the page to settle (navigation, network, DOM).

- A ref that went stale because the page re-rendered is found again by role and name.
- Transient failures retry up to three times.
- `expect` (url, title, text present or gone, ref visible) is checked at the end.
- Dialogs, new tabs and downloads are reported.
- Targets can be refs or `{text: "Sign in"}`. `help("browser")` lists every action.

**Extraction.** `browser.extract` turns pages into data with no model calls: tables, links, text, a CSS selector, or `{selector, fields}`.

**Visual fallback.** `browser.screenshot()` attaches a small image to the step, with refs drawn in yellow; `browser.screenshot({ref})` captures one element. `{clickAt: [x, y]}` clicks a point in the image. Only the two newest screenshots are sent to the model, and models marked `vision = false` get a note instead.

**Files.**

- Uploads take paths through the gate, so protected files are refused, and each upload asks before the file leaves the computer.
- Downloads land in the workspace's `downloads/` folder.

**Sign-in takeover.** `browser.handoff(reason)` opens the agent's browser as a window on this computer and shows a "Your turn" card in Bridge. Once you're done, the agent continues headless with the same session.

**Security.**

- Pages load only over http and https, and `fetch` rules in `policy.toml` block pages even when a link leads there.
- Services on this computer or your network (localhost, `192.168.x.x`, `.local` and so on) need your approval, once per site per conversation, unless a rule allows them, for example `effect = "fetch"`, `target = "http://localhost:3000/**"`, `decision = "allow"` for a dev server. This keeps an injected page from steering the agent into Bridge's own web interface or your router. The runtime's own port is always refused. The same rule applies to `web.fetch` and `web.request`.
- State-changing requests (POST, PUT, DELETE) that an agent action starts are paused at the network layer and decided by the same policy, taint and approvals as `web.request`. A request counts as action-started if it's a form submission, carries the action's user gesture, or goes to the page's own site. Once a conversation has read the web, that means one approval per site per conversation. A prompt-injected page can't submit anything without your approval.
- Secrets typed with `secret("name")` go only to that secret's sites and are recorded as dots.
- Background page traffic that an agent action didn't start isn't gated. Value-level taint tracking comes after 1.0.

**Trajectories and selectors.**

- Every action is journaled as a `browser.step`, with a description of its target (role, name, attributes, path).
- `browser.trajectory()` returns them, and `browser.replay(steps, {params})` replays them in a fresh session by description, without the model. On a mismatch it stops, or with `fallback: "llm"` asks the model for that step only.
- `browser.run(goal, {selector})` works toward a goal one step at a time. The selector is the agent's model (`llm`), or an external decision model configured under `[[browser.selectors]]` (`command` for stdio, or `url` for HTTP) that speaks `bridge.browser.select/1`:

```text
→ {"protocol": "bridge.browser.select/1", "goal", "url", "title", "snapshot": [lines], "history": [{actions, ok, result}], "step"}
← {"actions": [{"click": "e12"}, …], "expect": {…}, "done": false, "answer": null}
```

`bridge browser status` shows the browser and profiles; `bridge browser forget AGENT` signs an agent out of every site.

## Attachments

Attach images and files (up to 25 MB each) to a message in Bridge, or with `bridge chat --attach FILE "message"`.

- Each file is saved in the agent's workspace under `uploads/`, and the message tells the agent its path, type and size.
- The model sees attached images directly, as a copy at most 1,568 px on the long side. Images from the last three messages that had them are shown; older ones are noted and can be looked at again.
- `fs.read` reads PDFs as text (needs `pdftotext` from poppler); `fs.view(path, {page?})` shows the agent an image or a PDF page.
- `fs.share(path, {name?})` sends a file to you with the agent's reply. Bridge shows images inline and other files with a download button. Sharing follows the same read rules as `fs.read`, so credential stores and the runtime's own files can't be shared.
- Over A2A, file parts with bytes arrive as attachments, and shared files go back as file parts.

Uploads go through `blobs.write` in pieces (`{data, more}`, then `{upload, data}`), so large files fit through relays with frame limits; `blobs.read {handle, offset, length}` reads them back the same way.

## Generative UI

`ui.show(spec)` puts components in the conversation, under the agent's reply:

```js
ui.show([
  { kind: 'metric', label: 'Revenue', value: 14986003.97, format: 'currency', delta: '+4%' },
  { kind: 'chart', type: 'line', data: 'sales.csv', x: 'date', y: 'revenue' },
  {
    kind: 'form',
    title: 'Trip',
    fields: [
      { name: 'city', required: true },
      { name: 'nights', type: 'number' },
    ],
  },
]);
```

- Components: `metric`, `table`, `chart` (`line`, `area`, `bar`, `scatter`, `pie`), `form`, `diagram` (Mermaid) and `text` (Markdown), laid out with `row`, `column`, `grid` and `tabs`. `help("ui")` lists the fields.
- **Data stays out of the model's context.** A table's or chart's `data` (rows from code, a CSV/TSV/JSON/JSONL file in the workspace, or a handle) is stored as a dataset; the agent gets a one-line receipt. A 10,000-row chart costs about 60 tokens.
- Bridge asks the runtime for what it shows (`ui.data`): a table page (offset, sort, filter), or a chart's points thinned to the screen width. Lines keep their shape and spikes; bars and pies add up y for each x and fold the smallest groups into "Other".
- Forms: Bridge checks required fields, and the runtime checks every value against the field's type, options and range (`ui.submit`). Each form is sent once, and the answers reach the agent as a message with the values as JSON.

## Compute governor

Each step's model and reasoning effort are chosen per step, inside your budgets.

```toml
[[agents]]
id = "default"
model = "chatgpt/gpt-6-luna"         # the top tier
tiers = ["openrouter/google/gemini-3-flash"]  # cheaper models tried first (optional)
compute = "balanced"                 # "cheap", "balanced" (default) or "best"
```

- The ladder is: the cheaper tiers, then the agent's model, then that model at higher effort (effort applies when the provider sets one, such as `effort = "medium"` for ChatGPT).
- `cheap` starts at low effort, `balanced` at the provider's effort, `best` uses the top model at high effort every step. Bridge's agent editor has the same setting (Compute); `tiers` stay in `runtime.toml`.
- A turn starts at the bottom and climbs one rung for each sign of trouble: two failed steps in a row, a failed check (an `expect`, a test run), a repeated step or a screen action going in circles, you stepping in mid-turn or correcting the last answer, or a turn running past ten steps. The next turn starts at the bottom again.
- Every change is journaled with its reason, shown in `bridge chat` (`⇅ gpt-6-luna (high effort): two steps failed in a row`) and in Bridge's budget chip.
- Encrypted reasoning only replays on the model that produced it. Switching models costs some prompt caching.

## Sub-agents and other agents

- `agent.spawn(task)` runs a sub-agent: a fresh session of the same agent (or `{agent: "Beta"}`) that sees only its task, plus any handles you attach, not the conversation. It returns `{answer, handle}`; the full answer is a handle on this conversation's blackboard (`agent.board()`, `expand(handle)`).
- `agent.all([...])` runs up to eight in parallel; `agent.race([...])` returns the first good answer and stops the rest. `dial` sets a sub-agent's compute.
- **One budget.** Sub-agents share what's left of the turn's budget (`limits.turn_tokens`, `turn_usd`): each gets an equal slice and is stopped at its limit, and their spend counts toward the parent's turn and conversation. Sub-agents can start sub-agents only one level further.
- Sub-agents' approval cards appear in the conversation that started them, marked "(sub-task)". A conversation that has read untrusted content passes that on, and a sub-agent that read some passes it back.
- Sub-agent sessions don't appear in Bridge's conversation list.

**Asking other agents.** `agent.ask(name, task)` reaches:

- another Bridge Native agent, by name or id (it answers in its own session, with its own persona, memory and model);
- an agent on another platform connected in Bridge (Hermes, OpenClaw, Ollama, A2A connections): the runtime asks Bridge, which routes the request through its agent hub and follows its **Agents may ask each other** setting (auto, ask you first, or off). This works while Bridge is open with that platform connected;
- a remote A2A agent: `[[peers]]` in `runtime.toml` (`name`, `url`, `token_env`), or an `https://` URL.

Asking is the `agent` effect in `policy.toml` (targets: the agent's id, `bridge <name>`, `a2a <url>`). After a conversation has read untrusted content, asks need your approval, and answers from outside the runtime count as untrusted.

## A2A server

Every agent is also an [A2A](https://a2a-protocol.org) agent (protocol 0.3, JSON-RPC):

- card: `http://127.0.0.1:9150/a2a/<agent>/.well-known/agent-card.json` (public; name and a generic description only)
- endpoint: `POST http://127.0.0.1:9150/a2a/<agent>` with `message/send`, `tasks/get`, `tasks/cancel`, and `Authorization: Bearer <A2A token>`

`bridge a2a` prints the addresses and the token. The token can only give your agents tasks (it isn't the pairing token). Each `contextId` is one conversation, shown in Bridge as "A2A: …" and treated as untrusted, so sends, secrets, memory writes and asks still need your approval. To reach it from elsewhere, put it behind Tailscale or a tunnel. Bridge's own "A2A agent" connection works with these addresses.

## Desktop

For apps with no API, command line or website, each agent gets its own screen.

- **Linux:** a private virtual desktop: TigerVNC's `Xvnc` (an X server with a built-in VNC server), its own D-Bus session with the accessibility bus, and a window manager if one is installed (openbox, icewm, xfwm4 and others). It doesn't touch your screen or mouse.
  - Apps the agent opens run with the desktop's own home folder (`~/.bridge-native/desktop/<agent>/home`), so their settings and sign-ins persist between runs and stay separate from yours and other agents'. Cells can't read that folder.
  - It starts on first use (about 1 s) and stops after 60 idle minutes (`[desktop] idle_minutes`; never while you're watching or have control). `[desktop] size` sets the screen size (default 1280×800).
  - Needs `Xvnc`; `dbus-daemon` and `at-spi2-core` for accessibility and `tesseract` for OCR are recommended. `bridge desktop status` lists what's missing and the install command. On Debian/Ubuntu: `sudo apt-get install tigervnc-standalone-server at-spi2-core dbus tesseract-ocr openbox`.
- **macOS:** the agent uses your main display, with screenshots (`screencapture`) and Quartz mouse and keyboard events. Allow Bridge Native in System Settings → Privacy & Security → Screen Recording and Accessibility. Every conversation asks once before it uses your screen, and the agent stops when you move the mouse. Accessibility trees and background control of single apps come from [Cua Driver](https://cua.ai) as an MCP server: `bridge mcp add cua -- cua-driver mcp`.

**What the model sees.** Windows are read through accessibility (AT-SPI) as short lines with stable refs, the same shape as browser snapshots. Unnamed fields take the label next to them:

```text
desktop 1280×800 · 1 window
window "Order Form" (active)
[d1] text "Name" focused
[d2] password text "Password"
text: Not saved
[d3] button "Save"
```

Apps without an accessibility tree (games, canvas apps, some toolkits) are read by OCR, with positions to click:

```text
window "Pixel Game" (active) · no accessibility; text by OCR
~ "Level 1 Ready" @966,171
~ "Continue" @965,318
```

After actions the model gets only what changed, plus the changed screen regions:

```text
✓ 2 actions · screen changed: 416×48 at 64,128; 112×48 at 64,256
changes:
+ [d1] text "Name" = "Ada"
+ text: Saved: Ada
- text: Not saved
```

**Acting.** `desktop.act([...], {expect})` runs several actions in one step. Targets are refs (`"d3"`), `{text: "Save"}` (accessibility first, then OCR), `{role, name}`, or a point `[x, y]`. Each action:

1. waits until its element is on screen, enabled and not covered by another window (refs that went stale are found again by role and name);
2. checks the permission gate and is journaled (`desktop.step`, before and after);
3. sends real input (XTEST on Linux, Quartz events on macOS);
4. waits for the screen to stop changing (caret blinking and animations are switched off for GTK apps).

- Problems before input is sent (element not there yet, covered, disabled) are retried up to three times. Input that was sent is never repeated automatically.
- `expect` (text present or gone, a window, focus) is checked at the end.
- `desktop.screenshot()` attaches a small JPEG with refs drawn in yellow, only when lines aren't enough; `{region}`, `{window}` or `{ref}` zoom in. `desktop.read()` returns OCR text with positions.
- `desktop.launch("Terminal")` opens an app (an `exec` permission, in the same OS sandbox as shell commands, with the desktop's home writable), waits for its window and makes it full-size (`{maximize: false}` to keep its own size).
  - It takes an app name ("Terminal", "Firefox", "Files", "Text editor"), a program, or a command line. Names come from the apps installed here (`.desktop` entries); a kind like "terminal" or "browser", or a program from another system such as `gnome-terminal` or `x-terminal-emulator`, opens whichever one is installed. `desktop.apps()` lists them, and an empty desktop's snapshot names the common ones.
  - A program that isn't installed fails at once with the apps that are; an app that quits with an error is reported straight away with its last output, instead of after the full wait.
  - Programs that only work in your own Wayland session (`foot`, `hyprctl`, `uwsm`, …) are left out.
- An empty desktop shows a soft gradient, so it doesn't look like a stream that hasn't started.

**Safety.**

- Every action is a `computer` effect in `policy.toml`, with targets like `desktop Order Form: click "Save"`; rules can allow, ask or deny by app or element. Your real screen (macOS) uses targets starting with `screen`, and asks unless a rule allows it.
- Screen content counts as untrusted, like web pages. After a conversation has read it, clicks that look irreversible (Send, Delete, Pay, Submit, Confirm, …) ask first, as do sends, secret use and memory writes.
- **Loops:** the same action on the same unchanged screen is refused after two fruitless tries.
- **Uncertain outcomes:** an irreversible-looking action with no visible effect is flagged, and isn't repeated on the same screen without `again: true`. If the runtime stops in the middle of an action, the resumed turn is told exactly which action may or may not have happened and to look before repeating it.
- `secret("name")` can be typed only if the secret allows the host `desktop` (`bridge secret set name --host desktop`), and is recorded as dots.

**Watching and taking over** (Linux). Bridge's screen panel shows the agent's desktop live on desktop, the browser site and phone (VNC over the runtime's own port).

- Viewing needs a single-use, 30-second ticket from `display.observe`, issued to that Bridge connection.
- The runtime parses everything a viewer sends: keys, pointer and clipboard reach the desktop only while that viewer holds the control lease (**Take Over**). Resizing is never forwarded. Only the connection that took over can hand back.
- While you have control, the agent's screen tools wait (and anything it had planned stops), and it can't take screenshots.
- On **Hand Back**, the agent gets a summary of what you did ("clicked "Billing", typed 12 characters into "Search", pressed Enter"). Typed text is never recorded: it becomes a parameter in the trajectory, so a replay can fill it in later, for example from a secret.
- `desktop.handoff(reason)` asks you to take over (sign-ins, captchas); the "Your turn" card has an **Open screen** button and settles when you hand back.

**Provider-native computer tools.** Set `computer = true` on a model in `runtime.toml` to also give it its provider's own trained tool: Claude's computer toolset (`computer_toolset_20260801`; set `computer = "computer_20251124"` for models that only take the earlier tool) or OpenAI's `computer` tool (batched actions; its safety checks always ask you; OpenAI API only, since the ChatGPT subscription backend refuses it, so there the model uses `desktop.*` through code). Their calls run through `desktop.native`, so the gate, journal, leases, loop rules and budgets are the same as for code.

**Trajectories and selectors.** `desktop.trajectory()` returns the agent's and your steps; `desktop.replay(steps, {params, allowRisky})` repeats them by element description without the model, stopping before irreversible steps unless allowed. `desktop.run(goal, {selector})` works step by step with the agent's model or an external decision model under `[[desktop.selectors]]` speaking `bridge.desktop.select/1` (same fields as the browser's, with `screen` instead of `url`).

`bridge desktop status` shows what's installed and which agents have a desktop; `bridge desktop forget AGENT` clears an agent's desktop home (its apps' settings and sign-ins).

## Learner

A nightly pass (3 am by default) that learns from what agents did, as commits in the memory repository that you approve or take back in Bridge (right panel → Agent → **What it learned**). **Learn now** runs it straight away.

**Skills from repeated steps.** A step (one cell) that succeeded in two conversations, or in three turns, with the same code apart from its strings and numbers becomes a skill:

- The literals that changed become inputs; the parts of a string that never changed stay (``web.fetch(`https://wttr.in/${args.city}?format=3`)``). The agent's model names the skill and its inputs in one small call; without one, the name comes from words the requests shared.
- The skill is `skills/<name>/` with `SKILL.md` (front matter `learned:` with the agent, status, uses and a signature of the step's shape), `skill.js` and `test.json`.
- **Replay test:** before it is proposed, the script runs once with the inputs of its last use, allowed only to read and fetch. Anything else (writing, shell, sending, a step that would ask for approval) fails the test with the reason; you can still approve it.
- Proposed skills stay switched off. **Approve** switches one on: the runtime then suggests it like any skill, and the agent runs it in one step with `skills.run(name, args)` instead of re-deriving the steps. **Dismiss** removes it and never proposes the same step again. **Test again** reruns the test.
- Only steps that do something count: at least two actions (fetching, files, shell, desktop, browser, MCP, …), or one with substantial code around it. Looking around (`help`, snapshots, reading skills) doesn't count, and neither do routines, sub-tasks or steps that already call a skill.

**Memory consolidation.** In each scope (shared, and each agent's own), exact repeats are dropped (keeping the newest), and the agent's model suggests notes that say the same thing; merges are checked (real notes, at least two, no new facts beyond a short margin) and written as one commit per scope, such as "Learner: consolidate shared memory (12 → 9 notes)", with an **Undo** button.

```toml
[learner]
enabled = true     # run every night (Learn now always works)
hour = 3           # local hour
min_repeats = 2    # conversations a step must succeed in
days = 30          # how far back to look
```

RPCs: `learner.list`, `learner.run`, `learner.approve`, `learner.remove`, `learner.test`.

## Importing Hermes and OpenClaw

```sh
bridge import hermes      # ~/.hermes (or $HERMES_HOME, or a folder you name)
bridge import openclaw    # ~/.openclaw
```

| From Hermes                    | Becomes                                         |
| ------------------------------ | ----------------------------------------------- |
| `SOUL.md`                      | the default agent's persona, if it has none yet |
| `profiles/<name>/`             | one agent each, with its persona and memory     |
| `memories/USER.md`             | lines in `user.md`, then saved facts            |
| `memories/MEMORY.md`           | one saved fact per entry                        |
| `skills/**/SKILL.md`           | skills                                          |
| `mcp_servers` in `config.yaml` | `mcp.toml` (local servers marked trusted)       |

OpenClaw maps the same way:

- its agents' workspaces (`IDENTITY.md`, `SOUL.md`, `USER.md`, `MEMORY.md`, daily notes)
- its skills and plugin skills
- `mcp.servers` from `openclaw.json`

- Nothing existing is overwritten, and running an import again adds nothing new.
- Memory and skills land in one commit, so an import can be undone from Settings → Memory → History.
- Hermes and OpenClaw files are only read.
- Hermes scheduled jobs:
  - Script-only jobs become trusted script routines.
  - Script-plus-agent jobs become check watchers.
  - Jobs that delivered to Telegram now deliver to their conversation in Bridge.

## Layout

| Module       | Job                                                                         |
| ------------ | --------------------------------------------------------------------------- |
| `journal`    | Append-only event log (SQLite WAL), blobs with handles, conversation search |
| `engine`     | Turn state machine: steering, cancel, crash resume, budgets                 |
| `context`    | Prompt compiler: stable cached prefix, receipts, cost-based folding, cuts   |
| `project`    | Owner-approved project instruction files from the workspace root            |
| `model`      | OpenAI (Chat Completions and Responses), Anthropic and scripted mock        |
| `cells`      | QuickJS sandbox for model-written JavaScript                                |
| `host`       | Functions cells can call, each routed through the gate and policy           |
| `gate`       | Path scope and protected paths                                              |
| `policy`     | Effect classes, `policy.toml` rules with tests, grants                      |
| `approvals`  | Approval cards and staged sends that cells wait on                          |
| `sandbox`    | Landlock and Seatbelt for `sh` and `py`                                     |
| `checkpoint` | Shadow-git workspace checkpoints and per-step restore, one lock per repo    |
| `plan`       | Plan mode (`/plan`, `/approve`) and the task list                           |
| `secrets`    | Secret vault, placeholders, substitution and scrubbing                      |
| `memory`     | Memory repository, beliefs, FTS5 recall and history                         |
| `skills`     | `SKILL.md` skills: index, suggestions, reading                              |
| `learner`    | Nightly learner: skills from repeated steps, replay tests, consolidation    |
| `apps`       | Installed apps (`.desktop` entries) and app names for `desktop.launch`      |
| `mcp`        | MCP client (stdio and Streamable HTTP) and the connection hub               |
| `mcp_auth`   | OAuth for HTTP MCP servers (discovery, registration, PKCE, refresh)         |
| `import`     | Import from Hermes and OpenClaw                                             |
| `schedule`   | Plain-English and cron schedules, time zones                                |
| `routines`   | Routine files, watches, capsules                                            |
| `scheduler`  | The timer loop, watch checks, script and agent runs, recordings, webhooks   |
| `cdp`        | A small Chrome DevTools Protocol client (WebSocket, sessions, events)       |
| `browser`    | Managed Chromium per agent: snapshots, diffs, actions, the network gate     |
| `browser.js` | The page script: refs, snapshots, actionability, recovery, extraction       |
| `governor`   | Compute governor: per-step model and effort, escalation with reasons        |
| `files`      | Attachments: uploads, model-sized images, PDFs, file names and types        |
| `ui`         | Generative UI: spec checks, datasets, table pages, chart thinning, forms    |
| `desktop`    | Agents' desktops: observation, gated actions, leases, takeover recording    |
| `x11`        | Linux virtual desktop: Xvnc, session bus, window manager, XTEST input       |
| `atspi`      | Accessibility trees over AT-SPI (D-Bus)                                     |
| `screen`     | Frames, changed regions, JPEG, set-of-marks, OCR (tesseract)                |
| `rfb`        | The viewer's VNC stream: input only from the lease holder                   |
| `macos`      | macOS main display: screencapture and Quartz events                         |
| `server`     | Bridge Native Protocol: JSON-RPC over WebSocket with replay                 |

## Test

```sh
cargo test        # unit tests, permission tests, and end-to-end tests that kill -9 the server mid-cell
```
