# Bridge Native

Bridge's own agent runtime: one local-first service that Bridge Desktop, Bridge Mobile and the browser site connect to. Design: [docs/native](../docs/native/README.md). What works today: [ROADMAP.md](../ROADMAP.md).

## Run it

```sh
cargo build --release
./target/release/bridge-native service install   # run in the background at login (systemd / launchd)
./target/release/bridge-native chat "what is in my workspace?"
./target/release/bridge-native token             # pairing token for Bridge
```

`~/.bridge-native/runtime.toml` holds providers, agents and hard budgets (`[limits]`). API keys go in `~/.bridge-native/env` as `KEY=value` lines; each provider names its key in `api_key_env`. For a ChatGPT subscription, run `bridge-native login chatgpt`.

## Permissions

Every action a cell takes is checked against `~/.bridge-native/policy.toml`. Edits apply immediately. `bridge-native policy test` checks the file and its examples.

| Effect   | What it covers                                                | Default                       |
| -------- | ------------------------------------------------------------- | ----------------------------- |
| `read`   | reading local files (credential stores are always off limits) | allow                         |
| `write`  | changing files in the agent's workspace                       | allow, with undo in Bridge    |
| `exec`   | `sh` and `py`, inside the OS sandbox                          | allow                         |
| `fetch`  | web search, page fetch, GET requests                          | allow                         |
| `send`   | POST, PUT, DELETE and anything else that leaves your computer | wait 60 s for undo, then send |
| `secret` | using a stored secret in a request or command                 | allow, to its declared hosts  |

**Decisions.**

- Each effect can be `allow`, `undo` (sends wait out the undo window), `ask` (a card in Bridge: allow once, for this conversation, always, or deny) or `deny`.
- "Always allow" writes a rule into `policy.toml` that you can read and remove.
- A policy whose examples don't hold is rejected as a whole. Until it's fixed, only reads are allowed.

**Undo.** Before a cell changes anything, the runtime checkpoints the workspace in a shadow git repository under `~/.bridge-native/snapshots/`. Your own git history isn't touched. Bridge shows **Undo file changes** under any step that changed files.

**Prompt injection.** Once a conversation has read web content:

- sends and secret use need your approval, whatever the policy says;
- shell commands run with no network access.

**Sandbox.** `sh` and `py` run under Landlock on Linux (5.13+; network blocking needs 6.7+) and Seatbelt on macOS.

- They can read everything except credential stores and the runtime's own files.
- They can write only to the workspace, temp folders and package caches. Add more with `[sandbox] writable` in `policy.toml`.
- They never see the runtime's environment, so model API keys stay out of reach.

**Secrets.** `bridge-native secret set github --host api.github.com` stores a value that cells use as `secret("github")`.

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
- Each saved fact records where it came from: you, the agent, or the agent with your approval.
- Saving a subject again replaces it; the old text stays in git.
- Once a conversation has read web content, saving to memory needs your approval.

Cells use `memory.profile()`, `memory.save(subject, text, {shared})`, `memory.search(query)`, `memory.read(subject)` and `memory.forget(subject)`.

## Layout

| Module       | Job                                                                         |
| ------------ | --------------------------------------------------------------------------- |
| `journal`    | Append-only event log (SQLite WAL) and content-addressed blobs with handles |
| `engine`     | Turn state machine: steering, cancel, crash resume, budgets                 |
| `context`    | Prompt compiler: stable cached prefix, receipts, cost-based folding         |
| `model`      | OpenAI (Chat Completions and Responses), Anthropic and scripted mock        |
| `cells`      | QuickJS sandbox for model-written JavaScript                                |
| `host`       | Functions cells can call, each routed through the gate and policy           |
| `gate`       | Path scope and protected paths                                              |
| `policy`     | Effect classes, `policy.toml` rules with tests, grants                      |
| `approvals`  | Approval cards and staged sends that cells wait on                          |
| `sandbox`    | Landlock and Seatbelt for `sh` and `py`                                     |
| `checkpoint` | Shadow-git workspace checkpoints and restore                                |
| `secrets`    | Secret vault, placeholders, substitution and scrubbing                      |
| `memory`     | Memory repository, beliefs, FTS5 recall and history                         |
| `server`     | Bridge Native Protocol: JSON-RPC over WebSocket with replay                 |

## Test

```sh
cargo test        # unit tests, permission tests, and end-to-end tests that kill -9 the server mid-cell
```
