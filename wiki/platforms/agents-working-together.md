---
description: How connected agents ask each other for help.
---

# Agents working together

Bridge lets any connected agents help each other from an ordinary conversation. It only uses each platform's normal messaging, so no platform needs to know about Bridge. There is no separate team or setup screen.

## How it works

* **Briefing.** On the first message of a conversation Bridge prepends a short hidden note (`<bridge-peers>`) that lists the other connected agents and how to ask one. Bridge strips the note when it shows the transcript.
* **Asking.** To get help or split a job, an agent puts one or more `bridge-ask` JSON requests in its reply. Bridge runs them in parallel (up to three per reply), each in a fresh private conversation with the target agent. Then it sends all the answers back to the asking agent as one follow-up message (`<bridge-peer-reply>`). The chat shows each answer as a collapsible card.
* **Limits.** Asked agents cannot ask onward. At most four ask-and-answer rounds happen per message you send. An unknown agent name returns the roster so the agent can retry.

## Control

**Settings → Appearance → Chat → Agents asking each other:**

| Option | Behaviour |
| --- | --- |
| Automatic (default) | Agents ask without prompting you. |
| Ask me first | An Allow or Decline card appears in the chat. |
| Off | Nothing is added to your messages. |

Group chats remain the place for several agents talking in one room.

## Good to know

* Nothing is stored beyond the conversation itself. On Hermes the asked agent's private conversation appears in its history. On OpenAI-compatible and A2A connections it is removed from the device store afterwards.
* Agents can only be coordinated while Bridge is open. There is no server-side hub yet.
* Bridge Native agents can also use `agent.ask(name, task)` and sub-agents. See [Bridge Native runtime](../concepts/bridge-native-runtime.md) for the overview and the [permission gate](../concepts/permissions.md) for the `agent` effect.
