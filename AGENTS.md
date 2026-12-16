# AGENTS.md

A map of this repository for coding agents. Bridge is a desktop and mobile app for AI agents;
Bridge Native is its own agent runtime. Read `README.md`, `ROADMAP.md` and `CONTRIBUTING.md`
for the product; this file says where things are and how to check your work.

## Layout

| Path                    | What it is                                                                                              |
| ----------------------- | ------------------------------------------------------------------------------------------------------- |
| `apps/bridge/src`       | The app's React + Vite frontend (`App.tsx`, `components/`, `lib/`)                                      |
| `apps/bridge/src-tauri` | Tauri shell (Rust): transports, keychain, the runtime RPC allowlist (`src/lib.rs`)                      |
| `apps/bridge/public`    | Static assets: `platforms/` (logos + `ATTRIBUTION.md`), `providers/`, `catalog/`                        |
| `apps/wiki`             | Fumadocs/Next.js site built from `wiki/`. Excluded from npm workspaces; has its own `package-lock.json` |
| `native/`               | Bridge Native runtime, crate `bridge-native`, binary `bridge`                                           |
| `crates/bridge-pqsig`   | Hybrid post-quantum signatures for update packages                                                      |
| `packages/core`         | Shared types: `AgentProvider`, `AgentCapabilities`, `UsageSummary`…                                     |
| `packages/native`       | TS client for the runtime (`BridgeNativeProvider`, provider/usage types)                                |
| `packages/hermes`       | Hermes provider and the JSON-RPC client the Native client reuses                                        |
| `packages/agents`       | Other platforms (OpenAI-compatible, A2A, ACP, Agent Link) and `platforms.ts`                            |
| `packages/ui`           | Design system: `tokens.css`, `Button`, `Badge`, `ProgressBar`…                                          |
| `packages/arena`        | Agent benchmark tasks and runner                                                                        |
| `tests/ui`              | Playwright specs; `native-fixture.ts` fakes the runtime over a routed WebSocket                         |
| `docs/`, `wiki/`        | Design and architecture notes (`docs/native/`), user docs                                               |

## Where key areas live

**Providers (runtime)**: `native/src/providers/`

- `mod.rs`: the built-in API providers (OpenRouter, OpenAI, Anthropic, xAI), credentials,
  `redact`, the `providers.*` RPCs, live model lists (`chat_models`, `remember_models`) and
  `catalog()`.
- `cli/mod.rs`: CLI providers (Codex, Claude Code, Grok Build, OpenCode): status, enablement,
  probes, installs, and Codex `app-server` reads (rate limits, `model/list`).
- `cli/runner.rs`: sandboxed process groups (`isolated`, `run`, `converse`, login sync).
- `cli/reply.rs`: parses each CLI's event stream; anything unexpected fails closed.
- `usage.rs`: `providers.usage`. Bridge's counted tokens, plus limits a provider really reports.

**`runtime.describe` catalog**: `handle()` in `native/src/server.rs` returns
`providers::catalog(engine)`. Every model picker reads it. Enabled CLIs count as connected.

**Sandbox**: `native/src/sandbox.rs` (Linux Landlock via `bridge __sandbox`, macOS Seatbelt via
`sandbox-exec`) and `native/src/gate.rs` (protected paths). The review is in
`docs/native/permission-gate-review.md`.

**Other runtime pieces**: `engine.rs` (turns), `governor.rs` (model routing), `journal.rs`
(SQLite events, preferences, usage queries), `config.rs` (`runtime.toml`), `memory.rs`,
`routines.rs`, `browser.rs` and `desktop.rs` (computer use).

**Frontend**

- Settings shell and navigation: `components/Settings.tsx`. Sections: `Providers.tsx`,
  `Usage.tsx`, `Connections.tsx`, `AccountSettings.tsx`, and `Management.tsx` for skills, MCP,
  memory, routines and Hermes usage.
- Agent sidebar: `AgentPanel.tsx`. Chat: `Chat.tsx`.
- Standard dropdown: `Picker` and `ModelChoice` in `ModelPicker.tsx`. Reuse it; don't add
  `<select>`s or free-text model fields.
