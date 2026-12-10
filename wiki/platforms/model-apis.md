---
description: Use Grok and Muse Spark models through their APIs with your own key.
---

# Grok and Muse Spark model APIs

These two presets give you the **models**. They do not reach your always-on Grok Bot or your Muse agent. For those, use [Agent Link](agent-link.md).

Both are OpenAI-compatible, so they are presets on Bridge's OpenAI-compatible provider. Keys go through `agent_fetch` into the system keychain. Usage is billed to your own account with each provider.

| Preset | Base URL | Key | Example model |
| --- | --- | --- | --- |
| Grok (xAI API) | `https://api.x.ai/v1` | `XAI_API_KEY`, entered in Bridge | `grok-4.7` |
| Muse Spark (Meta Model API) | `https://api.meta.ai/v1` | `MODEL_API_KEY` as a Bearer key | `muse-spark-1.3` |

## Set up

{% tabs %}
{% tab title="Grok (xAI API)" %}
1. Create an API key in the xAI console. Calls are billed to your xAI account.
2. In **Settings → Connections → Add an agent platform**, choose **Grok (xAI API)** and enter the key.
3. Each model the API lists (for example `grok-4.7`) appears as an agent.
{% endtab %}

{% tab title="Muse Spark (Meta Model API)" %}
1. Create a Model API key at [dev.meta.ai](https://dev.meta.ai). Calls are billed to your Meta developer account.
2. In **Settings → Connections → Add an agent platform**, choose **Muse Spark (Meta Model API)** and enter the key.
3. Each model the API lists (for example `muse-spark-1.3`) appears as an agent.
{% endtab %}
{% endtabs %}

{% hint style="warning" %}
Both presets are covered by tests that use the documented response format. Neither has been run live, because they need a paid key.
{% endhint %}
