---
description: Fixes for the problems people hit most often.
---

# Troubleshooting

**Settings → Diagnostics** shows recent host diagnostics with credentials redacted. Host logs can include prompts and file paths, so review them before sharing.

## Install and launch

<details>

<summary>macOS says Bridge cannot be opened</summary>

The build is unsigned and not notarized. In Applications, **right-click Bridge and choose Open**, then confirm. If macOS still refuses, allow it in **System Settings → Privacy & Security**.

</details>

<details>

<summary>Linux: "Failed to initialize GTK"</summary>

GTK needs access to your graphical login session. Some embedded terminals do not inherit `DISPLAY` or `WAYLAND_DISPLAY`. Start Bridge from a desktop terminal or application menu. In a development checkout, `npm run tauri -- dev` recovers missing display settings from your systemd session. If there is no graphical session, it says so before starting.

On Wayland with a loaded NVIDIA driver, Bridge disables WebKitGTK's DMA-BUF renderer before starting GTK to avoid a known `Error 71 (Protocol error)` crash. An explicit `WEBKIT_DISABLE_DMABUF_RENDERER` value you set is respected.

</details>

<details>

<summary>Linux: remembered credentials do not stick</summary>

Bridge stores remembered remote credentials in the Secret Service (for example GNOME Keyring). If that store is locked or unavailable, credential use fails visibly. Unlock it, or turn **Remember** off.

</details>

## Connecting

<details>

<summary>Hermes: Bridge cannot find or attach to the gateway</summary>

* Start Hermes through its normal gateway workflow first.
* **Local Hermes → Connect** only works with a running default-home POSIX gateway. Custom Hermes homes and Windows local discovery are not supported yet. Use **Add an agent platform → Hermes Agent → Connect** instead.
* Remote connections need the gateway's HTTPS origin and session token. TLS, reverse-proxy WebSocket upgrades and host access policy must already be set up. A loopback SSH tunnel may use HTTP.

</details>

<details>

<summary>Bridge Native: Connect fails</summary>

* Bridge normally starts its bundled runtime for you (v0.3.1 and later). If you run your own, check it is running: `bridge serve` in a terminal, or `bridge service install` for the background service.
* The address is `http://127.0.0.1:9150` unless you changed `listen` in `runtime.toml`.
* For manual connections, paste the pairing token printed by `bridge token`. **This computer** reads it automatically.
* The browser preview cannot use secure connections. Use the desktop app.

</details>

<details>

<summary>OpenClaw: models do not appear</summary>

Set `gateway.http.endpoints.chatCompletions.enabled` to `true` in your OpenClaw config, and use the shared secret from `gateway.auth` as the key.

</details>

<details>

<summary>Muse Code: "Muse Code is not signed in"</summary>

Run `muse login` in a terminal, then try again. Muse Code only works in the desktop app. If your PATH uses a shim that points to another executable, enter the real Muse executable path.

</details>

<details>

<summary>Agent Link: "Waiting for … to check in"</summary>

The linked agent has not called Agent Link yet. Nothing is delivered until it checks in.

* Open **Settings → Connections** and the platform's panel. Step 1 should say Agent Link is on; if not, press **Turn on Agent Link**.
* Step 2 should say the address is **Reachable from the internet**. If it says it cannot reach the address, wait a few seconds after starting a tunnel and press **Check again**. A free tunnel gets a new address each time it starts, so add the new address to the platform.
* Confirm the platform sends `Authorization: Bearer <link token>`. A replaced or revoked token stops working. Press **Replace link token** in step 3 and paste the new one.
* Ask the agent to check `bridge_inbox`. Replies are picked up by polling every 15 seconds.
* Calls are limited to 60 a minute per platform.

</details>

## Bridge Native behaviour

<details>

<summary>Only reading works, and nothing else is allowed</summary>

A `policy.toml` that fails its own examples is rejected as a whole, and only reads are allowed until it is fixed. Run `bridge policy test` to see why.

</details>

<details>

<summary>Shell commands cannot reach the network</summary>

Once a conversation has read web content, shell commands run with no network access. Start a new conversation if you need network access in a shell step.

</details>

<details>

<summary>An agent keeps asking for approval</summary>

Choose **Allow for this conversation** to stop repeat questions in that conversation. **Always** adds a rule to `policy.toml`. After a conversation has read web content, risky actions always ask and "always allow" is not offered.

</details>

<details>

<summary>My AGENTS.md is not being used</summary>

It must be at the root of the agent's workspace, and you must approve that version. Run `bridge project status`. Files over 256 KB, hardlinked files and symlinks that leave the workspace are ignored.

</details>

<details>

<summary>The agent forgot earlier parts of a long conversation</summary>

Past `working_set_tokens` (48,000 by default) the oldest turns are left out of what the agent sees and are summarised. Bridge still shows the whole conversation. Use `/compact keep …` to choose what the summary keeps, or raise `working_set_tokens` in `[limits]`.

</details>

<details>

<summary>Desktop or browser tools are unavailable on Linux</summary>

Run `bridge desktop status` for a list of missing packages (`Xvnc`, and recommended `dbus-daemon`, `at-spi2-core` and `tesseract`). For the browser, install a Chromium-based browser or set `[browser] path`.

</details>

<details>

<summary>System notifications do not appear</summary>

Turn them on in **Settings → Appearance**. If your system has blocked them for Bridge, allow them in your system settings. Notifications never include reply text.

</details>

## Still stuck?

Open an issue at [github.com/Browny01/bridge-agents/issues](https://github.com/Browny01/bridge-agents/issues) with your Bridge and platform versions and the boundary involved. Never include tokens, personal transcripts or raw gateway output. For security problems, see [Security model](../security/security-model.md#reporting-a-vulnerability).
