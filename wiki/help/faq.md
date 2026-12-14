---
description: Short answers to common questions.
---

# FAQ

## Is Bridge free and open source?

Bridge's original code is MIT licensed and public on [GitHub](https://github.com/Browny01/bridge-agents). The noVNC client it bundles stays under MPL-2.0. Model and API usage is billed by whichever provider you connect, not by Bridge.

## Do I need Hermes to use Bridge?

No. Hermes was the first backend, but Bridge also connects to Bridge Native, OpenClaw, Ollama, LM Studio, OpenAI-compatible servers, A2A agents and Muse Code. See [Platforms overview](../platforms/overview.md).

## Do I need Bridge Native?

No. It is Bridge's own optional runtime. Since v0.3.1 it ships inside the desktop app, but you only use it if you choose Bridge Native. You also need it for [Agent Link](../platforms/agent-link.md). Other adapters work independently. Bridge Native still needs a model provider key of your own.

## What platforms does Bridge run on?

The releases include macOS (Apple Silicon and Intel) and Linux x86\_64 builds. Windows and mobile builds are not part of the downloads. The first mobile builds are a development port.

## Why does macOS warn me?

The macOS build is ad-hoc signed and not notarized, because there is no Apple Developer ID yet. Use right-click → **Open** the first time. See [Quickstart](../getting-started/quickstart.md).

## How do I update?

The auto-updater is off in unsigned builds. Download a newer release and install it over the old one.

## Can Grok Bot, OpenAI Dots or Muse talk to Bridge?

Bridge offers experimental [Agent Link](../platforms/agent-link.md) support. The agent must check in through your public HTTPS tunnel. It has not yet been verified against a live Grok Bot, Dot or Muse agent. Whether OpenAI Dots can use a custom connector is unverified.

## What is the difference between "Grok (xAI API)" and "Grok Bot"?

Grok (xAI API) is the model, called with your API key. Grok Bot is the always-on agent app, which would have to check in through Agent Link. The same applies to Muse Spark (model) and Muse (app).

## Where are my conversations stored?

It depends on the platform. See [Agents and conversations](../concepts/agents-and-conversations.md). Bridge has no telemetry, and an optional Bridge Account syncs only appearance preferences and shared gateway addresses. Transcripts and credentials stay out of the account service.

## Can I undo what an agent did?

For Bridge Native, file changes in the workspace can be undone from the conversation, memory changes have history, and sends wait out an undo window. See [Undo](../concepts/undo.md).

## Can agents ask each other for help?

Yes, while Bridge is open. See [Agents working together](../platforms/agents-working-together.md).

## Is Bridge production ready?

No. It is a working desktop foundation. The repository's own status says it is not a production release. Read [Security model](../security/security-model.md).
