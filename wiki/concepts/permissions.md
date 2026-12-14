---
description: How Bridge Native decides what an agent may do, and when it asks you.
---

# Permissions and approvals

Every action a Bridge Native agent takes is checked against `~/.bridge-native/policy.toml`. Edits to the file apply immediately, and `bridge policy test` checks the file and its built-in examples.

## Effects and their defaults

| Effect | What it covers | Default |
| --- | --- | --- |
| `read` | Reading local files. Credential stores are always off limits. | allow |
| `write` | Changing files in the agent's workspace | allow, with undo in Bridge |
| `exec` | `sh` and `py`, inside the OS sandbox | allow |
| `fetch` | Web search, page fetch, GET requests | allow. Asks for addresses on this computer or network. |
| `send` | POST, PUT, DELETE and anything else that leaves your computer | waits 60 seconds for undo, then sends |
| `secret` | Using a stored secret in a request or command | allow, to its declared hosts |
| `computer` | Clicking and typing on the agent's desktop (your real screen always asks) | allow |
| `agent` | Asking another agent (native, in Bridge, or over A2A) | allow |

## Decisions

Each effect can be:

* `allow`: do it.
* `undo`: sends wait out an undo window first.
* `ask`: show an approval card in Bridge. You choose allow once, allow for this conversation, always, or deny.
* `deny`: refuse.

"Always allow" writes a rule into `policy.toml` that you can read and remove. A policy whose examples do not hold is rejected as a whole, and until it is fixed only reads are allowed.

<Callout type="info">

Approval cards that wait too long expire as **deny**. Staged sends that nobody cancels go out when their undo window ends. Routine runs that need approval wait for the `approval_minutes` limit (30 by default) and then stop safely.

</Callout>

## Your computer and network are opt-in

Fetching `localhost`, a private or link-local address (including cloud metadata) or a `.local` name asks first, unless a `fetch` rule allows it. That holds when a public page redirects there and when a public name resolves there (checked again at connect time, to defend against DNS rebinding). Routine page watches need a rule, because no one is there to ask. Requests that carry secrets do not follow redirects.

Rules live in `policy.toml`. They are checked in order and the first match wins. `match` and `not_match` are examples that must hold, so a typo cannot silently widen a rule. This rule lets agents reach a local development server:

```toml
[[rules]]
effect = "fetch"
target = "http://localhost:3000/**"
decision = "allow"
match = ["http://localhost:3000/api/health"]
not_match = ["http://localhost:8080/"]
```

The `[defaults]` table sets the decision for each effect (`read`, `write`, `exec`, `fetch`, `send`, `secret`, `memory`, `tool`, `routine`, `computer`, `agent`) and holds `undo_seconds` (60 by default) and `approval_minutes` (30 by default). Setting `mode = "required"` under `[sandbox]` refuses shell commands when the OS sandbox is unavailable.

<Callout type="info">

Shell (`exec`) rules match the command's text. They steer an honest agent but are not a security boundary. The OS sandbox is.

</Callout>

## Prompt injection

Once a conversation has read web content (or other untrusted content such as untrusted MCP results, screen text or another agent's answer):

* Sends and secret use need your approval, whatever the policy says.
* Memory writes, MCP calls, routine changes and agent asks also need approval.
* "Always allow" is not offered on those cards.
* Shell commands run with no network access.

## Sandbox

`sh` and `py` run under Landlock on Linux (ABI 3 or newer, normally Linux 6.2 or newer, with TCP blocking from 6.7) and Seatbelt on macOS.

* They can read everything except credential stores and the runtime's own files.
* They can write only to the workspace, temp folders and package caches. Add more with `[sandbox] writable` in `policy.toml`.
* They never see the runtime's environment, so model API keys stay out of reach.

Linux refuses sandboxed commands if it cannot enforce file protection, including protection against truncation. When a writable folder contains a protected path, Native grants access to existing siblings along the path. The shell cannot list those parent folders or create, remove or rename entries directly in them, even if the protected file does not exist yet. Existing sibling files remain editable and unprotected subfolders still allow new files. Keep the workspace separate from the runtime home for full access at the workspace root.

## Secrets

`bridge secret set github --host api.github.com` stores a value that agents use as `secret("github")`. The agent only ever sees a placeholder, the real value is inserted into requests to the hosts you named (and into shell environments only with `--shell`), and the value is scrubbed from all output.

## Related

* [Security model](../security/security-model.md)
* [Undo](undo.md)
