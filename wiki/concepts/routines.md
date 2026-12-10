---
description: Work that runs on a schedule, on a change, or from a webhook.
---

# Routines

The simplest way to set up a routine is to ask your agent: "every weekday at 8am, summarise my inbox". You can also create one in **Settings → Routines & tasks**, or write `~/.bridge-native/memory/routines/<id>.toml`. Each routine has three parts. On Hermes, the same screen creates, edits, pauses, resumes, triggers, cancels and deletes Hermes' scheduled jobs and shows their history.

## When

Plain English or cron, in your time zone (`timezone` in `runtime.toml`, else the computer's). Local times hold across daylight-saving changes.

```text
every 30 minutes               every day at 9am and 5pm       every mon, wed and fri at 6pm
every 15 minutes from 9am to 5pm on weekdays                  every month on the 1st at 9am
tomorrow at 3pm                in 2 hours                     30 7 * * *
```

`bridge routines when "every weekday at 9am"` reads a schedule back with its next three times.

## Only when (optional)

These checks run on the schedule without the model, so an idle routine spends nothing.

| Watch | Fires when |
| --- | --- |
| `url` | the page's text changes. The agent gets the added and removed lines. A page on this computer or network needs a `fetch` rule. |
| `file` | a file, or anything in a folder, changes |
| `check = "…"` | a JavaScript check returns something. The agent gets what it returned. |
| `webhook = true` | something POSTs to `http://127.0.0.1:9150/hooks/<id>?key=…` |

## Do

| What you give | What happens |
| --- | --- |
| `prompt` | The agent does it in a fresh turn that sees only this run, with full tools, skills and MCP. A reply of "Nothing to report" is quiet. |
| `script` | Code runs with no model calls. Non-empty output is the result and empty output is quiet. `llm(prompt)` makes one model call when the script needs a judgement. |
| both | The script runs first. If it fails, the agent takes over with the error. |

## Results and approvals

* Each routine has one conversation in Bridge ("⏰ Name"). Every run that produces something appears there, and you can reply to follow up. Run history, with tokens and cost, is under **Settings → Routines & tasks**.
* After a successful agent run, **Use the steps from the last successful run** turns what the agent did into the routine's script. Later runs replay it without the model, and the agent takes over only if the steps fail.
* If a run needs your approval, the card waits in the routine's conversation and expires per `policy.toml` (30 minutes by default). The run then stops safely.
* A script you wrote can be marked `trusted = true` so its shell commands run outside the OS sandbox, for example for `sudo` or `docker`. Agents cannot set this and cannot change a trusted script.
* Runs missed while the computer was off are made up if they were due within the last 12 hours.
