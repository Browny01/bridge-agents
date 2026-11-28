# Agent platforms and multi-agent work

Bridge connects to agents from several platforms and lets them work together. This page records which platforms were researched, what Bridge speaks to each, what was actually verified, and how cross-platform collaboration works.

## Connection model

An adapter implements `AgentProvider` from `@bridge/core`. Three contracts are implemented:

| Contract                                                           | Package                           | Platforms it covers                                                                   | Bots are                                          |
| ------------------------------------------------------------------ | --------------------------------- | ------------------------------------------------------------------------------------- | ------------------------------------------------- |
| Hermes gateway RPC                                                 | `@bridge/hermes`                  | Hermes Agent                                                                          | Hermes profiles                                   |
| OpenAI-compatible HTTP (`/v1/models`, `/v1/chat/completions`, SSE) | `@bridge/agents` `OpenAIProvider` | OpenClaw, Ollama, LM Studio, vLLM, LiteLLM, Open WebUI, OpenRouter and other gateways | models, or OpenClaw agents (`openclaw/<agentId>`) |
| Agent2Agent (A2A)                                                  | `@bridge/agents` `A2AProvider`    | any A2A agent (LangGraph, CrewAI, Google ADK, Semantic Kernel, Strands, …)            | the agent described by its agent card             |

Hermes keeps conversations on its host. OpenAI-compatible and A2A servers do not keep a Bridge-visible transcript, so Bridge stores those conversations on the device (IndexedDB, per connection). OpenClaw additionally keeps its own session for the key `bridge-<conversation id>`.

All non-Hermes traffic goes through one scoped native command, `agent_fetch`: user-added origin only (HTTPS, or HTTP on loopback), no redirects, allowlisted headers, bounded bodies, 300 s idle timeout, and credentials in the system keychain under a service separate from Hermes credentials. A2A agent cards may advertise another host; Bridge uses only the card's path and keeps the origin you configured.

## Platforms researched

Status is what Bridge does today. “Verified” says what evidence exists; it is not a claim of testing against every version.

| Platform                                                                   | Contract                                                                        | Status      | Evidence                                                                                                                                                                                                                                |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Hermes Agent                                                               | gateway RPC                                                                     | native      | used daily, live tests                                                                                                                                                                                                                  |
| OpenClaw                                                                   | OpenAI-compatible HTTP (needs `gateway.http.endpoints.chatCompletions.enabled`) | compatible  | live test against OpenClaw 2026.6.11 (isolated gateway): model list, agent routing, session key, in-stream errors. No model credentials were configured, so a successful model answer was not observed.                                 |
| Ollama, LM Studio                                                          | OpenAI-compatible HTTP                                                          | compatible  | contract tests against recorded shapes; not run against a live server in this build                                                                                                                                                     |
| vLLM, LiteLLM, Open WebUI, OpenRouter, Together, Groq                      | OpenAI-compatible HTTP                                                          | compatible  | same                                                                                                                                                                                                                                    |
| A2A agents                                                                 | JSON-RPC (v0.3 and v1.0 names) and HTTP+JSON                                    | compatible  | built from the published specification, tested against spec-conformant mocks. v1.0 JSON-RPC method names came from a summarized page and are provisional. Not yet run against a third-party A2A server.                                 |
| OpenCode                                                                   | HTTP + event stream                                                             | planned     | its server API is marked experimental in the docs; wait for a stable contract                                                                                                                                                           |
| Letta                                                                      | REST agents API + SSE                                                           | planned     | streaming contract needs verification against a live Letta server                                                                                                                                                                       |
| Claude Code, Codex, Gemini CLI, goose, OpenCode, Cursor and others via ACP | Agent Client Protocol over stdio                                                | planned     | ACP defines a stdio transport (JSON-RPC, newline-delimited). Bridge's host deliberately cannot launch local processes, so this needs a reviewed process-launch capability. A Streamable HTTP transport exists only as a draft proposal. |
| OpenHands, Dify, n8n, LangGraph Platform                                   | various                                                                         | not started | OpenHands can already drive Claude Code, Codex and others over ACP; LangGraph agents are reachable today through A2A                                                                                                                    |

Sources: OpenClaw docs shipped with 2026.6.11 (`gateway/openai-http-api`, `gateway/protocol`), the A2A specification at a2a-protocol.org (1.0.0, with 0.3.0 differences), agentclientprotocol.com, opencode.ai/docs/server, docs.letta.com. The OpenClaw native WebSocket protocol needs a signed device identity and pairing; the HTTP surface was chosen for Bridge’s first adapter because it works with a shared secret and is documented as stable for tools.

## Agents working together

`@bridge/agents` `hub.ts` lets any connected agents help each other from an ordinary conversation. It only uses `AgentProvider` and plain text, so no platform needs to know about Bridge. There is no separate team or setup screen.

- **Briefing.** On the first message of a conversation Bridge prepends a short hidden note (`<bridge-peers>`) listing the other connected agents and how to ask one. Bridge strips the note when showing the transcript.
- **Asking.** To get help (or to split a job) an agent puts one or more `bridge-ask` JSON requests in its reply. Bridge runs them in parallel (up to three per reply), each in a fresh private conversation with the target agent, then sends all answers back to the asking agent as one follow-up message (`<bridge-peer-reply>`). The agent continues and answers you. The chat shows each answer as a collapsible card.
- **Limits.** Asked agents cannot ask onward. At most four ask/answer rounds per message you send. An unknown agent name returns the roster so the agent can retry.
- **Control.** Settings → Chat → _Agents asking each other_: _Automatic_ (default), _Ask me first_ (an Allow/Decline card appears in the chat), or _Off_ (nothing is added to your messages). Group chats remain the place for several agents talking in one room.

Nothing is stored beyond the conversation itself. On Hermes the asked agent’s private conversation appears in its history. On OpenAI-compatible and A2A connections it is removed from the device store afterwards.

Limits: agents can only be coordinated while Bridge is open; there is no server-side hub yet. A later step is exposing the hub as an MCP server so agents can call each other without Bridge in the loop.

## Adding a platform

Follow [adapters.md](adapters.md). For HTTP-based platforms subclass `LocalProvider` (sessions, events, cancel and persistence are handled) and implement `connect`, `profiles` and `runTurn`; record the contract in this file, add a recorded-shape test, and add an opt-in live test like `packages/agents/src/live.test.ts`.
