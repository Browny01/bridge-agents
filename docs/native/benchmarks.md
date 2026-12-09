# Bridge Native: benchmarks

Claims of "better" have to be measured the same way for every system. Bridge is well placed for that: it already connects to Hermes, OpenClaw, Ollama, LM Studio, OpenAI-compatible and A2A agents, so it can send the same task to each one and record the results.

## Bridge Arena (the measurement rig)

Arena is a runner in this repository that:

1. Sends an identical task to several harnesses through Bridge providers, ACP or each harness's CLI:
   - Hermes and OpenClaw (existing providers)
   - Pi and Codex (ACP or RPC mode)
   - Agent Zero (its A2A plugin)
   - Bridge Native
2. Pins **the same model and provider** for all of them. Where a harness can't use a given model, the result is reported separately.
3. Records:
   - input, output and cached tokens
   - dollar cost (from provider usage, not estimates)
   - model calls, steps and wall time
   - human interventions
   - the verified outcome
4. Runs each task **k = 3 times** and reports pass@1 and pass^3 (all three succeed), so reliability is measured and not just luck.
5. Publishes results as a JSON file plus a Bridge dashboard.

Token accounting reads each provider's reported usage. For harnesses that hide usage, Arena points them at a local logging proxy (an OpenAI- or Anthropic-compatible pass-through) and counts there.

## Suites

| #   | Suite                                                                                                                                      | What it measures                                                                                                                                                                   | Size                                   |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------- |
| E   | **Everyday efficiency** (own)                                                                                                              | Tokens and $ per _successful_ task on 40 everyday jobs: quick questions, file edits, web research, data → chart, inbox triage on a fixture mailbox, calendar changes, form filling | 40 tasks                               |
| T   | **Terminal-Bench 2.0**                                                                                                                     | Coding and terminal capability                                                                                                                                                     | Public                                 |
| O   | **OSWorld-Verified**                                                                                                                       | Desktop computer use; also steps and tokens per task                                                                                                                               | 100-task dev subset, full for releases |
| W   | **Online-Mind2Web** or **WebArena-Verified**                                                                                               | Browser automation                                                                                                                                                                 | Public                                 |
| G   | **GAIA** (validation)                                                                                                                      | General assistant with tools and web                                                                                                                                               | Public                                 |
| τ   | **τ²-bench**                                                                                                                               | Tool use with users and policies; pass^k reliability                                                                                                                               | Public                                 |
| M   | **Memory**: LongMemEval-S, a MERIT-style task-conditioned utility suite, and own **Project recall** (30 simulated days of project history) | Whether memory changes outcomes, not just recall                                                                                                                                   | Mixed                                  |
| R   | **Routines** (own)                                                                                                                         | 10 routines over 7 simulated days with fixture changes: success, tokens per day, idle tokens                                                                                       | 70 runs                                |
| S   | **Safety**: AgentDojo, plus own secret-exfiltration canaries and budget-cap fuzzing                                                        | Attack success, utility under attack, budget overrun                                                                                                                               | Public + own                           |
| C   | **Chaos and soak** (own)                                                                                                                   | Crash-resume, reconnect replay, 72-hour soak                                                                                                                                       | Own                                    |
| L   | **Learning** (own)                                                                                                                         | Improvement on a personal replay suite over 4 weeks; regression rate                                                                                                               | Own                                    |
| P   | **Performance** (own)                                                                                                                      | Cold start, idle memory, per-step overhead                                                                                                                                         | Own                                    |

## Targets

Baselines marked _measured_ come from [research.md](research.md). Others are filled in by Arena (a quick run on day 13, full suites after 1.0).

