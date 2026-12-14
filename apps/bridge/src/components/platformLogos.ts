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
}

const mark = (file: string, mode: LogoMark['mode'] = 'mono', color?: string): LogoMark => ({
  file,
  mode,
  ...(color ? { color } : {}),
});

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
  'openai-dots': [mark('openai.svg')],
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
 * Platforms with no official mark Bridge can use; they keep a neutral icon.
 * - openai-compatible: a category of servers (vLLM, LiteLLM, OpenRouter…), not one product.
 *   The OpenAI logo would suggest the connection goes to OpenAI.
 */
export const fallbackPlatforms = ['openai-compatible'] as const;

export const logoUrl = (file: string) => `/platforms/${file}`;
