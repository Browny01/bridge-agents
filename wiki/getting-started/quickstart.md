---
description: Install the Bridge desktop app on macOS or Linux.
---

# Quickstart: install Bridge

Download the latest release from the [GitHub releases page](https://github.com/Browny01/bridge-agents/releases/latest). Each release lists its files and a `SHA256SUMS.txt` with checksums.

| Platform | File |
| --- | --- |
| macOS, Apple Silicon | `Bridge-macOS-arm64.dmg` |
| macOS, Intel | `Bridge-macOS-x86_64.dmg` |
| Linux x86\_64, Debian or Ubuntu | `Bridge-linux-amd64.deb` |
| Linux x86\_64, other distributions | `Bridge-linux-amd64.AppImage` |

The v0.3.0 downloads exclude Windows, mobile and the [Bridge Native runtime](../native/install-and-run.md). You only need the runtime for Bridge Native agents and Agent Link.

{% hint style="warning" %}
The desktop builds are **unsigned**. The macOS build has an ad-hoc signature only and is not notarized, and the Linux packages are not signed. Check the file against `SHA256SUMS.txt` if you want to be sure it is the file the release published.
{% endhint %}

{% tabs %}
{% tab title="macOS" %}
1. Open the `.dmg` and drag **Bridge** into **Applications**.
2. In Applications, **right-click Bridge and choose Open**, then confirm. Do not double-click it the first time, because macOS will refuse an unnotarized app.
3. If macOS still refuses, open **System Settings → Privacy & Security** and allow Bridge there.

You only need to do this once.
{% endtab %}

{% tab title="Linux (.deb)" %}
On Debian or Ubuntu, install the package and start Bridge from your application menu:

```sh
sudo apt install ./Bridge-linux-amd64.deb
```
{% endtab %}

{% tab title="Linux (AppImage)" %}
Make the file executable and run it:

```sh
chmod +x Bridge-linux-amd64.AppImage
./Bridge-linux-amd64.AppImage
```
{% endtab %}
{% endtabs %}

Bridge needs GTK 3, WebKitGTK 4.1 and a working Secret Service (for example GNOME Keyring or KeePassXC) on Linux if you want it to remember remote credentials.

## Updating

The auto-updater is off in unsigned builds. To update, download a newer release and install it over the old one.

## Building from source instead

See [Contributing and development setup](../contributing/dev-setup.md).

## Next step

{% content-ref url="first-run.md" %}
[first-run.md](first-run.md)
{% endcontent-ref %}
