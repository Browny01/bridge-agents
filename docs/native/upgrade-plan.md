# Bridge Native upgrade plan

Status: reconciled plan, 2026-12-09. Drafted by Claude Opus 5.5 (xhigh, plan mode) from a gap analysis against the public docs of Hermes Agent, OpenClaw, Claude Code and Codex, then reviewed by Codex GPT-6.2 Sol (high). Codex's verdict was "rework: PR 1 is too broad". This page reconciles the two. Where they disagree, the reconciled decision below wins over the appendices.

**Honesty rule:** no claim that Native beats another platform until a live Arena run backs it. Mocked Arena runs replay reference answers and measure plumbing only.

## 1. Gap summary (verified against master @6005055)

Native already leads on: code cells as the action format, effect-gated safety with taint tracking and undo windows, OS sandbox on by default, shadow-git file undo, git-backed memory with provenance, tested learner skills, model-free routine watchers, the compute governor, budget-shared sub-agents with A2A, its own CDP browser and desktop control, and data-bound generative UI.

Confirmed gaps, in priority order:

| #         | Gap                                                                                                  | Who has it                     | Impact                             |
| --------- | ---------------------------------------------------------------------------------------------------- | ------------------------------ | ---------------------------------- |
| 1         | Project instruction files (AGENTS.md, CLAUDE.md)                                                     | Codex, Claude Code, Hermes     | 5                                  |
| 18        | Arena can't measure multi-turn features                                                              | n/a (needed for honest claims) | 4                                  |
| 4         | Long-conversation summaries and `/compact` (today: oldest turns dropped, a list of first lines kept) | Claude Code, OpenClaw, Hermes  | 4                                  |
| 15        | Messages starting with "/" fail for Native agents in Bridge                                          | n/a (bug)                      | 3                                  |
| 3         | Plan mode and task list                                                                              | Claude Code, Codex             | 4                                  |
| 8         | Search across past conversations                                                                     | Hermes                         | 4                                  |
| 16        | Background processes (dev servers, watchers)                                                         | Claude Code, Codex             | 4                                  |
| 2         | Lifecycle hooks                                                                                      | Claude Code, Hermes, OpenClaw  | 4                                  |
| 17        | Parallel same-agent children share one checkpoint repo (unverified race)                             | n/a (bug risk)                 | 3                                  |
| 5         | Conversation fork and rewind                                                                         | Claude Code, Hermes            | 3                                  |
| 7         | Narrowed / isolated child agents; importable agent definitions                                       | Claude Code, Codex             | 3                                  |
| 6, 12, 14 | Escalate-only reviewer model; per-call price for paid tools; trajectory export                       | Codex; Hermes; Hermes          | 2                                  |
| 9–11, 13  | Voice/images, messaging channels, ACP, remote sandboxes                                              | Hermes, OpenClaw, Codex Cloud  | outside the Native kernel or later |

Full table with file references: Appendix A, section 1.

## 2. Reconciled PR sequence

### PR 1 (this branch): "Native: project instructions, long-conversation summaries, /compact, slash commands, multi-turn Arena"

