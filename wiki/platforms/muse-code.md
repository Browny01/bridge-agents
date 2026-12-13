---
description: Run Meta's Muse Code coding agent inside Bridge over the Agent Client Protocol.
---

# Muse Code (ACP)

Muse Code is Meta's terminal coding agent. `muse acp` serves the Agent Client Protocol (ACP) v1 over stdio, and Bridge is the client. This works **in the desktop app only**, because only the desktop app can start local programs. The web preview and mobile apps cannot.

## Set up

1. Install Muse Code and run `muse login` once in a terminal. Bridge stores no Muse key and passes none to the process.
2. In Bridge choose **Muse Code** under **Settings → Connections → Add an agent platform**.
3. Choose the project folder Muse Code may work in.
4. Bridge starts `muse acp` itself (no shell, fixed arguments) and stops it when you disconnect or quit.

If Muse Code is not signed in, Bridge shows "Muse Code is not signed in … Run `muse login` in a terminal".

If your PATH uses a version-manager shim that points at a different executable, enter the actual Muse executable path.

## What Bridge supports

* One agent per project folder, with `session/new`, `session/list` and `session/load` (transcript replay) when Muse Code advertises them.
* Streamed replies, tool-call rows and plan rows.
* Permission requests as Bridge approval cards: allow once, always, deny, or the agent's own option names. Cancelling answers open requests with `cancelled` and sends `session/cancel`.
* Thoughts, usage and command lists are not shown.
* Bridge declares **no** file-system or terminal capabilities, so requests for `fs/*` and `terminal/*` are refused as method-not-found.
* If the process exits mid-turn, the turn ends with an error that includes the exit code and the last lines of stderr. The prompt is never resubmitted. The next action starts a fresh process and reloads the conversation.

## How the launcher keeps this safe

The launcher (`acp_spawn`, `acp_send`, `acp_close` in the desktop host) is deliberately narrow:

* An allowlist maps agent id to binary name and fixed arguments. Only `muse-code` → `muse acp` exists.
* The binary is either a path you confirmed whose file name is `muse`, or a lookup over absolute PATH entries, with symlinks resolved to an executable of the allowlisted name.
* No shell is used, extra arguments are refused, and the environment is cleared except an allowlist (PATH, HOME, locale, temp, XDG, D-Bus session, proxy and certificate variables).
* The working directory is the project folder you chose. It cannot be `/` or your home folder itself. Every frame that names a folder must stay inside it. `mcpServers` and `additionalDirectories` must be empty.
* Frames and lines are capped at 4 MiB.
* On Unix the process group is killed on disconnect, when the handle is dropped and when the app exits. On Linux the direct child also gets a kill signal if Bridge crashes.

{% hint style="info" %}
**Not yet verified:** a real Muse Code model turn with tool calls and permission requests (it needs your `muse login`), and launches on Windows and macOS.
{% endhint %}

Muse Code's ACP guide: [meta-models.github.io/muse-code-sdk/next/guides/editors-acp/](https://meta-models.github.io/muse-code-sdk/next/guides/editors-acp/).
