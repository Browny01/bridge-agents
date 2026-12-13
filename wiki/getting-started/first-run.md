---
description: Connect your first agent and send a message.
---

# First run

When Bridge starts with no agents connected, it shows **Connect your first agent**. You can also open **Settings → Connections** at any time (`Ctrl/Cmd ,`).

<figure><img src="../.gitbook/assets/settings-connections-light.png" alt="Settings, Connections page"><figcaption></figcaption></figure>

Pick whichever of these matches what you already run.

{% tabs %}
{% tab title="Hermes Agent" %}
Start Hermes through its normal documented gateway workflow first. Then choose **Local Hermes → Connect** under **This computer**. Bridge attaches to the running default-home POSIX gateway over Hermes' same-user control socket with a one-use ticket. It never reads your provider API keys.

For a remote or Windows-hosted Hermes, choose **Add an agent platform → Hermes Agent → Connect**, enter the gateway's HTTPS origin and its session token, and optionally remember it in the system credential store. A loopback SSH tunnel may use HTTP.
{% endtab %}

{% tab title="Bridge Native" %}
Install and start the runtime first. See [Install and run Bridge Native](../native/install-and-run.md). Then choose **Connect** next to **Bridge Native** under **This computer**. Bridge reads the local token and listen address (default `127.0.0.1:9150`).
{% endtab %}

{% tab title="Something else" %}
Choose a platform under **Add an agent platform**. Select **Connect** for setup steps. Entries marked **Coming soon** are unavailable. See [Platforms overview](../platforms/overview.md).
{% endtab %}
{% endtabs %}

## Send your first message

1. Pick the agent in the left sidebar. OpenAI-compatible connections show up to 200 models as agents.
2. Type in the message box at the bottom. `Enter` sends, `Shift Enter` adds a new line.
3. Watch tool activity in the conversation. If the agent needs permission, an approval card appears in the conversation. See [Permissions and approvals](../concepts/permissions.md).

Useful shortcuts: `Ctrl/Cmd K` searches conversations and actions, `Ctrl/Cmd N` starts a new chat, `Ctrl/Cmd B` toggles the sidebar and `Ctrl/Cmd ,` opens Settings.

## If something does not connect

See [Troubleshooting](../help/troubleshooting.md).
