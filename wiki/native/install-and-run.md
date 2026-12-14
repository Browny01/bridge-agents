---
description: Build the Bridge Native runtime, start it, and connect Bridge to it.
---

# Install and run Bridge Native

Bridge Native is the runtime that Bridge's agents run on. Since v0.3.1 the macOS and Linux desktop apps bundle it, so you normally do not need to install anything. This page is for running the standalone `bridge` program yourself, for example on a server or for the command line. The desktop app connects to a runtime over WebSocket, on `127.0.0.1:9150` by default.

<Callout type="info">

[v0.3.1](https://github.com/Browny01/bridge-agents/releases) bundles the runtime inside the desktop app as the `bridge-runtime` sidecar. Bridge reuses a healthy runtime already listening on `127.0.0.1:9150`, or starts the bundled one on a random localhost port if that address is taken. The bundled runtime stops when you quit Bridge. [v0.3.0 and v0.2.0](https://github.com/Browny01/bridge-agents/releases) do not include it. There is no separate runtime download: to run the standalone `bridge` program, build it from source. If you already have a running service, skip to [Connect Bridge to it](#connect-bridge-to-it).

</Callout>

## Build from source

You need a recent stable Rust toolchain and Cargo’s bin directory (usually `~/.cargo/bin`) on your PATH.

```sh
git clone https://github.com/Browny01/bridge-agents.git
cd bridge-agents/native
cargo install --path . --locked
bridge version
```

## Workflow artifacts

The repository's `native-release.yml` workflow builds `bridge-native-X.Y.Z-<target>.tar.gz` archives for Linux x86\_64 and arm64 and macOS Apple Silicon and Intel, with `.sha256` files and a `SHA256SUMS` file. It uploads GitHub Actions artifacts only. Publishing a release requires a separate manual step. If you have the combined artifact, extract it and choose the archive for your target. For example, on Linux x86\_64:

```sh
sha256sum --check SHA256SUMS
tar xzf bridge-native-*-x86_64-unknown-linux-gnu.tar.gz
mkdir -p ~/.local/bin
install -m 755 bridge-native-*-x86_64-unknown-linux-gnu/bridge ~/.local/bin/bridge
~/.local/bin/bridge --version
```

* Linux binaries are built on Ubuntu 24.04 and need glibc 2.39 or newer.
* macOS binaries are not code-signed. A downloaded one needs `xattr -d com.apple.quarantine bridge`.
* The runtime has no self-updater. To update, replace the binary and restart the service.

## Start it

```sh
bridge service install       # run in the background at login (systemd or launchd)
bridge token                 # the pairing token for Bridge
```

Or run it in the foreground with `bridge serve`. On first start, `~/.bridge-native/runtime.toml` is created from a commented template. Use `--home DIR` or the `BRIDGE_NATIVE_HOME` environment variable to keep state somewhere else.

## Add a model

The easiest way: connect Bridge to Native (below), open **Settings → Providers**, paste an OpenRouter, OpenAI, Anthropic or xAI key, then **Test** and **Save**, and choose the default model. Saved keys apply immediately, no restart needed. They are stored in owner-only files under `~/.bridge-native/secrets/providers/`.

Experimental CLI providers (Codex, Claude Code and OpenCode v2) use a CLI you have signed in to. They are off until you click **Enable** on their row in **Settings → Providers**, and they act only as the model: Native's tools, approvals, checkpoints and Undo still apply, and the CLI's own tools never run. Claude Code shows a warning first: Anthropic's terms don't allow using a Claude Pro or Max subscription login in third-party apps, and doing so could get your account limited. An Anthropic API key is the safe option. Grok Build is listed but disabled. See [Experimental CLI setup](https://github.com/Browny01/bridge-agents/blob/master/native/README.md#experimental-cli-setup).

Fallback: put keys in the service environment or in `~/.bridge-native/env` as `KEY=value` lines. Each provider names its key variable with `api_key_env`. A key saved in Settings wins over both. Keys never go in `runtime.toml`. The generated `runtime.toml` already contains the OpenRouter example below. Edit those entries in place for custom endpoints.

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

Restart the service after changing `runtime.toml` or the `env` file, then test it with `bridge chat "what is in my workspace?"`.

## Connect Bridge to it

1. Open Bridge → **Settings → Connections → This computer**, and choose **Connect** next to **Bridge Native**. Bridge reads the local token and listen address (default `127.0.0.1:9150`) automatically.
2. For a manual connection, choose **Add an agent platform → Bridge Native → Connect** and enter the address and pairing token from `bridge token`. For another computer, put the service behind HTTPS (for example Tailscale Serve).

Make, edit and delete agents in Bridge (right panel → **Agent**), or list them under `[[agents]]` in `runtime.toml`. Agents from `runtime.toml` are re-created at start, so delete those in the file. Deleting an agent removes its conversations and routines. Its workspace folder stays on disk.

## Optional system packages

Desktop use on Linux needs `Xvnc`. `dbus-daemon`, `at-spi2-core` and `tesseract` are recommended. `bridge desktop status` lists what is missing and the install command. See [Browser, desktop and other abilities](abilities.md).
