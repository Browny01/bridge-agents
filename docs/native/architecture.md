# Bridge Native: architecture

Bridge Native is an open-source agent runtime that Bridge connects to as a first-class platform, next to Hermes, OpenClaw and the rest. It is one small daemon. It can run on your laptop, a home server or a VPS, and Bridge Desktop, Bridge Mobile and the browser site all talk to it over the same protocol.

The design starts from the evidence in [research.md](research.md). The aim is not more features than Hermes or OpenClaw. The aim is a different foundation, where the default is that **code decides and the model judges**.

## 1. Principles

1. **Code decides, the model judges.** Anything a deterministic program can do correctly, it does:
   - when to compact context
   - when a schedule fires or a watched value changes
   - which files matter for a project
   - whether an action is allowed
   - how a known procedure is replayed

   The model is used only where language or judgement is needed.

2. **Pay only when something changes.** An idle agent costs zero tokens. A recurring task that has worked before replays without the model, and calls it only when something unexpected happens.
3. **The prompt is compiled, not accumulated.** The context sent to the model is a view computed from an event journal, under a token budget, with a cache-aware layout. It is not an ever-growing chat log.
4. **Effects are transactions.** Side effects are staged, classified by whether they can be undone, and committed by policy. Reversible work runs freely inside snapshots. Irreversible work needs a capability or a person.
5. **Everything is inspectable and reversible.** State is either an event in the journal or a file in a git repository. Memory, skills, policies and learned changes all have history, diffs and revert.
6. **A small kernel, capabilities at the edge.** The kernel has eight parts (§3). Everything else is a skill, an MCP server, a plugin or a connector.
7. **Measure every step.** Every model call, action and outcome is recorded with tokens, cost, latency and result. Routing, learning and benchmarks all read the same numbers.

## 2. Conventions challenged

| Convention                                                          | What goes wrong                                                                  | Bridge Native                                                                                                                                                                  |
| ------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| The agent is a `while` loop around chat completion                  | State lives in memory, so a crash loses work; replays aren't possible            | An event-sourced state machine. Every step is committed before it is shown, so it can resume after a crash and be replayed exactly                                             |
| Context is the growing transcript, summarised at a threshold        | Summaries lose detail; the threshold ignores cost; long contexts degrade quality | A **context compiler** builds each prompt from the journal. Tool outputs stay outside the prompt behind handles. Compaction is timed by comparing carry cost with rewrite cost |
| Tools are JSON schemas sent every call (~450 tokens each in Hermes) | Fixed overhead grows with every tool; many round trips                           | **Code cells**: one `run` action and a compact TypeScript-style API index. Intermediate data stays in the sandbox                                                              |
| A bigger system prompt makes a smarter agent                        | Instructions compete; tokens are spent on rarely relevant text                   | About 2k fixed tokens. Behaviour lives in deterministic kernel code and skills loaded on demand                                                                                |
| Scheduled agents run a full turn on a timer                         | Idle agents burn tokens; recurring work costs the same every time                | **Watchers** are code. **Compiled routines** replay without the model                                                                                                          |
| Safety means asking permission, or a model reviewing commands       | Approval fatigue; string matching misses things; reviewers can be manipulated    | **Capabilities, snapshots, an outbox and taint tracking.** Reversible work is free; irreversible work is gated by data flow, not by command text                               |
| Memory is text injected into every turn                             | Pollution, recall loops, tokens on every call; memories can quietly hurt         | **Beliefs with provenance and a measured usefulness score.** A small core in the cached prefix; everything else prefetched by code                                             |
| One model per agent                                                 | Overpays on easy steps, underpowers hard ones                                    | **Per-step compute governor** that escalates on observed failure signals and learns from your outcomes                                                                         |
| Self-improvement means the model edits its own prompt               | Untested, unversioned changes; drift                                             | **Tested, versioned, canaried and reversible proposals.** The safety layers are locked                                                                                         |
| Generated UI is HTML written by the model                           | Thousands of tokens; data has to pass through the model                          | A **declarative UI spec bound to data handles.** Bridge renders it and the data never enters the context                                                                       |

## 3. System overview

