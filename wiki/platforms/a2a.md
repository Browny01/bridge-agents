---
description: Connect an Agent2Agent (A2A) server over JSON-RPC or HTTP+JSON, and let others reach yours.
---

# A2A agents

[A2A](https://a2a-protocol.org) is an open protocol for agents to talk to each other.

## Connect to an A2A agent

Choose **A2A agent** under **Add an agent platform** and enter the agent's base address (and an optional Bearer token). Bridge reads `/.well-known/agent-card.json` and shows the agent it describes. Bridge supports the JSON-RPC (both v0.3 and v1.0 method names) and HTTP+JSON bindings, with streaming. It uses only the card's path and keeps the origin you configured, even if the card advertises another host.

{% hint style="warning" %}
Bridge's A2A support is built from the published specification and tested against spec-conformant mocks. The v1.0 JSON-RPC method names came from a summarised page and are provisional. It has not yet been run against a third-party A2A server.
{% endhint %}

To try a LangGraph agent, expose it through a supported A2A endpoint.

## Your Bridge Native agents as A2A agents

Every Bridge Native agent is also an A2A agent (protocol 0.3, JSON-RPC):

* Card: `http://127.0.0.1:9150/a2a/<agent>/.well-known/agent-card.json`. It is public and shows only a name and a generic description.
* Endpoint: `POST http://127.0.0.1:9150/a2a/<agent>` with `message/send`, `tasks/get` and `tasks/cancel`, plus `Authorization: Bearer <A2A token>`.

`bridge a2a` prints the addresses and the token. The A2A token can only give your agents tasks. It is not the pairing token. Each `contextId` is one conversation, shown in Bridge as "A2A: …" and treated as untrusted, so sends, secrets, memory writes and asks still need your approval. To reach it from another computer, put it behind Tailscale or a tunnel.

## Native agents asking remote A2A agents

List peers under `[[peers]]` in `runtime.toml` (`name`, `url`, `token_env`, `description`), or pass an `https://` URL. See [Configuration](../native/configuration.md).
