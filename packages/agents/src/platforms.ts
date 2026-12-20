import type { ConnectionConfig, ProviderKind } from '@bridge/core';

/**
 * Agent platforms Bridge can connect to. `status` is deliberately honest:
 * - `native`: purpose-built adapter, used daily.
 * - `compatible`: speaks an open protocol Bridge implements; follows that protocol's documented contract.
 * - `planned`: researched, needs a host capability Bridge does not have yet (see docs/platforms.md).
 */
export interface Platform {
  id: string;
  name: string;
  provider?: ProviderKind;
  status: 'native' | 'compatible' | 'planned';
  tagline: string;
  /** Prefilled address. */
  url?: string;
  /** Secret needed to connect. */
  auth?: 'required' | 'optional' | 'none';
  authLabel?: string;
  setup?: string[];
  docs?: string;
  /** Why it is not connectable yet. */
  blocker?: string;
  /** What has not been verified yet, shown with the setup steps. */
  note?: string;
  /** Needs the desktop app (for example, it launches a local process). */
  desktopOnly?: string;
  /**
   * Agent Link platforms: what to do inside the platform itself once Bridge has an address and a
   * token for it. `{endpoint}` stands for the public address ending in /mcp.
   */
  connector?: LinkConnector;
}
export interface LinkConnector {
  /** Why a public address is needed, in plain words. */
  why: string;
  /** Numbered steps on the platform's own side. */
  steps: string[];
  /** Messages to send the agent, with `{endpoint}` filled in. Each is shown with a copy button. */
  messages?: { label: string; text: string }[];
  /** Whether the platform asks for the token as a request header. */
  header?: boolean;
}

/** `{endpoint}` filled into connector text. */
export function fillEndpoint(text: string, endpoint: string) {
  return text.replaceAll('{endpoint}', endpoint);
}

