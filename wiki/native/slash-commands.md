---
description: The slash commands Bridge Native understands, and how /compact works.
---

# Slash commands and /compact

Bridge Native reads a small set of commands from the start of a message. Bridge's slash menu lists the commands that the connected runtime reports.

| Command | What it does |
| --- | --- |
| `/compact [what to keep]` | Leaves out every earlier turn now, with a summary, and tells you what it saved. |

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

{% hint style="info" %}
Plan mode and search across past conversations are on the [roadmap](https://github.com/Browny01/bridge-agents/blob/master/ROADMAP.md) and are not covered here.
{% endhint %}
