---
description: Every bridge command and what it does.
---

# Command-line reference

`bridge` is the Bridge Native command-line program. Every command accepts `--home DIR` before the command name to use a different state folder. `bridge help` prints the list below.

The `--plan` flag, `/approve` and `bridge history` arrived in v0.3.1. They are not in v0.3.0.

| Command | What it does |
| --- | --- |
| `bridge serve` | Run the service (WebSocket on the `listen` address from `runtime.toml`) |
| `bridge chat [--agent ID] [--new] [--plan] [--attach FILE]... MESSAGE` | Send a message and stream the reply in the terminal. Reuses the agent's last CLI session unless `--new`. Use `/compact` to summarise earlier turns or `--plan` to [plan before acting](slash-commands.md#plan-and-approve-a-task). |
| `bridge history [--agent ID] [--limit N] QUERY` | Search your messages and agent replies across agents, or restrict the search to one agent. The default is 10 results (range 1–100). |
| `bridge token` | Print the pairing token for Bridge |
| `bridge service install` / `bridge service uninstall` | Run in the background at login (systemd or launchd), or remove it |
| `bridge login chatgpt` | Sign in with your ChatGPT subscription (device code) |
| `bridge usage` | Show total tokens and cost |
| `bridge secret set NAME [--host HOST]... [--shell]` | Store a secret agents can use but never see |
| `bridge secret list` / `bridge secret rm NAME` | List or remove stored secrets |
| `bridge policy test` | Check `policy.toml` and its examples |
| `bridge import hermes\|openclaw [DIR]` | Bring in personas, memory, skills and MCP servers. See [Importing](importing.md). |
| `bridge routines [list]` | Scheduled routines and when they run next |
| `bridge routines run ID` | Run a routine now and print the result |
| `bridge routines when TEXT` | Check a schedule, such as `'every weekday at 9am'` |
| `bridge browser status` / `bridge browser forget AGENT` | The managed browser. `forget` signs an agent out of every site. |
| `bridge desktop status` / `bridge desktop forget AGENT` | The agents' virtual desktops |
| `bridge link status` / `on` / `off` / `token PLATFORM` / `revoke PLATFORM` | Agent Link for `grok-bot`, `openai-dots`, `muse-app` (the app does this itself) |
| `bridge a2a` | A2A addresses of your agents and their token |
| `bridge project [status\|trust\|deny\|forget] [--agent ID]` | Whether you approved this version of the workspace's `AGENTS.md`, `CLAUDE.md` or `.cursorrules` |
| `bridge skills list` | Installed skills |
| `bridge mcp list` / `tools NAME` / `login NAME` | MCP servers: list, show tools, sign in (OAuth) |
| `bridge version` | Print the version |

For example, `bridge history --agent default --limit 5 "staging server"` shows up to five matches with dates, conversation titles and snippets. Search indexes message text and excludes tool output.

`bridge chat --attach FILE "message"` attaches a file (up to 25 MB each) to a message. Each file is saved in the agent's workspace under `uploads/`.