```text
 Bridge Desktop / Mobile / Web            Editors (ACP)    Other agents (A2A)    MCP clients
          │  Bridge Native Protocol (JSON-RPC over WebSocket, seq-numbered events)
          ▼
┌────────────────────────────────────────── bridge-native (one binary) ─────────────────────────┐
│  Protocol server ── sessions, replay from seq, approvals, UI data, computer display stream     │
│                                                                                                │
│  ┌──────────────┐   ┌─────────────────┐   ┌───────────────┐   ┌──────────────────────────────┐ │
│  │ Turn engine  │──▶│ Context compiler │──▶│ Compute       │──▶│ Model adapters (Anthropic,   │ │
│  │ (state       │   │ (views, folding, │   │ governor      │   │ OpenAI, Gemini, OpenAI-compat│ │
│  │  machine)    │   │  prefetch)       │   │ (route, budget)│   │ Ollama, LM Studio, llama.cpp)│ │
│  └──────┬───────┘   └─────────────────┘   └───────────────┘   └──────────────────────────────┘ │
│         │ actions (code cells / native tools)                                                  │
│         ▼                                                                                      │
│  ┌──────────────┐   ┌────────────────────────────────────────────────────────────────────────┐ │
│  │ Cell sandbox │──▶│ EFFECT GATE: capabilities · budgets · taint · reversibility · outbox  │ │
│  │ (QuickJS)    │   └───────┬───────────┬────────────┬────────────┬────────────┬─────────────┘ │
│  └──────────────┘           ▼           ▼            ▼            ▼            ▼               │
│                      OS sandbox   Computer &    Connectors   Peer agents   UI renderer          │
│                      (fs, shell)  browser       (MCP)        (A2A, ACP,    (spec + data         │
│                      + snapshots  drivers                     Bridge)       handles)            │
│                                                                                                │
│  Journal (SQLite WAL + content-addressed blobs) ◀── every step, cost and outcome               │
│  Agent homes (git): persona, user model, memory, skills, routines, policies                    │
│  Scheduler & watchers (zero-token triggers)      Learner (offline, batch, tested, reversible)  │
└────────────────────────────────────────────────────────────────────────────────────────────────┘
```

The eight kernel parts:

1. Journal
2. Turn engine
3. Context compiler
4. Compute governor
5. Effect gate
6. Scheduler
7. Learner
8. Protocol server

Cells, drivers, connectors and the UI spec are capabilities behind the gate.

## 4. Components

### 4.1 Journal

- An append-only event log in SQLite (WAL mode). It records:
  - user messages
  - model requests and responses, with token usage, price and cache hits
  - cell executions
  - effects and their commit state
  - approvals
  - UI events
  - outcomes
- Large values (tool output, screenshots, page snapshots) go to a content-addressed blob store. The journal holds their hashes. A **handle** such as `h:3f2a91` is a stable reference the model can expand later.
- **Commit before show** (from Pi durable). A step is visible to clients only after it is written.
  - After a crash, the turn engine resumes from the last committed step.
  - An in-flight model call counts as a failed attempt and is retried.
  - An external effect is never repeated, because idempotency keys live in the outbox.
- Clients subscribe from a sequence number and get exact replay after a reconnect. This closes the Hermes gap Bridge records today: no automatic event replay.

### 4.2 Turn engine

- A state machine with explicit states: `waiting` → `calling` → `acting` → `observing` → `waiting`, plus `blocked(approval|budget|takeover)` and `done`.
- Steering messages from the user are queued and applied at the next safe point, after the current action finishes, as a first-class event rather than prose markers.
- Turns end when the model replies without an action. No mandatory "response tool" is needed, which avoids Agent Zero's extra calls.
- **Model calls ride out a provider's bad moments.**
  - All calls share one warm connection pool, which saves a TLS handshake per step (about 0.2 s to a distant provider).
  - Connection failures, rate limits (429) and overload (5xx, 529) are tried again up to 3 more times. The wait is the provider's `retry-after`, else 1, 2 and 4 s. Nothing has streamed yet, so a retry is invisible.
  - A request the provider rejects (400, 401) fails at once. A stream that goes quiet for 3 minutes ends the turn with an error instead of hanging it.
