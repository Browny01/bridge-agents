# Release checklist

Everything a person has to do to ship a Bridge desktop release and Bridge Native binaries. The workflows build, sign and stage; they never publish a GitHub release, push a tag, or upload to an update host. Each step below says who or what does it.

## 0. Before any release

1. Merge to `master` and wait for CI to pass on that commit (frontend, desktop app on Linux, Windows and macOS, runtime on Linux and macOS, release tooling, Rust audit). A cancelled macOS job with no steps means no runner was free; rerun it.
2. Run the Arena live (see [benchmarks.md](native/benchmarks.md#running-the-arena)) and fix any P0 failures it shows. This is the day-13 "done when".
3. Read [SECURITY.md](../SECURITY.md) release gates and decide whether each open one blocks this release.
4. Decide the version numbers: the desktop app (tag `desktop-vX.Y.Z`, greater than the last published one) and Bridge Native (`version` in `native/Cargo.toml`, tag `native-vX.Y.Z`).

## 1. One-time setup (repository settings)

| Name                                 | Kind     | Needed for                     | How to make it                                                                                                                                  |
| ------------------------------------ | -------- | ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | secret   | desktop updates                | `npm run tauri -- signer generate --write-keys /safe/place/bridge.key`, then the file's contents. Back it up: every release needs the same key. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | secret   | desktop updates                | The password chosen above.                                                                                                                      |
| `BRIDGE_UPDATER_PUBKEY`              | variable | desktop updates                | Contents of `bridge.key.pub`. It is built into the app.                                                                                         |
| `BRIDGE_UPDATE_URL`                  | variable | desktop updates                | The stable HTTPS URL of `latest.json` on your update host. A secret of the same name also works.                                                |
| `BRIDGE_PQ_UPDATE_PUBKEY`            | variable | optional post-quantum updates  | `bridge-pqsig keygen`; see [post-quantum.md](security/post-quantum.md). Once set, apps refuse updates without the second signature.             |
| `BRIDGE_PQ_SIGNING_KEY`              | secret   | optional post-quantum updates  | The secret half from `bridge-pqsig keygen`. Required whenever the variable above is set.                                                        |
| Update host                          | service  | desktop updates                | Any HTTPS static host you control. GitHub Actions artifact links expire and need sign-in, so they can't serve the feed.                         |
| Apple Developer ID and notarization  | paid     | optional: no Gatekeeper prompt | Not configured. Builds are ad-hoc signed; users approve them once in Privacy & Security.                                                        |
| Windows Authenticode certificate     | paid     | optional: no SmartScreen       | Not configured. Users see a SmartScreen warning on first run.                                                                                   |

The desktop workflow's `preflight` job fails in about a minute, before any build, if a required secret or variable is missing.

## 2. Desktop release

1. Run **Signed desktop update packages** (`desktop-release.yml`) with the version, or push the tag `desktop-vX.Y.Z` yourself.
2. Download the artifacts: `desktop-<platform>` (installers for first installs) and `desktop-update-feed` (`latest.json` and `releases/`).
3. Check the feed: every platform is present, and with the post-quantum key configured every entry has `pqSignature`. Verify one by hand:
   `bridge-pqsig verify --version X.Y.Z --target linux-x86_64 --artifact <AppImage> --pubkey "$BRIDGE_PQ_UPDATE_PUBKEY" --signature "<pqSignature>"`.
4. Install the previous release on each platform, then upload `releases/` to the update host, then `latest.json` (in that order, with no long caching on `latest.json`). Check **Settings → About Bridge → Install update and restart** on each platform.
5. Create the GitHub release by hand with the installers and notes. Say plainly that macOS builds are not notarized and Windows builds are not Authenticode-signed, if that is still true.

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
