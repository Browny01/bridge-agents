---
description: What Bridge Native is and how it is built.
---

# Bridge Native runtime

Bridge Native is Bridge's own agent runtime: one local-first service that Bridge Desktop (and, in the design, mobile and a browser site) connect to. It is written in Rust and is open source in the `native/` folder of the repository.

<figure><img src="../.gitbook/assets/native-logo-light.png" alt="Bridge Native listed in Settings with the Bridge logo"><figcaption><p>Bridge Native appears in Settings → Connections with the Bridge logo.</p></figcaption></figure>

## Key ideas

* **Local first.** The service runs on your computer. Its state lives in `~/.bridge-native/`: `runtime.toml` (configuration), `policy.toml` (permissions), `mcp.toml` (MCP servers), `memory/`, `snapshots/`, `browser/` and more.
* **Agents write small programs.** Each model step runs JavaScript in a sandboxed QuickJS "cell" that calls host functions (files, shell, web, memory, browser, desktop, sub-agents). Every function goes through the permission gate.
* **Few tokens.** The fixed prompt is small, tool definitions stay out of the prompt until needed, big results are kept as handles instead of being pasted into the conversation, and long conversations are summarised. Details are in the [benchmarks](../native/benchmarks-and-arena.md) page.
* **Crash safe.** Turns are journaled in an append-only SQLite log. After a crash the runtime resumes interrupted turns.
* **Bounded spend.** Hard limits for steps, tokens and dollars apply per turn and per day.

## What it can do

| Area | Summary |
| --- | --- |
| Permissions | One gate checks every action. See [Permissions and approvals](permissions.md). |
| Undo | File changes are checkpointed first. See [Undo](undo.md). |
| Memory | A git repository of notes shared across or private to agents. See [Memory](memory.md). |
| Skills and MCP | `SKILL.md` skills and MCP servers. See [Skills and tools](skills-and-tools.md) and [MCP servers](mcp-servers.md). |
| Routines | Scheduled, watched or webhook-triggered work. See [Routines](routines.md). |
| Browser and desktop | A managed Chromium per agent and a private virtual desktop. See [Browser, desktop and other abilities](../native/abilities.md). |
| Sub-agents | An agent can start sub-agents that share the turn's budget. |
| A2A server and Agent Link | Other agents can reach yours. See [A2A agents](../platforms/a2a.md) and [Agent Link](../platforms/agent-link.md). |
| Compute governor | Picks the model and reasoning effort per step, within your budgets. See [Configuration](../native/configuration.md). |

## Models

Bridge Native speaks OpenAI Chat Completions (and compatible servers such as OpenRouter, Ollama, LM Studio, llama.cpp and vLLM), the OpenAI Responses API (including a ChatGPT subscription through `bridge login chatgpt`), and Anthropic. Providers and models, with their prices, are listed in `runtime.toml`.

## Next

{% content-ref url="../native/install-and-run.md" %}
[install-and-run.md](../native/install-and-run.md)
{% endcontent-ref %}
