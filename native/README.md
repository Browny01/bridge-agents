# Bridge Native

Bridge's own agent runtime: one local-first service that Bridge Desktop, Bridge Mobile and the browser site connect to. Design: [docs/native](../docs/native/README.md).

## Run it

```sh
cargo build --release
./target/release/bridge-native serve          # writes ~/.bridge-native/runtime.toml on first run
./target/release/bridge-native chat "what is in my workspace?"
./target/release/bridge-native token          # pairing token for Bridge
```

Edit `~/.bridge-native/runtime.toml` to add providers (OpenAI-compatible servers such as OpenRouter, Ollama and LM Studio, or Anthropic) and agents. API keys are read from the environment variable each provider names in `api_key_env`.

## Layout

| Module    | Job                                                                         |
| --------- | --------------------------------------------------------------------------- |
| `journal` | Append-only event log (SQLite WAL) and content-addressed blobs with handles |
| `engine`  | Turn state machine: steering, cancel, crash resume                          |
| `context` | Prompt compiler: stable cached prefix, receipts, cost-based folding         |
| `model`   | OpenAI-compatible, Anthropic and scripted mock adapters                     |
| `cells`   | QuickJS sandbox for model-written JavaScript                                |
| `host`    | Functions cells can call (`fs`, `sh`, `py`, `web`, `expand`, `store`)       |
| `gate`    | Checks every capability a cell uses                                         |
| `server`  | Bridge Native Protocol: JSON-RPC over WebSocket with replay                 |

## Test

```sh
cargo test        # unit tests plus end-to-end tests that kill -9 the server mid-cell
```
