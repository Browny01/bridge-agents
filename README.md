<p><img src="assets/bridge-icon.png" width="72" height="72" alt="Bridge logo"></p>

# Bridge

An independent, open-source AI agent workspace built with Tauri 2, Rust, React, and TypeScript. Hermes is the first backend; the provider contracts are framework-neutral.

**Status: 0.5.0 (pre-release), still pre-1.0.** The desktop app for macOS and Linux is usable day to day, but the macOS build is ad-hoc signed and not notarized, and there is no Windows build or mobile app yet. Signed auto-updates start with this release. Real Hermes streaming and persisted conversations have been tested against a running gateway. Mobile native integration and voice remain unfinished. Hermes management pages are implemented, with host-specific availability and authentication limits. The browser preview never fabricates responses or connects through an insecure development proxy.

## Install

Download the latest build from the [Releases page](https://github.com/Browny01/bridge-agents/releases/latest).

| Platform                        | File                          |
| ------------------------------- | ----------------------------- |
| macOS, Apple Silicon            | `Bridge-macOS-arm64.dmg`      |
| macOS, Intel                    | `Bridge-macOS-x86_64.dmg`     |
| Linux x86_64 (Debian or Ubuntu) | `Bridge-linux-amd64.deb`      |
| Linux x86_64 (other)            | `Bridge-linux-amd64.AppImage` |

Each file is also attached with the version in its name (for example `Bridge-0.5.0-macOS-arm64.dmg`). `SHA256SUMS.txt` lists the checksums; check a download with `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`.

- **macOS: the app is unsigned and not notarized** (ad-hoc signature only). Open the DMG and drag Bridge to Applications. The first time, right-click Bridge in Applications, choose **Open**, then confirm. If macOS still refuses, open **System Settings → Privacy & Security** and choose **Open Anyway**.
- **Linux:** install the `.deb` with `sudo apt install ./Bridge-linux-amd64.deb`, or make the AppImage executable (`chmod +x Bridge-linux-amd64.AppImage`) and run it. The packages are not signed.
- **Bridge Native is included** in the macOS and Linux desktop packages. Choose **Connect** in Settings → Connections to use it. Bridge reuses a running local service or starts its bundled runtime and stops it when you quit. You can still [build the standalone `bridge` CLI from source](native/README.md).
- Connect local Bridge Native and open **Settings → Providers**. Add an OpenRouter, OpenAI, Anthropic or xAI key, test it, save it and choose the default model. No environment file or restart is needed. See [Native provider setup](native/README.md#model-providers) for CLI status, storage and legacy configuration. Git enables memory history and undo. File memory and search work without it.
- Windows, iOS and Android builds are unavailable.
- **No auto-update in these builds.** The updater is not configured in the unsigned release, so install a newer release over the old one. The signed update path is described in [Desktop updates](docs/desktop-updates.md).

## Agent platforms

Bridge Native (bundled with the app) and Hermes Agent work end to end. Adapters for OpenClaw, Ollama, LM Studio and other OpenAI-compatible servers, A2A agents, and Muse Code are supported but not live-verified (Muse Code is launched locally over the Agent Client Protocol, desktop only; sign in with `muse login`, Bridge stores no Muse key). Claude Code, Codex, Gemini CLI, goose, OpenCode and Letta are planned, and T3 Code is not supported. The xAI API and Meta Model API presets use your own key for Grok and Muse Spark. The desktop app saves the key in the system keychain when **Remember** is on. Live verification varies by adapter. See the [platform evidence table](docs/platforms.md#platforms-researched).

**Agent Link** is an experimental MCP server inside Bridge Native at `127.0.0.1:9151/mcp`. It lets a compatible connector check in on behalf of Grok Bot, OpenAI Dots or Meta's Muse app.

- Off by default. Turn it on from the app (Settings → Connections → Grok Bot, OpenAI Dots or Muse); it starts at once and the choice is remembered.
- It listens on loopback only. The app can start a free Cloudflare quick tunnel for it when `cloudflared` is installed, or take the address of a tunnel you already run. Nothing is installed or started without you asking.
- Each platform gets its own bearer token, shown once and revocable. There is no OAuth.
- Its four tools only carry text (`bridge_inbox`, `bridge_reply`, `bridge_post`, `bridge_status`). Replies appear when the agent checks in; nothing is streamed or simulated.

Agent Link has passed MCP conformance tests against itself, but no real Grok Bot, Dot or Muse agent has connected to it yet, and whether a Dot can use a custom connector with a static token is unverified. See [docs/platforms.md](docs/platforms.md) for what each platform is, how it connects, and what has been verified.

## Bridge Native

Bridge Native is Bridge's own agent runtime ([design and plan](docs/native/README.md), [runtime README](native/README.md)). Since 0.2.0 it adds:

- **Long conversations:** past the working-set limit, one tool-free call on the cheapest route summarises the turns that were left out, instead of keeping only a list of first lines. If the call is refused or fails, the previous summary is kept.
- **`/compact [what to keep]`:** compacts the conversation now and reports what it saved. It works from Bridge's message box (the slash menu lists it) and `bridge chat`.
- **Project instructions:** the first of `AGENTS.md`, `CLAUDE.md` or `.cursorrules` at the workspace root is used only after you approve that exact version, through an approval card or `bridge project trust`. A changed file asks again.
- **Slash messages:** a message to a Native agent that starts with `/` but is not a command (such as `/etc/hosts is …`) is now sent as written.
- **Multi-message Arena:** benchmark tasks can span several messages and fresh conversations; the suite has 24 tasks. It has only run against mock servers, so it supports no comparison claims yet.

## Run locally

Requirements: Node.js 24 LTS, Rust stable, a C toolchain, and [Tauri 2 platform prerequisites](https://v2.tauri.app/start/prerequisites/). Linux needs GTK 3, WebKitGTK 4.1, and a working Secret Service for remembered remote credentials. No Hermes runtime is bundled.

```sh
npm ci
npm run tauri -- dev
```

Choose **Connect your first agent → This computer → Local Hermes → Connect** to attach to an already running default-home POSIX gateway. Bridge uses Hermes' same-user control socket and one-use native ticket; it never reads your provider API keys. Start Hermes through its normal documented gateway workflow first.

For a remote or Windows-hosted connection, choose **Add an agent platform → Hermes Agent → Connect**, enter the gateway's HTTPS origin and its session token, and optionally remember it in the OS credential store. Remote TLS, token mode, reverse proxy WebSocket upgrades, and host access policy must already be configured. SSO-only hosts, Windows local discovery, custom Hermes homes, and multiplexed local sibling profiles need further work. A loopback SSH tunnel may use HTTP.

```sh
npm run dev             # browser preview without native integrations at http://127.0.0.1:1420
npm run check           # TypeScript, ESLint, unit tests, frontend production build
npm run test:ui         # Chromium desktop + mobile viewport interaction tests
npm run tauri -- build # native build and unsigned platform bundles
```

Install Chromium for UI tests with `npx playwright install chromium`. On a fresh Linux CI machine use `npx playwright install --with-deps chromium`.

## Current functionality

- One design system ([tokens, primitives and patterns](docs/design-system.md)) across chat, Settings and the rest of the app, in light, dark or system appearance, with AA text contrast and visible focus outlines. Supplied Bridge branding; bot-only sidebar, grouped message bubbles, a card composer on desktop and a pill composer on phones, resizable screen/routines inspector, conversation history palette, and adaptive phone layouts.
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

- [Bridge wiki](https://wiki.bridge-agents.com): user guide, platform status, Bridge Native reference and changelog (source in [`wiki/`](wiki/)).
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

Settings opens as its own rounded, framed surface. Its sidebar has a **Search settings…** field and three groups: Personal (account, appearance, shortcuts), Agents (connections, skills and tools, MCP servers, memory, routines) and Workspace (usage, activity, diagnostics, about), each with a simple line icon. Bridge Native connections show the Bridge app icon. On phones the sidebar is the first screen and each section opens as its own page with an "All settings" back button. Esc or **Back to app** returns to the chat. Floating menus stay anchored as interface size changes. Appearance includes interface zoom, independent chat text sizing, response streaming, compact or hidden tool activity, Enter-to-send, reduced animation, and in-app activity alerts. Preferences persist per device. Model pickers load the connected/configured providers and model IDs from Hermes; a custom-ID entry remains available. Model selections apply to new conversations.

Plugins opens a searchable marketplace popup with featured and full MCP Registry listings, locally cached publisher artwork, connected servers, and custom configuration. Directory entries prefill supported endpoints/packages and declared environment variables for review before installation. See [directory documentation](docs/mcp-directory.md) for snapshot and authentication limitations. Routine hover/focus controls in the bot inspector open an editor popup or pause/resume/run through Hermes.

Management pages cover skills/toolsets, MCP server add/test/enable/disable/remove (including optional bearer-token provisioning), built-in memory editing/provider selection, routine create/edit/pause/resume/trigger/cancel/delete/history, available account usage, recent diagnostics, and in-app activity. Hermes executes and owns this state. Unsupported methods and unavailable usage are surfaced; MCP OAuth sign-in and provider-specific external memory setup still use Hermes. System notifications are off by default; turning them on in Settings asks the OS for permission, and they show only the agent and event, never reply text.

Generated file references in assistant replies gain **View image/Get file** cards and downloads. Retrieval uses Hermes' authenticated filesystem API and permission checks; no host path is read directly by the frontend. Images load on request, and arbitrary external images remain blocked. Large files retain the backend's size limits.

Hosted group chats are available from **Group chats** in the bot sidebar. Select two to six profiles advertised by Hermes; the server owns the group and continues its work after its window closes. Bot pins persist per device, and bot activity determines ordering beneath pinned entries.

Assistant attachments render as inline raster images or file download cards, with host paths hidden from response prose. Attached user images preview above their messages and expand on click. Model/provider selection uses searchable menus and supported reasoning/priority controls for new conversations. Start the composer with `/` for up to four filtered Hermes command suggestions.

Conversation history offers additional list results and paged transcript rows. Partial title filtering covers the loaded list; exact title lookup reaches Hermes. The current gateway does not expose general full-text history search or a session-list offset cursor.
