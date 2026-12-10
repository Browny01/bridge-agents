---
description: How to take back file changes an agent made.
---

# Undo

Before a Bridge Native step changes anything, the runtime checkpoints the workspace in a **shadow git repository** under `~/.bridge-native/snapshots/`. Your own git history is not touched.

Bridge shows **Undo file changes** under any step that changed files. Choosing it restores the workspace to the checkpoint taken before that step.

## Other kinds of undo

| What | How to take it back |
| --- | --- |
| Outgoing requests (`send`) | The policy's undo window (60 seconds by default) lets you cancel before the request is sent. |
| Memory changes | Memory is a git repository, so every change has history. Use **Settings → Memory → History**. |
| Memory consolidation by the learner | Each consolidation has an **Undo** button. |
| Imports from Hermes or OpenClaw | One commit in the memory repository, so undo from **Settings → Memory → History**. |

{% hint style="warning" %}
Undo covers workspace files and memory. It cannot recall a request that has already been sent, or reverse changes made outside the workspace.
{% endhint %}
