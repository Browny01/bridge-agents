---
description: Build Bridge from source, run the checks and open a pull request.
---

# Contributing and development setup

Bridge is MIT licensed and developed in the open at [github.com/Browny01/bridge-agents](https://github.com/Browny01/bridge-agents). The default branch is `master`.

## Requirements

Node.js 24 LTS, Rust stable, a C toolchain and the [Tauri 2 platform prerequisites](https://v2.tauri.app/start/prerequisites/). Linux needs GTK 3, WebKitGTK 4.1 and a working Secret Service for remembered remote credentials. macOS builds need full Xcode, and Windows builds need the Microsoft C++ Build Tools and WebView2.

## Run it

```sh
npm ci
npm run tauri -- dev       # the desktop app
npm run dev                # browser-only preview at http://127.0.0.1:1420
```

The browser preview has no privileged agent bridge and never fabricates responses.

## Build

```sh
npm run check              # TypeScript, ESLint, unit tests, frontend production build
npm run tauri -- build     # native build and unsigned platform bundles
cd native && cargo build --release   # the Bridge Native runtime
```

## Repository map

```text
apps/bridge       Shared React frontend + Tauri 2 host
packages/core     Framework-neutral messages, sessions, capabilities, providers
packages/hermes   Hermes RPC negotiation and normalization
packages/agents   OpenAI-compatible, A2A, ACP and Agent Link providers, platform catalog, hub
packages/native   Bridge Native client
packages/arena    Benchmark harness
packages/ui       Button primitives and accessible tooltips
native/           Bridge Native runtime (Rust)
crates/           bridge-pqsig (post-quantum update signatures)
docs/             Design notes, release checklist, native design
wiki/             This wiki (Markdown, published with Fumadocs)
apps/wiki/        The Fumadocs site that builds and deploys the wiki
```

## Before a pull request

```sh
npm run format:check
npm run check
npm run test:ui                      # Chromium desktop and mobile interaction tests
cargo fmt --manifest-path apps/bridge/src-tauri/Cargo.toml --check
cargo test --manifest-path apps/bridge/src-tauri/Cargo.toml --lib
cargo clippy --manifest-path apps/bridge/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path native/Cargo.toml     # Bridge Native
```

Install Chromium for UI tests with `npx playwright install chromium` (`--with-deps` on a fresh Linux CI machine).

## Guidelines

* Keep backend wire details inside adapters and platform code inside the Tauri host.
* Advertise a capability only when its implementation works. Never fabricate service responses in shipped code. Put fixtures in tests.
* Add focused regression tests for protocol handling, state transitions, input validation and permissions.
* UI changes should preserve keyboard focus, accessible names, reduced motion, safe areas and narrow layouts. Test both themes. Design tokens are documented in [`docs/design-system.md`](https://github.com/Browny01/bridge-agents/blob/master/docs/design-system.md).
* Native changes need real OS or device verification. Chromium screenshots are not a substitute.
* New dependencies need a reason and compatible licensing.
* Never commit tokens, personal transcripts, live test output containing agent content or `.env` files.
* Describe the user-visible change, the validation you ran and the remaining limitations in your pull request. Keep unrelated refactors out.

## Adding an agent platform

Implement `AgentProvider` from `@bridge/core`. For HTTP platforms, subclass `LocalProvider` (sessions, events, cancel and persistence are handled) and implement `connect`, `profiles` and `runTurn`. Record the contract in `docs/platforms.md`, add a recorded-shape contract test and an opt-in live test. Read the [adapter guide](https://github.com/Browny01/bridge-agents/blob/master/docs/adapters.md) first. ACP agents join the launcher allowlist (`apps/bridge/src-tauri/src/acp.rs`) only after they have been tested.

## Editing this wiki

The wiki lives in `wiki/` as Markdown, and the repository is its single source of truth. It is published at [wiki.bridge-agents.com](https://wiki.bridge-agents.com) by a [Fumadocs](https://fumadocs.dev) site in `apps/wiki/`.

* **Add a page.** Create the `.md` file in the matching folder and add it to `wiki/SUMMARY.md`. The summary decides the sidebar groups and their order. A page needs a first `# Heading`, which becomes its title, and a one-line `description` in the frontmatter.
* **Use components for callouts, tabs and steps.** Write `<Callout type="info">`, `<Tabs items={["A", "B"]}>` with `<Tab value="A">`, and `<Steps>` with `<Step>`. Leave a blank line after each opening tag and before each closing tag. Images go in `wiki/images/` and are referenced with a relative path such as `../images/chat-dark.png`.
* **Link with relative `.md` paths** such as `[Undo](../concepts/undo.md)`. The build rewrites them to site URLs and fails on a missing page.
* **Preview locally.** Run `npm ci` and then `npm run dev` inside `apps/wiki`, and open the address it prints. Edits to `wiki/` reload automatically. `npm run build` produces the static site in `apps/wiki/out`.
* **Deploy.** A pull request that changes `wiki/` or `apps/wiki/` runs a build check. After it merges to `master`, the `wiki` workflow deploys the site to `wiki.bridge-agents.com` on Cloudflare Workers, when the Cloudflare repository secrets are set.

Only document what the code does today, and mark anything unverified as such.