export const platforms: Platform[] = [
  {
    id: 'bridge-native',
    name: 'Bridge Native',
    provider: 'native',
    status: 'native',
    tagline: 'Bridge’s own open-source runtime: local-first, low-token agents on your computer.',
    url: 'http://127.0.0.1:9150',
    auth: 'required',
    authLabel: 'Pairing token',
    setup: [
      'On the other device, start Bridge Native (bridge serve) so it can host your agents.',
      'Run bridge token there and paste the token here.',
      'For another computer, put it behind HTTPS (for example Tailscale Serve) and use that address.',
    ],
  },
  {
    id: 'hermes',
    name: 'Hermes Agent',
    provider: 'hermes',
    status: 'compatible',
    tagline: 'Nous Research’s personal agent: memory, skills, routines, computer use.',
    auth: 'required',
    authLabel: 'Gateway session token',
    setup: ['Run Hermes with its gateway enabled.', 'Paste the gateway address and session token.'],
  },
  {
    id: 'openclaw',
    name: 'OpenClaw',
    provider: 'openai',
    status: 'compatible',
    tagline: 'Self-hosted agent gateway with channels, tools, and sub-agents.',
    url: 'http://127.0.0.1:18789',
    auth: 'required',
    authLabel: 'Gateway token or password',
    setup: [
      'In your OpenClaw config set gateway.http.endpoints.chatCompletions.enabled to true.',
      'Use the shared secret from gateway.auth (token or password) as the key.',
      'Each OpenClaw agent appears as its own agent in Bridge.',
    ],
    docs: 'https://docs.openclaw.ai/gateway/openai-http-api',
  },
  {
    id: 'ollama',
    name: 'Ollama',
    provider: 'openai',
    status: 'compatible',
    tagline: 'Run open models locally and chat with each as an agent.',
    url: 'http://127.0.0.1:11434',
    auth: 'none',
    setup: ['Start Ollama (ollama serve).', 'Every pulled model appears as an agent.'],
    docs: 'https://docs.ollama.com/api/openai-compatibility',
  },
  {
    id: 'lmstudio',
    name: 'LM Studio',
    provider: 'openai',
    status: 'compatible',
    tagline: 'Local models served from LM Studio’s developer server.',
    url: 'http://127.0.0.1:1234',
    auth: 'none',
    setup: ['In LM Studio open the Developer tab and start the server.'],
  },
  {
    id: 'openai-compatible',
    name: 'OpenAI-compatible API',
    provider: 'openai',
    status: 'compatible',
    tagline: 'vLLM, LiteLLM, Open WebUI, OpenRouter, Together, Groq and more.',
    auth: 'optional',
    authLabel: 'API key',
    setup: [
      'Enter the server origin, and a path such as /v1 if it is mounted below the root.',
      'Each model the server lists appears as an agent.',
    ],
  },
  {
    id: 'a2a',
    name: 'A2A agent',
    provider: 'a2a',
    status: 'compatible',
    tagline:
      'Any agent that speaks the Agent2Agent protocol: LangGraph, CrewAI, Google ADK, Semantic Kernel, Strands, and others.',
    auth: 'optional',
    authLabel: 'Bearer token',
    setup: [
      'Enter the agent’s base address. Bridge reads /.well-known/agent-card.json.',
      'Bridge supports the JSON-RPC and HTTP+JSON bindings, streaming included.',
    ],
    docs: 'https://a2a-protocol.org/latest/specification/',
  },
  {
    id: 'muse-code',
    name: 'Muse Code',
    provider: 'acp',
    status: 'compatible',
    tagline: 'Meta’s terminal coding agent, launched by Bridge over the Agent Client Protocol.',
    auth: 'none',
    setup: [
      'Install Muse Code and run muse login once in a terminal. Bridge stores no Muse key.',
      'Choose the project folder Muse Code may work in.',
      'Bridge starts muse acp itself (no shell, fixed arguments) and stops it when you disconnect or quit.',
    ],
    docs: 'https://meta-models.github.io/muse-code-sdk/next/guides/editors-acp/',
    desktopOnly:
      'Muse Code runs as a local process, which only the desktop app can start. The web and mobile apps cannot launch programs.',
  },
  {
    id: 'xai',
    name: 'Grok (xAI API)',
    provider: 'openai',
    status: 'compatible',
    tagline:
      'The Grok model through the xAI API with your API key. This is the model, not the Grok Bot app.',
    url: 'https://api.x.ai/v1',
    auth: 'required',
    authLabel: 'xAI API key (XAI_API_KEY)',
    setup: [
      'Create an API key in the xAI console. Calls are billed to your xAI account.',
      'Each model the API lists (for example grok-4.7) appears as an agent.',
      'To talk to your always-on Grok Bot instead, use Grok Bot via Agent Link.',
    ],
    docs: 'https://docs.grok.com/developers/tools/remote-mcp',
  },
  {
    id: 'meta-model-api',
    name: 'Muse Spark (Meta Model API)',
    provider: 'openai',
    status: 'compatible',
    tagline:
      'Muse Spark and Wonder models through the Meta Model API with your key. This is the model, not the Muse app.',
    url: 'https://api.meta.ai/v1',
    auth: 'required',
    authLabel: 'Meta Model API key (MODEL_API_KEY)',
    setup: [
      'Create a Model API key at dev.meta.ai. Calls are billed to your Meta developer account.',
      'Each model the API lists (for example muse-spark-1.3) appears as an agent.',
      'To talk to your Muse personal agent instead, use Muse via Agent Link.',
    ],
    docs: 'https://dev.meta.ai/docs/quickstart',
  },
  {
    id: 'grok-bot',
    name: 'Grok Bot',
    provider: 'link',
    status: 'compatible',
    tagline:
      'Your always-on Grok Bot checks in to Bridge through Agent Link, a custom MCP connector. Replies arrive when it checks in.',
    url: 'http://127.0.0.1:9150',
    auth: 'required',
    authLabel: 'Bridge Native pairing token',
    setup: [
      'Agent Link is switched on from the Bridge desktop app on the computer that runs Bridge Native (Connections → Grok Bot).',
      'Then enter that Bridge Native’s address and pairing token here to chat with Grok Bot.',
    ],
    connector: {
      why: 'Grok Bot runs in the cloud, so it cannot reach this computer directly. It needs a public HTTPS address that forwards to Agent Link here.',
      steps: [
        'In Grok Bot open Connect apps and choose Add custom connector.',
        'Paste the server address below as the server URL.',
        'Add the header Authorization with the value Bearer followed by your link token (the header below has it filled in).',
        'Ask Grok Bot to start checking in, using the message below.',
      ],
      header: true,
      messages: [
        {
          label: 'Message for Grok Bot',
          text: 'Use the Bridge connector: call bridge_inbox regularly for messages from me, and answer each one with bridge_reply.',
        },
      ],
    },
    docs: 'https://docs.grok.com/grok-bot/mcp',
    note: 'Via Agent Link; not yet verified against a live Grok Bot. Grok Bot cannot be messaged directly: there is no public API for it.',
  },
  {
    id: 'openai-dots',
    name: 'OpenAI Dots',
    provider: 'link',
    status: 'compatible',
    tagline:
      'A ChatGPT Dot checks in to Bridge through Agent Link, using a ChatGPT custom MCP connector.',
    url: 'http://127.0.0.1:9150',
    auth: 'required',
    authLabel: 'Bridge Native pairing token',
    setup: [
      'Agent Link is switched on from the Bridge desktop app on the computer that runs Bridge Native (Connections → OpenAI Dots).',
      'Then enter that Bridge Native’s address and pairing token here to chat with your Dot.',
    ],
    connector: {
      why: 'ChatGPT runs in the cloud, so it cannot reach this computer directly. It needs a public HTTPS address that forwards to Agent Link here.',
      steps: [
        'In ChatGPT open Settings → Apps & Connectors and add a custom connector.',
        'Paste the server address below as the server URL.',
        'If ChatGPT offers a Bearer token or API key option, paste your link token there.',
        'Ask your Dot to start checking in, using the message below.',
      ],
      messages: [
        {
          label: 'Message for your Dot',
          text: 'Use the Bridge connector: call bridge_inbox regularly for messages from me, and answer each one with bridge_reply.',
        },
      ],
    },
    docs: 'https://help.openai.com/en/articles/20001529',
    note: 'Unverified: it is not confirmed that Dots can use a custom MCP connector you add, or that ChatGPT accepts a static Bearer token (Agent Link has no OAuth). Dots have no public API.',
  },
  {
    id: 'muse-app',
    name: 'Muse (Meta AI app)',
    provider: 'link',
    status: 'compatible',
    tagline:
      'Meta’s Muse personal agent checks in to Bridge through Agent Link, a remote MCP integration Muse builds for you.',
    url: 'http://127.0.0.1:9150',
    auth: 'required',
    authLabel: 'Bridge Native pairing token',
    setup: [
      'Agent Link is switched on from the Bridge desktop app on the computer that runs Bridge Native (Connections → Muse).',
      'Then enter that Bridge Native’s address and pairing token here to chat with Muse.',
    ],
    connector: {
      why: 'Muse runs in a cloud VM, so it cannot reach this computer directly. It needs a public HTTPS address that forwards to Agent Link here.',
      steps: [
        'Send Muse the first message below. It builds a custom MCP integration for the address and saves it as a skill.',
        'When Muse asks for a credential, paste your link token into Muse’s secure credential prompt as a Bearer token. Do not put it in the chat.',
        'Send Muse the second message so it checks in regularly.',
      ],
      messages: [
        {
          label: 'First message for Muse',
          text: 'Build a custom MCP integration for {endpoint} (Streamable HTTP) and save it as a skill. It needs a Bearer token, which I will enter in your secure credential prompt.',
        },
        {
          label: 'Second message for Muse',
          text: 'Use the Bridge integration: call bridge_inbox regularly for messages from me, and answer each one with bridge_reply.',
        },
      ],
    },
    docs: 'https://parallel.ai/articles/meta-muse-custom-integrations',
    note: 'Via Agent Link; not yet verified against a live Muse agent. Muse has no public API.',
  },
  {
    id: 'opencode',
    name: 'OpenCode',
    status: 'planned',
    tagline: 'Terminal coding agent with an HTTP server and event stream.',
    blocker: 'Its server API is still marked experimental; adapter waits for a stable contract.',
  },
  {
    id: 'letta',
    name: 'Letta',
    status: 'planned',
    tagline: 'Stateful agents with persistent memory over a REST API.',
    blocker: 'Streaming message contract needs live verification against a Letta server.',
  },
  {
    id: 'acp',
    name: 'Claude Code, Codex, Gemini CLI, goose via ACP',
    status: 'planned',
    tagline: 'Coding agents that speak the Agent Client Protocol over stdio.',
    blocker:
      'Bridge’s desktop app can now launch allowlisted ACP agents (Muse Code first). Each other agent is added to the allowlist only after it is tested.',
  },
];
export const connectable = platforms.filter((p) => p.provider);
export function platformFor(config: Pick<ConnectionConfig, 'provider' | 'platform'>) {
  return (
    platforms.find((p) => p.id === config.platform) ??
    platforms.find((p) => p.provider === config.provider && p.status !== 'planned')
  );
}
/** Split a pasted URL into the origin Bridge stores and a path prefix. */
export function splitAddress(raw: string): { url: string; path: string } {
  const url = new URL(raw.trim());
  const path = url.pathname.replace(/\/+$/, '');
  return { url: url.origin, path };
}