- **Verification is part of finishing.**
  - When a task has a checkable result (tests, a file, a page state, a sent draft), the engine asks the model for a check, or runs a skill's built-in check, before marking it done.
  - A failed check is a signal to the compute governor (§4.4).

### 4.3 Context compiler

The prompt is rebuilt from the journal for each call, in four layers:

```text
[1] Stable prefix        cached across sessions of this agent           target ≤ 1,600 tokens
    kernel rules (~350) · action API index (~250) · persona + user model (≤ 600) · environment (~100)
[2] Episode memory       cached within the session, rewritten only at folds
    folded receipts of earlier work · task plan and state
[3] Live tail            append-only
    recent turns · action receipts with handles
[4] Turn notes           attached to the newest message only            target ≤ 300 tokens
    prefetched memory hits · suggested skills · what changed since last turn
```

**Receipts instead of transcripts.**

- A finished action is stored in full in the journal but shown to the model as a one-line receipt, for example:
  - `sh("npm test") → exit 1, 3 failures in auth.spec.ts [h:91bc]`
  - `fs.read("src/a.ts") → 240 lines [h:3f2a]`
- The model calls `expand(h)` to see the full output, or prints only the slice it needs from inside a cell.
- This compression can be undone, and it needs no model call.

**Cost-optimal folding.** Folding older history into receipts and a short state summary rewrites part of the cached prefix. It is worth doing only when the savings outweigh the rewrite. The compiler folds when:

```text
(P − S) · r · n  >  (S + R) · w  [+ summary cost, if a model summary is needed]

P = foldable tokens    S = tokens after folding    R = tail that must be re-cached
r = cache-read price   w = cache-write price        n = expected remaining calls
```

Worked example at Anthropic-style pricing (r = 0.1×, w = 1.25× base input), with P = 50k, S = 3k and R = 10k: folding pays off once at least 4 more calls are expected. `n` is estimated from the task plan and the step history of similar past tasks.

There is also a hard **quality ceiling**: a working-set cap (default 48k tokens, set per model from evals). Long contexts lose accuracy even when the window is much larger.

- When the prompt is still over the cap after folding, the compiler leaves out the oldest whole turns, so the rest fits in half the cap. The current turn always stays.
- A `context.omitted` event records the cut, how many turns are out, and the user's last eight requests from them. That list leads the first kept message, so the agent can pick threads back up without a summarising model call.
- Cutting to half the cap means the cache prefix is rewritten rarely, not every step.
- Each step reads only events newer than the last step. The working set bounds the rest of the per-step work.

**Prefetch by code, not by the model.**

- Before each call, the compiler extracts the entities in the newest message and the active task: files, people, projects, URLs and dates.
- It queries memory and the world index (§4.6), and attaches at most a few high-scoring hits as turn notes.
- A hit must plainly share the topic: the note has at least half of the message's meaningful words, or the message has at least half of the note's subject. Everyday verbs ("open", "run", "check") don't count. Skill suggestions follow the same rule, by name and description. A ranked search alone matched long notes to almost any message; on a real home this rule cut memory notes from 39 of 41 messages to 5 (95% fewer tokens) and skill suggestions by half.
- This costs no model call. Every hit is logged so the learner can measure whether it helped.

**Cache discipline.**

- Layer 1 is byte-identical across sessions of the same agent, so new sessions start with a cache hit.
- Changes to persona, memory or skills apply at the next session or the next fold, never mid-prefix. Pi's section patches handle the exceptions.
- Local models benefit too: llama.cpp and Ollama reuse matching prefixes.

### 4.4 Compute governor

The governor chooses a model, a reasoning effort and an action format for **each step**, inside hard budgets.

**Budgets are enforced, not suggested.**

- Limits apply per step, task, agent, day and month, in money, tokens and wall time.
- Before every call, the governor computes the worst-case cost: input tokens × price + max output × price. It refuses the call if that would cross a cap, and sets the session to `blocked(budget)` with a one-tap raise in Bridge.

**Routing by signals.**

