---
description: Connect your first agent and send a message.
---

# First run

When Bridge starts with no agents connected, it shows **Connect your first agent**. You can also open **Settings → Connections** at any time (`Ctrl/Cmd ,`).

![Settings, Connections page](../images/settings-connections-light.png)

Pick whichever of these matches what you already run.

<Tabs items={["Hermes Agent", "Bridge Native", "Something else"]}>

<Tab value="Hermes Agent">

Start Hermes through its normal documented gateway workflow first. Then choose **Local Hermes → Connect** under **This computer**. Bridge attaches to the running default-home POSIX gateway over Hermes' same-user control socket with a one-use ticket. It never reads your provider API keys.

For a remote or Windows-hosted Hermes, choose **Add an agent platform → Hermes Agent → Connect**, enter the gateway's HTTPS origin and its session token, and optionally remember it in the system credential store. A loopback SSH tunnel may use HTTP.

</Tab>

<Tab value="Bridge Native">

Choose **Connect** next to **Bridge Native**, shown as **Included with Bridge**, under **This computer**. Bridge reuses a runtime that is already running or starts the bundled one, and reads the local token for you. Add a model provider key before your first request. See [Install and run Bridge Native](../native/install-and-run.md). (v0.3.0 and earlier needed you to install the runtime yourself.)

</Tab>

<Tab value="Something else">

Choose a platform under **Add an agent platform**. Select **Connect** for setup steps. Entries marked **Coming soon** are unavailable. See [Platforms overview](../platforms/overview.md).

</Tab>

</Tabs>

## Send your first message

1. Pick the agent in the left sidebar. OpenAI-compatible connections show up to 200 models as agents.
2. Type in the message box at the bottom. `Enter` sends, `Shift Enter` adds a new line.
3. Watch tool activity in the conversation. If the agent needs permission, an approval card appears in the conversation. See [Permissions and approvals](../concepts/permissions.md).

Useful shortcuts: `Ctrl/Cmd K` searches conversations and actions, `Ctrl/Cmd N` starts a new chat, `Ctrl/Cmd B` toggles the sidebar and `Ctrl/Cmd ,` opens Settings.

## If something does not connect

See [Troubleshooting](../help/troubleshooting.md).
