<p><img src="assets/bridge-icon.png" width="72" height="72" alt="Bridge logo"></p>

# Bridge

An independent, open-source AI agent workspace built with Tauri 2, Rust, React, and TypeScript. Hermes is the first backend; the provider contracts are framework-neutral.

**Status: working desktop foundation, not a production release.** Real Hermes streaming and persisted conversations have been tested against a running gateway. Mobile native integration, voice, and release qualification remain unfinished. Hermes management pages are implemented, with host-specific availability and authentication limits. The browser preview never fabricates responses or connects through an insecure development proxy.

## Agent platforms

Bridge connects to Bridge Native, Hermes, OpenClaw, Ollama, LM Studio and other OpenAI-compatible servers, A2A agents, and Muse Code (launched locally over the Agent Client Protocol, desktop only). Grok and Muse Spark models connect through their APIs with your key. Grok Bot, OpenAI Dots and Meta's Muse app have no public API, so they check in to Bridge through Bridge Native's Agent Link MCP endpoint, which you publish with your own HTTPS tunnel. See [docs/platforms.md](docs/platforms.md) for what each one is, how it connects, and what has been verified.

## Run locally

Requirements: Node.js 24 LTS, Rust stable, a C toolchain, and [Tauri 2 platform prerequisites](https://v2.tauri.app/start/prerequisites/). Linux needs GTK 3, WebKitGTK 4.1, and a working Secret Service for remembered remote credentials. No Hermes runtime is bundled.

```sh
npm ci
npm run tauri -- dev
```

Choose **Connect your first bot → Connect local Hermes** to attach to an already running default-home POSIX gateway. Bridge uses Hermes' same-user control socket and one-use native ticket; it never reads your provider API keys. Start Hermes through its normal documented gateway workflow first.

For a remote or Windows-hosted connection, choose **Add remote connection**, enter the gateway's HTTPS origin and its session token, and optionally remember it in the OS credential store. Remote TLS, token mode, reverse proxy WebSocket upgrades, and host access policy must already be configured. SSO-only hosts, Windows local discovery, custom Hermes homes, and multiplexed local sibling profiles need further work. A loopback SSH tunnel may use HTTP.

```sh
npm run dev             # disconnected browser preview at http://127.0.0.1:1420
npm run check           # TypeScript, ESLint, unit tests, frontend production build
npm run test:ui         # Chromium desktop + mobile viewport interaction tests
npm run tauri -- build # native build and unsigned platform bundles
```

Install Chromium for UI tests with `npx playwright install chromium`. On a fresh Linux CI machine use `npx playwright install --with-deps chromium`.

## Current functionality

- Supplied Bridge branding; bot-only sidebar, bubble conversations, pill composer, resizable screen/routines inspector, dark/light/system themes, conversation history palette, and adaptive phone layouts.
- Multiple saved connection definitions, profile creation/switching and customization, real chat history, streamed Markdown and highlighted code, copy controls, measured virtualized transcript.
- Image and file uploads (10 MB each), new-session model/provider override, cancellation, tool events and collapsible results, backend-offered approval choices.
- Native secure WebSockets, desktop system credential storage, HTTPS for remote hosts, narrow RPC allowlist, restrictive CSP, no shell or generic file access exposed to agent content.
- Lazy-loaded noVNC computer workspace; gateway viewing tickets, view-only default, Take over/Hand back leases, explicit clipboard sending, fullscreen, side-by-side resizable panels. Display lifetime is independent of chat navigation.

Computer integration requires Hermes Bot Screen to be installed and available on the **agent host**. Bridge can start an installed screen but does not install system packages or bypass Hermes' permissions. The headless Linux screen is not a physical macOS/Windows desktop stream. End-to-end screen rendering, input, clipboard, and lease recovery still need live/device validation.

Browser emulation tests the adaptive UI; it does not establish iOS/Android or system-webview compatibility. There are no fake agents, demo responses, simulated desktops, or pretend management controls.

## Verification

```sh
cargo test --manifest-path apps/bridge/src-tauri/Cargo.toml --lib
# Needs an existing local Hermes gateway. Reads status, and an RFB greeting if its screen is running:
cargo test --manifest-path apps/bridge/src-tauri/Cargo.toml --lib real_native_gateway_and_display -- --ignored --nocapture
# Creates one real conversation and sends a tool-free verification prompt using the configured model:
BRIDGE_LIVE_TEST=1 npm test -- packages/hermes/src/live.test.ts
```

The live chat test may incur normal model usage and leaves its verification conversation in Hermes. It does not alter existing conversations or run tools. Tests that use protocol fixtures are confined to the test suite.

## Structure and contributing

- [Architecture](docs/architecture.md): trust boundaries, state ownership, platform split.
- [Desktop updates](docs/desktop-updates.md) explains first installs, signing, and publishing the update feed.
- [Agent platforms](docs/platforms.md): supported platforms and how agents ask each other.
- [Adapter guide](docs/adapters.md): adding another real provider.
- [Bridge Native](docs/native/README.md): design and plan for Bridge's own agent runtime. [ROADMAP.md](ROADMAP.md) lists what works today and what comes next.
- [Contributing](CONTRIBUTING.md), [security policy](SECURITY.md), [licensing](docs/licensing.md).

Desktop shortcuts: `Ctrl/Cmd K` command palette, `Ctrl/Cmd N` new chat, `Ctrl/Cmd B` sidebar, `Ctrl/Cmd ,` settings, Enter to send, Shift Enter for a newline.

Bridge is independent of Nous Research and xAI. It ships independently implemented UI and the supplied Bridge logo and integrates with Hermes' existing services. MIT licensed; unmodified noVNC remains MPL-2.0 and carries separate source/notice obligations. See [third-party notices](THIRD_PARTY_NOTICES.md).

### Linux launch: “Failed to initialize GTK”

GTK needs access to your graphical login session. Some embedded terminals do not inherit `DISPLAY` or `WAYLAND_DISPLAY`, even while the desktop is running. The `npm run tauri -- dev` launcher now recovers missing display settings from the same user’s systemd session. Explicit display settings and SSH sessions are left untouched. No system configuration is changed.

If no graphical session is available, the launcher reports that before starting Vite or Cargo. Run from a desktop terminal, or supply the actual display name for your session. `npm run dev` remains available for a browser-only UI preview.

On Linux with Wayland and a loaded NVIDIA driver, Bridge disables WebKitGTK's DMA-BUF renderer before initializing GTK. This avoids the independently reproduced `Error 71 (Protocol error) dispatching to Wayland display` crash. It follows [Tauri's Linux graphics guidance](https://v2.tauri.app/develop/debug/linux-graphics/); it does not disable the webview sandbox. Explicit `WEBKIT_DISABLE_DMABUF_RENDERER` values are respected. Other GPU/session combinations retain their default renderer.

Bot customization: open a bot’s conversation menu and choose **Customize bot**. New bots use the same editor. Display names, colors, shapes, descriptions, instructions, and model/provider choices are stored on Hermes; appearance writes detect conflicting edits. Model changes affect new conversations.

## Settings and management

Bridge remembers the last successful gateway, bot, and conversation on each device and restores them at launch. Unexpected connection loss retries with backoff and resumes server history without resending prompts. Remote credentials use the native system credential store when Remember is enabled (on by default); local connections authenticate again through Hermes. Explicit Disconnect in Settings stops restoration until you connect again. The personal web adapter continues to use its existing Cloudflare Access login.

Settings opens a full workspace page with the same typography and sizing system as the bot sidebar. Floating menus stay anchored as interface size changes. Appearance includes interface zoom, independent chat text sizing, response streaming, compact or hidden tool activity, Enter-to-send, reduced animation, and in-app activity alerts. Preferences persist per device. Model pickers load the connected/configured providers and model IDs from Hermes; a custom-ID entry remains available. Model selections apply to new conversations.

Plugins opens a searchable marketplace popup with featured and full MCP Registry listings, locally cached publisher artwork, connected servers, and custom configuration. Directory entries prefill supported endpoints/packages and declared environment variables for review before installation. See [directory documentation](docs/mcp-directory.md) for snapshot and authentication limitations. Routine hover/focus controls in the bot inspector open an editor popup or pause/resume/run through Hermes.

Management pages cover skills/toolsets, MCP server add/test/enable/disable/remove (including optional bearer-token provisioning), built-in memory editing/provider selection, routine create/edit/pause/resume/trigger/cancel/delete/history, available account usage, recent diagnostics, and in-app activity. Hermes executes and owns this state. Unsupported methods and unavailable usage are surfaced; MCP OAuth sign-in and provider-specific external memory setup still use Hermes. System notifications are off by default; turning them on in Settings asks the OS for permission, and they show only the agent and event, never reply text.

Generated file references in assistant replies gain **View image/Get file** cards and downloads. Retrieval uses Hermes' authenticated filesystem API and permission checks; no host path is read directly by the frontend. Images load on request, and arbitrary external images remain blocked. Large files retain the backend's size limits.

Hosted group chats are available from **Group chats** in the bot sidebar. Select two to six profiles advertised by Hermes; the server owns the group and continues its work after its window closes. Bot pins persist per device, and bot activity determines ordering beneath pinned entries.

Assistant attachments render as inline raster images or file download cards, with host paths hidden from response prose. Attached user images preview above their messages and expand on click. Model/provider selection uses searchable menus and supported reasoning/priority controls for new conversations. Start the composer with `/` for up to four filtered Hermes command suggestions.

Conversation history offers additional list results and paged transcript rows. Partial title filtering covers the loaded list; exact title lookup reaches Hermes. The current gateway does not expose general full-text history search or a session-list offset cursor.
