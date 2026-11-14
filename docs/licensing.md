# License selection

MIT is recommended and applied to original Bridge code. The Bridge logo was supplied by the project owner; its source is preserved in `assets/bridge-icon.png`. It matches Hermes' permissive license, permits independent desktop/mobile distribution, and is familiar to contributors. Apache-2.0 is a reasonable alternative when an explicit patent grant is preferred; changing the project license later requires contributor/rightsholder review.

No Hermes implementation code or Grok assets are copied into Bridge. Hermes was inspected to implement a client of its existing protocols. Hermes upstream is MIT. This does not imply ownership of Hermes branding or an affiliation.

Direct dependency review:

| Dependency                                                           | Published license                                                |
| -------------------------------------------------------------------- | ---------------------------------------------------------------- |
| React, Vite, Tailwind, Radix UI, Motion, Zustand, TanStack Virtual   | MIT                                                              |
| Tauri, Tauri API/CLI                                                 | MIT OR Apache-2.0                                                |
| TypeScript                                                           | Apache-2.0                                                       |
| Lucide icons                                                         | ISC                                                              |
| react-markdown, remark-gfm, rehype-highlight/highlight.js            | MIT / BSD-3-Clause as declared by each package                   |
| noVNC                                                                | MPL-2.0, with separately licensed bundled components             |
| keyring                                                              | MIT OR Apache-2.0                                                |
| Tokio, tokio-tungstenite, futures-util, serde, serde_json, url, dirs | Permissive MIT/Apache/BSD combinations as declared by each crate |
| Playwright, ESLint, Vitest, Prettier                                 | Permissive Apache/MIT licenses as declared                       |

The lockfiles identify actual resolved versions. noVNC is **not** relicensed under MIT. Bridge uses its unmodified client; preserve its notices and provide exact corresponding source access with distributions. `THIRD_PARTY_NOTICES.md` records source and license locations. License obligations for Tauri's system webviews and all bundled transitive Rust/JS components still need a complete artifact-level audit before public releases or stores. This is an initial dependency review, not a claim that installers have passed distribution review.

The development-only minimatch override selects a patched version for the globparts amplification advisory. Validate lint/tests after dependency updates; do not suppress production audit findings. Run `npm audit`, and review `Cargo.lock` and a Rust advisory scanner before releases.