1. **Start** at the cheapest tier predicted to meet your quality floor for this kind of task. The prediction comes from a nearest-neighbour match against your past tasks with known outcomes and costs, seeded from public benchmark priors.
2. **Escalate** model or effort on observed signals:
   - failed verification
   - repeated or looping actions
   - tool error streaks
   - a user correction
   - low agreement between two cheap attempts, for tasks marked high-stakes
   - a plan that grows beyond the estimate
3. **Consult** a stronger model only at decision points (plan, review, stuck), then return to the cheaper tier for execution. Unlike goose's removed Lead/Worker mode, this is triggered by signals and checked by verification, not by a fixed turn count.
4. **Learn** a contextual bandit per user. Reward = verified success − λ × cost, where λ comes from the quality-vs-cost dial you set. Routing improves with use and stays explainable: "Chose a small model: 14 similar tasks, 93% success".

**Action format adapts to the model.**

- Strong models use code cells.
- Small local models that write unreliable code get a direct mode: the five most likely functions exposed as JSON schemas.
- The choice comes from per-model evals, not assumptions.

### 4.5 Actions: code cells

The model gets one `run(code)` tool and a compact API index written as TypeScript signatures, about 10–15 tokens per function:

```ts
fs.read(path, {lines?}): string        fs.edit(path, old, new): Diff     fs.find(glob): string[]
sh(cmd, {cwd?, timeout?}): {code, out} web.search(q): Hit[]              web.fetch(url): Page
browser.*  desktop.*  mail.*  cal.*  ui.show(spec)  mem.recall(q)  skill.load(name)
agent.ask(name, task)  agent.spawn(capsule)  ask(question, choices?)  expand(handle)  help("ns.fn")
```

- **Namespaces load lazily.** MCP servers and connectors appear as `gmail.*` or `linear.*` by name only. `help("gmail.send")` returns the signature on first use. This is tool search done inside code.
- **The model sees only what it prints.** A cell can call ten tools, filter 10,000 rows and print three lines. Values that are too large come back as handles with a short preview.
- Cells run in **QuickJS** (embedded through `rquickjs`):
  - about 1 MB, and starts in under a millisecond
  - memory and time limits
  - no ambient authority: every capability is a host function that goes through the effect gate
- Python, for data work, is an _effect_ (`py(code)`): a sandboxed subprocess managed by `uv`, not part of the kernel.
- **Provider-native tools are kept where models were trained on them.** For example, Claude's computer and text-editor tools, or OpenAI's computer-use tool. They are enabled per model profile because trained schemas beat any custom format.

### 4.6 Memory and the world model

Agent memory is a **git repository per agent** (from Letta), with **provenance and admission rules** (from OpenClaw), plus one thing nobody has: **a usefulness score**.

```text
agents/<id>/
  persona.md            who the agent is (written by you)
  user.md               principles about you, shared across your agents (≤ 600 tokens, budget-enforced)
  memory/               beliefs: one Markdown file per subject, with front-matter
  skills/<name>/        SKILL.md · script.ts (optional compiled procedure) · tests/
  routines/*.toml       schedules and watchers
  policy/*.policy       capabilities and autonomy rules (with tests)
```

**Beliefs, not notes.**

- Each memory has:
  - a claim
  - provenance (owner, agent, untrusted or system)
  - evidence (journal links)
  - observed time and a supersession key
  - confidence
  - `uses` and `helped` counters
- Untrusted-origin content (web, email, other agents) can't become a belief without owner confirmation, or corroboration from a trusted source.

**Usefulness tracking.**

- When a recalled memory appears in turn notes, the journal records whether the step that followed used it (by reference or by matching content) and whether the task succeeded.
- Memories that are recalled but never help decay out of prefetch.
- Memories that prove valuable become candidates for `user.md` or a skill.
- This turns "relevance looks high" into "it actually helped", the gap the 2026 memory-transfer research points at.

**Where memory is written.**

- Never on the reply path, and never by a forked agent after every turn.
- The learner (§4.10) consolidates in a batch, using provider batch APIs where they are available.
- Only interactive sessions with verified outcomes feed it. Routine runs, sub-agents and recalled text don't (OpenClaw's rules).

**The world model is built by indexers, not the model.**

- Deterministic indexers keep a small graph of:
  - projects and repositories, with their languages and their build, test and run commands detected from manifests
  - machines
  - accounts and connected apps
  - people and contacts
  - recent activity: git commits, calendar, focused project in Bridge
