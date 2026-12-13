---
description: How to take back file changes an agent made.
---

# Undo

**Unreleased on `master` (next release v0.3.1).** In v0.3.0, Undo restores a workspace checkpoint. On `master`, **Undo file changes** restores only the files recorded for that step. Undoing one parallel sub-agent’s edits leaves its sibling’s changes to other files intact.

Bridge Native records the before and after versions for checkpointed `fs.write` and `fs.edit` steps in a shadow Git repository under `~/.bridge-native/snapshots/`. Your own Git history is untouched.

Undo checks every recorded path before restoring any file. If a file has changed since the step, Undo reports a conflict and leaves all files alone. Otherwise it restores previous versions and removes files created by the step.

Shell commands, Python and browser downloads can change untracked paths, so those steps report why Undo is unavailable. Older checkpoints without file versions cannot be restored by the new runtime.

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
