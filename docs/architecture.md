# Architecture

Bridge owns its UI and integrates with external agent runtimes. No Hermes source is forked or embedded.

```text
apps/bridge          Shared React frontend + Tauri 2 host
packages/core       Framework-neutral messages, sessions, capabilities, providers,
                    computer, voice, tasks, connection validation
packages/hermes     Verified Hermes RPC negotiation and normalization
packages/agents     OpenAI-compatible, A2A, ACP and Agent Link providers, platform catalog, hub
packages/ui         Bridge button primitives and accessible Radix tooltips
```

`AgentProvider` is the UI's agent boundary. `AgentComputer` is independent of chat selection. `AgentVoice` and `AgentTask` define extension contracts; no voice or task implementation is claimed. New providers implement these contracts and advertise only implemented capabilities. Unsupported features stay unavailable. The frontend does not need Hermes request shapes; provider construction is selected by `ConnectionConfig.provider` (`hermes`, `native`, `openai`, `a2a`, `acp`, `link`) in the store. Non-Hermes traffic uses the scoped `agent_fetch` host command; ACP agents use `acp_spawn`.

The Rust host implements a scoped network boundary. It accepts HTTP origins only on loopback, requires HTTPS remotely, validates WebSocket destinations, restricts gateway RPC methods, and bounds outgoing messages. It keeps long-lived credentials in system credential stores on desktop and sends local one-use tickets only in the expected subprotocol. Display sockets can connect only to the connected gateway's `/api/display/ws` and require its viewing ticket. They have a distinct binary input command.

The desktop host has one narrowly scoped process launcher for Agent Client Protocol agents (`acp.rs`): allowlisted binaries with fixed arguments (`muse acp`), no shell, a cleared environment with an allowlist, the user's project folder as working directory with every ACP frame that names a folder checked against it, no ACP MCP servers, bounded frames, and the process group killed on disconnect and app exit. Mobile builds refuse it.

Tauri grants only the bundled main window's capability. There is no shell, filesystem, arbitrary HTTP, or plugin opener API exposed to agent text. Markdown does not interpret HTML or load remote images. CSP restricts the frontend to bundled scripts and IPC; backend networking happens in Rust. Conversation content is not stored in localStorage. Only connection metadata and theme preference are stored there. Remote hosts still see the prompts, attachments, tool activity, and agent execution they serve.

Chat state lives in Zustand. Transcript rows use TanStack Virtual and measured heights. Assistant messages are memoized. UI chrome avoids subscribing to token updates. noVNC loads on demand and uses a WebSocket-compatible native binary channel. The computer component remains mounted when hidden, so navigation does not end a display session. Switching profile or connection intentionally disposes the viewer and attempts to return owned control. Server lease enforcement remains authoritative.

Hermes is the cross-device source of truth. The optional Bridge Accounts preview syncs encrypted appearance preferences and shared gateway addresses. Transcripts, gateway credentials, and background tasks stay outside the account service. Disconnecting the client does not stop Hermes execution. Refresh/resume reconciles history; this build has explicit reconnect controls, not automatic event replay or seamless network recovery.

## Platform boundary

Desktop credential storage: macOS Keychain, Windows Credential Manager, Linux Secret Service/keyring via the `keyring` crate. If a store is locked or unavailable, persistent credential use fails visibly. Local native discovery currently supports the default POSIX `~/.hermes/gateway.sock` only. Custom homes, multiplexed sibling identities, Windows named-pipe discovery, and sandboxed packaging need separate implementations.

The Tauri host has a mobile entry point and shared responsive UI. iOS/Android native projects are intentionally not initialized before desktop integration is proven. Android Keystore/iOS device credential persistence, microphone/audio lifecycle, notifications, background handling, pinch-zoom, and mobile networking need native implementation and device verification. A desktop plugin or browser emulation is not evidence of mobile readiness.

## Tradeoffs and limits

No generic privileged command router, local agent installer, credential sync, OS desktop streaming, extension loader, or speculative service infrastructure. This keeps the current integration reviewable. It is a working desktop foundation, not a production release.

## Bridge rename and presentation

The product, packages, Rust crate, application directory, and assets are named Bridge. The installed Tauri identifier and keyring service retain `org.orbit.agent` to preserve existing webview data and credentials. Preferences read the legacy `orbit.*` keys when no `bridge.*` value exists and write only new keys. Do not change the installed identifier without an explicit native data migration.

The left rail contains Hermes profiles (bots), not individual sessions. Selecting a bot resumes its canonical conversation where provided, otherwise the last selected/latest session. The conversation menu and Ctrl/Cmd K expose history and new conversations. The screen inspector remains mounted when hidden. Routines, voice, and plugin management are labeled unavailable; no sample bots, messages, or screens ship in the app. The plus button creates a profile through Hermes `profiles.create` when connected, or opens connection onboarding.

The provided desktop-and-iOS Grok Bot screenshot is the primary layout reference. Components are implemented independently with Radix primitives and original geometric avatars; no proprietary Grok application code or artwork is included. `assets/bridge-icon.png` is the user-supplied Bridge logo, also used to generate native icons.
