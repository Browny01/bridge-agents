---
description: How Bridge Native remembers things between conversations.
---

# Memory

Bridge Native's memory is a git repository at `~/.bridge-native/memory/`. Every change has history and can be undone. You can edit it in Bridge (**Settings → Memory**) or by hand.

| Path | What it holds |
| --- | --- |
| `user.md` | Lasting preferences about you, shared by all agents (at most 600 tokens) |
| `agents/<id>/persona.md` | Who each agent is |
| `shared/<subject>.md` | Facts every agent can recall |
| `agents/<id>/memory/<subject>.md` | Facts only that agent recalls |

## How recall works

* `user.md` and the persona are part of the cached prompt prefix.
* Before each model call the runtime searches saved facts (SQLite FTS5) for the newest message and attaches up to three as notes. Recall costs no model call, and a fact is not repeated within one conversation.
* A note is recalled only when it plainly shares the message's topic. Everyday words such as "open", "run" and "check" do not count. The `memory.search` function still finds anything that matches.
* Each saved fact records where it came from: you, the agent, or the agent with your approval.
* Saving a subject again replaces it, and the old text stays in git history.
* Once a conversation has read web content, saving to memory needs your approval.

Agents use `memory.profile()`, `memory.save(subject, text, {shared})`, `memory.search(query)`, `memory.read(subject)` and `memory.forget(subject)`.

## Nightly learner

An optional nightly learner can consolidate memory (dropping exact repeats and merging notes that say the same thing) and propose skills from repeated steps. Memory consolidation is written as one commit per scope with an **Undo** button. See [Skills and tools](skills-and-tools.md) and [Configuration](../native/configuration.md#learner).

## On other platforms

Hermes owns its own memory. In **Settings → Memory**, Bridge edits Hermes' built-in memory and lets you pick a memory provider. Provider-specific external memory setup is done in Hermes.

{% hint style="info" %}
Imported memory from Hermes or OpenClaw lands in one commit, so you can undo an import from **Settings → Memory → History**. See [Importing from Hermes and OpenClaw](../native/importing.md).
{% endhint %}
