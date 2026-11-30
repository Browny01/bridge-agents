# Bridge Native

Bridge Native is Bridge's own open-source agent runtime: one small, local-first daemon that Bridge Desktop, Bridge Mobile and the browser site connect to next to Hermes, OpenClaw and the other platforms.

**Status:** in development. Code lives in [`native/`](../../native). See [plan.md](plan.md) for what is done and what is next.

| Document                           | Contents                                                                                                                         |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| [research.md](research.md)         | What Hermes, OpenClaw, Pi, Agent Zero, Codex, goose, Letta, Grok Bot and others do well and badly, with measurements and sources |
| [architecture.md](architecture.md) | The design, component by component                                                                                               |
| [benchmarks.md](benchmarks.md)     | How "better" is measured, baselines and targets                                                                                  |
| [plan.md](plan.md)                 | 14-day plan to 1.0, then continuous improvement                                                                                  |

## The idea in one paragraph

Today's harnesses grow one long chat transcript, send ~5–15k tokens of instructions and tool schemas on every call, wake full agents on timers, ask permission by pattern-matching commands, and let the model edit its own memory and prompts without tests. Bridge Native inverts these defaults:

- **Code decides, the model judges.** Deterministic code handles scheduling, compaction, indexing, policy and replaying known procedures, so model calls go only to work that needs judgement.
- **Context is compiled, not accumulated.** Each prompt is built from an event journal, with tool outputs kept behind handles.
- **Side effects are transactions.** Reversible work runs freely inside snapshots; irreversible work goes through an outbox.
- **Learning is versioned.** Every learned change is tested and reversible, like a code change.

## Ten things it does differently

1. **About 2k tokens of fixed overhead with full capability.** Pi-sized overhead, Hermes-sized capability. Hermes measures about 12k.
2. **Context compiler.** Receipts and handles replace raw tool output. Compaction happens when its measured cost pays off. A working-set cap protects quality.
3. **Code cells as actions.** One `run` tool, a TypeScript-style API index, lazy namespaces, and the model sees only what it prints.
4. **Muscle memory.** Successful browser, desktop and routine runs compile into scripts that replay without the model and self-heal on change.
5. **Zero-token idle.** Watchers and schedules are code; agents wake only when something changed.
6. **Undo-first autonomy.** Capabilities, snapshots, an outbox with undo windows, taint tracking against prompt injection, and secrets the model never sees.
7. **Memory that earns its place.** Beliefs carry provenance, evidence and a measured usefulness score, live in git, and are consolidated offline.
8. **Per-step compute governor.** Hard budgets, signal-driven escalation, consult-at-checkpoints, and routing learned from your own outcomes.
9. **Generative UI bound to data.** Declarative charts, tables, forms and live dashboards whose data never passes through the model, plus MCP Apps compatibility.
10. **Safe evolution.** Skills mined from real successes come with tests, then go through a replay suite, a canary and auto-rollback. The judge and the safety layers are out of the learner's reach.
