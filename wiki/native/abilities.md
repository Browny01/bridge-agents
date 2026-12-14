---
description: The managed browser, the agent desktop, attachments, generative UI and sub-agents in Bridge Native.
---

# Browser, desktop and other abilities

Everything here goes through the [permission gate](../concepts/permissions.md).

## Browser

Each agent has its own Chromium profile in `~/.bridge-native/browser/<agent>/`, driven over the DevTools protocol with no Node or Playwright in between.

* Sign-ins persist across restarts. Agents never share logins, and cells cannot read the profile.
* The browser starts on first use, closes after 15 idle minutes (`[browser] idle_minutes`) and exits with the runtime.
* Any Chromium-based browser works: Chromium, Chrome, Brave or Edge. Set `[browser] path` if it is not found automatically.
* The model sees a compact snapshot of the page, and after an action only what changed.
* **Sign-in takeover:** `browser.handoff(reason)` opens the agent's browser as a window on your computer and shows a "Your turn" card in Bridge. Once you are done the agent continues headless with the same session.
* Pages load only over http and https. Services on your computer or network need your approval once per site per conversation, unless a rule allows them. State-changing requests (POST, PUT, DELETE) that an agent action starts are paused and decided by the same policy and approvals as `web.request`.
* `bridge browser status` shows the browser and profiles. `bridge browser forget AGENT` signs an agent out everywhere.

## Desktop

For apps with no API, command line or website, each agent gets its own screen.

<Tabs items={["Linux", "macOS"]}>

<Tab value="Linux">

A private virtual desktop: TigerVNC's `Xvnc`, its own D-Bus session with the accessibility bus, and a window manager if one is installed. It does not touch your screen or mouse. Apps the agent opens run with their own home folder (`~/.bridge-native/desktop/<agent>/home`), so settings and sign-ins persist and stay separate from yours. It starts on first use and stops after 60 idle minutes (`[desktop] idle_minutes`), never while you are watching or have control.

On Debian or Ubuntu:

```sh
sudo apt-get install tigervnc-standalone-server at-spi2-core dbus tesseract-ocr openbox
```

`bridge desktop status` lists what is missing.

</Tab>

<Tab value="macOS">

The agent uses your main display, with screenshots and Quartz mouse and keyboard events. Allow Bridge Native in **System Settings → Privacy & Security → Screen Recording** and **Accessibility**. Every conversation asks once before it uses your screen, and the agent stops when you move the mouse.

</Tab>

</Tabs>

Windows are read through accessibility (AT-SPI on Linux). Apps without an accessibility tree are read with OCR (needs `tesseract`).

## Attachments

Attach images and files (up to 25 MB each) to a message in Bridge. The model sees attached images directly, as a copy at most 1,568 px on the long side. PDFs are read as text (needs `pdftotext` from poppler). An agent can send a file back to you, and Bridge shows images inline and other files with a download button.

## Generative UI

An agent can show components under its reply: `metric`, `table`, `chart` (`line`, `area`, `bar`, `scatter`, `pie`), `form`, `diagram` (Mermaid) and `text` (Markdown), laid out with `row`, `column`, `grid` and `tabs`. Table and chart data stays out of the model's context. A 10,000-row chart costs about 60 tokens. Form answers reach the agent as a message with the values as JSON.

## Sub-agents

* `agent.spawn(task)` starts a sub-agent that sees only its task. `agent.all([...])` runs up to eight in parallel. `agent.race([...])` returns the first good answer.
* Sub-agents share what is left of the turn's budget and can start sub-agents only one level further.
* Approval cards from sub-agents appear in the conversation that started them, marked "(sub-task)".
* `agent.ask(name, task)` reaches another Bridge Native agent, an agent on another platform connected in Bridge (while Bridge is open), or a remote A2A agent from `[[peers]]`.
