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
      'Run bridge-native serve on the computer that should host your agents.',
      'Run bridge-native token there and paste the token here.',
      'For another computer, put it behind HTTPS (for example Tailscale Serve) and use that address.',
    ],
  },
  {
    id: 'hermes',
    name: 'Hermes Agent',
    provider: 'hermes',
    status: 'native',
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
      'ACP is a stdio protocol: Bridge would have to launch local processes, which its sandboxed host intentionally cannot do yet.',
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