- From it, the compiler adds a **situation line**: what you're working on, what changed and what's due. This costs no model call.

**Retrieval.**

- SQLite FTS5 (BM25) plus optional small local embeddings (`sqlite-vec`), reranked by recency, provenance, usefulness and entity overlap.
- No vector database server.

### 4.7 Effect gate and sandbox

Every capability call from a cell passes through one gate. The gate checks, in order:

1. **Capability:** is this agent allowed this resource (paths, domains, apps, connector scopes, peer agents)?
2. **Budget:** money, tokens, CPU, memory, wall time, concurrency.
3. **Taint:** does any argument come from untrusted data?
4. **Reversibility class.**
5. **Autonomy rule** for that class.

| Effect class          | Examples                                                             | Default autonomy                                                                                            |
| --------------------- | -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Read                  | read files in scope, fetch an allowed page, search                   | Allowed                                                                                                     |
| Local reversible      | edit files, run builds, install into a project sandbox               | Allowed inside a snapshot (Btrfs/APFS snapshot, overlay or git checkpoint); one-tap undo in Bridge          |
| External reversible   | create a draft, add a tentative calendar hold, open a PR as draft    | Allowed; listed in the activity feed                                                                        |
| External irreversible | send email or messages, publish, delete remotely, purchase, transfer | Staged in the **outbox**: ask, or auto-commit after an undo window (for example 60 s) if your policy allows |
| Forbidden             | outside granted scope, secret export, policy violations              | Refused, with the reason                                                                                    |

**Taint tracking.**

