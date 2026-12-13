---
description: Compact a conversation, plan a task, approve it and find earlier messages.
---

# Slash commands and /compact

Bridge Native reads a small set of commands from the start of a message. Bridge's slash menu lists the commands that the connected runtime reports.

| Command | What it does |
| --- | --- |
| `/compact [what to keep]` | Leaves out every earlier turn now, with a summary, and tells you what it saved. |
| `/plan <task>` | Ask the agent to inspect the task and save a checklist (unreleased). |
| `/approve [notes]` | Approve the saved checklist and let the agent proceed with optional instructions (unreleased). |

Any other message that starts with `/` (for example `/etc/hosts is …`) is an ordinary message.

## /compact

`/compact` replies with what it saved, for example "Compacted 14 earlier turns: ~31.0k → ~600 tokens." No model turn runs for the reply itself.

* It works from Bridge's message box and from `bridge chat`.
* Add text after it to say what the summary should keep, for example `/compact keep the database schema decisions`.
* It never overlaps a reply. While a reply is running it is refused, and a message you send while it runs is answered when it ends.
* A message with attachments is treated as an ordinary message, not a command.

## Automatic summaries of long conversations

The prompt stays under `working_set_tokens` (48,000 by default, in `[limits]`). Past that, the oldest turns are left out of what the agent sees. One extra model call summarises them (goals, decisions, files and handles, open threads, your preferences), and the summary leads the next prompt together with a list of what you asked then. Bridge still shows the whole conversation.

* The summary goes to the cheapest of the agent's models by configured price, at low effort, and counts in usage and budgets.
* It runs only if the turn's dollar and token budgets, and the daily cap, still have room for it and for the step after it. Otherwise, or if the call fails, the previous summary and the list of requests are kept and the reply goes ahead.
* Less than about 2,000 tokens left out gets no summary.
* The summary is shown to the agent as notes about the past, not instructions.
* `summarise_omitted = false` in `[limits]` turns it off.

## Steering a running reply

You can send a message while Bridge Native is replying to steer the turn, and cancel a reply that is running.

## Plan mode and history search

{% hint style="info" %}
These features are on `master` and unreleased. The next release is v0.3.1. A runtime built from v0.3.0 treats `/plan` and `/approve` as ordinary messages.
{% endhint %}

### Plan and approve a task

1. Wait for the current reply to finish or stop it. In Bridge, send `/plan Add tests for the CSV importer`. In the terminal, use `bridge chat --plan "Add tests for the CSV importer"`.
2. Review the checklist. The agent can inspect files, fetch and search the web, read memory, skills and history, and update its checklist. It cannot edit workspace files, run shell or Python commands, send external requests that change data or delegate work. Follow-ups, **Stop** and restarting the runtime leave plan mode active.
3. When the agent is idle, send `/approve` in the same conversation, optionally with notes such as `/approve Start with empty files`. In the terminal, use `bridge chat "/approve"`. This approves the current saved version and ends plan mode. If the agent only described a plan in prose, ask it to save at least one step with `plan.set` first.

Only messages you send through Bridge or `bridge chat` can start or approve a plan. The agent can keep a task list in any mode with `plan.set`, `plan.add`, `plan.done` and `plan.get`. The agent calls these tools in code cells. `bridge chat` prints checklist updates.

### Find an earlier conversation

Ask the agent to find a previous discussion. It can use `history.search(query)` to find matching messages in its own earlier conversations with you and `history.read(session, {seq, around})` to read nearby messages. Peer conversations, delegated tasks and routine runs are excluded. For a terminal search across agents, use [`bridge history`](cli.md).
