---
description: Let Grok Bot, OpenAI Dots and the Muse app check in to Bridge through an MCP endpoint.
---

# Agent Link: Grok Bot, OpenAI Dots and Muse

None of these always-on agents can be messaged from outside:

* **Grok Bot** (xAI's always-on agent app) has no public API for sending a Bot a message. Bots can add custom MCP connectors over public HTTPS (Streamable HTTP or SSE) with OAuth 2.1, or a static Bearer token or custom headers. Localhost is not reachable.
* **OpenAI Dots** (ChatGPT always-on agents) have no public API or CLI for messaging an existing Dot. They are reachable inside ChatGPT, Slack, Teams and iMessage/RCS and use the owner's ChatGPT apps and MCP connections. Whether a Dot can use a custom MCP connector you add is **unverified**.
* **Muse** (Meta's personal agent app) has no public API. On request it can build a client for a remote HTTP MCP server and save it as a skill. Its VM cannot reach localhost.

So Bridge lets them connect **in**. Bridge Native's **Agent Link** is an MCP server they call to check in, read your messages and reply.

{% hint style="warning" %}
**Agent Link is off by default.** It needs Bridge Native, and you must publish it over public HTTPS with a tunnel you run yourself. Bridge never creates a tunnel. **Verification status:** Agent Link passes its own MCP conformance tests (initialize, `tools/list`, auth, limits), but it has not yet been connected from a real Grok Bot, OpenAI Dot or Muse agent.
{% endhint %}

## How it works

* Agent Link is an MCP server using Streamable HTTP, `POST /mcp`, with JSON responses. Supported protocol revisions are 2025-11-25, 2025-06-18 and 2025-03-26.
* It binds its own loopback port, `127.0.0.1:9151`, and refuses any non-loopback `listen` address. Only `/mcp` is served there. The owner API is not.
* You publish that port over public HTTPS with your own tunnel, for example Tailscale Funnel or Cloudflare Tunnel.
* Each platform gets its own random bearer token (`bl_…`), shown once. Only its SHA-256 hash is stored, in `<home>/secrets/agent-link.json` (owner-only), and it is compared in constant time. Replacing a token invalidates the old one, and tokens can be revoked. There is no OAuth.
* Nothing reaches the agent until it checks in, so response time depends on how often the agent checks.

### The four tools

They only carry text. None of them runs commands or reads files.

| Tool | What it does |
| --- | --- |
| `bridge_inbox` | Returns your unread messages to this agent. Reading marks them delivered. |
| `bridge_reply` | Answers in a conversation. An agent can only reply in its own. |
| `bridge_post` | Starts a conversation. |
| `bridge_status` | Reports the unread count and last check-in. |

### Limits and protections

* Requests with a browser `Origin` or `Sec-Fetch-Site` header are refused.
* 60 requests a minute per platform (`requests_per_minute`) and 30 failed sign-ins a minute overall.
* Bodies up to 64 KiB and messages up to 8,000 characters.
* `GET` and `DELETE` return 405, because there is no server-initiated stream.

## Set up

{% stepper %}
{% step %}
### Turn Agent Link on

Add this to `~/.bridge-native/runtime.toml`, then restart `bridge serve` (or the background service):

```toml
[agent_link]
enabled = true
# listen = "127.0.0.1:9151"      # loopback only
# requests_per_minute = 60
```
{% endstep %}

{% step %}
### Publish it over HTTPS

Point your tunnel at `127.0.0.1:9151` so that `https://<your tunnel>/mcp` reaches it. Grok Bot, Dots and Muse run in the cloud and cannot reach your computer directly.
{% endstep %}

{% step %}
### Connect in Bridge and create a link token

In **Settings → Connections → Add an agent platform** choose **Grok Bot**, **OpenAI Dots** or **Muse (Meta AI app)**. Connect to Bridge Native's address (`http://127.0.0.1:9150`) with your pairing token (`bridge token`). Then use **Create link token** in the Agent Link panel. The token is shown once. Copy it.

You can also manage tokens from a terminal: `bridge link status`, `bridge link token PLATFORM` and `bridge link revoke PLATFORM`, where PLATFORM is `grok-bot`, `openai-dots` or `muse-app`.
{% endstep %}

{% step %}
### Add the connector on the platform

{% tabs %}
{% tab title="Grok Bot" %}
In Grok Bot open **Connect apps → Add custom connector**. Use the URL `https://<your tunnel>/mcp` and the header `Authorization: Bearer <link token>`. Then ask the Bot to check `bridge_inbox` regularly and answer with `bridge_reply`.
{% endtab %}

{% tab title="OpenAI Dots" %}
In ChatGPT add a custom connector (**Settings → Apps & Connectors**) with `https://<your tunnel>/mcp` and the link token as a Bearer token, if ChatGPT offers that option. Ask your Dot to check `bridge_inbox` and answer with `bridge_reply`.

This is **unverified**: it is not confirmed that Dots can use a custom connector you add, or that ChatGPT accepts a static Bearer token.
{% endtab %}

{% tab title="Muse" %}
Ask Muse: "Build a custom MCP integration for `https://<your tunnel>/mcp` (Streamable HTTP) and save it as a skill." Enter the link token only in Muse's secure credential prompt, as a Bearer token. Then ask Muse to check `bridge_inbox` and answer with `bridge_reply`.
{% endtab %}
{% endtabs %}
{% endstep %}
{% endstepper %}

## Using it

A message you send to a linked agent is queued. The conversation says "Waiting for Grok Bot to check in · checked in 5 min ago", or that it read your message and a reply is pending. Nothing is streamed or simulated. Replies appear when the agent posts them, picked up by polling every 15 seconds. Conversations are stored by Bridge Native in `<home>/agent-link/messages.json`.

## Limits

* No OAuth. A platform that requires OAuth for custom connectors cannot link yet.
* One queue per Bridge Native.
* Agent Link carries messages between you and a linked agent. It does not route asks between agents.

Docs for each platform: [Grok Bot MCP](https://docs.grok.com/grok-bot/mcp), [OpenAI Dots](https://help.openai.com/en/articles/20001529) and [Meta Muse custom integrations](https://parallel.ai/articles/meta-muse-custom-integrations).