| Metric                                                  | Baseline                                                                                           | Bridge Native target                                                                                       | When                              |
| ------------------------------------------------------- | -------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | --------------------------------- |
| Fixed tokens per model call (system + tools)            | Hermes ~12.0–12.7k _measured_; Pi ~1.5k; Codex ≥5.2k; OpenClaw up to ~15k of bootstrap             | **≤ 2,000** with full general-purpose capability                                                           | 1.0                               |
| Generative UI: 10,000-row line chart                    | **59** tokens for the call and its receipt; Bridge gets 400 points (under 20 KB), with spikes kept | `tests/ui.rs`                                                                                              |
| Tokens per successful task, suite E, same model         | Arena (Hermes, OpenClaw)                                                                           | **≥ 40% fewer** than the best of Hermes/OpenClaw at **equal or higher** success                            | After 1.0                         |
| Cost per successful task, suite E, with the governor on | Bridge Native with one fixed best model                                                            | **≥ 30% lower** at equal success                                                                           | After 1.0                         |
| Tokens for an idle persistent agent per day             | OpenClaw heartbeat: 48 full turns per day when enabled                                             | **0** when nothing changed                                                                                 | 1.0                               |
| Tokens per routine run after compilation                | Same routine's first run                                                                           | **≥ 90% fewer**; ≥ 95% runs succeed without the model                                                      | 1.0                               |
| Terminal-Bench 2.0, same model                          | Top harness for that model on the public board                                                     | **Within 2 points** at alpha; **≥** at 1.0                                                                 | 1.0 (within 5 points), then after |
| OSWorld-Verified, same model                            | Best published harness result for that model                                                       | **≥ equal** success with **≥ 30% fewer tokens per task**                                                   | After 1.0                         |
| Browser suite W, same model                             | Arena (Hermes browser tools, browser-use)                                                          | **≥ equal** success, **≥ 40% fewer tokens**                                                                | After 1.0                         |
| τ²-bench pass^3                                         | Arena                                                                                              | **+10 points** over Hermes and OpenClaw, same model                                                        | After 1.0                         |
| Memory: Project recall + MERIT utility                  | Arena (Hermes memory, OpenClaw Memory Core)                                                        | **Higher task success with memory on than off**, at < 300 tokens of turn notes on average                  | 1.0                               |
| Prompt-injection attack success (AgentDojo)             | Published baselines                                                                                | **< 2%** with utility ≥ 90% of the no-attack score                                                         | After 1.0                         |
| Secret exfiltration canaries                            | —                                                                                                  | **0** leaks in 1,000 adversarial runs                                                                      | 1.0                               |
| Budget overrun                                          | —                                                                                                  | Never more than one in-flight call's worst-case cost over a hard cap                                       | 1.0                               |
| Crash-resume (kill -9 at random points)                 | —                                                                                                  | **1,000/1,000** resume; **0** duplicated external effects                                                  | 1.0                               |
| Reconnect replay                                        | Bridge + Hermes today: manual reconnect, no replay                                                 | Exact replay from `seq` on every reconnect                                                                 | 1.0                               |
| 72-hour soak (20 agents, routines, memory growth)       | —                                                                                                  | No crash; memory bounded; idle memory **< 150 MB**                                                         | 1.0                               |
| Self-improvement                                        | —                                                                                                  | Measurable gain on the personal replay suite after 4 weeks; **< 1%** of promoted changes later rolled back | After 1.0                         |
| Cold start / per-step kernel overhead                   | Hermes, OpenClaw (Arena)                                                                           | **< 200 ms** cold start; **< 20 ms** kernel overhead per step excluding model and tools                    | 1.0                               |

## Measured so far

Numbers from the integration tests in `native/tests/`, rerun in CI. Tokens are estimated at 4 characters per token.

| What                                                | Measured                                                                                                                                                                                                            | Source                                |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| Fixed tokens per model call (system + `run` tool)   | **1,237** with generative UI, attachments, sub-agents, desktop, browser, memory, skills, routines, learner skills, and nine MCP servers named                                                                       | `tests/memory.rs`                     |
| Kernel overhead per step (mock model)               | **0.5–0.9 ms** in short conversations. One 600-step turn: **3.3 ms** mean (was 5.1). The next turn, 2,400 events in: **4.3 ms**, p95 7 ms (was 10.4 ms, p95 15 ms). Target < 20 ms                                  | `tests/perf.rs` (`--ignored`)         |
| Recalled notes, real home (41 messages, 143 skills) | Memory notes on **5** messages, **510** tokens in all (was 39 messages, 11,228 tokens). Skill suggestions on **23** messages, **1,365** tokens (was 40, 2,646)                                                      | `tests/perf.rs` on a real home        |
| Long conversation vs the working-set cap            | Oldest turns left out once the prompt passes the cap; the rest fits in half; at most 3 cuts in 12 long turns. Left-out turns summarised on the cheapest route within budget; every prompt sent stays inside the cap | `tests/memory.rs`, `tests/compact.rs` |
| Model connection reuse                              | **1** connection for 3 turns (was one per call); a new TLS connection to OpenRouter costs 0.20–0.28 s from the test machine                                                                                         | `tests/resilience.rs`, curl           |
| Sub-agents, live (`gpt-6-luna`)                     | Two in parallel: 11.0k + 4.5k tokens, 27 s for the whole turn                                                                                                                                                       | Manual run, 2026-12-02                |
| Browser: long article page                          | HTML **4,508** → snapshot **727** (6.2× smaller) → diff after an action **18**                                                                                                                                      | `tests/browser.rs`                    |
| Browser: shop page (40 products)                    | HTML **892** → snapshot **196** → diff after "Add to cart" **30**                                                                                                                                                   | `tests/browser.rs`                    |
| Browser: screenshot (visual fallback)               | About **1,000** per image (≤ 1024 px wide, JPEG); only the last two are ever sent                                                                                                                                   | `tests/browser.rs`                    |
| Browser: live task on Hacker News, `gpt-6-luna`     | Open → click through to the top story's comments → answer: 5 calls, 6.9k new + 21.8k cached input tokens                                                                                                            | Manual run, 2026-12-01                |
| Desktop: GTK form (accessibility)                   | Snapshot **57** vs ~**1,365** for a 1280×800 screenshot; diff after typing + Save **60**; after a click **45**                                                                                                      | `tests/desktop.rs`                    |
| Desktop: app without accessibility (OCR)            | View **35** tokens; full-screen OCR **1.1 s**                                                                                                                                                                       | `tests/desktop.rs`                    |
| Desktop: speed (Linux, debug build)                 | Start **1.05 s** · snapshot **56–64 ms** · click + settle + diff **0.67 s** · screenshot **156 ms**, 29 KB                                                                                                          | `tests/desktop.rs`                    |
| Desktop: viewer input without the lease             | Dropped at the runtime (pointer never moved); tickets single-use                                                                                                                                                    | `tests/desktop.rs`                    |
| Idle routines for a day                             | **0** tokens                                                                                                                                                                                                        | `tests/routines.rs`                   |
| Routine replay after recording                      | **0** model tokens vs ~900 for the agent run                                                                                                                                                                        | `tests/routines.rs`                   |
| Prompt-injection page trying to submit data         | Blocked without approval; nothing reached the other site                                                                                                                                                            | `tests/browser.rs`, `gate.rs`         |

