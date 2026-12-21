---
description: Let Grok Bot, OpenAI Dots and the Muse app check in to Bridge through an MCP endpoint.
---

# Agent Link: Grok Bot, OpenAI Dots and Muse

None of these always-on agents can be messaged from outside:

* **Grok Bot** (xAI's always-on agent app) has no public API for sending a Bot a message. Bots can add custom MCP connectors over public HTTPS (Streamable HTTP or SSE) with OAuth 2.1, or a static Bearer token or custom headers. Localhost is not reachable.
* **OpenAI Dots** (ChatGPT always-on agents) have no public API or CLI for messaging an existing Dot. They are reachable inside ChatGPT, Slack, Teams and iMessage/RCS and use the owner's ChatGPT apps and MCP connections. Whether a Dot can use a custom MCP connector you add is **unverified**.
* **Muse** (Meta's personal agent app) has no public API. On request it can build a client for a remote HTTP MCP server and save it as a skill. Its VM cannot reach localhost.

So Bridge lets them connect **in**. Bridge Native's **Agent Link** is an MCP server they call to check in, read your messages and reply.

<Callout type="warn">

**Agent Link is off by default.** You turn it on, get a public HTTPS address and add the connector to the platform, all from the Bridge desktop app. Bridge only starts a tunnel when you ask, and it never installs anything. **Verification status:** Agent Link passes its own MCP conformance tests (initialize, `tools/list`, auth, limits), but it has not yet been connected from a real Grok Bot, OpenAI Dot or Muse agent.

</Callout>

## How it works

* Agent Link is an MCP server using Streamable HTTP, `POST /mcp`, with JSON responses. Supported protocol revisions are 2025-11-25, 2025-06-18 and 2025-03-26.
* It binds its own loopback port, `127.0.0.1:9151`, and refuses any non-loopback `listen` address. Only `/mcp` is served there. The owner API is not.
* The on/off switch in the app takes effect at once (no restart) and is remembered across restarts. Only the Bridge desktop app on the same computer can change it: the app uses a private admin token that stays on that computer, so a paired phone or another computer cannot switch Agent Link on or off.
* The platform reaches that port over public HTTPS. The app can start a free Cloudflare quick tunnel for you when `cloudflared` is installed (no account; only Agent Link is shared), or you can give it the address of a tunnel you already run, such as Tailscale Funnel.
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

Open **Settings → Connections** in the Bridge desktop app and choose **Grok Bot**, **OpenAI Dots** or **Muse (Meta AI app)**. The guided panel walks through four steps and shows a live status line at the bottom. You never edit a file.

<Steps>

<Step>

### Turn on Agent Link

Press **Turn on Agent Link**. It listens on this computer only and starts at once. **Turn off Agent Link** closes the port and ends any tunnel; your link tokens are kept.

</Step>

<Step>

### Give it a public HTTPS address

The platform runs in the cloud, so it needs an address it can reach.

* If `cloudflared` is installed, press **Start free tunnel**. Bridge starts it, reads the `https://….trycloudflare.com` address and keeps checking that the address reaches Agent Link. The address changes each time the tunnel starts, so add it to the platform again if you restart the tunnel. The tunnel ends when you stop it, turn Agent Link off or quit Bridge Native.
* If `cloudflared` is not installed, the panel links to its download. Bridge notices it once it is installed.
* If you already run a tunnel (Tailscale Funnel, your own domain, a named Cloudflare tunnel), paste its `https://` address instead. Bridge refuses addresses that point at your own computer or network, and adds `/mcp` itself.

</Step>

<Step>

### Create a link token

Press **Create link token**. The token is shown once, with a copy button. Replacing it invalidates the old one.

</Step>

<Step>

### Add the connector on the platform

The panel shows the exact address, header and messages to paste, with copy buttons.

<Tabs items={["Grok Bot", "OpenAI Dots", "Muse"]}>

<Tab value="Grok Bot">

In Grok Bot open **Connect apps → Add custom connector**. Paste the address, add the `Authorization: Bearer <link token>` header (the panel has it filled in), then send the Bot the message from the panel so it checks `bridge_inbox` regularly and answers with `bridge_reply`.

</Tab>

<Tab value="OpenAI Dots">

In ChatGPT add a custom connector (**Settings → Apps & Connectors**) with the address and the link token as a Bearer token, if ChatGPT offers that option. Send your Dot the message from the panel.

This is **unverified**: it is not confirmed that Dots can use a custom connector you add, or that ChatGPT accepts a static Bearer token.

</Tab>

<Tab value="Muse">

Send Muse the first message from the panel (it asks Muse to build a custom MCP integration for the address and save it as a skill). Enter the link token only in Muse's secure credential prompt, as a Bearer token. Then send the second message so Muse checks `bridge_inbox` and answers with `bridge_reply`.

</Tab>

</Tabs>
</Step>

</Steps>

The status line shows **Waiting for first check-in** until the platform calls Agent Link, then **Linked** with when it last checked in.

### Not using the desktop app?

On a computer that runs Bridge Native without the desktop app, `bridge link on` and `bridge link off` change the same saved setting (restart `bridge serve` to apply it), and `bridge link status`, `bridge link token PLATFORM` and `bridge link revoke PLATFORM` manage tokens. Phones and other computers can chat with a linked agent by connecting to that Bridge Native, but Agent Link itself is switched on from the desktop app on the computer that runs it.

## Using it

A message you send to a linked agent is queued. The conversation says "Waiting for Grok Bot to check in · checked in 5 min ago", or that it read your message and a reply is pending. Nothing is streamed or simulated. Replies appear when the agent posts them, picked up by polling every 15 seconds. Conversations are stored by Bridge Native in `<home>/agent-link/messages.json`.

## Limits

* No OAuth. A platform that requires OAuth for custom connectors cannot link yet.
* One queue per Bridge Native.
* Agent Link carries messages between you and a linked agent. It does not route asks between agents.

Docs for each platform: [Grok Bot MCP](https://docs.grok.com/grok-bot/mcp), [OpenAI Dots](https://help.openai.com/en/articles/20001529) and [Meta Muse custom integrations](https://parallel.ai/articles/meta-muse-custom-integrations).
