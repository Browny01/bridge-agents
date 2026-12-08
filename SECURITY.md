# Security

Bridge is pre-release software. Do not use it with an untrusted agent host or highly sensitive work until its release gates are met.

The bundled frontend has narrowly scoped native RPC and display transport commands. Agent Markdown is rendered without raw HTML, remote images, or privileged actions. Credentials are stored per device using OS facilities when requested; they are never synchronized by Bridge. Remote agent hosts require TLS. The gateway still controls tools, approvals, and computer input; the UI must never weaken those checks.

A Hermes computer's agent may share the same OS user as its desktop. A viewing/control lease is a gateway input fence, not an OS isolation boundary. Avoid entering secrets into a runtime you do not trust. A dropped connection preserves the Hermes human lease; return it using the original viewer or a supported Hermes client if recovery is needed. Bridge has no force-release override.

For a vulnerability, use the repository's private GitHub vulnerability reporting when enabled. Until that channel exists, do not publish secrets or exploit details in public issues. Sanitized public reports should describe the affected Bridge/Hermes versions and boundary, with no credentials, screenshots of private work, or raw gateway transcripts.

Cryptography, including what is post-quantum and what is controlled by providers, is inventoried in [docs/security/post-quantum.md](docs/security/post-quantum.md).

Release blockers include mobile credential storage/lifecycle, native-webview validation, reconnect reconciliation for Hermes connections (Bridge Native's is done and tested), attachment boundary testing, resource caps under hostile servers, clipboard/input lease recovery, supply-chain review, and signed distribution.

The Bridge Native permission gate was reviewed against its threat model; findings and what was fixed, accepted or deferred are in [docs/native/permission-gate-review.md](docs/native/permission-gate-review.md).
