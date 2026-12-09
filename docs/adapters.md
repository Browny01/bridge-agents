# Backend adapter guide

Implement `AgentProvider` from `@bridge/core`. Normalize service messages/events into Bridge's types, and provide `AgentComputer` only for a supported computer service. Voice providers are separate from agent runtimes.

1. Inspect the backend's actual versioned contracts and auth flow. Record primary-source references and tested revisions.
2. Implement connection negotiation through a `SocketFactory` or appropriate scoped native service. Keep credentials out of browser persistence and diagnostic messages.
3. Normalize sessions, message content, streaming events, tool IDs, statuses, approvals, and errors. Preserve backend identities and session ownership. Distinguish a refused operation from an unknown network outcome.
4. Advertise implemented capabilities; disable unavailable controls. Unsupported methods should fail explicitly, never return simulated success.
5. Restore authoritative history and approvals on attach. Never auto-resubmit a prompt after a disconnect. Account for duplicate event delivery, event epochs, and execution generations.
6. Add meaningful contract tests and an opt-in live backend test. Use a separate verification session and document side effects/costs.
7. Register the new provider in connection configuration and provider construction. Expand native permissions only for the required operations, with validation and tests. No arbitrary shell or generic remote URL proxy.

The current Hermes adapter negotiates canonical versus standalone protocol using `gateway.ready`. Canonical create uses `source: gui` and an idempotent `request_id`; submit uses `submission_id`. It merges live and stored session listings. Canonical image upload stages bytes but does not queue them automatically: the returned path/mime must be included explicitly on prompt admission. Standalone image upload queues the image on the session. These differences belong in the adapter.

The display adapter's observe result supplies the server-minted viewer identity and a spent-after-use ticket. Client input remains view-only until an explicit Take over receives a lease. Clipboard sends require deliberate user interaction and ownership. A native display socket may only dial the connected gateway's display route. Preserve the server's human lease on network loss; never automatically hand control to an agent during an uncertain transition.

ACP agents (`AcpProvider`) run through the desktop host's `acp_spawn` command, which can only start allowlisted binaries with fixed arguments in a user-chosen project folder; add an agent to `apps/bridge/src-tauri/src/acp.rs` `AGENTS` only after testing it. Agents that cannot be called at all (Grok Bot, OpenAI Dots, the Muse app) connect inbound through Bridge Native's Agent Link (`AgentLinkProvider`); never simulate their replies.

Platforms are not stubbed as working providers. Add them only with real contracts and integration evidence. OpenAI-compatible HTTP (which covers OpenClaw’s gateway, Ollama and similar) and A2A are implemented in `@bridge/agents`; see [platforms.md](platforms.md) for the research, the verification ledger, and what remains planned.
