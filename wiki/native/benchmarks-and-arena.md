---
description: How Bridge Native is measured, and how to run the Arena yourself.
---

# Benchmarks and the Arena

Bridge Native is designed to use few tokens. The **Arena** is the measurement rig in the repository (`packages/arena`) built to test that, and this page explains what it is, what it has and has not shown, and how to run it.

{% hint style="warning" %}
**There are no live Arena results yet.** The Arena has run against mock servers only. No published number compares Bridge Native with Hermes or OpenClaw on real models. The targets on this page are goals, not measurements.
{% endhint %}

## What the Arena does

* Runs everyday tasks against Bridge Native, Hermes and OpenClaw through their Bridge adapters, one task at a time, with the same model, `k = 3` attempts each.
* The quick run has 24 tasks: quick questions, file jobs, data jobs on a CSV and a JSON file, inbox and calendar jobs on fixture files, code jobs and a summary, plus four tasks for long conversations and project rules (`project-rules`, `long-thread-recall`, `recall-last-week` and `plan-then-do`).
* Every task starts from fixture files in a fresh folder and is judged by a fixed check on the final reply and on the folder afterwards. No model grades another.
* It records pass or fail with the reason, the final reply, tool steps, wall time, and tokens and dollars where the harness reports them.

### Fair-comparison rules

* Same model, provider, temperature and maximum output for every harness, where each allows it.
* Each harness runs at its documented defaults, plus any setting its maintainers recommend for that benchmark.
* Tasks that need connectors or credentials use fixtures, never real accounts.
* Bridge Native may not train or tune on public benchmark test sets. The learner is disabled during public benchmark runs.
* All raw logs are kept, so every number can be traced to a run.

## Run it

Dry run (no model, no account, no cost; writes `artifacts/arena/` only):

```sh
BRIDGE_ARENA=mock npm test -- packages/arena/src/run.test.ts
```

Live run. This sends every task to every harness `k` times, with more model calls than that because some tasks have several turns, so **it costs money on a paid model**. A local model (Ollama or LM Studio) costs nothing. Pick one model and set it everywhere, give each harness a folder its agent may write to, and turn the learner off for the run (`[learner]` in `runtime.toml`). Then set `BRIDGE_ARENA=live` and the `BRIDGE_ARENA_*` variables for each harness:

```sh
BRIDGE_ARENA=live \
BRIDGE_ARENA_MODEL=openrouter/<model> \
BRIDGE_ARENA_NATIVE_AGENT=arena \
BRIDGE_ARENA_NATIVE_WORKDIR=~/.bridge-native/agents/arena/workspace \
npm test -- packages/arena/src/run.test.ts
```

The full list of environment variables for Hermes and OpenClaw is in [`docs/native/benchmarks.md`](https://github.com/Browny01/bridge-agents/blob/master/docs/native/benchmarks.md#running-the-arena). Each live run leaves its conversations in Hermes and Bridge Native, and its task folders under the work folders. Reports are written to `artifacts/arena/<run>.{json,md}`.

## Measured so far

The numbers that exist come from the integration tests in `native/tests/`, rerun in CI. Tokens are estimated at four characters per token. For example, the fixed prompt per model call (system prompt plus the `run` tool) is 1,237 tokens with generative UI, attachments, sub-agents, desktop, browser, memory, skills, routines, learner skills and nine MCP servers named. See [`benchmarks.md`](https://github.com/Browny01/bridge-agents/blob/master/docs/native/benchmarks.md) for the table and the full list of targets.
