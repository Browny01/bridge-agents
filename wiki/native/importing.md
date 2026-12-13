---
description: Bring your Hermes or OpenClaw setup into Bridge Native.
---

# Importing from Hermes and OpenClaw

```sh
bridge import hermes      # ~/.hermes (or $HERMES_HOME, or a folder you name)
bridge import openclaw    # ~/.openclaw
```

## From Hermes

| From Hermes | Becomes |
| --- | --- |
| `SOUL.md` | the default agent's persona, if it has none yet |
| `profiles/<name>/` | one agent each, with its persona and memory |
| `memories/USER.md` | lines in `user.md`, then saved facts |
| `memories/MEMORY.md` | one saved fact per entry |
| `skills/**/SKILL.md` | skills |
| `mcp_servers` in `config.yaml` | `mcp.toml` (local servers marked trusted) |

Hermes scheduled jobs: script-only jobs become trusted script routines, script-plus-agent jobs become check watchers, and jobs that delivered to Telegram now deliver to their conversation in Bridge.

## From OpenClaw

OpenClaw maps the same way: its agents' workspaces (`IDENTITY.md`, `SOUL.md`, `USER.md`, `MEMORY.md`, daily notes), its skills and plugin skills, and `mcp.servers` from `openclaw.json`.

## Safe to run

* Nothing existing is overwritten, and running an import again adds nothing new.
* Memory and skills land in one commit, so an import can be undone from **Settings → Memory → History**.
* Hermes and OpenClaw files are only read.
