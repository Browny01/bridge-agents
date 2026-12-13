---
description: Skills teach an agent a procedure. Tools are what it can call.
---

# Skills and tools

## Skills

Bridge Native skills use the common `SKILL.md` format: front matter plus instructions, with optional `scripts/`, `references/` and `templates/` folders. They live in `~/.bridge-native/memory/skills/`, so every change has history.

* The prompt never lists all skills. Before each model call the runtime suggests up to two skills that match the message by name, description and tags. A skill must share the message's topic, like memory recall. `skills.search` finds the rest.
* The agent reads one with `skills.read(name)`, which returns its instructions, folder and files, and runs its scripts from that folder.
* Skills that include a `skill.js` (the learner's) run in one step with `skills.run(name, args)`.
* Skills for another operating system, and skills you turn off in **Settings → Skills & tools**, are never suggested.

List installed skills with `bridge skills list`.

### Skills the learner proposes

When the nightly learner sees a step succeed in at least `min_repeats` conversations, it can write a skill for it (`SKILL.md`, `skill.js` and `test.json`). Before it is proposed, the script runs once with the inputs of its last use, allowed only to read and fetch. Proposed skills stay **switched off** until you approve them. **Approve** turns one on. **Dismiss** removes it and never proposes the same step again. **Test again** reruns the test.

## Tools

On Hermes, **Settings → Skills & tools** also lists Hermes toolsets. You can switch skills and toolsets on or off and save the enabled set.

On Bridge Native, tools come from the host functions agents can call (files, shell, web, memory, browser, desktop, sub-agents), from skills, and from [MCP servers](mcp-servers.md). Each call is checked by the [permission gate](permissions.md).

{% hint style="info" %}
Management screens such as Skills & tools are available for Hermes and Bridge Native connections. Other platforms show a "Connect an agent" notice there.
{% endhint %}
