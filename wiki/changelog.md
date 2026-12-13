---
description: What changed in each Bridge release.
---

# Changelog

Release downloads and full notes are on the [GitHub releases page](https://github.com/Browny01/bridge-agents/releases). Both releases are unsigned, pre-1.0 builds.

## Unreleased (next: v0.3.1)

Bridge Native on `master` adds [plan mode and task lists](native/slash-commands.md#plan-and-approve-a-task), [history search](native/cli.md) and [per-step Undo](concepts/undo.md) that preserves unrelated edits by parallel sub-agents.

## v0.3.0

New agent platforms:

* **Muse Code** over the Agent Client Protocol (ACP v1). Bridge launches `muse acp` through a scoped, allowlisted launcher in the desktop app. See [Muse Code](platforms/muse-code.md).
* **Grok (xAI API)** and **Muse Spark (Meta Model API)** presets on the OpenAI-compatible provider. See [Grok and Muse Spark model APIs](platforms/model-apis.md).
* **Agent Link**, an inbound MCP endpoint in Bridge Native (off by default, loopback only, per-platform bearer tokens) so **Grok Bot**, **OpenAI Dots** and the **Muse app** can check in. It is not yet verified against live instances of those platforms. See [Agent Link](platforms/agent-link.md).

Bridge Native:

* **Project instructions.** `AGENTS.md`, `CLAUDE.md` or `.cursorrules` at the workspace root is used only after you approve that exact version. See [Project instructions](native/project-instructions.md).
* **Summaries of left-out turns** in long conversations, and the **`/compact`** command. See [Slash commands and /compact](native/slash-commands.md).
* The Arena grew to 24 tasks, including multi-turn ones. It has still run only against mock servers. See [Benchmarks and the Arena](native/benchmarks-and-arena.md).
* Hardening of project-file trust, compaction and Arena deadlines, plus ACP launch and Agent Link request-handling fixes.

Interface:

* **Redesigned chat and Settings** on a new set of design tokens, carried across panels, dialogs and the remaining screens.
* **Settings** is now one framed panel with a search box and a grouped sidebar (Personal, Agents, Workspace), one family of thin line icons, and a section-per-page layout on phones. See [Settings reference](settings/reference.md).
* Bridge Native now shows the Bridge logo in Settings instead of a placeholder icon.
* Accessibility fixes: chat links reach 4.5:1 contrast on every accent colour, focus moves into Settings on entry and back to the opener on exit, `Esc` closes Settings, and tool badges and the mobile settings focus are clearer.
* Fixed a bug where saving one Bridge Native memory field could wipe text typed into the other.

Still true in this release: the macOS build is not notarized, Linux packages are not signed, Windows, mobile and the Bridge Native runtime binary are not included, and the auto-updater is off.

## v0.2.0

The first public build, unsigned.

Downloads: `Bridge-macOS-arm64.dmg`, `Bridge-macOS-x86_64.dmg`, `Bridge-linux-amd64.deb` and `Bridge-linux-amd64.AppImage`, with `SHA256SUMS.txt`. Windows and mobile were not included, the auto-updater was not active, and the Bridge Native runtime binary was not part of the downloads.

Security hardening:

* Hybrid post-quantum update signatures (Ed25519 and ML-DSA-65) in the release tooling and the app's update check. They take effect only in signed builds with the updater configured.
* ML-KEM hybrid key exchange (X25519MLKEM768) offered on the desktop app's TLS connections.
* SSRF, path and token hardening: a wider private-address filter, rejection of encoded dot and slash segments in agent paths, constant-time token checks, API security headers and a warning for plain `ws://` connections.
* Vulnerable and yanked Rust dependencies updated, with `cargo audit` in CI.

Bridge Native and the desktop app:

* The **Arena**, a harness that runs everyday tasks against Bridge Native, Hermes and OpenClaw with the same model (run against mock servers so far).
* Crash and reconnect hardening: reconnect reconciliation, crash-resume fuzzing, outbox recovery, journal subscriptions that resume after a dropped connection, and turn completion serialized with follow-up messages.
* Permission gate review fixes: protected stores hold behind a symlinked home folder, a broken `policy.toml` refuses instead of allowing everything, glob matching no longer backtracks exponentially, more credential stores and browser profiles are protected, case-insensitive matching on macOS and Windows, and `$HOME` and `${HOME}` spellings are caught.
* Release qualification: reproducible Bridge Native builds and a preflight check for the signed desktop release.
* A system notifications toggle (off by default) that sends real desktop notifications without message content.
* Steering a running Bridge Native reply from Bridge.
* New tests for chat controls, generative UI, settings, routines, profile memory editing, gate denials and notification privacy.
