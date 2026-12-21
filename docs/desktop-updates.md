# Desktop updates

**Install an updater-enabled release manually once.** Releases through v0.4.0 have no feed or updater key. They cannot discover the first signed update. On macOS, copy Bridge to Applications and launch it there. On Linux, make the x86_64 AppImage executable and keep it in a writable directory. DEB and RPM installations use their package installer.

Bridge checks quietly after startup and every six hours. In **Settings → About Bridge**, choose **Check for updates**, then **Install update and restart**. Bridge rechecks the selected version and verifies the signed package before replacing the app. If the release changed, check again to review the new version.

## GitHub Releases

The **Desktop release** workflow (`release-unsigned.yml`) builds both macOS architectures and Linux x86_64 with Bridge Native bundled. Updater signing is independent of Apple Developer ID and notarization. The Mac builds are ad-hoc signed and may require first-launch approval in Privacy & Security.

Generate a Tauri key pair once with `npm run tauri -- signer generate --write-keys /safe/place/bridge.key`. Keep the private key outside the repository, back it up securely and reuse it for all releases. In GitHub Actions settings, configure the following.

| Kind     | Name                                 | Value                                                        |
| -------- | ------------------------------------ | ------------------------------------------------------------ |
| Secret   | `TAURI_SIGNING_PRIVATE_KEY`          | Entire private key file                                      |
| Variable | `BRIDGE_UPDATER_PUBKEY`              | Entire matching `bridge.key.pub` file                        |
| Secret   | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Required only for a password-protected key                   |
| Variable | `BRIDGE_UPDATE_URL`                  | Optional HTTPS static feed override ending in `/latest.json` |

Leave the URL unset for [the GitHub feed](https://github.com/itsbrownyy/bridge-agents/releases/latest/download/latest.json). No additional host or token is needed. A `vX.Y.Z` tag push or dispatch for an existing tag with **publish** selected creates the latest release. A dispatch without **publish** stages artifacts only. Pull requests always build unsigned. If either required setting is missing, the workflow logs a notice and builds installers without updates. **An unsigned latest release interrupts the GitHub feed for existing users.**

The signed workflow output includes `desktop-update-feed`. Its `latest.json` embeds the Tauri signatures and points directly to flat assets under `releases/download/vX.Y.Z/`. Each Mac architecture has its own `.app.tar.gz`. Linux uses the versioned installer AppImage. The release also includes detached `.sig` files. See the [release checklist](release-checklist.md) for verification.

## Custom hosting and local builds

With a custom URL, upload the staged `releases/<version>/<target>/` tree to the static host first, then replace `latest.json` beside `releases/`. Avoid long caching of the manifest. GitHub Actions artifacts expire and require authentication. The workflow does not upload to a custom host.

The separate **Signed desktop update packages** workflow (`desktop-v*` or manual version) also builds Windows MSI and stages artifacts only. It bundles Bridge Native on macOS and Linux. For the default feed its assets must be on the matching **vX.Y.Z** release. Use a separate custom feed for an independent channel.

For a local Linux build, use the same version and feed for both commands. Keep signing keys outside the served directory. Supply the password in the build environment if required.

```sh
export CARGO_BUILD_JOBS=2
export BRIDGE_RELEASE_VERSION=1.2.3
export BRIDGE_UPDATE_URL=https://updates.example.com/latest.json
export BRIDGE_UPDATER_PUBKEY="$(cat /safe/place/bridge.key.pub)"
node scripts/releases/native.mjs sidecar x86_64-unknown-linux-gnu
node scripts/releases/desktop.mjs config apps/bridge/src-tauri/update.release.json
TAURI_SIGNING_PRIVATE_KEY=/safe/place/bridge.key npm run tauri -- build \
  --config src-tauri/sidecar.json --config src-tauri/update.release.json \
  --target x86_64-unknown-linux-gnu --bundles appimage
node scripts/releases/desktop.mjs manifest artifacts/desktop-feed \
  linux-x86_64=apps/bridge/src-tauri/target/x86_64-unknown-linux-gnu/release/bundle
```

## Optional hybrid signatures

Set variable `BRIDGE_PQ_UPDATE_PUBKEY` and secret `BRIDGE_PQ_SIGNING_KEY` together to add Ed25519 + ML-DSA-65 verification. Builds embedding this key require the second signature for all future updates. See [Post-quantum cryptography](security/post-quantum.md).
