---
description: Build or install the Bridge Native runtime, start it, and connect Bridge to it.
---

# Install and run Bridge Native

Bridge Native is a separate program (`bridge`) from the desktop app. The desktop app connects to it over WebSocket on `127.0.0.1:9150`.

{% hint style="info" %}
The runtime binary was not part of the v0.2.0 desktop downloads. Check the assets on the [releases page](https://github.com/Browny01/bridge-agents/releases) for the version you are using. If a release does not include Bridge Native archives, build it from source as shown below.
{% endhint %}

## Option 1: build from source

You need a recent stable Rust toolchain.

```sh
git clone https://github.com/Browny01/bridge-agents.git
cd bridge-agents/native
cargo build --release
./target/release/bridge version
```

## Option 2: the Bridge Native binaries workflow

The repository's `native-release.yml` workflow builds `bridge-native-X.Y.Z-<target>.tar.gz` archives for Linux x86\_64 and arm64 and macOS Apple Silicon and Intel, with `.sha256` files and a `SHA256SUMS` file. To install one:

```sh
sha256sum --check SHA256SUMS
tar xzf bridge-native-*.tar.gz
install -m 755 bridge-native-*/bridge ~/.local/bin/bridge
bridge --version
```

* Linux binaries are built on Ubuntu 24.04 and need glibc 2.39 or newer.
* macOS binaries are not code-signed. A downloaded one needs `xattr -d com.apple.quarantine bridge`.
* The runtime has no self-updater. To update, replace the binary and restart the service.

## Start it

```sh
bridge service install       # run in the background at login (systemd or launchd)
bridge chat "what is in my workspace?"
bridge token                 # the pairing token for Bridge
```

Or run it in the foreground with `bridge serve`. On first start, `~/.bridge-native/runtime.toml` is created from a commented template. Use `--home DIR` or the `BRIDGE_NATIVE_HOME` environment variable to keep state somewhere else.

## Add a model

Providers live in `runtime.toml`. API keys go in `~/.bridge-native/env` as `KEY=value` lines, and each provider names its key variable with `api_key_env`. Keys never go in `runtime.toml`.

```toml
[[providers]]
id = "openrouter"
kind = "openai"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

[[agents]]
id = "default"
name = "Assistant"
model = "openrouter/openrouter/auto"
```

For a ChatGPT subscription, run `bridge login chatgpt` and use a `responses` provider with `auth = "chatgpt"`. More provider examples are in [Configuration](configuration.md).

## Connect Bridge to it

1. Open Bridge → **Settings → Connections → This computer**, and choose **Connect** next to **Bridge Native**. The connection uses `http://127.0.0.1:9150`.
2. Paste the pairing token from `bridge token` if Bridge asks for one.
3. For another computer, put the service behind HTTPS (for example Tailscale Serve) and use that address.

Make, edit and delete agents in Bridge (right panel → **Agent**), or list them under `[[agents]]` in `runtime.toml`. Agents from `runtime.toml` are re-created at start, so delete those in the file. Deleting an agent removes its conversations and routines. Its workspace folder stays on disk.

## Optional system packages

Desktop use on Linux needs `Xvnc`. `dbus-daemon`, `at-spi2-core` and `tesseract` are recommended. `bridge desktop status` lists what is missing and the install command. See [Browser, desktop and other abilities](abilities.md).