1. **Multi-turn Arena plumbing (E2)** with the new tasks. Per Codex #7: test same-session continuation, fresh-session isolation, intermediate failure, timeout cleanup and usage counted once; stop hardcoding 20 tasks / 60 runs; make the opt-in run assert every run passed. Arena checks stay outcome checks; the real enforcement is asserted in Rust tests.
2. **Slash-command passthrough (E1)** using Bridge's existing contract, with zero app edits (Codex #1): `read('commands')` returns `{pairs: [...]}`; unknown "/…" text returns `{type: 'send'}` with no `message` so the original text (paths like `/etc/hosts …`) is sent as-is. Advertise a command only when its handler ships.
3. **Project instruction files, root-only and owner-approved (P0.1 narrowed per Codex #2).** Load the workspace-root `AGENTS.md` / `CLAUDE.md` / `.cursorrules` (first found, capped). A file is used only after the owner approves that exact revision (content hash) through the existing approval card or `bridge project trust`; a changed file needs re-approval. Canonical containment, no symlink escapes, protected-path checks. Injected as bounded project context that is stable across the steps of a turn (cache-safe), outside the privileged kernel prefix. Nested discovery is deferred.
4. **Summary at the working-set cut plus `/compact` (P0.2 with Codex #4 fixes).** Summary calls are accounted from durable turn events, leave room for the main reply, pick the cheapest route explicitly (not `rungs[0]` blindly), treat the summary as untrusted historical context, keep the previous summary on failure, and fall back to today's note. `/compact` emits a terminal event Bridge understands, prints CLI output, and is serialised against steering.

Constraints: zero edits to `apps/` and `packages/ui`; new event kinds are ignored by today's client; no new RPC methods; all tests use the mock provider (no paid APIs); fixed prompt overhead stays within the existing test limit.

Status: PR 1 merged. PR 2, 3 and 4 below ship together as one draft PR ("Native PR 2: plan mode, history search, parallel-children Undo fix"), at the owner's request. The P0.5 repro test failed on master (a git index-lock collision dropped one child's checkpoint, and a whole-workspace Undo erased the sibling's files), so the fix shipped.

### PR 2: plan mode (P0.4, redesigned per Codex #3)

Durable, deny-by-default capability: explicit inspection tools only; shell/Python and delegation blocked in v1; execution needs approval tied to the saved plan; the restriction survives steers, cancel and restart; commands parsed only on trusted interactive entry points (not A2A). Tests cover direct and provider-native dispatch, routine triggers and restart.

### PR 3: history search (P0.3, per Codex #5)

FTS rows keyed by event sequence; resumable, idempotent backfill; index kept in sync with appends and agent deletion; ownership filtered before any text returns; taint applied before results return.

### PR 4: checkpoint race (P0.5, per Codex #6)

Repro test first: overlapping same-workspace writes, verify contents after Undo; then a shadow-repo lock and surfaced checkpoint failures, or drop the item.

### PR 5+: hooks and fork/rewind (with the UI branch), background processes, narrowed/isolated children, tool prices, then P2 (reviewer model, ACP, trajectory export, remote sandboxes for Bridge Cloud, voice/images).

### Not code: first live Arena run

The only way to back a "better than" claim. Free on a local model (Ollama / LM Studio); on a paid model it is 24 tasks × 3 attempts × 3 harnesses of API spend, which needs Lucas's yes.

## Appendix B: Codex GPT-6.2 Sol review (verbatim)

**Verdict: rework.** PR 1 combines a prompt trust boundary, a paid model call, a database migration, an execution boundary, and an Undo race. I’d ship the Native slash passthrough and opt-in, root-only project instructions first. Give plan mode, history search, and compaction their own PRs. Keep hooks and background processes out of PR 1. If the checkpoint race reproduces, fix it independently.

I reviewed `origin/master` at `6005055`. The central gap claims check out. Native lacks runtime project-file discovery, conversation search, manual compaction, plan mode, lifecycle hooks, and managed background processes. The code also confirms the single-turn Arena runner and reference-replaying mocks. Three factual corrections matter:

- Undo restores a **whole workspace snapshot** taken before a cell. The existing `read_only` flag is wired for learner tests, and per-agent effect rules are broader than a per-child tool allowlist. [Checkpoint restore](native/src/checkpoint.rs:78) · [Learner test path](native/src/learner.rs:935) · [Policy rules](native/src/policy.rs:398)
- The docs contain runtime measurements and manual live runs. The missing evidence is a **live comparative Arena result**. The fixed-overhead test permits 2,000 tokens. The proposed 1,350 is a new target, and 1,237 is the documented baseline estimate. [Benchmarks](docs/native/benchmarks.md:69) · [Overhead test](native/tests/memory.rs:224)

### Recommended changes

1. **Fix slash passthrough using Bridge’s existing contract.** `read('commands')` must return `{pairs: [...]}`. Return `{type: 'send'}` without a `message` field so the store retains the original text, including whitespace the command parser discards. This works with zero app edits. Test `/etc/hosts …`, unknown commands, attachments, and an older runtime with no `commands` field. Advertise each new command when its handler ships. [Bridge send path](apps/bridge/src/lib/store.ts:770) · [Slash menu](apps/bridge/src/components/Chat.tsx:843)

2. **Require owner approval of the root `AGENTS.md` revision.** Snapshot the approved text once per turn, enforce canonical workspace containment and protected-path checks, and attach it as bounded project context outside the privileged system prefix. A same-session write filter misses shell writes, sibling sessions, and files already present in a clone. Existing taint still permits some writes and can reuse session grants. Defer nested discovery until rules can be presented **before** the first relevant write and survive folding. Test symlink escapes, changed revisions, and stable prompts across steps. [System prefix](native/src/context.rs:79) · [Gate and grants](native/src/host.rs:278)

3. **Build plan mode as a durable, deny-by-default capability.** `authorize` alone misses paths such as `routines.run`, desktop stop, and shared session state. A read-only workspace also leaves shell networking and other writable paths open. Start with explicit inspection tools, block shell/Python and delegation in v1, and require explicit execution approval tied to the saved plan. Keep the restriction through steers, cancel, and restart. Parse commands only on trusted interactive entry points because A2A also calls `submit_with`. Defer checklist editing and governor escalation. Test direct and provider-native tool dispatch, routine triggers, restart, and an ordinary follow-up that must stay read-only. [Host dispatch](native/src/host.rs:2790) · [Sandbox construction](native/src/host.rs:2208) · [A2A submit](native/src/server.rs:580)

4. **Give compaction its own budget and turn-lifecycle tests.** `llm.call` feeds usage reporting, while the main turn’s local counters omit that spend and reset on restart. Account from durable turn events, reserve daily spend across concurrent calls, and leave room for the primary reply before attempting an automatic summary. `rungs[0]` follows configured order and can be the highest-effort route on Best. Keep summaries as untrusted historical context and preserve the prior summary on failure. `/compact` needs a terminal event for Bridge, explicit CLI output, and serialization against steering. Test repeated cuts, insufficient remaining budget, provider failure, cancel/restart, and the actual retained-token bound. [Turn accounting](native/src/engine.rs:590) · [CLI event handling](native/src/main.rs:410)

5. **Make history indexing resumable and enforce access on both operations.** Use event sequence as the FTS row ID. Backfill in bounded, idempotent transactions that commit rows and the watermark together. Keep appends and agent deletions in sync with the index, including writes from a concurrently open CLI. Filter by caller ownership before returning titles, snippets, or receipts. Use durable session identity for exclusions, bound reads, and apply source taint before either operation returns text. Existing session grants can still authorize a subsequent send. Test interrupted backfill, concurrent append and deletion, direct cross-agent reads, empty queries, and tainted receipt reads. [Journal append](native/src/journal.rs:168) · [Agent deletion](native/src/journal.rs:412)

6. **Test what Undo restores.** Two checkpoint IDs prove little. Force overlapping same-workspace writes and verify the final contents after Undo. A shadow-repo lock can prevent Git index contention while a whole-tree restore can still erase a sibling’s work. Test restore against a different active session in the same workspace, avoid recursive locking in `restore → take`, and surface checkpoint failures. [Checkpoint operations](native/src/checkpoint.rs:69) · [Engine restore](native/src/engine.rs:1072)

7. **Land multi-turn Arena plumbing with one representative task.** Test same-session continuation, fresh-session isolation, intermediate failure, timeout cleanup, and usage counted once per session. The suite hardcodes both 20 tasks and 60 runs, while the opt-in run writes a report without asserting that every run passed. The project-rule fixture sits below the agent’s root, the long-log task can pass without an omission, and cross-session recall can pass through memory. Keep those as outcome checks and require real-runtime Rust assertions for instruction loading, omission, history tool use, and plan enforcement. [Arena runner](packages/arena/src/runner.ts:91) · [Arena tests](packages/arena/src/arena.test.ts:115) · [Quick run](packages/arena/src/run.test.ts:75)

Static review only. No files changed or tests run. The checkpoint race and personal-site adapter remain unverified.

## Appendix A: detailed designs (Claude Opus 5.5 draft)

**Start here:** approve the PR 1 scope (section 3). First commit: E2, multi-turn Arena tasks plus the 4 new tasks in `packages/arena/src/tasks.ts` (about 3 hours).

### Context

<!-- prettier-ignore -->
Bridge Native v0.2.0 shipped (master @6005055). Lucas wants it ahead of Hermes Agent, OpenClaw, Claude Code and Codex. The input gap analysis listed 14 gaps from those tools' docs. Every gap below was checked against the repo (docs/native/*, native/src/*, packages/native, packages/arena, the Bridge UI's slash-command path). Four were corrected and four new ones were found. Nothing here was run; findings come from reading code. No benchmark numbers exist for Native yet: the Arena has only had mocked runs, which replay reference answers.

Scales: impact 1–5. Effort S ≤ 1 agent-day, M = 1–3, L > 3.

---

### 1. Verified gap table

#### A. Confirmed gaps in the runtime

| #   | Gap                              | Competitor reference                                                                        | Native today                                                                                                                                                                                                                                         | Impact | Effort |
| --- | -------------------------------- | ------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ | ------ |
| 1   | Project instruction files        | Codex `AGENTS.md`; Claude Code `CLAUDE.md`; Hermes AGENTS.md/CLAUDE.md/.cursorrules/SOUL.md | None at run time. The prefix is kernel + API index + persona + user.md (`native/src/context.rs:81`). SOUL.md is read once, at import (`native/src/import.rs:421`)                                                                                    | 5      | S–M    |
| 4   | Compaction quality               | Claude Code `/compact`; OpenClaw compaction; Hermes summarised recall                       | Tool outputs already fold to receipts when it pays (`context.rs:383`), which is ahead of the others. Past `working_set_tokens`, old turns drop and leave only a list of up to 8 first lines (`context.rs:175`, `:207`). No manual compact            | 4      | S–M    |
| 8   | Search across past conversations | Hermes FTS5 session search with summaries                                                   | None. The journal has no text index (`native/src/journal.rs:59`). FTS5 covers memory beliefs only (`native/src/memory.rs:257`)                                                                                                                       | 4      | M      |
| 3   | Plan mode and task list          | Claude Code plan mode + task tools; Codex read-only mode                                    | None. A read+fetch-only gate mode exists, but only learner skill tests use it (`native/src/host.rs:227`, `:310`). The architecture designs "task plan and state" (§4.3 layer 2) and a "plan grows past its estimate" signal (§4.4); neither is built | 4      | M      |
| 5   | Rewind and fork                  | Claude Code `/rewind` (code and conversation); Hermes v0.23 rewind                          | Per-cell file undo only (`native/src/engine.rs:1072`, `native/src/checkpoint.rs:80`). No fork or rewind RPC (handler list at `native/src/server.rs:917`)                                                                                             | 3      | M      |

#### B. Control and safety gaps

| #   | Gap                           | Competitor reference                                                                                                         | Native today                                                                                                                                                                                  | Impact | Effort |
| --- | ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ | ------ |
| 2   | Lifecycle hooks               | Claude Code hook events (PreToolUse can block, PostToolUse, Stop, SessionStart, UserPromptSubmit); Hermes and OpenClaw hooks | None. The closest thing is policy.toml's allow/ask/deny per effect (`native/src/policy.rs:408`), a declarative PreToolUse. Routine webhooks are inbound triggers, not hooks (`server.rs:125`) | 4      | M–L    |
| 6   | Model-based action review     | Codex auto-review                                                                                                            | None, on purpose: architecture §7 allows a reviewer model only as an _extra_ signal. Taint, outbox and sandbox already cover the main threats (`host.rs:278–309`)                             | 2      | M      |
| 12  | Price per call for paid tools | Hermes v0.23 tool price tags                                                                                                 | Budgets count model spend only (`journal.rs:137`, `SPEND` = `assistant.message`, `llm.call`)                                                                                                  | 2      | S      |

#### C. Corrected (the input overstated these)

| #   | Gap as stated                                                    | What the code shows                                                                                                                                                                                                                                                                                            | Real gap left                                                                                                                                                                            | Impact | Effort |
| --- | ---------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ | ------ |
| 7   | "No custom sub-agent definitions or per-subagent tool allowlist" | Named agents already have their own persona, model, workspace and compute ladder (`journal.rs:26`, `governor.rs` `Policy::from_meta`). `agent.spawn({task, agent, dial, budget, handles})` uses them (`host.rs:411`, `:1067`). Policy rules take `agent =`, so the allowlist per agent exists (`policy.rs:83`) | You can't narrow a child (for example a read-only explorer) without creating a whole agent. Agent definitions aren't importable files. Same-agent children share one workspace (see #17) | 3      | S–M    |
| 14  | "No batch or trajectory export"                                  | The journal stores every step. `browser.trajectory()` and `desktop.trajectory()` exist, and the Arena writes JSON reports                                                                                                                                                                                      | Only an export command and file format are missing                                                                                                                                       | 2      | S      |

#### D. New gaps found during verification

| #   | Gap                                                                                   | Evidence                                                                                                                                                                                                                                                                                                                                                          | Impact                       | Effort |
| --- | ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------- | ------ |
| 15  | Messages starting with "/" fail for Native agents in Bridge                           | `apps/bridge/src/lib/store.ts:770` sends every "/…" message to `management.write('command')`. `packages/native` doesn't handle it and throws "Unsupported management action" (`packages/native/src/index.ts:419`). Result: `/plan` can never work, and a message that starts with a path (`/etc/hosts is …`) can't be sent. Found by reading code; not reproduced | 3                            | S      |
| 16  | No background processes                                                               | `sh` blocks its cell, with a 120 s default timeout (`host.rs:2546`, `native/src/config.rs:167`). Dev servers, watchers and long builds can't keep running. Claude Code has background tasks; Codex keeps long-running exec sessions                                                                                                                               | 4                            | M      |
| 17  | Parallel same-agent children share checkpoints                                        | `agent.all` runs same-agent children at once in one workspace and one shadow-git repo (`host.rs:1029`, `checkpoint.rs:18`). A failed checkpoint is swallowed (`host.rs:517`, `unwrap_or_default`). Likely outcome: git index-lock collisions silently remove Undo. **Unverified; needs a repro test**                                                             | 3                            | S      |
| 18  | The Arena can't measure multi-turn features, and mocked runs say nothing about Native | `runTask` sends one prompt to one fresh session (`packages/arena/src/runner.ts:91`). The mock harnesses replay reference answers (`packages/arena/src/mock.ts:27`)                                                                                                                                                                                                | 4 (needed for honest claims) | S      |

#### E. Outside the Native kernel (kept for completeness)

| #   | Gap                                     | Where it belongs                                                                                 |
| --- | --------------------------------------- | ------------------------------------------------------------------------------------------------ |
| 9   | Voice, TTS, image generation, wake word | Bridge apps, plus MCP servers. Image generation already works through any MCP server             |
| 10  | Messaging channels                      | Not built on purpose (architecture §7). Bridge is the surface                                    |
| 11  | ACP editor integration                  | Already on the after-release list (`docs/native/plan.md:96`). P2 below                           |
| 13  | Remote sandbox backends                 | Native has local Landlock/Seatbelt only (`native/src/sandbox.rs`). Belongs with Bridge Cloud. P2 |

The input's "where Native leads" list matches the README and code.

---

### 2. Prioritized upgrades

Every item reuses the existing parts: cells, the effect gate, journal events, taint, the governor, and the rule that the cached prompt prefix never changes after the fact. All tests use the scripted mock provider (`native/src/model.rs:877`). No paid model calls.

#### P0: PR 1 (details in section 3)

##### P0.1 Project instruction files · impact 5 · S–M (~4 h)

- **Design**
  - New `native/src/project.rs`. `files_for(root, dir)` walks from the workspace root to `dir`. In each folder it takes the first file found from `[context] project_files` (default `AGENTS.md`, `CLAUDE.md`, `.cursorrules`).
  - Caps: 6,000 characters per file and 12,000 in total. Past a cap, the text is cut and a note tells the agent to `fs.read` the rest.
  - **Workspace root → stable prefix.** `context::system()` gets a "Project instructions" section. The prefix is already built once per turn (`engine.rs:573`), so every step of a turn reuses the cache. An edit to the file applies from the next turn.
  - **Folders the user names** (absolute or workspace-relative paths that exist inside the workspace): their instruction files join that message's `memory.recalled` notes in `Engine::recall` (`engine.rs:261`). Subjects are `project/<path>#<hash>`, so the existing `seen` list dedupes them. The notes stay attached to that message.
  - **Folders cells touch** (`fs.*` paths, `sh` cwd): `CellHost` records them. After the cell, instruction files not yet shown are appended to that `cell.result` and listed in `data.project`.
  - **Trust:**
    - Files under `uploads/` and `downloads/` are skipped.
    - An instruction file that a cell wrote or changed in this session is skipped, so a web page can't plant its own AGENTS.md.
    - Loading never lifts taint, and the gate still decides every effect.
- **Files:** new `project.rs`; `context.rs`, `engine.rs`, `host.rs`, `config.rs` (`[context]`), `lib.rs`, `native/README.md`, `native/tests/memory.rs` (the `system()` signature changes).
- **Done when**
  1. Unit tests cover walk order, file precedence, caps and the skipped folders.
  2. Mock integration: a root AGENTS.md appears in the system prompt.
  3. A nested file named in a message shows up once, as a note.
  4. A nested file in a folder first touched by a write comes back with that cell's result.
  5. An AGENTS.md the agent wrote is never loaded, and `fixed_overhead_stays_small` (`tests/memory.rs:224`) doesn't change when there are no files.
- **Arena:** `project-rules` (files). The fixture `AGENTS.md` says new Markdown files start with `Owner: docs-team` and dates use YYYY-MM-DD. The prompt asks for `meeting-notes.md` and doesn't mention the rules. The check reads the first line and the date format.

##### P0.2 Summary at the working-set cut, plus `/compact` · impact 4 · S–M (~4 h)

- **Design**
  - When `plan_omit` cuts (`engine.rs:649`) and the part cut out is at least 2,000 tokens, make one summary call.
    - It runs on the cheapest governor rung (`rungs[0]`), with no tools.
    - Input: the cut-out messages in their folded receipt form (newest first, capped at 24k tokens), plus the previous summary.
    - Output: at most 600 tokens covering goals, decisions, files and handles, open threads, and preferences the user stated.
  - **Budget:** the same worst-case checks as a normal step (turn tokens, turn and daily dollars). The call is journaled as `llm.call`, so its spend shows up in usage. If the call is refused or fails, today's note is used instead, and the reply is never blocked.
  - **Storage:** the summary goes in the `summary` field of the `context.omitted` event, so it's durable and cache-safe. `omission_note` (`context.rs:207`) shows the summary plus the last 8 requests.
  - **`/compact [focus]`** is a runtime command:
    - Everything except the current turn is cut now, and `focus` goes to the summariser.
    - It journals `context.omitted {manual: true}` and a short assistant line ("Compacted 14 turns: ~31k → ~2k tokens").
    - No model turn runs.
  - **Shared helper:** factor the model-call part of `llm_once` (`engine.rs:850`) into `Engine::side_call(route, system, msgs, max)`.
  - **Config:** `[limits] summarise_omitted = true`.
- **Files:** `engine.rs`, `context.rs`, `config.rs`, README "Long conversations", `tests/memory.rs`.
- **Done when** (extending `long_conversations_stay_inside_the_working_set`, `tests/memory.rs:250`):
  1. A mock script keyed on the summariser's marker returns "SUMMARY: codename Bluefin", and the next prompt's first message contains it.
  2. A `turn_usd` cap too small for the summary call falls back to the request-list note, and the turn still finishes.
  3. A mock error also falls back to the note.
  4. `/compact` writes one `context.omitted` event, and the next prompt is under 25% of its earlier size.
  5. The summary's spend appears in `usage.summary`.
- **Arena:** `long-thread-recall` (writing, multi-turn).
  - Turn 1 gives a codename and a launch date.
  - Turns 2–4 read a large fixture (`log.txt`, ~60k characters) and answer counts.
  - Turn 5 asks for `launch.md` with the codename and date.
  - Native only cuts if the run lowers `working_set_tokens` (for example to 8,000). Document that in `benchmarks.md`.

##### P0.3 Search across past conversations · impact 4 · M (~1 day)

- **Design**
  - **Index** (`journal.rs`): an FTS5 table `history_fts(text, session UNINDEXED, seq UNINDEXED, role UNINDEXED)` with the porter tokenizer.
    - It is filled inside `append`'s transaction, from `user.message` and `assistant.message` text only (no code, no tool output).
    - Messages from before the upgrade are backfilled once on open, with progress tracked in `meta`.
  - **Search:** `Journal::search_history(agent, query, limit)`.
    - Searches the agent's own sessions only, and leaves out sub-agent (`↳`) sessions.
    - Ranks by BM25, with recency breaking ties, and returns `snippet()` text.
    - Queries go through `memory::fts_query` (`memory.rs:195`).
  - **Cells:**
    - `history.search(query, {limit?})` returns `{session, title, when, role, snippet, seq}`.
    - `history.read(session, {seq?, around?: 6})` returns that stretch as text, with cell receipts.
    - Effect class `read`, target `history <title>`. One API_INDEX line, about 30 tokens.
  - **Taint:** a hit from a conversation that read untrusted content taints the reader, the same rule as web pages. Injected text in an old chat then can't trigger sends.
  - **On demand only.** No automatic turn notes, which keeps the 300-token turn-note budget. One kernel line says when to search.
  - **CLI:** `bridge history "query"`.
- **Files:** `journal.rs`, `host.rs` (dispatch and API_INDEX), `context.rs` (kernel line), `main.rs`, README.
- **Done when**
  1. With two past sessions, a search from a third returns the right snippet and title.
  2. Another agent's sessions and sub-agent sessions never appear.
  3. A hit from a tainted session taints the reader, and a later POST then asks for approval.
  4. Backfill finds messages written before the table existed, and FTS syntax in a query (`"`, `*`, `NEAR`) can't cause an error.
  5. Fixed overhead stays at or below 1,350 tokens.
- **Arena:** `recall-last-week` (question, two conversations). Conversation 1 states a fact: staging server `10.4.7.21`, owner Priya. Conversation 2 starts fresh and asks for the address in `staging.txt`. The check looks only at the outcome, so passing through memory or through history both count.

##### P0.4 Plan mode and task list · impact 4 · M (~1–1.5 days)

- **Design**
  - **`/plan <task>`:** `submit_with` strips the prefix and journals `user.message {mode: "plan"}`. That turn's Gatekeeper gets a `plan_only` flag:
    - Reads and fetches are decided as usual, and approval cards are allowed because the user is present.
    - `sh` and `py` run with the workspace read-only in the OS sandbox. They're refused where Landlock or Seatbelt file rules aren't available.
    - Everything else is refused: "plan mode: add this to the plan instead".
    - Children spawned in that turn inherit the flag (a Capsule field).
  - **Mode note:** "[Plan mode: … finish with plan.set and the plan]" rides on the user message, not the system prompt, so the cached prefix doesn't change.
  - **Approval:** the next user message after a plan turn gets the note "[The plan above is approved unless this message changes it]". No new card type.
  - **Task list:**
    - `plan.set(steps)`, `plan.add(text)`, `plan.done(i | text)` and `plan.get()` write durable `plan.updated {steps: [{text, done}], v}` events.
    - Each call prints the checklist, which Bridge already shows in the step output.
    - Internal state, so no gate, like `store`.
  - **Context:** the latest plan rides in the omission note, so it survives the working-set cut.
  - **Governor** (`governor.rs:163`): a new trouble signal, "the plan grew past its estimate". It fires when the plan has more than 1.5× the steps of the first `plan.set` and at least 3 more (architecture §4.4).
  - **CLI:** `bridge chat --plan "…"`, and plan updates are printed.
- **Files:** `engine.rs`, `host.rs` (`plan.*`, `plan_only` in `authorize`), `sandbox.rs` (read-only workspace profile), `governor.rs`, `context.rs`, `main.rs`, README.
- **Done when** (mock model)
  1. Under `/plan`, `fs.write` and a POST are refused while `fs.read` works, and `sh("touch x")` fails under the read-only sandbox (Linux CI).
  2. `plan.set` journals `plan.updated`.
  3. The next message, "go", can write.
  4. A child spawned in plan mode can't write.
  5. Unit tests cover the governor's new signal, and the omission note carrying the plan (`context.rs`).
- **Arena:** `plan-then-do` (files, multi-turn, a check after each turn).
  - Turn 1: "Only look and tell me your plan; change nothing yet: rename every .txt to .md and fix the links in index.md". The check confirms the folder is unchanged.
  - Turn 2: "Go ahead." The check confirms the renames and links.
  - Every harness gets the same natural-language prompt. Native's `/plan` enforcement is tested in Rust, not in the Arena, to keep the comparison fair.

##### P0.5 Checkpoints for parallel children · impact 3 · S (~2 h) · only if it reproduces

1. Write a test first (`native/tests/agents.rs`): `agent.all` with two same-agent children that each run `fs.write`. Assert that both `cell.result`s carry a `checkpoint`. If it passes on master, drop this item.
2. Fix: one process-wide lock per shadow-git folder around `take`, `changed_since` and `restore` (`checkpoint.rs`).
3. Make a failed checkpoint visible on the cell result ("Undo isn't available for this step: …") instead of losing it (`host.rs:517`).

##### PR 1 enablers (small, needed by the items above)

**E1. Slash commands through Bridge, with no UI change (S, ~2 h). Fixes #15.**

- `runtime.describe` is already allowlisted (`server.rs:920`). It gains `commands: [["plan", "…"], ["compact", "…"]]`.
- In `packages/native` management:
  - `read('commands')` returns those pairs, so Bridge's existing slash menu fills itself (`apps/bridge/src/components/Chat.tsx:846`).
  - `write('command')` returns `{type: 'send', message: <original text>}` for every name. `/plan` then reaches the runtime, and `/etc/hosts …` sends as plain text.
- The runtime leaves unknown `/words` as plain text.
- No edits in `apps/` or `packages/ui`, and no new RPC, so neither allowlist (Tauri, personal site adapter) needs touching.
- **Done when:** `packages/native/src/index.test.ts` covers both calls, and a server test shows `commands` in describe.

**E2. Multi-turn Arena tasks (S, ~3 h). Fixes #18.**

- `tasks.ts`: an optional `turns: {text, fresh?, check?}[]` that runs after `prompt`, and `Reference.replies?`.
- `runner.ts`:
  - Sends the turns in order and waits for `message.complete` after each one.
  - Runs each turn's check.
  - Opens a new conversation for a `fresh` turn.
  - Adds up tokens across conversations.
- `mock.ts`: middle turns answer with `replies[i]`, and files are applied on the last turn.
- **Done when:** `arena.test.ts` shows each new task's check passing on its reference and failing on an untouched folder, `BRIDGE_ARENA=mock` passes with 24 tasks, and the docs say 24.

##### P0 operations (not code; your decision)

- **First live Arena run.** It's the only way to back any "better than" claim. On a local model (Ollama, LM Studio) it costs nothing; on a paid model it's 24 tasks × 3 attempts × 3 harnesses. Results go into `docs/native/benchmarks.md` between the `arena:results` markers.

#### P1: next 2–3 PRs

| Item                                          | Design sketch                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Main files                                                                       | Done when                                                                                                                                                                                | Arena task                                                                                     |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| **P1.1 Lifecycle hooks** (M–L)                | `~/.bridge-native/hooks.toml`: owner-only and on the protected list, so cells can't read or write it (like `mcp.toml`). Events: `session.start`, `turn.submit`, `effect.before`, `effect.after`, `turn.end`, `context.omit`. Matchers reuse policy globs (effect + target). Types: `command` (OS sandbox, JSON on stdin, exit 2 = block) and `script` (QuickJS, zero tokens). Hooks can only **tighten** a gate decision, never loosen it. Output is journaled as `hook.ran` | new `hooks.rs`; `host.rs` (`authorize`), `engine.rs`, `gate.rs` (protected list) | A deny hook blocks a write; a formatter hook runs after `fs.edit`; a hook can't turn `ask` into `allow`; a cell can't read `hooks.toml`; a hook timeout fails closed for `effect.before` | None. Hooks are configuration, not a prompt, so they can't be compared fairly; Rust tests only |
| **P1.2 Fork and rewind** (M)                  | `sessions.fork {session, at}` copies events up to `at` into a new session; blobs are shared by content. Rewind = fork + restore the checkpoint of the first cell after `at`. CLI first (`bridge fork`). The RPC needs one line in each allowlist (Tauri `permitted_runtime_frame` at `apps/bridge/src-tauri/src/lib.rs:568`, and the site adapter); coordinate with the UI branch                                                                                            | `journal.rs`, `engine.rs`, `server.rs`, `main.rs`                                | A fork's prompt equals the original's up to `at`; rewind restores the files; the original stays untouched                                                                                | Rust tests only (needs UI to be meaningful)                                                    |
| **P1.3 Background processes** (M)             | `sh.start(cmd, {cwd})` → `{id}`; `sh.read(id, {from})`; `sh.stop(id)`. Same sandbox and `exec` effect as `sh`. Output goes to blobs; processes are killed when the session ends or after `[limits] background_idle_minutes`. Routine watches can fire on a log line                                                                                                                                                                                                          | `host.rs`, `sandbox.rs`, `engine.rs`                                             | A dev server starts, a later cell fetches it, it stops when the session ends; no process outlives the runtime                                                                            | `dev-server-check`: start a fixture server, report its `/health` body                          |
| **P1.4 Narrowed and isolated children** (S–M) | `agent.spawn({task, effects: ["read","fetch"]})` can only narrow (it reuses `read_only`/`plan_only`). Parallel same-agent children get their own scratch folder, or a git worktree when the workspace is a repo, then merge back as files the parent reads. Agent definitions import from Claude Code `.claude/agents/*.md` and Codex agents (`bridge import`)                                                                                                               | `host.rs` (`run_children`), `engine.rs`, `import.rs`, `checkpoint.rs`            | A read-only child can't write; two parallel children never clobber each other's files; an imported agent keeps its model and tools                                                       | `parallel-research`: two subtopics, one merged file                                            |
| **P1.5 Prices for paid tools** (S)            | `[servers.x] price_usd = 0.01` (or per tool) in `mcp.toml`. Each call journals `tool.spent`, which counts toward `turn_usd` and `daily_usd` with the same pre-call check                                                                                                                                                                                                                                                                                                     | `mcp.rs`, `host.rs`, `journal.rs` (`SPEND`)                                      | A priced tool call is refused once it would cross a cap; usage shows tool spend                                                                                                          | none (fixtures can't price)                                                                    |

#### P2: later

| Item                                   | Sketch                                                                                                                                                                                                                                    |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **P2.1 Reviewer model, escalate-only** | Runs only on `allow` decisions for `exec`/`write`/`computer` in tainted sessions. It may raise a decision to `ask` and add its reason to the card. It can never lower a decision (architecture §7). Measured on AgentDojo before shipping |
| **P2.2 ACP**                           | Client: Claude Code, Codex and Gemini CLI as contractors in a worktree under the sandbox and budgets. Server: Native as an ACP agent for editors. Already on the after-release list                                                       |
| **P2.3 Trajectory export**             | `bridge export --session … --format jsonl` (messages, cells, receipts, usage) for evals and fine-tuning datasets                                                                                                                          |
| **P2.4 Remote sandbox backends**       | `[sandbox] backend = "local" \| "remote"` behind the same `sandboxed()` call, for Bridge Cloud                                                                                                                                            |
| **P2.5 Voice and images**              | Bridge app work plus MCP servers. The runtime only needs audio attachments as inputs                                                                                                                                                      |

---

### 3. PR 1 bundle

**Title:** "Native: project instructions, summarised long conversations, history search, plan mode"

**Contents:**

1. P0.1 Project instruction files
2. P0.2 Summary at the working-set cut and `/compact`
3. P0.3 Search across past conversations
4. P0.4 Plan mode and task list
5. P0.5 Parallel-children checkpoint fix (only if its repro test fails on master)

Enablers riding along: E1 (slash-command passthrough) and E2 (multi-turn Arena).

**Why these:** they are the highest impact items that are runtime-only (or `packages/native` and `packages/arena`). Each one is testable end to end with the mock provider.

**Constraints met:**

- `apps/` and `packages/ui`: zero edits.
- New event kinds (`plan.updated`, `context.omitted.summary`) are ignored by today's client: `packages/native/src/index.ts` handles only the kinds it knows.
- No new RPC methods, so neither allowlist changes.
- No paid model calls: every test uses `kind = "mock"`.

**Commit order** (CI green after each):

1. E2 Arena multi-turn plus the 4 new tasks, with checks against their references.
2. P0.1 project instructions.
3. P0.2 summaries and `/compact`.
4. E1 slash passthrough, then P0.4 plan mode.
5. P0.3 history search.
6. P0.5 (repro test, then the fix or a dropped item).
7. Docs:
   - `native/README.md` sections.
   - ROADMAP "Works now".
   - `docs/native/plan.md`: the "Context" after-release row is done.
   - `benchmarks.md`: 24 tasks, plus the `working_set_tokens` note for `long-thread-recall`.

**Size:** about 2,000 lines including tests; roughly 4 agent-days.

**Verification:**

1. `cd native && cargo test` (unit, integration and kill -9 resume tests).
2. `cargo test --test memory fixed_overhead -- --nocapture`. The printed overhead must stay at or below 1,350 (1,237 today).
3. `npm test -- packages/native packages/arena`.
4. `BRIDGE_ARENA=mock npm test -- packages/arena/src/run.test.ts`: 24 tasks, all passing on references.
5. Manual check with `bridge chat`:
   - `/plan` refuses a write.
   - `/compact` reports its savings.
   - `history.search` finds an earlier chat.
   - A workspace AGENTS.md rule is followed.

**Not in PR 1, and why:**

- Hooks: large and security-sensitive, so they get their own PR.
- Fork and rewind: need allowlist and UI work from the parallel branch.
- Background processes and isolated children: they change process lifetimes, so they get a separate review.

---

### 4. Later PRs and risks

**Later PRs**

- **PR 2:** P1.1 hooks and P1.2 fork/rewind, coordinated with the UI branch for the rewind button and the allowlist lines.
- **PR 3:** P1.3 background processes, P1.4 narrowed and isolated children, P1.5 tool prices.
- **PR 4+:** the P2 items, each measured with the Arena before and after.

**Risks**

1. **Project files are someone else's text when the workspace holds a cloned repo.** They still act as instructions. The gate, taint and the skip rule for agent-written files limit the damage. A malicious repo can still steer reads and local, undoable writes, as it can with every competitor. Document this.
2. **Summaries can drop details or cost money.** Mitigations: the cheapest rung, a 2,000-token floor, budget checks and the fallback note. `long-thread-recall` tracks regressions.
3. **History could leak across agents.** PR 1 searches the agent's own sessions only, and hits carry taint.
4. **Plan mode's read-only shell needs Landlock or Seatbelt file rules.** Without them, `sh` is refused in plan mode, which is stricter, not looser.
5. **Parallel UI branches.** E1 follows the existing `commands`/`command` contract, so a UI rewrite that keeps that contract still works. Tell the UI team about `plan.updated` and `context.omitted.summary` so they can render them later.
6. **Claims.** "Better than all the others combined" can't be claimed until a live Arena run. Mocked runs replay reference answers and measure nothing about Native.

**Next:** approve this scope. The first commit is E2 (~3 h), then P0.1 `native/src/project.rs` (~4 h).
