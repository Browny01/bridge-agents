# Desktop updates

Install a release built with the updater enabled once. Open **Settings → About Bridge** to check for a newer release, then select **Install update and restart**. Bridge checks at startup and every six hours. Updates are supported by the macOS app, Windows MSI and Linux AppImage. Install the macOS app into Applications and keep the AppImage at a writable path. Linux DEB and RPM packages use their package manager.

## Release procedure

1. Generate a Tauri updater key with `npm run tauri -- signer generate --write-keys /path/to/bridge.key`. Keep a protected backup. All releases on the same channel need the same key.
2. Configure repository variables `BRIDGE_UPDATER_PUBKEY` with the contents of the public key file and `BRIDGE_UPDATE_URL` with the stable HTTPS URL ending in `/latest.json`. Set GitHub Actions secrets `TAURI_SIGNING_PRIVATE_KEY` to the contents of the private key and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` to its password.
3. Run **Signed desktop update packages** with a version greater than the published version, or push a release tag such as `desktop-v0.1.2`. Download the platform installer artifacts for first-time installs and the `desktop-update-feed` artifact for updates. Beta macOS packages are ad-hoc signed and may require first-launch approval in Privacy & Security. Updater signatures are separate from Gatekeeper notarization and Windows Authenticode.
4. Publish the versioned `releases/` files from that artifact to an HTTPS static host first, then publish `latest.json` at the configured URL. Prevent long-lived caching of `latest.json`. A private beta can use Tailscale Serve. GitHub Actions artifact URLs are temporary and require GitHub authentication, so they are unsuitable for the update feed.

For a local release, use `scripts/releases/desktop.mjs config` to produce a Tauri config overlay and `scripts/releases/desktop.mjs manifest` to stage the signed bundles. The same `BRIDGE_UPDATE_URL` and release version must be used at both steps. For example:

```sh
export BRIDGE_RELEASE_VERSION=0.1.1
export BRIDGE_UPDATE_URL=https://updates.example.com/latest.json
export BRIDGE_UPDATER_PUBKEY="$(cat /path/to/bridge.key.pub)"
node scripts/releases/desktop.mjs config apps/bridge/src-tauri/update.release.json
TAURI_SIGNING_PRIVATE_KEY=/path/to/bridge.key npm run tauri -- build \
  --config src-tauri/update.release.json --bundles appimage
node scripts/releases/desktop.mjs manifest artifacts/desktop-feed \
  linux-x86_64=apps/bridge/src-tauri/target/release/bundle/appimage
```

Use the signing-key password in the build environment. Private keys belong outside the checkout and outside the directory served over HTTPS. A local manifest includes only the supplied targets. Use the full build matrix before publishing a shared release. iPhone and Android distribution are separate from desktop updates.

## Optional: hybrid post-quantum signatures

The Tauri updater signs updates with Ed25519 only. A second Ed25519 + ML-DSA-65 signature can be required in addition; see [Post-quantum cryptography](security/post-quantum.md) for the key ceremony and the repository secret and variable (`BRIDGE_PQ_SIGNING_KEY`, `BRIDGE_PQ_UPDATE_PUBKEY`). Without them the pipeline behaves as described above.
