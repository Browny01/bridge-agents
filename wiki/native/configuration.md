---
description: The runtime.toml settings that control Bridge Native.
---

# Configuration: runtime.toml

`~/.bridge-native/runtime.toml` holds providers, agents and hard budgets. It is created from a commented template the first time the runtime starts. Top-level keys such as `listen` and `timezone` must come **before** the first `[table]` or `[[array]]` header, as in any TOML file.

## Top level

| Key | Default | Meaning |
| --- | --- | --- |
| `listen` | `127.0.0.1:9150` | Where the service listens |
| `timezone` | the computer's | Time zone for routines and the agent's idea of today, such as `"Australia/Perth"` |
| `codex_enabled` | `true` | Default for the Codex CLI provider. Settings overrides this value. The older `experimental_codex` key still works |
| `conformance_clis` | `[]` | Development only: treats the listed disabled CLI providers (such as `"grok-build"`) as experimental so a local conformance run can enable them |

## [limits]

Hard limits are enforced before every model call.

| Key | Default | Meaning |
| --- | --- | --- |
| `max_steps_per_turn` | 40 | Steps one request may take |
| `cell_timeout_seconds` | 120 | Time limit for one program step |
| `working_set_tokens` | 48000 | Older turns past this are left out (and summarised) |
| `daily_usd` | none | Model spend cap per UTC day across all agents |
| `turn_usd` | none | Model spend cap for one request, including every step |
| `turn_tokens` | 1000000 | Prompt tokens per turn, even on subscription models |
| `summarise_omitted` | `true` | Summarise left-out turns with one extra call |

## [[providers]] and [[providers.models]]

```toml
[[providers]]
id = "openrouter"
kind = "openai"                    # "openai", "responses", "anthropic"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY" # the variable name, never the key

# Your ChatGPT subscription (run `bridge login chatgpt` once):
[[providers]]
id = "chatgpt"
kind = "responses"
auth = "chatgpt"
effort = "medium"                  # low, medium or high

[[providers]]
id = "anthropic"
kind = "anthropic"
api_key_env = "ANTHROPIC_API_KEY"

[[providers.models]]               # optional prices, in US dollars per million tokens
id = "claude-sonnet-4-5"
input = 3.0
output = 15.0
cache_read = 0.3
cache_write = 3.75
```

Model entries can also set `context`, `max_output` and `vision`. Local servers work too: set `kind = "openai"` and `base_url = "http://127.0.0.1:11434/v1"` for Ollama.

## [[agents]] and the compute governor

```toml
[[agents]]
id = "default"
name = "Assistant"
model = "chatgpt/gpt-6-luna"                    # the top tier
tiers = ["openrouter/google/gemini-3-flash"]    # cheaper models tried first (optional)
compute = "balanced"                            # "cheap", "balanced" (default) or "best"
```

Other agent keys are `workspace` and `persona`. Each step's model and reasoning effort are chosen inside your budgets:

* The ladder is: the cheaper tiers, then the agent's model, then that model at higher effort.
* `cheap` starts at low effort, `balanced` at the provider's effort, and `best` uses the top model at high effort every step. The agent editor in Bridge has the same setting (**Compute**), but `tiers` stay in `runtime.toml`.
* A turn starts at the bottom and climbs one rung for each sign of trouble: two failed steps in a row, a failed check, a repeated step, you stepping in mid-turn or correcting the last answer, or a turn running past ten steps. The next turn starts at the bottom again.
* Every change is journaled with its reason and shown in `bridge chat` and in Bridge's budget chip.
* Encrypted reasoning only replays on the model that produced it, so switching models costs some prompt caching.

## [context]

```toml
[context]
project_files = ["AGENTS.md", "CLAUDE.md", ".cursorrules"]
```

See [Project instructions](project-instructions.md).

## [browser] and [desktop]

```toml
[browser]
# path = "/usr/bin/chromium"   # if it is not found automatically
# idle_minutes = 15

[desktop]
# size = "1280x800"
# idle_minutes = 60            # 0 keeps it running
# ocr = true
```

See [Browser, desktop and other abilities](abilities.md).

## [learner]

```toml
[learner]
enabled = true     # run every night ("Learn now" always works)
hour = 3           # local hour
min_repeats = 2    # conversations a step must succeed in
days = 30          # how far back to look
```

## [agent_link]

Most people never edit this: turn Agent Link on and off in Bridge (**Settings → Connections**). That choice is saved by the app and overrides the section below.

```toml
[agent_link]
enabled = false                # the app's on/off switch wins once you have used it
listen = "127.0.0.1:9151"      # loopback only
requests_per_minute = 60
```

See [Agent Link](../platforms/agent-link.md).

## [[peers]]

Remote A2A agents your agents can ask:

```toml
[[peers]]
name = "reviewer"
url = "https://agents.example.com/a2a/reviewer"
token_env = "REVIEWER_TOKEN"
description = "Reviews pull requests"
```

## Other files

| File | Purpose |
| --- | --- |
| `~/.bridge-native/secrets/providers/<id>` | API keys saved in **Settings → Providers** (owner-only, write-only from the UI) |
| `~/.bridge-native/env` | Fallback `KEY=value` lines for API keys |
| `~/.bridge-native/policy.toml` | [Permissions](../concepts/permissions.md) |
| `~/.bridge-native/mcp.toml` | [MCP servers](../concepts/mcp-servers.md) |
