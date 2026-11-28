import { describe, expect, it } from 'vitest';
import type { AgentProfile } from '@bridge/core';
import { LocalProvider, type TurnContext, type TurnResult } from './local';
import { mockHttp } from './testing';
import {
  askAgent,
  findAgent,
  parseAskRequests,
  parsePlan,
  runTeam,
  stripAskRequests,
  type HubAgent,
  type Team,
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
const team = (over: Partial<Team> = {}): Team => ({
  id: 't',
  name: 'T',
  lead: 'c:Lead',
  members: ['c:Lead', 'c:Research', 'c:Writer'],
  mode: 'plan',
  rounds: 2,
  peerAsk: 'off',
  ...over,
});
const plan = (steps: unknown[]) => '```json\n' + JSON.stringify({ steps }) + '\n```';

describe('hub parsing', () => {
  it('parses plans from fenced or bare JSON and rejects cycles', () => {
    const steps = [
      { id: 'a', agent: 'Research', task: 'find', dependsOn: [] },
      { id: 'b', agent: 'Writer', task: 'write', dependsOn: ['a', 'ghost'] },
    ];
    expect(parsePlan(plan(steps))!.map((s) => s.dependsOn)).toEqual([[], ['a']]);
    expect(parsePlan(`Sure! ${JSON.stringify({ steps })}`)).toHaveLength(2);
    expect(
      parsePlan(
        plan([
          { id: 'a', agent: 'x', task: 't', dependsOn: ['b'] },
          { id: 'b', agent: 'x', task: 't', dependsOn: ['a'] },
        ]),
      ),
    ).toBeUndefined();
    expect(parsePlan('no json here')).toBeUndefined();
    expect(parsePlan(plan([{ agent: 'x' }]))).toBeUndefined();
  });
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

describe('plan mode', () => {
  it('splits work across platforms, runs independent steps in parallel, and synthesizes', async () => {
    const lead = new Scripted((prompt) =>
      prompt.includes('Split the goal')
        ? plan([
            { id: 's1', agent: 'Research', task: 'collect facts', dependsOn: [] },
            { id: 's2', agent: 'Writer', task: 'collect style notes', dependsOn: [] },
            { id: 's3', agent: 'Writer', task: 'write the post', dependsOn: ['s1', 's2'] },
          ])
        : 'FINAL ANSWER',
    );
    const log: string[] = [];
    const slow = async (name: string, text: string) => {
      log.push(`${name}:start`);
      await new Promise((r) => setTimeout(r, 25));
      log.push(`${name}:end`);
      return text;
    };
    const research = new Scripted(() => slow('research', 'facts: A, B'));
    const writer = new Scripted((prompt) =>
      prompt.includes('write the post')
        ? slow('post', `post using ${prompt.includes('facts: A, B') ? 'facts' : 'nothing'}`)
        : slow('style', 'style: terse'),
    );
    const updates: string[] = [];
    const run = await runTeam({
      team: team(),
      goal: 'Write a post',
      agents: [
        agent('Lead', lead, 'hermes'),
        agent('Research', research, 'openclaw'),
        agent('Writer', writer, 'a2a'),
      ],
      onUpdate: (r) => updates.push(r.status),
    });
    expect(run.status).toBe('done');
    expect(run.final).toBe('FINAL ANSWER');
    expect(run.steps.map((s) => [s.id, s.status])).toEqual([
      ['s1', 'done'],
      ['s2', 'done'],
      ['s3', 'done'],
    ]);
    expect(run.steps[2]!.output).toBe('post using facts');
    expect(updates).toContain('planning');
    expect(updates).toContain('synthesizing');
    // s1 and s2 ran at the same time on different platforms; s3 waited for both.
    expect(log.slice(0, 2).sort()).toEqual(['research:start', 'style:start']);
    expect(log.indexOf('post:start')).toBeGreaterThan(log.indexOf('research:end'));
    expect(log.indexOf('post:start')).toBeGreaterThan(log.indexOf('style:end'));
    expect(lead.prompts.at(-1)).toContain('post using facts');
    expect(writer.prompts[0]).not.toContain('post using');
  });

  it('answers directly when the lead returns no usable plan', async () => {
    const lead = new Scripted(() => 'Just 4.');
    const run = await runTeam({ team: team(), goal: '2+2', agents: [agent('Lead', lead)] });
    expect(run.status).toBe('done');
    expect(run.final).toBe('Just 4.');
    expect(run.steps).toHaveLength(0);
    expect(run.note).toMatch(/directly/);
  });

  it('keeps going when a step fails and skips dependents', async () => {
    const lead = new Scripted((p) =>
      p.includes('Split the goal')
        ? plan([
            { id: 'a', agent: 'Research', task: 'bad', dependsOn: [] },
            { id: 'b', agent: 'Writer', task: 'needs a', dependsOn: ['a'] },
            { id: 'c', agent: 'Writer', task: 'independent', dependsOn: [] },
          ])
        : 'partial summary',
    );
    const run = await runTeam({
      team: team(),
      goal: 'g',
      agents: [
        agent('Lead', lead),
        agent('Research', new Scripted(() => '__fail__')),
        agent('Writer', new Scripted(() => 'ok')),
      ],
    });
    expect(run.steps.map((s) => s.status)).toEqual(['error', 'skipped', 'done']);
    expect(run.steps[0]!.error).toBe('platform exploded');
    expect(run.final).toBe('partial summary');
  });

  it('lets an agent ask a teammate directly, with consent', async () => {
    const lead = new Scripted((p) =>
      p.includes('Split the goal')
        ? plan([{ id: 'a', agent: 'Writer', task: 'write', dependsOn: [] }])
        : 'done',
    );
    const writer = new Scripted((p, turn) =>
      turn === 0
        ? '```bridge-ask\n{"to":"Research","task":"capital of France?"}\n```'
        : p.includes('Paris')
          ? 'Written: Paris'
          : 'no answer',
    );
    const research = new Scripted((p) => (p.includes('capital of France') ? 'Paris' : '?'));
    const asked: string[] = [];
    const agents = [agent('Lead', lead), agent('Research', research), agent('Writer', writer)];
    const run = await runTeam({
      team: team({ peerAsk: 'ask' }),
      goal: 'g',
      agents,
      confirmAsk: async (from, to, task) => {
        asked.push(`${from.label}->${to.label}:${task}`);
        return true;
      },
    });
    expect(asked).toEqual(['Writer->Research:capital of France?']);
    expect(run.steps[0]!.asks[0]).toMatchObject({
      to: 'Research',
      output: 'Paris',
      status: 'done',
    });
    expect(run.steps[0]!.output).toBe('Written: Paris');

    const refused = await runTeam({
      team: team({ peerAsk: 'ask' }),
      goal: 'g',
      agents,
      confirmAsk: async () => false,
    });
    expect(refused.steps[0]!.asks[0]).toMatchObject({
      status: 'error',
      output: 'The user declined this request.',
    });
  });

  it('lets agents ask teammates without prompting when set to auto', async () => {
    const lead = new Scripted((p) =>
      p.includes('Split the goal')
        ? plan([{ id: 'a', agent: 'Writer', task: 'write', dependsOn: [] }])
        : 'done',
    );
    const writer = new Scripted((_p, turn) =>
      turn === 0 ? '```bridge-ask\n{"to":"Research","task":"q"}\n```' : 'finished',
    );
    let prompted = false;
    const run = await runTeam({
      team: team({ peerAsk: 'auto' }),
      goal: 'g',
      agents: [
        agent('Lead', lead),
        agent('Research', new Scripted(() => 'A')),
        agent('Writer', writer),
      ],
      confirmAsk: async () => ((prompted = true), false),
    });
    expect(prompted).toBe(false);
    expect(run.steps[0]!.asks[0]!.output).toBe('A');
  });

  it('can be cancelled', async () => {
    const lead = new Scripted(() => '', 200);
    const controller = new AbortController();
    const promise = runTeam({
      team: team(),
      goal: 'g',
      agents: [agent('Lead', lead)],
      signal: controller.signal,
    });
    setTimeout(() => controller.abort(), 30);
    expect((await promise).status).toBe('cancelled');
  });
});

describe('roundtable mode', () => {
  it('lets agents answer each other, stops when everyone passes, and concludes', async () => {
    const seenByWriter: string[] = [];
    const lead = new Scripted((p) =>
      p.includes('write the conclusion')
        ? 'CONCLUSION'
        : p.includes('Round 1')
          ? 'lead idea'
          : 'PASS',
    );
    const research = new Scripted((p) => (p.includes('Round 1') ? 'research view' : 'PASS'));
    const writer = new Scripted((p) => {
      seenByWriter.push(p);
      return p.includes('Round 1') ? 'writer view' : 'PASS';
    });
    const run = await runTeam({
      team: team({ mode: 'roundtable', rounds: 3 }),
      goal: 'Pick a name',
      agents: [agent('Lead', lead), agent('Research', research), agent('Writer', writer)],
    });
    expect(run.status).toBe('done');
    expect(run.turns.map((t) => `${t.agent}:${t.round}`)).toEqual([
      'Lead:1',
      'Research:1',
      'Writer:1',
    ]);
    expect(seenByWriter[0]).toContain('lead idea');
    expect(seenByWriter[0]).toContain('research view');
    expect(run.final).toBe('CONCLUSION');
  });
});
