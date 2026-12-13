---
description: Every agent platform Bridge can connect to, how it connects, and what has been verified.
---

# Platforms overview

<figure><img src="../.gitbook/assets/settings-platforms-light.png" alt="Settings, Connections: Add an agent platform list"><figcaption><p>Settings → Connections → Add an agent platform.</p></figcaption></figure>

Each platform you add is its own connection. Bridge speaks five contracts:

| Contract | Covers | Agents are |
| --- | --- | --- |
| Hermes gateway RPC | Hermes Agent | Hermes profiles |
| OpenAI-compatible HTTP (`/v1/models`, `/v1/chat/completions`, SSE) | OpenClaw, Ollama, LM Studio, vLLM, LiteLLM, Open WebUI, OpenRouter and other gateways, plus the xAI and Meta Model API presets | models, or OpenClaw agents |
| Agent2Agent (A2A) | any A2A agent (LangGraph, CrewAI, Google ADK, Semantic Kernel, Strands and others) | the agent described by its card |
| Agent Client Protocol (ACP) v1 over stdio | Muse Code (`muse acp`) | the coding agent, one per project folder |
| Agent Link (inbound MCP, Streamable HTTP) | Grok Bot, OpenAI Dots, Meta's Muse app | the linked agent |

Bridge Native has its own protocol (JSON-RPC over WebSocket). Choosing **Bridge Native** in the list, or **Connect** next to it under **This computer**, uses it.

## Status of each platform

"Native" means used daily with live tests. "Compatible" means Bridge implements the contract and tests it. It is not a claim that every version was tested.

| Platform | How it connects | Status | What has been verified |
| --- | --- | --- | --- |
| [Hermes Agent](hermes.md) | gateway RPC | Native | Used daily, with live tests |
| Bridge Native | its own protocol | Native | Integration tests that include killing the server mid-turn |
| [OpenClaw](openai-compatible.md) | OpenAI-compatible HTTP | Compatible | Live test against OpenClaw 2026.6.11 (isolated gateway): model list, agent routing, session key, in-stream errors. No model credentials were configured, so a successful model answer was not seen. |
| [Ollama, LM Studio](openai-compatible.md) | OpenAI-compatible HTTP | Compatible | Contract tests against recorded shapes. Not run against a live server in this build. |
| [vLLM, LiteLLM, Open WebUI, OpenRouter, Together, Groq](openai-compatible.md) | OpenAI-compatible HTTP | Compatible | Same as above |
| [A2A agents](a2a.md) | JSON-RPC (v0.3 and v1.0 names) and HTTP+JSON | Compatible | Tested against spec-conformant mocks. Not yet run against a third-party A2A server. |
| [Muse Code](muse-code.md) | ACP v1 over stdio, launched by the desktop app | Compatible | Contract tests replay shapes recorded from Muse Code 1.4.25. An opt-in live test passed with its free `echo` provider. A real model turn with tools and permission requests was not observed. |
| [Grok (xAI API)](model-apis.md) | OpenAI-compatible HTTP, `https://api.x.ai/v1` | Compatible | Preset tests use the documented response format. Not run live (needs a paid key). |
| [Muse Spark (Meta Model API)](model-apis.md) | OpenAI-compatible HTTP, `https://api.meta.ai/v1` | Compatible | Same. Not run live. |
| [Grok Bot](agent-link.md) | Agent Link (inbound MCP) | Compatible | MCP conformance tests against Agent Link itself. **Not yet connected from a real Grok Bot.** |
| [OpenAI Dots](agent-link.md) | Agent Link (inbound MCP) | Compatible | Same tests. **Unverified** that a Dot can use a custom connector, or that ChatGPT accepts a static Bearer token. |
| [Muse (Meta AI app)](agent-link.md) | Agent Link (inbound MCP) | Compatible | Same tests. **Not yet verified live.** |
| OpenCode | HTTP and event stream | Planned | Its server API is marked experimental. Bridge waits for a stable contract. |
| Letta | REST agents API and SSE | Planned | Streaming contract needs live verification. |
| Claude Code, Codex, Gemini CLI, goose via ACP | ACP over stdio | Planned | The ACP client and launcher exist. An agent joins the launcher's allowlist only after it is tested, and none of these has been. |

In the app these platforms show a **Native**, **Compatible** or **Agent Link** badge, and planned ones show **Coming soon**.

## How non-Hermes traffic is handled

All non-Hermes HTTP traffic goes through one scoped native command, `agent_fetch`:

* user-added origin only (HTTPS, or HTTP on loopback), no redirects, allowlisted headers, bounded bodies and a 300 second idle timeout;
* credentials live in the system keychain under a service separate from Hermes credentials;
* an A2A agent card may advertise another host. Bridge uses only the card's path and keeps the origin you configured.

## Add a platform that is not listed

Developers can add a provider. See [Contributing and development setup](../contributing/dev-setup.md).