- Today taint is per conversation. Once it reads untrusted content (web pages, search results, untrusted MCP servers, other agents' replies), sends, secrets, memory writes, tools, routines and sub-agents need approval, and so do irreversible screen actions and shell commands that can't be cut off from the network.
- Reading more of the web stays allowed, since that is the point of browsing. The known gap: an injected page could ask the agent to put private data in a GET address. Value-level taint labels inside the cell runtime (CaMeL-style data flow) close it after 1.0.
- Code cells make data flow visible, which JSON tool calling doesn't.

**Addresses on this computer or network are opt-in.**

- Fetching a private, loopback, link-local (cloud metadata) or `.local` address asks first, or needs a `fetch` rule in policy.toml.
- The same holds wherever a request could slip past the check:
  - Redirects are followed only where a direct request could go without asking. A public page can't bounce a fetch to `127.0.0.1` or the router, and a redirect never reaches the runtime itself or a denied address.
  - A public host name that resolves to a local address is asked about like one, and connections check the address again when they are made, which stops DNS rebinding.
  - Requests that carry secrets don't follow redirects, so the secret reaches only the host it is for.
  - Routine page watches run with no one to ask, so a local address needs a policy rule.

**Secrets never enter context.**

- `secret("github")` returns an opaque reference.
- The gate substitutes the real value only inside an approved effect (an HTTP header, a form fill, a CLI env var) and scrubs it from all output.
- Sign-in, 2FA, passkeys and CAPTCHAs are handed to you through Bridge (§4.8 takeover).

**OS sandboxes.**

- Linux: Landlock + seccomp, or bubblewrap.
- macOS: Seatbelt profiles.
- Windows: AppContainer / Job Objects (later phase).
- Resource limits: cgroups on Linux, rlimits elsewhere.

**Policies are files with tests** (from Codex `execpolicy`).

- Example: `allow fs.write in ~/code/**`, `ask mail.send to *`, `forbid sh "rm -rf /"`.
- Each rule carries `match`/`not_match` examples that are checked when the policy loads.
- Bridge edits them through Settings.

### 4.8 Computer use and browser

**A perception ladder.** Use the cheapest representation that works, and escalate only when it doesn't:

| Rung | Interface                                                                                                                            | Cost per observation                                                       |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- |
| 0    | Connector API or CLI (Gmail API, `gh`, calendar)                                                                                     | ~0 visual tokens                                                           |
| 1    | Structured UI: browser DOM + accessibility tree over CDP; desktop accessibility (AT-SPI, macOS AX, Windows UIA) with element indices | Hundreds of tokens; **diffs after the first snapshot**                     |
| 2    | Vision: Set-of-Marks screenshot, changed regions only, OCR text layer                                                                | Thousands; used when structure is missing (canvas, games, remote desktops) |

**Observation diffs.** After an action, the model receives what changed (new dialog, field value, navigation) instead of a fresh full snapshot.

**Background displays.**

- The agent works on its own virtual display:
  - Linux: Xvfb or headless wlroots
  - macOS: a virtual display, or a separate user session where possible
  - Windows: a separate desktop session
- So it never fights you for the mouse.
- The display streams to Bridge's existing viewer over RFB. The lease rules Bridge already follows (Take Over, Hand Back, view-only enforced on the server) carry over unchanged.

**Browser.**

- A managed Chromium profile per agent, driven over CDP directly (no Node or Playwright dependency in the kernel).
- Logged-in sessions are scoped per agent. Unlike Grok Bot, agents don't share logins unless you grant it.

**Trajectory compilation ("muscle memory").**

1. A successful run of a procedure is compiled into a deterministic script: selectors, expected-state assertions, and parameters lifted from the task.
2. The script is saved as a skill with a test.
3. Next time, the runtime replays it **without the model**, checking each assertion.
4. On a mismatch (a redesigned page, a new dialog), it calls the model only for the divergent step, patches the script, and records the fix.

Recurring browser and desktop work drops to near-zero tokens after the first success.

**Teach by takeover.**

- When you take over the agent's screen, Bridge can record your actions as a trajectory: events, element targets and before/after state.
- On Hand Back, the agent receives a compact summary of what you did ("you opened Billing → Invoices and exported March"), not a pile of screenshots.
- You can save the recording as a skill. This generalises Grok Bot's "teach by demonstration" to the desktop, and ties it to compilation.

### 4.9 Scheduler and watchers

**Triggers are code:**

- cron and one-shot times
- file changes
- webhooks
- IMAP or connector events
- RSS or web-page diffs
- calendar events
- other agents' outputs
- conditions over any of these, written as small cell expressions (`price < 900 && in_stock`)

Watchers run without the model. When a trigger fires, the scheduler starts a turn with a **capsule**: the routine's instructions, the triggering data (as handles) and its budget. The turn has no conversation history.

**Routines compile** the same way trajectories do. A routine that succeeded becomes a script. Later runs are code with checkpoints, and the model is consulted only on divergence or when the routine explicitly asks for a judgement (for example "summarise these 3 new emails").

**Background approvals** reach Bridge Mobile as push notifications that you can act on. They expire per policy: the default is 30 minutes, after which the routine pauses safely.

### 4.10 Learner: an evolving harness, safely

The learner runs **offline**, usually overnight, inside its own budget, on the cheapest adequate model, using batch APIs (about 50% cheaper) where available.

1. **Consolidate memory:** extract beliefs from verified interactive sessions, merge duplicates, apply supersession, decay unhelpful memories.
2. **Mine skills:** cluster repeated, verified trajectories. Propose a skill: `SKILL.md`, an optional compiled script, and a **test built from the real trajectory**.
3. **Diagnose failures:** for failed or corrected tasks, propose a fix. That can be a skill patch, a routing prior, a policy suggestion or a prompt-fragment change.
4. **Propose infrastructure changes:**
   - For the harness itself (kernel code, drivers, the compiler), the learner writes an issue or a branch with a patch and benchmark evidence.
   - These are **never auto-applied**. You review them like any PR.

**Promotion pipeline** for skills, memory structure, routing priors and prompt fragments:

```text
proposal → its own tests pass → personal replay suite: no regression (pass^k) and cost not worse
        → canary (used on a share of matching live tasks, compared with the incumbent)
        → promoted (git commit) → auto-rollback if live failure rate rises
```

- The **personal replay suite** is built from your journal: past tasks with verified outcomes, replayed against fixtures and snapshots.
- Everything is a commit in the agent home.
- Bridge's Evolution screen shows proposals, evidence, diffs, and revert buttons.

**Locked layers.** The learner can't modify:

- the effect gate
- policies, budgets and autonomy rules
- the evaluator and replay suite
- itself

Self-modifying agents have been reported to game their own evaluations (noted in the Darwin Gödel Machine work). The fix is structural: the judge is out of reach.

### 4.11 Generative UI in conversations

Agents call `ui.show(spec)` with a compact declarative spec. Bridge renders it with built-in components:

- text and Markdown, metric, table, chart, diagram (Mermaid)
- form, list or board, timeline, map
- code and diff, image or gallery
- layout: row, column, grid, tabs

```ts
ui.show({
  kind: 'chart',
  type: 'line',
  x: 'date',
  y: 'revenue',
  data: rows /* sandbox value → becomes handle h:7c1e, never printed */,
});
```

- **Data binds to handles.** The runtime serves rows to Bridge directly and pages them. A 10,000-row dashboard costs the model about 60 tokens, not the 10,000+ it would cost to inline data in HTML.
- **Live views.** A spec can bind to a watcher or routine output, so dashboards update without the model.
- **Forms and buttons** send structured events back to the agent as small typed messages.
- **Escape hatch:** full HTML apps run as **MCP Apps** (`ui://` resources, a sandboxed iframe, JSON-RPC to the host). Bridge Native is compatible with the standard, and any MCP server's UI works in Bridge.

### 4.12 Multi-agent orchestration and interop

**Native sub-agents.**

- `agent.spawn(capsule)` starts a child with only a task, the handles it needs, a budget slice and a model policy. It doesn't get the parent's transcript.
- Children write results as artifacts to a per-task **blackboard**. Parents read handles, not pasted text.
- `agent.all([...])` and `agent.race([...])` run work in parallel inside the parent's budget.

**Agents by name.** `agent.ask("Research", task)` works across every platform Bridge knows. For native agents it is a direct call. For Hermes or OpenClaw it goes through Bridge's existing provider layer and replaces today's text-block protocol.

**Contractor harnesses.**

- Claude Code, Codex, Gemini CLI, goose and OpenCode are driven through **ACP**; remote agents through **A2A**.
- They run in a worktree inside the OS sandbox, under the same budget and outbox rules.

**Bridge Native is also a server for others:**

- an A2A agent card per agent
- an MCP server (tools: ask agent, run routine, read memory, all scoped)
- an ACP agent for editors

### 4.13 Protocol and Bridge integration

The protocol is JSON-RPC 2.0 over WebSocket, the same transport Bridge already uses for Hermes. Events carry `seq` and `epoch`, which `AgentEvent` already defines.

```text
runtime.describe                     agents.list | create | configure | delete
sessions.list | create | resume | subscribe(fromSeq)
turn.submit | cancel | steer         effects.list | approve | reject | undo
budget.get | set | forecast          usage.query
memory.list | read | write | history | revert
skills.list | read | test | revert   routines.list | upsert | run | pause
computer.status | start | observe | lease.acquire | lease.release   (RFB stream as today)
ui.data(handle, page) | ui.event      evolution.proposals | approve | reject | revert
policy.read | write | test
```

**Bridge changes**

- A new `ProviderKind` `native` and `packages/native` implementing `AgentProvider` with every capability set to true.
- Management sections map onto `ManagementApi`.
- New Bridge UI: budget and forecast chips, effect/undo feed, Memory, Skills, Policies and Evolution screens, the UI-spec renderer, and push approvals.

**Pairing**

- Bridge Desktop on the same machine connects to it locally, using the native ticket pattern Bridge already uses for Hermes.
- Bridge Mobile pairs by QR code. Each device gets its own key and can be revoked.
- Remote access goes over Tailscale or Cloudflare Tunnel (the pattern already used for the browser site). No Bridge cloud is required.

### 4.14 Extensibility

| Mechanism  | Use                                                     | Isolation                                                                                                     |
| ---------- | ------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Skill      | Know-how and optional compiled script + tests           | Runs in cells under the gate                                                                                  |
| MCP server | Tools and data from any MCP server                      | Out-of-process; scoped capability; MCP Apps UI supported                                                      |
| Connector  | First-party OAuth integrations (mail, calendar, GitHub) | Tokens held by the runtime, never in context                                                                  |
| Plugin     | New drivers, watchers, model adapters                   | WebAssembly components (WASI) with declared capabilities; native plugins only for drivers that need OS access |
| Policy     | Permissions and autonomy                                | Files with tests                                                                                              |

## 5. Data layout

```text
~/.bridge-native/                 (or $BRIDGE_NATIVE_HOME)
  runtime.toml                    providers, budgets, network, pairing
  runtime.db                      journal, indexes, usage (SQLite WAL)
  blobs/ab/cdef…                  content-addressed large values
  agents/<id>/                    git repo per agent (§4.6)
  shared/user.md                  your principles, shared across agents
  browser/<agent>/                Chromium profiles
  snapshots/                      effect snapshots (pruned by policy)
```

Secrets are stored in the OS keychain on desktops. On headless servers they live in an `age`-encrypted file unlocked at service start.

## 6. Technology choices

| Area       | Choice                                                                                                                                                           | Why                                                                                                                                                                                                                     | Rejected                                                                                            |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Kernel     | Rust + Tokio, one static binary                                                                                                                                  | Bridge's host is already Rust (shared crates for keyring, endpoint policy, sockets); low and stable memory for a long-running daemon; native access to Landlock, Seatbelt and AppContainer; runs on ARM boards and VPSs | Python (Hermes' size and packaging, startup), Node (weaker sandboxing and memory for a 24/7 daemon) |
| Cells      | QuickJS (`rquickjs`)                                                                                                                                             | About 1 MB, starts in under 1 ms, hard limits, no ambient authority; models write JS glue fluently                                                                                                                      | V8 (about 30 MB; JIT not needed for glue code)                                                      |
| Storage    | SQLite WAL + FTS5 + `sqlite-vec`, blobs on disk, git (`gix`)                                                                                                     | Zero-ops, local-first, inspectable                                                                                                                                                                                      | Postgres, vector database servers, queues                                                           |
| Embeddings | Optional local small model (ONNX) or Ollama                                                                                                                      | Private, cheap                                                                                                                                                                                                          | Mandatory cloud embeddings                                                                          |
| Browser    | CDP directly against managed Chromium                                                                                                                            | No Node dependency; full control of accessibility tree and diffs                                                                                                                                                        | Playwright in-process                                                                               |
| Desktop    | AT-SPI + Xvnc (RFB built in) (Linux), screenshots + Quartz events, AX via Cua Driver over MCP (macOS), UIA (Windows, later); Cua Driver evaluated in research.md | Background operation and accessibility first                                                                                                                                                                            | Pixel-only automation                                                                               |
| Interop    | MCP (`rmcp`), A2A, ACP, Bridge JSON-RPC                                                                                                                          | Standards already used by Bridge and the ecosystem                                                                                                                                                                      | Proprietary plugin APIs                                                                             |
| License    | MIT                                                                                                                                                              | Matches Bridge and Hermes                                                                                                                                                                                               | —                                                                                                   |