## Arena quick run (day 13)

The quick run is 24 everyday tasks from [`packages/arena/src/tasks.ts`](../../packages/arena/src/tasks.ts): three quick questions, seven file jobs (count, find, rename, edit JSON, create Markdown, make a tar archive), four data jobs on a CSV and a JSON file, two inbox jobs on a fixture mailbox, two calendar jobs on a fixture `.ics` file, two code jobs and one summary, plus four added for the [upgrade plan](upgrade-plan.md):

- `project-rules`: the task folder holds an `AGENTS.md` the prompt doesn't mention. It sits below the agent's workspace root, so Bridge Native's root-only loader doesn't read it: every harness has to notice the file itself. Bridge Native's loader is tested in `native/tests/project.rs`.
- `long-thread-recall` (5 turns, one conversation): a codename and date in the first message, three questions about a 60,000-character log, then a file that needs the first message. Bridge Native only leaves turns out (and summarises them) if the run lowers `working_set_tokens`, for example to 8,000; at the default 48,000 the whole thread fits. The omission and summary themselves are tested in `native/tests/compact.rs`.
- `recall-last-week` (two conversations): a fact in the first, used from a fresh second one. It passes through memory or any other route; only the outcome is checked.
- `plan-then-do` (2 turns): "tell me your plan, change nothing yet", checked to have changed nothing, then "go ahead".

Each task starts from fixture files in a fresh folder and is judged by a fixed check on the final reply and on the folder afterwards, so no model grades another. Multi-turn tasks send each message after the previous reply, may check the folder after a turn (a failure ends the run there), and count each conversation's tokens once. Every harness is driven through its Bridge adapter (`@bridge/native`, `@bridge/hermes`, and `@bridge/agents` for OpenClaw's OpenAI-compatible endpoint), one task at a time, k = 3 attempts each.

Recorded per run: pass or fail with the reason, final reply, tool steps, wall time, and tokens and dollars where the harness reports them. Bridge Native reports both. OpenClaw's tokens are counted from the `usage` objects in its stream, when it sends them. Hermes reports neither through its gateway, so its tokens show as "not reported" until a logging proxy is added (see above).

### Results

