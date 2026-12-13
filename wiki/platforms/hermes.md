---
description: Connect the Hermes Agent gateway to Bridge.
---

# Hermes Agent

Hermes is the first backend Bridge was built for. Bridge is a client of Hermes' existing protocols and does not fork or embed Hermes source.

## Connect to a local Hermes

Start Hermes through its normal documented gateway workflow. Then in Bridge choose **Connect your first agent → This computer → Local Hermes → Connect** (or **Settings → Connections → This computer → Local Hermes → Connect**). Bridge attaches to an already running default-home POSIX gateway using Hermes' same-user control socket and a one-use ticket. It never reads your provider API keys.

## Connect to a remote Hermes

Choose **Add an agent platform → Hermes Agent → Connect** and enter:

* the gateway's HTTPS origin;
* its session token;
* optionally, **Remember**, which stores the token in the operating system's credential store (on by default).

Remote TLS, token mode, reverse-proxy WebSocket upgrades and host access policy must already be configured on the Hermes side. A loopback SSH tunnel may use HTTP.

{% hint style="info" %}
SSO-only hosts, Windows local discovery, custom Hermes homes and multiplexed local sibling profiles need further work.
{% endhint %}

## What you get

* Real chat history and streaming, with conversations kept on the Hermes host.
* Per-conversation model and provider choice for new conversations. Pickers load the connected providers and model IDs from Hermes, and a custom model ID remains available.
* A **Customize bot** editor for names, colors, shapes, descriptions, instructions and models. Settings are stored on Hermes, and appearance writes detect conflicting edits.
* **Group chats** (two to six profiles advertised by Hermes) that the server owns and keeps working after the window closes.
* Management pages: skills and toolsets, MCP servers, memory, routines, available account usage, recent diagnostics and in-app activity. Hermes owns the state.
* The **computer workspace**: a noVNC view of the agent's screen with view-only by default, take over and hand back, explicit clipboard sending and fullscreen.

The computer workspace needs Hermes Bot Screen installed on the **agent host**. Bridge can start an installed screen but does not install packages or bypass Hermes' permissions. End-to-end screen rendering, input, clipboard and lease recovery still need live and device validation.

## Reconnecting

Unexpected connection loss retries with backoff and resumes server history without resending your prompts. **Settings → Connections → Disconnect** stops automatic restoration until you connect again.
