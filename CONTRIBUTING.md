# Contributing to Bridge

Use Node 24 and Rust stable. Run `npm ci`, install Tauri prerequisites, then `npm run tauri -- dev`. Browser development with `npm run dev` intentionally has no privileged agent bridge.

Keep backend wire details inside adapters and platform code inside the Tauri host. Advertise a capability only when its implementation works. Never fabricate service responses in shipped code. Put test fixtures in test files. Prefer Hermes as the conversation and execution source of truth.

Before a pull request:

```sh
npm run format:check
npm run check
npm run test:ui
cargo fmt --manifest-path apps/bridge/src-tauri/Cargo.toml --check
cargo test --manifest-path apps/bridge/src-tauri/Cargo.toml --lib
cargo clippy --manifest-path apps/bridge/src-tauri/Cargo.toml --all-targets -- -D warnings
```

Use `npm run format` and `cargo fmt --manifest-path apps/bridge/src-tauri/Cargo.toml` to format changes. Add focused regression tests for protocol handling, state transitions, input validation, and permissions. Include platform and backend versions when reporting failures. Never commit tokens, personal transcripts, live test output containing agent content, or `.env` files.

UI changes should preserve keyboard focus, accessible names, reduced motion, safe areas, and narrow layouts. Test both themes. Native changes need actual OS/device verification; Chromium screenshots are not a substitute. New dependencies need a reason and compatible licensing, including transitive and redistribution obligations.

Describe the concrete user-visible change, validation performed, and remaining limitations in your PR. Keep unrelated refactors out. A future release needs an agreed versioned Hermes compatibility baseline, signed builds, device verification, and a security review; CI compilation alone is insufficient.
