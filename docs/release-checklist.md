# Release checklist

The **Desktop release** workflow publishes installers and, when configured, signed updates. The separate signed packaging and Bridge Native workflows only stage artifacts.

## 0. Before any release

1. Merge to `master` and wait for CI to pass on that commit (frontend, desktop app on Linux, Windows and macOS, runtime on Linux and macOS, release tooling, Rust audit). A cancelled macOS job with no steps means no runner was free; rerun it.
2. Run the Arena live (see [benchmarks.md](native/benchmarks.md#running-the-arena)) and fix any P0 failures it shows. This is the day-13 "done when".
3. Read [SECURITY.md](../SECURITY.md) release gates and decide whether each open one blocks this release.
4. Decide the version numbers: the desktop app (tag `vX.Y.Z`, greater than the last published one) and Bridge Native (`version` in `native/Cargo.toml`, tag `native-vX.Y.Z`).

## 1. One-time setup (repository settings)

| Name                                 | Kind     | Needed for                     | How to make it                                                                                                                                  |
| ------------------------------------ | -------- | ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | secret   | desktop updates                | `npm run tauri -- signer generate --write-keys /safe/place/bridge.key`, then the file's contents. Back it up: every release needs the same key. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | secret   | desktop updates                | Only for an encrypted private key.                                                                                                              |
| `BRIDGE_UPDATER_PUBKEY`              | variable | desktop updates                | Contents of `bridge.key.pub`. It is built into the app.                                                                                         |
| `BRIDGE_UPDATE_URL`                  | variable | desktop updates                | Optional. Leave unset for GitHub Releases. Set an HTTPS URL ending in /latest.json for a custom host.                                           |
| `BRIDGE_PQ_UPDATE_PUBKEY`            | variable | optional post-quantum updates  | `bridge-pqsig keygen`; see [post-quantum.md](security/post-quantum.md). Once set, apps refuse updates without the second signature.             |
| `BRIDGE_PQ_SIGNING_KEY`              | secret   | optional post-quantum updates  | The secret half from `bridge-pqsig keygen`. Required whenever the variable above is set.                                                        |
| Apple Developer ID and notarization  | paid     | optional: no Gatekeeper prompt | Not configured. Builds are ad-hoc signed; users approve them once in Privacy & Security.                                                        |
| Windows Authenticode certificate     | paid     | optional: no SmartScreen       | Not configured. Users see a SmartScreen warning on first run.                                                                                   |

## 2. Desktop release

1. Match `X.Y.Z` in both package manifests, Tauri config, desktop Cargo manifest and lockfiles. Write `docs/releases/vX.Y.Z.md`. Mention ad-hoc macOS signing, lack of notarization, Linux AppImage versus DEB updates and the one-time manual install for users of releases through v0.4.0. Windows is outside this workflow.
2. Confirm the signing key and matching public key are configured. Missing either produces an unsigned release without a feed, breaking the latest feed URL until the next signed release. See [desktop updates](desktop-updates.md) for key setup and custom hosting.
3. After CI passes, a `vX.Y.Z` tag push runs **Desktop release** (`release-unsigned.yml`) and publishes immediately. Manual dispatch builds an existing tag and publishes only with **publish** checked. Pull requests touching the workflow or desktop script run unsigned dry builds.
4. Verify stable and versioned DMGs for arm64 and x86_64, Linux amd64 DEB and AppImage, and `SHA256SUMS.txt`. Check that Bridge Native starts on each platform.
5. For signed builds, verify [latest.json](https://github.com/itsbrownyy/bridge-agents/releases/latest/download/latest.json) lists `darwin-aarch64`, `darwin-x86_64` and `linux-x86_64`. Download each versioned URL and compare its detached `.sig` with the manifest. Check for `pqSignature` when enabled. With a custom host, upload the `desktop-update-feed` artifact's versioned tree first and manifest last, then check that URL instead.
6. From a previous updater-enabled build on each platform, check **Settings → About Bridge → Install update and restart** and verify the new version and bundled runtime after restart.

For separate packaging including Windows, **Signed desktop update packages** (`desktop-release.yml`) requires signing settings and only stages artifacts. Its `desktop-v*` tags do not publish the default feed.

## 3. Bridge Native binaries

1. Set `version` in `native/Cargo.toml`, run `cargo check --manifest-path native/Cargo.toml` so `Cargo.lock` picks it up, and merge.
2. Run **Bridge Native binaries** (`native-release.yml`) from the Actions tab, or push the tag `native-vX.Y.Z` (the job fails if the tag and `Cargo.toml` disagree).
3. Download `bridge-native-release`: one `bridge-native-X.Y.Z-<target>.tar.gz` per target (Linux x86_64 and arm64, macOS Apple Silicon and Intel), `.sha256` files, `SHA256SUMS` and `BUILDINFO-*.txt`. Run `sha256sum --check SHA256SUMS`.
4. Optional reproducibility check: on Linux with the toolchain in `BUILDINFO`, check out the same commit and run `SOURCE_DATE_EPOCH=$(git log -1 --format=%ct) node scripts/releases/native.mjs build x86_64-unknown-linux-gnu`, then compare `sha256sum native/target/x86_64-unknown-linux-gnu/release/bridge` with the binary in the archive.
5. Install and smoke-test on each OS: `tar xzf …`, `install -m 755 bridge-native-*/bridge ~/.local/bin/bridge`, `bridge --version`, `bridge service install`, then **Connect local Bridge Native** in Bridge and send a message.
6. Attach the archives and `SHA256SUMS` to the GitHub release by hand.

Notes: Linux binaries are built on Ubuntu 24.04 and need glibc 2.39 or newer. macOS binaries are not codesigned, so a downloaded one needs `xattr -d com.apple.quarantine bridge` or a Developer ID signature. The runtime has no self-updater; users replace the binary and run `systemctl --user restart bridge-native` (Linux) or run `bridge service install` again (macOS, which reloads the launchd agent).

## 4. After the release

1. Make Bridge Native your default runtime and watch a day of real use (the day-14 "done when").
2. Update [ROADMAP.md](../ROADMAP.md) and [plan.md](native/plan.md).
3. Fix the public pages (they live in a separate repository): the download links should point at the release's installers, and nothing should promise features that are not shipped.
