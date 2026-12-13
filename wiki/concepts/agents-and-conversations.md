---
description: How Bridge models agents, conversations and connections.
---

# Agents and conversations

## Connections and agents

A **connection** is one saved link from Bridge to an agent platform: Hermes, Bridge Native, an OpenClaw gateway, an Ollama server and so on. You can save several connections and switch between them in **Settings → Connections**.

An **agent** is what you talk to. What counts as an agent depends on the platform:

| Platform | Each agent is |
| --- | --- |
| Hermes Agent | a Hermes profile |
| Bridge Native | an agent defined in Bridge Native (its own persona, memory, workspace and model) |
| OpenClaw | an OpenClaw agent (`openclaw/<agentId>`) |
| Ollama, LM Studio, other OpenAI-compatible servers, xAI, Meta Model API | a model the server lists |
| A2A | the agent described by its agent card |
| Muse Code | the coding agent, one per project folder |
| Grok Bot, OpenAI Dots, Muse app (Agent Link) | the linked agent |

Agents appear in the left sidebar. Bridge remembers the last connection, agent and conversation on each device and restores them when it starts.

## Conversations

A conversation is a thread of messages with one agent. Bridge shows streamed Markdown and highlighted code, tool activity (which you can show, collapse or hide in **Settings → Appearance**), and approval cards when the agent needs your permission.

Where the transcript lives depends on the platform:

* **Hermes** keeps conversations on its own host.
* **Bridge Native** keeps them in its journal on your computer.
* **OpenAI-compatible and A2A servers** do not keep a transcript Bridge can read, so Bridge stores those conversations on your device, per connection.
* **ACP agents (Muse Code)** keep their own sessions, and Bridge keeps a device copy of titles and transcripts.
* **Agent Link conversations** are stored by Bridge Native on your computer.

You can attach images and files to messages, start a conversation with a different model or provider, cancel a running reply, and, on Bridge Native, steer a reply that is still running. Use `Ctrl/Cmd K` to search your conversation history.

## The agent panel

The panel on the right has tabs for the agent (name, description, instructions and model), its screen (when the platform provides one) and its routines.

{% hint style="info" %}
Model changes apply to **new** conversations, not ones already in progress.
{% endhint %}

## Related

* [Platforms overview](../platforms/overview.md)
* [Agents working together](../platforms/agents-working-together.md)