- Logos: `platformLogos.ts` (`platformLogos`, `providerMark`) and `ProviderLogo.tsx`.
- Usage maths: `lib/usage.ts`. State: `lib/store.ts` (zustand).

## Build and test

Run `npm ci` once per fresh worktree. Use `CARGO_BUILD_JOBS=2` for every cargo command: full
parallel builds have run out of memory on the maintainer's machine.

```sh
npm run format:check            # prettier
npm run check                   # tsc + eslint + vitest + vite build
npx vitest run apps/bridge/src  # one area
npm run test:ui                 # Playwright, desktop + mobile projects
npx playwright test tests/ui/native-ui-fixes.spec.ts --project=desktop

export CARGO_BUILD_JOBS=2
cargo fmt --manifest-path native/Cargo.toml --check
cargo clippy --locked --manifest-path native/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path native/Cargo.toml --lib
cargo test --manifest-path native/Cargo.toml --test cli_enablement   # one integration target
cargo test --locked --manifest-path apps/bridge/src-tauri/Cargo.toml --lib
cargo clippy --locked --manifest-path apps/bridge/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path crates/bridge-pqsig/Cargo.toml
```

CI (`.github/workflows/ci.yml`) runs these on Linux, the Tauri job also on macOS and Windows,
and the native job also on macOS.

Don't run paid conformance tests unless asked: the `#[ignore]`d `real_*` tests in
`native/tests/cli_conformance.rs` use the installed CLI's login and can consume quota. The
`fake_*` tests are scripted and safe.

## Conventions

- PRs go into `master` and land as merge commits ("Merge pull request #N"). Branch first;
  never push to `master`.
- Don't tag, release or bump versions. v0.4.0 is held until the maintainer says so.
- The repo is public. Never commit personal emails, hostnames, account values or keys.
  Deployment values live in ignored files such as `apps/bridge/.env.local`.
- Every logo file in `public/platforms/` needs a row in its `ATTRIBUTION.md`;
  `platformLogos.test.ts` enforces this.
- Never fake data in the UI. If a provider doesn't report a value, say "Not reported by
  provider".
- PR screenshots use fake fixture data and go on the `ui-redesign-screenshots` branch, one
  folder per PR, linked by raw URL.

## Gotchas

- **New runtime RPC methods** must be added to `permitted_runtime_frame` in
  `apps/bridge/src-tauri/src/lib.rs`, or the app refuses them. `providers.*` methods are
  local-only, and the Tauri host adds the admin token for them.
- **Slow `providers.*` methods** (network calls or CLI launches) belong in the spawned-job
  `matches!` list in `native/src/server.rs`; otherwise they block the connection.
- **Capability flags on mocks**: Playwright tests that replace `provider` with a spread object
  must set flags such as `historyPaging: true` themselves.
- **Vitest and the store**: importing a module that imports `lib/store.ts` fails under Vitest
  (`matchMedia is not defined`). Keep pure helpers in their own file (see `lib/usage.ts` and
  `lib/nativeUsage.ts`).
- **Global CSS**: `label` is `flex-direction: column`. `.picker-trigger > span` and
  `.model-menu [role='menuitem'] span` get `flex: 1`, so nested spans stretch unless you
  override them with a more specific selector.
- **Playwright locally**: Chrome needs a short `TMPDIR` that isn't on the quota-limited
  `/tmp`. Point `TMPDIR` at a short symlink to a folder under `native/target/`, for example
  `/tmp/claude-1000/t6`. A full run empties `test-results/`, so copy screenshots elsewhere
  first. Settings pages scroll inside `.settings-content`: grow the viewport before taking a
  full-page screenshot.
- **`native/tests/desktop.rs`** needs TigerVNC, at-spi2, dbus, tesseract, openbox and
  python3-tk (see the CI install step). Without them, its apps quit before opening a window.
- **`native/tests/browser.rs`** needs the short `TMPDIR` too.
  `sign_ins_persist_and_uploads_downloads_go_through_the_gate` is a known flake: rerun it once.
- **Cancelled macOS CI job with no steps** means no runner was assigned: rerun the failed jobs.
- **Codex rate limits** come from `codex app-server`, not from `codex exec --json`, which
  reports no limits. Run `codex app-server generate-ts --out DIR` to see the exact schema
  offline.
