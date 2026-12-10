---
description: How AGENTS.md, CLAUDE.md and .cursorrules reach a Bridge Native agent, and why you must approve them first.
---

# Project instructions: AGENTS.md and CLAUDE.md

The first of `AGENTS.md`, `CLAUDE.md` or `.cursorrules` at the **root of the agent's workspace** gives the agent instructions for that project, **once you approve that exact version**.

## Trust flow

* The first turn that finds a new or changed version shows an approval card with the text (**Always** or **Deny**). Until you approve it, the file is not used.
* A changed file asks again. A denied version is not asked about again.
* Routines, sub-agents and A2A conversations never ask. They use a version you already approved.

From a terminal:

```sh
bridge project status [--agent ID]
bridge project trust  [--agent ID]
bridge project deny   [--agent ID]
bridge project forget [--agent ID]
```

## Rules

* Discovery starts at the workspace root. A file lower in the tree is not read.
* Symlinks must stay inside the workspace.
* Protected paths, files over 256 KB and hardlinked files on Unix are ignored.
* The approval preview and the agent see the first 6,000 characters.
* The instructions go in their own block after Bridge Native's rules, so the cached prefix and the approval and budget rules stay intact.

## Change the file names

`[context] project_files` in `runtime.toml` changes the names. An empty list turns the feature off:

```toml
[context]
project_files = ["AGENTS.md", "CLAUDE.md", ".cursorrules"]
```

{% hint style="info" %}
This approval step exists because a project file can contain instructions from someone else (for example a repository you just cloned). Bridge Native never uses it until you have seen it.
{% endhint %}
