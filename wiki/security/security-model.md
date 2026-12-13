---
description: What Bridge protects, how, and what it does not protect.
---

# Security model

{% hint style="warning" %}
Bridge is pre-release software. Do not use it with an untrusted agent host or highly sensitive work until its release gates are met. Release blockers listed in the repository's `SECURITY.md` include signed distribution, mobile credential storage and lifecycle, native-webview validation, supply-chain review and more.
{% endhint %}

## Principles

* **The agent host controls tools and approvals.** Bridge's interface must never weaken those checks.
* **Agent content is untrusted.** Agent Markdown renders without raw HTML, remote images or privileged actions. Arbitrary external images stay blocked, and file downloads use the host's authenticated file API.
* **Narrow native surface.** The desktop frontend has a narrow RPC allowlist and a restrictive content security policy. No shell or generic file access is exposed to agent content.
* **No telemetry.** Bridge does not send usage data.

## Credentials

* Remote credentials use the system credential store (macOS Keychain, Linux Secret Service, iOS Keychain, Android Keystore) when **Remember** is on. They are never synchronized by Bridge.
* Local Hermes connections authenticate again each time through Hermes' control socket.
* On desktop, OpenAI-compatible, A2A and Agent Link owner requests use the scoped native command `agent_fetch`. See [Platforms overview](../platforms/overview.md#how-non-hermes-traffic-is-handled).
* Remote agent hosts require TLS. Plain `ws://` connections show a warning.

## Bridge Native

Bridge Native's gate is described in [Permissions and approvals](../concepts/permissions.md). Highlights:

* Credential stores and the runtime's own state are never readable or writable by agent programs.
* Writes stay in the workspace, with shadow-git undo.
* Once a conversation has read untrusted content, risky actions need your approval and "always allow" is not offered.
* Sends wait out an undo window or need approval.
* Secrets are bound to hosts and never shown to the model.
* Local and private network addresses are opt-in, including through redirects and DNS.
* Hard budgets limit steps, tokens and dollars.

The gate was reviewed against its threat model on 2026-12-08. The findings and what was fixed, accepted or deferred are in [`docs/native/permission-gate-review.md`](https://github.com/Browny01/bridge-agents/blob/master/docs/native/permission-gate-review.md). That review covers the gate. It is not an external audit.

{% hint style="info" %}
Bridge Native's secret vault (`secrets/vault.toml`), OAuth tokens and runtime database are plain files with owner-only permissions. They are **not encrypted at rest**.
{% endhint %}

## Agent Link

Agent Link is off by default, loopback-only, authenticated with one random token per platform (only the SHA-256 hash is stored), rate limited, and carries text only. You are responsible for the tunnel that makes it public. See [Agent Link](../platforms/agent-link.md).

## Cryptography and post-quantum

* The desktop app's TLS connections offer the hybrid **X25519MLKEM768** key exchange first. Servers without it negotiate X25519 as before.
* Bridge Native's TLS connections to model APIs and MCP servers already use the same hybrid exchange.
* The release tooling can require a second **Ed25519 + ML-DSA-65** signature on desktop update packages, in addition to the Tauri updater's Ed25519 signature. It applies only to signed builds with the updater configured, so it is **not active in the current unsigned downloads**.
* Server certificates stay RSA or ECDSA, and the certificate authorities are controlled by providers.

The full inventory is in [`docs/security/post-quantum.md`](https://github.com/Browny01/bridge-agents/blob/master/docs/security/post-quantum.md).

## Unsigned builds

The macOS build is ad-hoc signed and not notarized, and the Linux packages are not signed, so your operating system warns you the first time. Verify downloads against `SHA256SUMS.txt`. The auto-updater is off in these builds. Windows is not distributed.

## Reporting a vulnerability

Use the repository's private GitHub vulnerability reporting when it is enabled. Until that channel exists, do not publish secrets or exploit details in public issues. A sanitized report should describe the affected Bridge and Hermes versions and the boundary involved, with no credentials, screenshots of private work or raw gateway transcripts.

## Licensing

Bridge's original code is MIT licensed. The unmodified noVNC client Bridge bundles remains under MPL-2.0 and carries separate source and notice obligations. See `THIRD_PARTY_NOTICES.md` in the repository. Bridge is independent of Nous Research and xAI, and no Hermes implementation code or Grok assets are copied into it.