## 7. What we deliberately don't build

- 25 messaging channels in the core. Bridge is the surface; channels can come later as plugins.
- A vector database, message bus, microservices, or a Python runtime inside the kernel.
- Model training or fine-tuning.
- A model-based command classifier as the primary safety layer. It may be added as an _extra_ signal, never instead of capabilities and staging.
- Automatic application of kernel code changes.

## 8. Risks and open questions

1. **Rust development speed.** Mitigation: keep the kernel small (target under 25k lines for 1.0), and put breadth in skills, MCP and WASM plugins.
2. **macOS background displays.** Virtual displays are restricted. A fallback is a separate login session or a dedicated VM. Version 1 uses the main display.
3. **Weak local models with code cells.** Mitigation: per-model direct mode, chosen by evals.
4. **Taint precision.** A coarse label set may over-escalate. Measure the approval rate on the efficiency suite and tune it.
5. **Evaluation cost** for the learner. Mitigation: replay against recorded fixtures (no live model for unchanged steps), batch APIs, and a learner budget cap.
6. **Repository.** Bridge and Bridge Native are open source together. **Decided:** one public repository; Bridge Native lives in `native/`.
7. **Subscription sign-in for Claude or ChatGPT plans.** Don't reuse their OAuth. Drive those products' own CLIs as ACP contractors instead.
