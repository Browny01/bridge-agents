import { describe, expect, it } from 'vitest';
import type { AgentProfile } from '@bridge/core';
import { LocalProvider, type TurnContext, type TurnResult } from './local';
import { mockHttp } from './testing';
import {
  askAgent,
  findAgent,
  parseAskRequests,
  peerBrief,
  peerReplyParts,
  peerReplyText,
  stripAskRequests,
  visiblePeerText,
  type HubAgent,
} from './hub';

/** A platform-agnostic stand-in: replies come from a script keyed by agent and prompt. */
class Scripted extends LocalProvider {
  prompts: string[] = [];
  active = 0;
  peak = 0;
  constructor(
    private readonly script: (prompt: string, turn: number) => string | Promise<string>,
    private readonly delay = 0,
  ) {
    super(mockHttp(() => ({})).http);
  }
  async connect() {}
  async profiles(): Promise<AgentProfile[]> {
    return [];
  }
  protected async runTurn(context: TurnContext): Promise<TurnResult> {
    this.prompts.push(context.text);
    this.active++;
    this.peak = Math.max(this.peak, this.active);
    try {
      if (this.delay) await new Promise((r) => setTimeout(r, this.delay));
      const turn = context.history.filter((m) => m.role === 'user').length;
      const text = await this.script(context.text, turn);
      if (text === '__fail__') return { error: 'platform exploded' };
      context.delta(text);
      return {};
    } finally {
      this.active--;
    }
  }
}
const agent = (label: string, provider: LocalProvider, platform = 'test'): HubAgent => ({
  key: `c:${label}`,
  label,
  platform,
  provider,
  profile: label,
});
describe('hub parsing', () => {
  it('extracts and strips ask requests', () => {
    const text =
      'Thinking.\n```bridge-ask\n{"to":"Writer","task":"draft it"}\n```\nAnd\n```bridge-ask\nnot json\n```';
    expect(parseAskRequests(text)).toEqual([{ to: 'Writer', task: 'draft it' }]);
    expect(stripAskRequests(text)).toBe('Thinking.\n\nAnd');
  });
  it('finds agents by exact label, key, or a unique prefix', () => {
    const p = new Scripted(() => '');
    const agents = [agent('Research', p), agent('Review', p)];
    expect(findAgent(agents, 'research')?.label).toBe('Research');
    expect(findAgent(agents, 'c:Review')?.label).toBe('Review');
    expect(findAgent(agents, 'Res')?.label).toBe('Research');
    expect(findAgent(agents, 'Re')).toBeUndefined();
  });
});

describe('askAgent', () => {
  it('returns the reply from any provider and forgets the temporary session', async () => {
    const p = new Scripted((prompt) => `echo:${prompt}`);
    const a = agent('Research', p);
    expect(await askAgent(a, 'hi')).toBe('echo:hi');
    expect(await p.sessions('Research')).toHaveLength(0);
  });
  it('rejects with the platform error', async () => {
    const p = new Scripted(() => '__fail__');
    await expect(askAgent(agent('X', p), 'hi')).rejects.toThrow('platform exploded');
  });
});

describe('peer messages', () => {
  it('briefs an agent about the others but not itself, and stays hidden in the transcript', () => {
    const p = new Scripted(() => '');
    const me = agent('Lead', p);
    const brief = peerBrief(me, [me, agent('Research', p, 'OpenClaw')]);
    expect(brief).toContain('Research (OpenClaw)');
    expect(brief).not.toContain('- Lead');
    expect(visiblePeerText(`${brief}hello`)).toBe('hello');
    expect(peerBrief(me, [me])).toBe('');
  });
  it('carries answers back and renders them as parts', () => {
    const text = peerReplyText([
      { agent: 'Research', task: 'find x', output: 'x is 4' },
      { agent: 'Writer', task: 'draft', output: '', error: 'offline' },
    ]);
    expect(visiblePeerText(text)).toBe('');
    expect(peerReplyParts(text)).toEqual([
      { agent: 'Research', text: 'x is 4' },
      { agent: 'Writer', text: '(could not answer: offline)' },
    ]);
  });
  it('hides an ask block that is still streaming', () => {
    expect(stripAskRequests('Checking.\n```bridge-ask\n{"to":"Wri')).toBe('Checking.');
  });
});
