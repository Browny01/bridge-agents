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

## Teams: agents from different platforms working together

`@bridge/agents` `hub.ts` coordinates any set of connected agents. It only uses `AgentProvider`, and it communicates with agents in plain text, so no platform needs to know about Bridge.

- **Split the work.** The lead gets the goal and a roster and answers with a JSON plan (`steps`, each with an agent, a self-contained task, and `dependsOn`). Bridge validates it (unknown dependencies dropped, cycles rejected), runs independent steps in parallel (default 3 at once) across platforms, feeds each step the results it depends on, and sends all results back to the lead for the final answer. If the lead does not return a usable plan it answers directly, and Bridge says so.
- **Roundtable.** Agents take turns for up to four rounds, each seeing only what others said since its last turn. An agent may reply `PASS`. The lead writes the conclusion.
- **Agents asking each other.** While working, an agent may reply with a `bridge-ask` block naming a teammate and a question. Bridge delivers it to that agent in a fresh private conversation and returns the answer. Policy per team: _Not allowed_, _Ask me each time_ (default; an approval card appears), or _Allow automatically_. At most two hops and three asks per hop.
- Failures are isolated: a failed step marks its dependents skipped and the rest continue; the lead still synthesizes what finished. Runs can be stopped; running agents are cancelled.

Runs and results live in memory and are not written to storage. Team definitions (names, members, settings) are stored locally. On Hermes, a team run creates short-lived conversations that appear in that profile’s history. On OpenAI-compatible and A2A connections they are removed from the device store when the run ends.

Limits: agents can only be coordinated while Bridge is open; there is no server-side hub yet. A later step is exposing the hub as an MCP server so agents can call each other without Bridge in the loop.

## Adding a platform

Follow [adapters.md](adapters.md). For HTTP-based platforms subclass `LocalProvider` (sessions, events, cancel and persistence are handled) and implement `connect`, `profiles` and `runTurn`; record the contract in this file, add a recorded-shape test, and add an opt-in live test like `packages/agents/src/live.test.ts`.
