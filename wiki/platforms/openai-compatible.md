---
description: Connect OpenClaw, Ollama, LM Studio, vLLM, LiteLLM, OpenRouter and other OpenAI-compatible servers.
---

# OpenClaw, Ollama, LM Studio and other OpenAI-compatible servers

Bridge talks to any server that implements `/v1/models` and `/v1/chat/completions` with server-sent events. Each model the server lists appears as an agent. Bridge stores these conversations on your device, per connection.

In **Settings → Connections → Add an agent platform**, choose the platform that fits:

| Platform in the list | Default address | Key |
| --- | --- | --- |
| OpenClaw | `http://127.0.0.1:18789` | Gateway token or password |
| Ollama | `http://127.0.0.1:11434` | usually none |
| LM Studio | `http://127.0.0.1:1234` | usually none |
| OpenAI-compatible API | your server | your server's key |

For Ollama, start it with `ollama serve`. Every pulled model appears as an agent. For LM Studio, open the Developer tab and start the server. For a generic server, enter its origin, plus a path such as `/v1` if it is mounted below the root.

The same list entry covers vLLM, LiteLLM, Open WebUI, OpenRouter, Together and Groq.

## OpenClaw

1. In your OpenClaw config, set `gateway.http.endpoints.chatCompletions.enabled` to `true`.
2. Use the shared secret from `gateway.auth` (token or password) as the key in Bridge.
3. Each OpenClaw agent appears as its own agent in Bridge, addressed as `openclaw/<agentId>`.

OpenClaw also keeps its own session for the key `bridge-<conversation id>`. Its documentation: [docs.openclaw.ai/gateway/openai-http-api](https://docs.openclaw.ai/gateway/openai-http-api).

## Keys and addresses

* API keys go through the native `agent_fetch` command into the system keychain.
* Addresses must be HTTPS, or HTTP on loopback.
* Redirects are not followed.
* A response that errors mid-stream is shown as an error.

{% hint style="info" %}
Ollama, LM Studio, vLLM, LiteLLM, Open WebUI, OpenRouter, Together and Groq are covered by contract tests against recorded response shapes. They have not been run against a live server in this build.
{% endhint %}
