# Bridge Native: research

Research date: 2026-11-30. Source was read from shallow checkouts. Closed systems and benchmark results come from public documentation and published results, listed under [Sources](#sources).

| System                  | Commit read          | Language   | Size (non-test source)           | Shape                                                                               |
| ----------------------- | -------------------- | ---------- | -------------------------------- | ----------------------------------------------------------------------------------- |
| Hermes Agent            | `4c7beadc`           | Python     | ~1.18M lines                     | One agent core behind CLI, TUI, desktop, web, ACP and 25+ messaging channels        |
| OpenClaw                | `90fcf94fe`          | TypeScript | ~4.1M lines incl. 197 extensions | Gateway + channels + pluggable runtimes (own loop, Codex app-server, CLI backends)  |
| Pi (`pi-mono`)          | `a9ee7a3`            | TypeScript | ~282k lines, 12 packages         | Minimal coding agent, plus durable harness, code mode and live-reload object system |
| Agent Zero              | `a6e41ca`            | Python     | 3.4k files                       | Prompt-driven hierarchical agents in a Docker container                             |
| Codex                   | `39e7013`            | Rust       | 10.6k files                      | Coding agent with OS sandboxes, policy engine, app-server protocol                  |
| goose                   | `c546eaa`            | Rust       | 2.6k files                       | MCP-native desktop and CLI agent                                                    |
| Letta Code              | current `main`       | TypeScript | —                                | Stateful agents with git-backed memory                                              |
| smolagents, browser-use | `474bb33`, `211fd14` | Python     | small                            | Code-as-action agent library, browser agent                                         |
| Grok Bot                | closed source        | —          | —                                | Hosted agent with a per-user cloud computer                                         |

## Measured: fixed tokens per model call

Every call resends the system prompt and tool definitions. Prompt caching makes repeats cheaper, but it doesn't make them free. They still fill the context window, add latency, and cost full price on every cache miss.

| System       | Fixed tokens per call                                                                             | How it was obtained                                                                    |
| ------------ | ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Hermes Agent | **~12,000–12,700** (1,225–1,829 stable + 1,268 skill index + 9,476 for 21 tool schemas)           | Measured: Hermes' own committed snapshot `tests/fixtures/prompt_surface/surfaces.json` |
| OpenClaw     | Up to **~15,000** of workspace files alone (20k chars per file, 60k total by default), plus tools | Documented limits in `docs/concepts/system-prompt.md`; not rendered                    |
| Codex        | **~5,200** base instructions (`models-manager/prompt.md`, 20.9 KB), plus tools                    | File size; not rendered                                                                |
| Agent Zero   | Up to **~4,200** of system prompt files (16.9 KB), plus tool prompts                              | File size; not all files load at once                                                  |
| Pi           | **~1,500** (a one-sentence preamble, short rules, four tools)                                     | Read from `system-prompt.ts`                                                           |

Hermes spends about 450 tokens per tool on JSON schemas. Pi shows that a capable agent can run on a prompt about one eighth that size. The opportunity is **Pi-sized overhead with Hermes-sized capability**.

## Per-system findings

### Hermes Agent

**Strengths**

- It treats prompt caching as an invariant: anything that changes the system prompt waits until the next session. A CI snapshot (`prompt_surface`) blocks unreviewed growth of the prompt or `tools[]`.
- A "footprint ladder" keeps the core small: extend existing code → CLI + skill → gated tool → plugin → MCP → new core tool.
- It already has deferred tools (`tool_search`, `tool_describe`, `tool_call`).
- Computer use runs in the background through cua-driver. It uses accessibility trees and Set-of-Marks indices, refuses clicks on stale indices, and offers `capture_after` to save a round trip.
- Bot Screen uses an Xvfb/VNC display with a human/agent lease and an RFB input filter. Bridge already integrates this.

**Weaknesses**

- About 1.18M lines of Python. Profile-scope leaks need custom lint rules (HX002–HX012) because one process serves many profiles through globals and environment variables.
- About 12k tokens of fixed overhead on every call (measured above).
- The skill index tells the model to "err on the side of loading" any partially relevant skill. That trades tokens for recall on every turn.
- Memory is injected into every turn under a character cap.
- A forked "background review" agent replays the conversation on nudge intervals to decide what to save. These are extra model calls while you're actively using it.
- There are about 30 `approval_*.py` modules for pattern-matching shell commands. Safety is built by parsing strings, not by containing effects.

### OpenClaw

**Strengths**

- The best memory design in the field (`docs/concepts/memory-architecture.md`):
  - Tiers: instructions, curated core (`MEMORY.md`/`USER.md`), episodic daily notes, prospective standing intents, and a review file.
  - **Provenance** on every entry: owner, agent, untrusted or system.
  - Cron, heartbeat and sub-agent sessions can't produce durable memories.
  - **Recall-loop prevention**: recalled text is never re-extracted as a new memory.
  - Consolidation ("dreaming") runs off the reply path.
  - Memory failures never block a reply.
- Pluggable runtimes: its own loop, the Codex app-server, or CLI backends.

**Weaknesses**

- About 4.1M lines of TypeScript and 197 extensions. A very large surface to secure and maintain.
- Workspace files are injected up to 60k characters by default.
- The heartbeat runs a full agent turn every 30 minutes once enabled, whether or not anything changed.
- Its own production audit, quoted in its docs, found that most auto-captured memories were restated runtime instructions, heartbeat noise and recall loops. Write-time curation is the hard problem.

### Pi

**Strengths**

- A minimal prompt with four tools (read, bash, edit, write).
- System prompt sections are **diffed and patched** instead of rebuilt, which keeps the cached prefix intact.
- `pi-codemode`: model-written JavaScript runs in a QuickJS/WASM sandbox. Nested tool calls never enter the model's context; only printed output does.
- `pi-durable`: turns, tool calls and state are committed to storage _before_ anything is shown. A crashed process resumes, and an in-flight model request is retried.
- `chord`: plugins reload live while state and running work survive.

**Weaknesses**

- Coding-focused. Memory, scheduling and computer use are left to extensions.
- `durable` and `chord` are marked experimental.

### Agent Zero

**Strengths**

- The whole prompt is editable Markdown.
- Hierarchical superior/subordinate agents.
- A Docker-isolated execution environment.
- A plugin can change the agent's own behaviour rules (`_behavior_adjustment`).

**Weaknesses**

- Ending a loop requires an explicit `response` tool call with `break_loop`. Free text is treated as thinking and the loop keeps going, which costs calls when a model just answers.
- Prompt-heavy, and depends on LiteLLM.

### Codex

**Strengths**

- Real OS sandboxes: Linux (bubblewrap/Landlock), macOS Seatbelt, and a Windows sandbox service.
- `execpolicy`: Starlark prefix rules whose `match`/`not_match` examples are **validated at load time**, so policies carry their own tests.
- **Guardian**: a model-based risk reviewer with explicit rules on which evidence is trusted (user/developer messages, `AGENTS.md`) and which isn't (tool output, skills, plugin text).
- A two-phase memory pipeline that runs in the background at session start: it extracts per-session memories, then consolidates them. Sub-agent sessions are skipped.
- V8 code mode, and an agent message board for multi-agent work.

**Weaknesses**

- Coding-centric. About 5k tokens of base instructions.
- Memory consolidates only when a session starts.

### goose

- MCP-native from the start.
- It **removed its Lead/Worker mode**, and later the Planning Mode that replaced it. A fixed rule like "strong model plans, cheap model executes for N turns" didn't hold up.

**Lesson:** model routing has to respond to signals as the task runs, not follow a fixed schedule.

### Letta Code

- Memory is a **git repository**. Root Markdown files compile into the system prompt, and subdirectories are deferred memory with `MEMORY.md` indexes.
- A pre-commit hook enforces size caps: 65,536 characters of core memory and 20,000 per file by default.
- Edits apply only to _later_ prompts, which keeps them cache-safe.
- Its guidance: rewrite principles instead of appending a log.

**Weakness:** the default core cap allows around 16k tokens in every prompt.

### smolagents and browser-use

- CodeAct-style agents, which write code as their actions, take about **30% fewer steps** than JSON tool calling in the cited study.
- browser-use has moved to the same model: the model writes Python cells in a persistent REPL against a helper library.

### Grok Bot (closed; from xAI's docs)

**Strengths**

- A persistent per-user cloud computer that keeps working when your devices are closed.
- Connected apps are preferred over driving the browser.
- **Credentials never enter model context.** Logins come from Vault or 1Password, or through a secure form.
- Hands sign-in, passkeys and CAPTCHAs back to the user.
- Routines run on schedules or events (Slack, GitHub, email, webhooks).
- **Skills can be taught by demonstration** (up to 10 minutes of browser activity).

**Weaknesses**

- Bots share sessions, files and logins, so there's no security boundary between them.
- Memory is opaque, with no inspection screen.
- Approvals rely on a model-based reviewer.
- No model choice, and usage-pool pricing makes cost hard to predict.

### Cua Driver (evaluated for day 9)

[Cua Driver](https://github.com/trycua/cua) (MIT, Rust) drives apps on macOS (14+), Windows and, with limits, Linux. It reads accessibility trees (AX, UIA, AT-SPI), clicks by element token or pixel, and on macOS works in the background without moving your pointer or changing focus. It's used through a CLI or an MCP server (`cua-driver mcp`), and each response reports whether an action was confirmed.

- **Fit for Bridge Native's Linux desktop: no.** It drives the shared user session (one screen and keyboard for everyone; Hyprland and KDE are experimental). It has no isolated display, no VNC stream for Bridge's viewer, and no control lease. Those are the core of the Linux design, so that part uses TigerVNC's Xvnc, AT-SPI over D-Bus (`zbus`) and XTEST (`x11rb`), all in-process except Xvnc.
- **Fit for macOS: yes, as an add-on.** Its background, accessibility-first control is exactly what macOS lacks in version 1, which uses the main display with screenshots and Quartz events. It plugs in through the existing MCP client (`bridge mcp add cua -- cua-driver mcp`), so its tools go through the `tool` effect class, taint and approvals with no new code. A built-in adapter can follow once its tool schemas settle; permissions belong to its app bundle (`com.trycua.driver`), which the runtime can't grant itself.

## Where the field is converging

1. **Code as the action format.**
   - Implementations: Pi code mode, Codex code mode, the browser-use REPL, smolagents, Hermes `execute_code`.
   - Evidence:
     - About 30% fewer steps (smolagents' cited study).
     - Anthropic's programmatic tool calling: 24–37% fewer tokens in reported tests.
     - Tool search: about 85% fewer tool-definition tokens.
2. **Files plus background curation for memory.** OpenClaw dreaming, the Codex two-phase pipeline, Letta's git memory, Hermes' background review.
3. **Cache-preserving prompt discipline.** Hermes' invariant, Pi's section patches, Letta's apply-next-prompt rule.
4. **Model-based safety review.** Codex Guardian and Grok Auto Review.
5. **The harness matters as much as the model.**
   - Terminal-Bench 2.0 entries using the same model (Claude Opus 4.6) range from 76.4% to 84.3% depending on the harness.
   - The top entry is about 84.7%.
6. **Self-improvement works but needs guardrails.**
   - Darwin Gödel Machine took its own coding agent from 20% to 50% on SWE-bench by rewriting it, keeping an archive of variants.
   - Meta-Harness gains shrank when rerun on GAIA2.
   - Selection on the same tasks it is scored on inflates results.

## What nobody does well yet

These gaps define where Bridge Native can be fundamentally better:

1. **Paying only when something changes.**
   - Schedulers and heartbeats wake a full agent turn on a timer.
   - Recurring tasks cost the same tokens on run 100 as on run 1.
2. **Context as a managed resource.**
   - Everyone summarises when a threshold is hit. Nobody decides _when_ to compact by comparing what carrying the context costs against what rewriting the cache costs.
   - Few keep tool outputs outside the context with retrievable handles.
3. **Containing effects instead of asking permission.**
   - Safety today means pattern-matching commands or having a model review actions.
   - Nobody stages side effects so they can be undone, or tracks whether untrusted data flows into outgoing actions.
4. **Memory measured by usefulness.**
   - Research shows recall benchmarks are near-saturated. Retrieved memories can quietly hurt a task, and how relevant a memory looks doesn't predict whether it helps.
   - No harness tracks whether a memory actually helped.
5. **Learning that is tested and reversible.**
   - Skills and memories are edited by the model with no tests, no regression check and no rollback path.
6. **UI that doesn't cost tokens.**
   - Generated HTML for a chart can cost thousands of tokens and carries its data through the model.
   - MCP Apps standardises sandboxed UI, but nobody binds UI to data the model never had to read.
7. **Routing that learns from the user's own outcomes.** Grok hides model choice; goose's fixed split was removed.

## Interoperability standards to adopt

| Standard          | Layer                 | Status (Nov 2026)                                                                                                                      |
| ----------------- | --------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| MCP               | Tools and context     | De facto standard; **MCP Apps** (`ui://` HTML in sandboxed iframes, JSON-RPC bridge) became the first official extension on 2026-01-26 |
| ACP (Zed)         | Client ↔ coding agent | 30–50 agents including Claude Code, Codex, Gemini CLI; JSON-RPC over stdio                                                             |
| A2A               | Agent ↔ agent         | Linux Foundation; IBM's older "ACP" merged into it                                                                                     |
| Bridge (existing) | Bridge ↔ runtimes     | Hermes JSON-RPC over WebSocket, A2A, OpenAI-compatible                                                                                 |

## Benchmark landscape

All figures are as published, not independently verified.

- **Terminal-Bench 2.0:** top about 84.7%. Same-model harness spread is about 8 points.
- **OSWorld-Verified:**
  - Reported top results are 85–90%, from aggregators; check against the official board.
  - Human baseline is 72.4%.
  - The harder OSWorld 2.0 tops out around 44% on strict completion.
- **Memory:**
  - LoCoMo and LongMemEval are near-saturated by vendor claims.
  - Newer suites (MemoryArena, LongMemEval-V2, MERIT) measure whether memory changes task outcomes.
  - Scores drop to 40–60% on MemoryArena.
- **Prompt injection:** AgentDojo measures utility under attack and the attack success rate.

## Sources

- Hermes Agent: https://github.com/NousResearch/hermes-agent
- OpenClaw: https://github.com/openclaw/openclaw
- Pi: https://github.com/badlogic/pi-mono
- Agent Zero: https://github.com/agent0ai/agent-zero
- Codex: https://github.com/openai/codex
- goose: https://github.com/block/goose (Lead/Worker removal notice: `documentation/blog/2025-08-11-llm-tag-team-lead-worker-model`)
- Letta Code: https://github.com/letta-ai/letta-code
- smolagents: https://github.com/huggingface/smolagents
- browser-use: https://github.com/browser-use/browser-use
- Grok Bot docs: https://docs.x.ai/grok-bot/overview, https://docs.x.ai/grok-bot/computer-and-apps, https://docs.x.ai/grok-bot/approvals-security-and-privacy
- Anthropic, advanced tool use: https://www.anthropic.com/engineering/advanced-tool-use
- Programmatic tool calling: https://platform.claude.com/docs/en/agents-and-tools/tool-use/programmatic-tool-calling
- MCP Apps: https://modelcontextprotocol.io/seps/1865-mcp-apps-interactive-user-interfaces-for-mcp, https://github.com/modelcontextprotocol/ext-apps
- ACP: https://zed.dev/acp
- Terminal-Bench: https://www.tbench.ai/?version=2.0
- Synthesized harnesses (same-model spread): https://arxiv.org/html/2604.20801
- OSWorld leaderboards: https://presenc.ai/research/osworld-computer-use-leaderboard-2026, https://www.pointer.ai/blog/sota
- Darwin Gödel Machine: https://arxiv.org/abs/2505.22954
- Meta-Harness: https://arxiv.org/abs/2603.28052; GAIA2 rerun in AutoSaddler: https://arxiv.org/pdf/2608.23041
- Memory evaluation: https://arxiv.org/pdf/2609.05441 (MERIT), https://neurips.cc/virtual/2026/165606 (memory transfer), https://mem0.ai/library/agent-memory/ai-memory-benchmarks-in-2026
- CodeAct: https://huggingface.co/papers/2402.01030
