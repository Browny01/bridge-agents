---
description: Bridge is an independent, open-source desktop workspace for your AI agents.
---

# Welcome to Bridge

![The Bridge desktop app showing an agent list, a conversation and the agent panel](images/chat-dark.png)

*Bridge in dark mode: agents on the left, the conversation in the middle, the agent panel on the right.*

Bridge is an independent, open-source AI agent workspace built with Tauri 2, Rust, React and TypeScript. It gives all of your agents one place to live: you talk to them, approve what they do, and watch their work, whatever platform each one runs on.

Bridge has two parts:

* **Bridge, the desktop app.** The interface. It connects to agents, shows conversations, handles approvals and manages settings. It runs on macOS and Linux.
* **Bridge Native, the runtime.** Bridge's own local-first agent service, written in Rust. It runs on your computer, keeps its state in a folder you control, and is built to use few tokens. Bridge Native is optional. You can use Bridge with Hermes, OpenClaw, Ollama and other platforms without it.

<Callout type="warn">

**Bridge is pre-1.0 software.** Releases so far are unsigned. The desktop build for macOS is not notarized, Windows and mobile builds are not part of the downloads, and the in-app updater is off in unsigned builds. Read [Security model](security/security-model.md) before using Bridge with sensitive work.

</Callout>

## What you can do with Bridge

* **Chat with agents from many platforms.** Hermes Agent, Bridge Native, OpenClaw, Ollama, LM Studio, OpenAI-compatible servers, A2A agents and Muse Code. See [Platforms overview](platforms/overview.md).
* **Reach always-on agents that have no public API.** Grok Bot, OpenAI Dots and the Muse app check in to Bridge through [Agent Link](platforms/agent-link.md).
* **Stay in control.** Bridge Native checks every action against a policy file and asks you before anything risky. Changes to files can be undone. See [Permissions and approvals](concepts/permissions.md).
* **Let agents help each other.** Connected agents can ask one another for help from an ordinary conversation. See [Agents working together](platforms/agents-working-together.md).
* **Schedule work.** Routines run on a schedule, on a change, or from a webhook. See [Routines](concepts/routines.md).

## Where to start

* [Quickstart: install Bridge](getting-started/quickstart.md)
* [Platforms overview](platforms/overview.md)
* [Install and run Bridge Native](native/install-and-run.md)

## Links

* Source code and releases: [github.com/Browny01/bridge-agents](https://github.com/Browny01/bridge-agents)
* Licence: MIT for Bridge's original code. The noVNC client Bridge bundles stays under MPL-2.0. See [Security model](security/security-model.md#licensing).

Bridge is independent of Nous Research and xAI. It integrates with Hermes' existing services and does not copy Hermes code.
