---
description: Every section of Bridge's Settings, in the order they appear.
---

# Settings reference

Open Settings with `Ctrl/Cmd ,`, or from the sidebar. Settings is one rounded panel with a sidebar of sections and a search box at the top. Search matches section names and related words (for example "dark" finds Appearance). On a phone-sized window a section opens as its own page, with **All settings** to go back. `Esc` closes Settings.

<figure><img src="../.gitbook/assets/settings-connections-light.png" alt="Settings: Connections page in light mode"><figcaption><p>Settings, Connections. The sidebar groups sections under Personal, Agents and Workspace.</p></figcaption></figure>

Preferences such as Appearance are stored **per device**.

## Personal

### Bridge Account

An optional account that syncs appearance and chat preferences between your devices.

* Available in the desktop app. In the browser preview the page just says "Open the native Bridge app to use an account."
* **Appearance sync** shows the account server it is enabled on. **Pair another device** creates a single-use QR code and pairing code.
* **Account security** lets you verify your account email. You can also reset a password.
* **Signed-in devices** lists devices and lets you revoke access for ones you no longer use.
* **Shared gateways** shares a gateway address with your other devices. You enter its session token separately on each device.
* **Sign out on this device** ends the session.

### Appearance

| Group | Settings |
| --- | --- |
| Theme | Dark, Light or System (follows your operating system live). **Accent color:** Graphite, Blue, Violet, Green, Amber or Rose. |
| Display | Interface size, Chat text size, Chat width (Narrow, Normal, Wide), Message spacing (Comfortable, Compact), Chat font (Sans, Serif, Mono), Message bubbles, Show agent previews in the sidebar. |
| Chat | **Agents asking each other** (Automatic, Ask me first, Off), Stream response text, Show tool activity in chats, Compact tool activity, Enter sends messages, Follow new messages, Wrap long code lines, Suggest starter prompts. |
| Motion & alerts | Reduce animation, Show in-app activity alerts, **System notifications**. |

**System notifications** are off by default. Turning them on asks your operating system for permission. When Bridge is in the background they show finished replies, approvals and errors, and **never show reply text**.

**Reset display & chat preferences** at the bottom restores the defaults.

### Shortcuts

| Action | Keys |
| --- | --- |
| Search conversations and actions | `Ctrl/Cmd K` |
| New conversation | `Ctrl/Cmd N` |
| Open settings | `Ctrl/Cmd ,` |
| Toggle sidebar | `Ctrl/Cmd B` |
| Send message | `Enter` |
| New line | `Shift Enter` |

## Agents

### Connections

* **Saved connections:** your connections. Edit, connect, disconnect or delete them. Disconnect stops automatic restoration until you connect again.
* **Agent Link:** shown when a Grok Bot, OpenAI Dots or Muse connection is active. Creates and replaces the link token and shows check-in status. See [Agent Link](../platforms/agent-link.md).
* **This computer:** **Local Hermes** and (in the desktop app) **Bridge Native**.
* **Add an agent platform:** the full list from [Platforms overview](../platforms/overview.md). Planned platforms show **Coming soon**. Muse Code shows **Desktop app only** outside the desktop app.

### Skills & tools

Switch skills and toolsets on or off and save the enabled set. See [Skills and tools](../concepts/skills-and-tools.md).

### MCP servers

Add, test, enable, disable and remove MCP servers, with a searchable plugin directory. See [MCP servers](../concepts/mcp-servers.md).

### Memory

Edit the agent's memory. On Bridge Native you can also see history and undo changes. See [Memory](../concepts/memory.md).

### Routines & tasks

Create, edit, pause, resume, run, cancel and delete routines, and see run history. See [Routines](../concepts/routines.md).

{% hint style="info" %}
Skills & tools, MCP servers, Memory, Routines & tasks, Usage and Diagnostics are management screens. They work for Hermes and Bridge Native connections and show "Connect an agent" for other platforms.
{% endhint %}

## Workspace

### Usage

Shows available account usage reported by the provider, as progress bars of remaining plan or top-up credit. If the provider does not report usage, Bridge says so. For Bridge Native, `bridge usage` shows total tokens and cost in a terminal.

### Activity

Recent events from this connection. Approval requests remain in their conversations.

### Diagnostics

A **Host log** of recent diagnostics, with credentials redacted before display, and the current connection state. Host logs can include prompts and file paths, so review them before sharing.

### About Bridge

Shows an update panel (see [Quickstart](../getting-started/quickstart.md#updating) for unsigned builds), what is supported, and a privacy note: Bridge has **no telemetry**, conversations stay on your gateway, and an optional Bridge Account can sync your appearance preferences.

## On a phone

<figure><img src="../.gitbook/assets/settings-mobile-list-light.png" alt="Settings on a phone: a list of sections" width="320"><figcaption></figcaption></figure>

Mobile builds are a development port and are not part of the releases. The phone layout shown here is also used by narrow desktop windows.