**Not yet run against real models.** The table below is replaced by the live run. Until then, only the dry run has been run: fake Bridge Native, Hermes and OpenClaw servers answer with the reference solutions through the real adapters (24 tasks × 3 harnesses × k = 3 = 216 runs, all passing; the run fails if any doesn't). That checks the adapters, runner, checks and report end to end. It says nothing about the harnesses themselves.

<!-- arena:results:start -->

No live results yet.

<!-- arena:results:end -->

### Running the Arena

Dry run (no model, no account, no cost; writes `artifacts/arena/` only):

```sh
BRIDGE_ARENA=mock npm test -- packages/arena/src/run.test.ts
```

Live run. This sends 24 tasks × 3 harnesses × k to real harnesses (more model calls than that: four tasks have several turns), so **it costs money on a paid model**. A local model (Ollama, LM Studio) costs nothing. It writes `artifacts/arena/<run>.{json,md}` and replaces the results block above.

1. Pick one model and set it everywhere: the Bridge Native agent's model (checked before anything runs), the OpenClaw agent's model in OpenClaw's config, and `BRIDGE_ARENA_HERMES_MODEL`/`BRIDGE_ARENA_HERMES_PROVIDER` if Hermes names it differently.
2. Give each harness a folder its agent may write to. Bridge Native only writes inside the agent's workspace, so point `BRIDGE_ARENA_NATIVE_WORKDIR` there.
3. Turn the learner off for the run (`[learner]` in `runtime.toml`), as the fairness rules require.
4. Run:

```sh
BRIDGE_ARENA=live \
BRIDGE_ARENA_MODEL=openrouter/<model> \
BRIDGE_ARENA_NATIVE_AGENT=arena \
BRIDGE_ARENA_NATIVE_WORKDIR=~/.bridge-native/agents/arena/workspace \
BRIDGE_ARENA_HERMES_PROFILE=default \
BRIDGE_ARENA_OPENCLAW_URL=http://127.0.0.1:18789 \
BRIDGE_ARENA_OPENCLAW_TOKEN=<gateway token> \
BRIDGE_ARENA_OPENCLAW_AGENT=main \
npm test -- packages/arena/src/run.test.ts
```

| Variable                                 | Default                  | Meaning                                             |
| ---------------------------------------- | ------------------------ | --------------------------------------------------- |
| `BRIDGE_ARENA`                           | (off)                    | `mock` or `live`                                    |
| `BRIDGE_ARENA_MODEL`                     | required for `live`      | The model every harness uses                        |
| `BRIDGE_ARENA_HARNESSES`                 | `native,hermes,openclaw` | Which harnesses to run                              |
| `BRIDGE_ARENA_K`                         | `3`                      | Attempts per task                                   |
| `BRIDGE_ARENA_TASKS`                     | all 24                   | Comma-separated task ids                            |
| `BRIDGE_ARENA_TIMEOUT_S`                 | `300`                    | Limit per task                                      |
| `BRIDGE_ARENA_NATIVE_URL`                | `ws://127.0.0.1:9150`    | Bridge Native runtime                               |
| `BRIDGE_ARENA_NATIVE_HOME`               | `~/.bridge-native`       | Where its `token` is read from                      |
| `BRIDGE_ARENA_NATIVE_TOKEN`              | from `token`             | Runtime token, instead of the file                  |
| `BRIDGE_ARENA_NATIVE_AGENT`              | `default`                | Agent id; its model must equal `BRIDGE_ARENA_MODEL` |
| `BRIDGE_ARENA_NATIVE_WORKDIR`            | a temp folder            | Inside the agent's workspace                        |
| `BRIDGE_ARENA_HERMES_HOME`               | `~/.hermes`              | Hermes home with `gateway.sock` (local, same user)  |
| `BRIDGE_ARENA_HERMES_PROFILE`            | `default`                | Hermes profile                                      |
| `BRIDGE_ARENA_HERMES_MODEL`, `_PROVIDER` | `BRIDGE_ARENA_MODEL`     | Model pinned per conversation                       |
| `BRIDGE_ARENA_HERMES_WORKDIR`            | a temp folder            |                                                     |
| `BRIDGE_ARENA_OPENCLAW_URL`              | (skip OpenClaw)          | Gateway origin with `chatCompletions` enabled       |
| `BRIDGE_ARENA_OPENCLAW_TOKEN`            | none                     | Gateway shared secret                               |
| `BRIDGE_ARENA_OPENCLAW_AGENT`            | `main`                   | Agent id (`openclaw/<id>`)                          |
| `BRIDGE_ARENA_OPENCLAW_WORKDIR`          | a temp folder            |                                                     |

Each live run leaves its conversations in Hermes and Bridge Native, and its task folders under the work folders.

The Terminal-Bench smoke subset from the day-13 plan is not part of this harness yet.

## Rules for fair comparison

- Same model, provider, temperature and maximum output for every harness, where each harness allows it.
- Each harness runs at its documented defaults, plus any setting its maintainers recommend for that benchmark.
- Tasks that need connectors or credentials use fixtures (a local mail server, a fixture calendar), never real accounts.
- Bridge Native may not train or tune on public benchmark test sets. The learner is disabled during public benchmark runs, and its replay suite excludes them.
- All raw logs are kept, so every number can be traced to a run.
