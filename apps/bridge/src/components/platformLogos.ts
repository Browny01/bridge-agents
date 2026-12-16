import type { ConnectionConfig, ProviderKind } from '@bridge/core';
import { platforms } from '@bridge/agents';

/**
 * Official marks for the agent platforms on the Connections page. The files live in
 * public/platforms; public/platforms/ATTRIBUTION.md records where each one came from.
 *
 * - `mono`: a one-colour mark, painted as a mask so it takes the text colour (or `color`,
 *   the brand's official colour) and reads in both themes.
 * - `color`: a full-colour mark shown as-is on the neutral tile.
 * - `tile`: an app icon with its own background, shown edge to edge like Bridge Native's.
 */
export interface LogoMark {
  file: string;
  mode: 'mono' | 'color' | 'tile';
  /** Fixed fill for a `mono` mark; omit to follow the text colour. */
  color?: string;
  /** Display scale for a file with wide built-in padding, so the mark matches the others. */
  scale?: number;
}

const mark = (
  file: string,
  mode: LogoMark['mode'] = 'mono',
  color?: string,
  scale?: number,
): LogoMark => ({ file, mode, ...(color ? { color } : {}), ...(scale ? { scale } : {}) });

const grok = mark('grok.svg');

/** Platform id → its mark(s). The combined ACP row shows one mark per agent. */
export const platformLogos: Record<string, LogoMark[]> = {
  hermes: [mark('hermes-agent.svg')],
  openclaw: [mark('openclaw.svg', 'color')],
  ollama: [mark('ollama.svg')],
  lmstudio: [mark('lmstudio.svg')],
  a2a: [mark('a2a.svg')],
  'muse-code': [mark('muse-code.svg', 'tile')],
  xai: [grok],
  'meta-model-api': [mark('meta.svg', 'mono', '#0467DF')],
  'grok-bot': [grok],
  // The official blossom fills only about half of its 716-unit canvas.
  'openai-dots': [mark('openai.svg', 'mono', undefined, 1.8)],
  'muse-app': [mark('muse.svg', 'color')],
  opencode: [mark('opencode.svg')],
  letta: [mark('letta.svg')],
  acp: [
    mark('claude-code.svg', 'mono', '#D97757'),
    mark('codex.svg', 'color'),
    mark('gemini-cli.svg', 'color'),
    mark('goose.svg'),
  ],
};

/**
 * Model providers (Settings → Providers and Usage, and every model picker), by the provider id
 * Bridge Native and Hermes use. Files and sources are in public/platforms/ATTRIBUTION.md.
 */
const openai = mark('openai.svg', 'mono', undefined, 1.8);
const providerMarks: Record<string, LogoMark> = {
  openrouter: mark('openrouter.svg'),
  openai,
  anthropic: mark('anthropic.svg'),
  xai: mark('xai.svg'),
  codex: mark('codex.svg', 'color'),
  'openai-codex': mark('codex.svg', 'color'),
  'claude-code': mark('claude-code.svg', 'mono', '#D97757'),
  'grok-build': grok,
  opencode: mark('opencode.svg'),
  ollama: mark('ollama.svg'),
  lmstudio: mark('lmstudio.svg'),
};

/**
 * The mark for a model provider id, or undefined for a neutral icon. Exact ids first, then the
 * vendor a runtime.toml or Hermes id names (`openai-api`, `anthropic-main`).
 */
export function providerMark(id: string): LogoMark | undefined {
  if (providerMarks[id]) return providerMarks[id];
  const vendor = /^(openrouter|anthropic|xai|ollama|lmstudio|opencode)\b/.exec(id)?.[1];
  if (vendor) return providerMarks[vendor];
  if (/^(openai|chatgpt)\b/.test(id)) return openai;
  return undefined;
}

/**
 * Platforms with no official mark Bridge can use; they keep a neutral icon.
 * - openai-compatible: a category of servers (vLLM, LiteLLM, OpenRouter…), not one product.
 *   The OpenAI logo would suggest the connection goes to OpenAI.
 */
export const fallbackPlatforms = ['openai-compatible'] as const;

export const logoUrl = (file: string) => `/platforms/${file}`;

/**
 * Providers whose saved connections may carry no platform id, and the only platform each can be.
 * Other providers (openai, link, acp) serve several platforms, so guessing from the provider
 * would brand an unknown connection as the first match, for example OpenClaw for any
 * OpenAI-compatible server.
 */
const onlyPlatform: Partial<Record<ProviderKind, string>> = {
  native: 'bridge-native',
  hermes: 'hermes',
  a2a: 'a2a',
};

/** The platform whose logo a saved connection shows, or undefined for the neutral icon. */
export function logoPlatform(config: Pick<ConnectionConfig, 'provider' | 'platform'>) {
  if (config.platform)
    return platforms.find((p) => p.id === config.platform && p.provider === config.provider)?.id;
  return onlyPlatform[config.provider];
}

/** What a saved connection is called when its platform is not certain. */
const providerLabels: Record<ProviderKind, string> = {
  native: 'Bridge Native',
  hermes: 'Hermes Agent',
  openai: 'OpenAI-compatible API',
  a2a: 'A2A agent',
  acp: 'ACP agent',
  link: 'Agent Link',
};

/** The platform name in a saved connection's subtitle, resolved as strictly as its logo. */
export function savedConnectionLabel(config: Pick<ConnectionConfig, 'provider' | 'platform'>) {
  const id = logoPlatform(config);
  return platforms.find((p) => p.id === id)?.name ?? providerLabels[config.provider] ?? 'Agent';
}
