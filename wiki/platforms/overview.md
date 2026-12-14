---
description: Every agent platform Bridge can connect to, how it connects, and what has been verified.
---

# Platforms overview

![Settings, Connections: Add an agent platform list](../images/settings-platforms-light.png)

*Settings → Connections → Add an agent platform.*

Each platform you add is its own connection. Bridge speaks six contracts:

| Contract | Covers | Agents are |
| --- | --- | --- |
| Bridge Native JSON-RPC over WebSocket | [Bridge Native](../native/install-and-run.md) | runtime agents |
| Hermes gateway RPC | Hermes Agent | Hermes profiles |
| OpenAI-compatible HTTP (`/v1/models`, `/v1/chat/completions`, SSE) | OpenClaw, Ollama, LM Studio, vLLM, LiteLLM, Open WebUI, OpenRouter and other gateways, plus the xAI and Meta Model API presets | models, or OpenClaw agents |
| Agent2Agent (A2A) | servers offering JSON-RPC or HTTP+JSON (LangGraph, CrewAI, Google ADK, Semantic Kernel, Strands and others) | the agent described by its card |
| Agent Client Protocol (ACP) v1 over stdio | Muse Code (`muse acp`) | the coding agent, one per project folder |
| Agent Link (inbound MCP, Streamable HTTP) | Grok Bot, OpenAI Dots, Meta's Muse app | the linked agent |

Bridge Native is bundled with the macOS and Linux desktop apps (since v0.3.1). **This computer → Bridge Native → Connect** reuses a runtime that is already running or starts the bundled one, and the entry reads **Included with Bridge**. You still need your own model provider key.

## What works today

Bridge implements every contract above, but not every platform has been run live. This is the honest status of each one.

| Status | Platforms |
| --- | --- |
| **Works end to end** | [Bridge Native](../concepts/bridge-native-runtime.md), [Hermes Agent](hermes.md) |
| **Supported, not live-verified** | [OpenClaw](openai-compatible.md), [Ollama](openai-compatible.md), [LM Studio](openai-compatible.md), [OpenAI-compatible servers](openai-compatible.md), the [xAI (Grok) and Muse Spark presets](model-apis.md), [A2A agents](a2a.md), [Muse Code](muse-code.md) |
| **Beta, through Agent Link** | [Grok Bot, Dots and the Muse app](agent-link.md) |
| **Planned** | Claude Code, Codex, Gemini CLI, goose, OpenCode, Letta |

T3 Code is not supported.

<Callout type="warn">

"Supported, not live-verified" means Bridge implements the contract and tests it against recorded or mock responses, but has not been run against a real, working instance end to end. It is not a claim that every version works. Agent Link platforms are beta because none has been connected to a real Grok Bot, Dot or Muse account yet.

</Callout>

## Evidence for each platform

| Platform | How it connects | Status | What has been verified |
| --- | --- | --- | --- |
| [Hermes Agent](hermes.md) | gateway RPC | Works end to end | Used daily, with live tests |
| Bridge Native | its own protocol | Works end to end | Real runtime with a scripted model in the end-to-end tests, and integration tests that include killing the server mid-turn |
| [OpenClaw](openai-compatible.md) | OpenAI-compatible HTTP | Supported, not live-verified | Live test against OpenClaw 2026.6.11 (isolated gateway): model list, agent routing, session key, in-stream errors. No model credentials were configured, so a successful model answer was not seen. |
| [Ollama, LM Studio](openai-compatible.md) | OpenAI-compatible HTTP | Supported, not live-verified | Shared adapter tests with mock responses. Not run against a live server in this build. |
| [vLLM, LiteLLM, Open WebUI, OpenRouter, Together, Groq](openai-compatible.md) | OpenAI-compatible HTTP | Supported, not live-verified | Same as above |
| [A2A agents](a2a.md) | JSON-RPC (v0.3 and v1.0 names) and HTTP+JSON | Supported, not live-verified | Tested against spec-conformant mocks. Not yet run against a third-party A2A server. |
| [Muse Code](muse-code.md) | ACP v1 over stdio, launched by the desktop app | Supported, not live-verified | Contract tests replay shapes recorded from Muse Code 1.4.25. An opt-in live test passed with its free `echo` provider. A real model turn with tools and permission requests was not observed. |
| [Grok (xAI API)](model-apis.md) | OpenAI-compatible HTTP, `https://api.x.ai/v1` | Supported, not live-verified | Preset tests use the documented response format. Not run live (needs a paid key). |
| [Muse Spark (Meta Model API)](model-apis.md) | OpenAI-compatible HTTP, `https://api.meta.ai/v1` | Supported, not live-verified | Same. Not run live. |
| [Grok Bot](agent-link.md) | Agent Link (inbound MCP) | Beta | MCP conformance tests against Agent Link itself. **Not yet connected from a real Grok Bot.** |
| [OpenAI Dots](agent-link.md) | Agent Link (inbound MCP) | Beta | Same tests. **Unverified** that a Dot can use a custom connector, or that ChatGPT accepts a static Bearer token. |
| [Muse (Meta AI app)](agent-link.md) | Agent Link (inbound MCP) | Beta | Same tests. **Not yet verified live.** |
| OpenCode | HTTP and event stream | Planned | Its server API is marked experimental. Bridge waits for a stable contract. |
| Letta | REST agents API and SSE | Planned | Streaming contract needs live verification. |
| Claude Code, Codex, Gemini CLI, goose via ACP | ACP over stdio | Planned | The ACP client and launcher exist. An agent joins the launcher's allowlist only after it is tested, and none of these has been. |

In the app these platforms show a **Native**, **Compatible** or **Agent Link** badge, and planned ones show **Coming soon**. The badge names the adapter, not how well it has been verified. Use the table above for that.

## How non-Hermes traffic is handled

On desktop, OpenAI-compatible, A2A and Agent Link owner requests use the scoped native command `agent_fetch`:

* user-added origin only (HTTPS, or HTTP on loopback), no redirects, allowlisted headers, bounded bodies and a 300 second idle timeout;
* remembered credentials live in the system keychain under a service separate from Hermes credentials;
* an A2A agent card may advertise another host. Bridge uses only the card's path and keeps the origin you configured.

## Add a platform that is not listed

Developers can add a provider. See [Contributing and development setup](../contributing/dev-setup.md).
