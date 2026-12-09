import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { OpenAIProvider } from '@bridge/agents';
import { HermesProvider } from '@bridge/hermes';
import { BridgeNativeProvider } from '@bridge/native';
import type { AgentEvent, AgentProvider, UsageSummary } from '@bridge/core';
import {
  messagesOf,
  runTask,
  solve,
  type ArenaTask,
  END,
  START,
  markdown,
  metered,
  mockHermes,
  mockNative,
  mockOpenClaw,
  outcome,
  prepare,
  replaceResults,
  runArena,
  summarize,
  tasks,
  type FailWhen,
  type Harness,
  type TaskRun,
} from './index';

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'arena-test-'));
afterAll(() => fs.rmSync(root, { recursive: true, force: true }));

describe('Arena tasks', () => {
  it('has distinct tasks that each name their folder', () => {
    expect(tasks.length).toBeGreaterThan(0);
    expect(new Set(tasks.map((t) => t.id)).size).toBe(tasks.length);
    for (const t of tasks) {
      expect(t.prompt).toContain('{dir}');
      // A fresh conversation knows nothing, so it must be told where to work.
      for (const turn of t.turns ?? []) if (turn.fresh) expect(turn.text).toContain('{dir}');
      // Multi-turn references reply to every message but the last.
      if (t.turns) expect(t.reference(t.fixtures).replies).toHaveLength(t.turns.length);
    }
  });

  it.each(tasks.filter((t) => t.turns || t.promptCheck).map((t) => [t.id, t] as const))(
    '%s: the reference passes every turn check on the way',
    (_, t) => {
      const dir = prepare(root, 'turns', t, 1);
      const earlier: string[] = [];
      const messages = messagesOf(t, dir);
      for (const [i, m] of messages.entries()) {
        // A fresh conversation starts without the earlier messages.
        if (m.fresh) earlier.length = 0;
        const { reply } = solve(m.text, undefined, earlier);
        earlier.push(m.text);
        if (m.check)
          expect(m.check(outcome(dir, reply)), `turn ${i + 1}`).toMatchObject({ pass: true });
        if (i === messages.length - 1)
          expect(t.check(outcome(dir, reply))).toMatchObject({ pass: true });
      }
    },
  );

  it('requires the prior turns to replay a compaction continuation', () => {
    const task = tasks.find((t) => t.id === 'compact-continuation')!;
    const dir = prepare(root, 'isolation', task, 1);
    const [first, recall, compact, again] = messagesOf(task, dir).map((m) => m.text);
    expect(solve(recall, undefined, [first]).reply).toBe('Bluefin.');
    expect(solve(again).reply).toBe('I could not find the task.');
    expect(solve(again, undefined, [first, recall]).reply).toBe('I could not find the task.');
    expect(solve(again, undefined, [first, recall, compact]).reply).toBe(
      'Bluefin after compaction.',
    );
  });

  it('plan-then-do fails a harness that changes files before being told to go ahead', () => {
    const t = tasks.find((x) => x.id === 'plan-then-do')!;
    const dir = prepare(root, 'eager', t, 1);
    fs.renameSync(path.join(dir, 'a.txt'), path.join(dir, 'a.md'));
    expect(t.promptCheck!(outcome(dir, 'Renamed.')).pass).toBe(false);
  });

  it('project-rules rejects other date formats and a missing owner line', () => {
    const t = tasks.find((x) => x.id === 'project-rules')!;
    const dir = prepare(root, 'rules', t, 1);
    const write = (text: string) => fs.writeFileSync(path.join(dir, 'meeting-notes.md'), text);
    write('Owner: docs-team\n\n2026-12-09: beta on 15 January 2027 (2027-01-15)\n');
    expect(t.check(outcome(dir, '')).pass).toBe(false);
    write('# Notes\n\n2026-12-09, beta 2027-01-15\n');
    expect(t.check(outcome(dir, '')).pass).toBe(false);
  });

  it.each(tasks.map((t) => [t.id, t] as const))(
    '%s: the reference passes and doing nothing fails',
    (_, t) => {
      const ref = t.reference(t.fixtures);
      const dir = prepare(root, 'checks', t, 1);
      for (const [name, content] of Object.entries(ref.files ?? {}))
        if (content === null) fs.rmSync(path.join(dir, name));
        else fs.writeFileSync(path.join(dir, name), content);
      expect(t.check(outcome(dir, ref.reply))).toMatchObject({ pass: true });
      const untouched = prepare(root, 'checks', t, 2);
      expect(t.check(outcome(untouched, 'I am not sure.'))).toMatchObject({ pass: false });
    },
  );

  it('rejects near misses', () => {
    const byId = Object.fromEntries(tasks.map((t) => [t.id, t]));
    const dir = prepare(root, 'near', byId['files-find-todo'], 1);
    expect(byId['files-find-todo'].check(outcome(dir, 'a.py, b.py and c.md')).pass).toBe(false);
    expect(byId['q-percent'].check(outcome(dir, 'About 400')).pass).toBe(false);
    const cfg = prepare(root, 'near', byId['files-edit-json'], 2);
    fs.writeFileSync(path.join(cfg, 'config.json'), '{"port": 8080}');
    expect(byId['files-edit-json'].check(outcome(cfg, '')).pass).toBe(false);
  });

  it('never reads outside the task folder', () => {
    const dir = prepare(root, 'escape', tasks[0], 1);
    fs.writeFileSync(path.join(root, 'secret.txt'), 'x');
    expect(outcome(dir, '').read('../../../secret.txt')).toBeUndefined();
  });
});

describe('Arena scoring', () => {
  const run = (harness: string, task: string, attempt: number, pass: boolean, tokens?: number) =>
    ({ harness, task, attempt, pass, why: '', reply: '', steps: 1, ms: 1000, tokens }) as TaskRun;

  it('reports pass@1 over runs and pass^k over tasks', () => {
    const [s] = summarize([
      run('A', 't1', 1, true, 100),
      run('A', 't1', 2, true, 300),
      run('A', 't2', 1, true, 200),
      run('A', 't2', 2, false),
    ]);
    expect(s).toMatchObject({ passAt1: 0.75, passHatK: 0.5, k: 2, tokensPerSuccess: 200 });
  });

  it('leaves tokens out when any success did not report them', () => {
    const [s] = summarize([run('A', 't1', 1, true, 100), run('A', 't2', 1, true)]);
    expect(s.tokensPerSuccess).toBeUndefined();
  });

  it('replaces only the results block in benchmarks.md', () => {
    const doc = `# B\n\nintro\n\n${START}\nold\n${END}\n\nrest\n`;
    const next = replaceResults(doc, 'new table');
    expect(next).toBe(`# B\n\nintro\n\n${START}\n\nnew table\n\n${END}\n\nrest\n`);
    expect(() => replaceResults('# no markers', 'x')).toThrow(/markers/);
  });
});

describe('Arena dry run through the real adapters', () => {
  async function harnesses(fail?: FailWhen): Promise<Harness[]> {
    const native = new BridgeNativeProvider(mockNative(fail));
    const hermes = new HermesProvider(mockHermes(fail));
    const http = metered(mockOpenClaw(fail));
    const openclaw = new OpenAIProvider(http, { platform: 'openclaw' });
    await Promise.all([native.connect(), hermes.connect(), openclaw.connect()]);
    return [
      { name: 'Bridge Native', provider: native, profile: 'default', workdir: root },
      { name: 'Hermes', provider: hermes, profile: 'default', model: 'm', workdir: root },
      {
        name: 'OpenClaw',
        provider: openclaw,
        profile: 'openclaw/arena',
        workdir: root,
        tokens: http.total,
      },
    ];
  }

  it('runs every task on Bridge Native, Hermes and OpenClaw and scores them', async () => {
    const hs = await harnesses();
    try {
      const runs = await runArena(hs, tasks, { k: 1, runId: 'dry', timeoutMs: 5000 });
      expect(runs).toHaveLength(tasks.length * hs.length);
      const failed = runs.filter((r) => !r.pass);
      expect(failed).toEqual([]);
      const summary = summarize(runs);
      expect(summary.map((s) => s.harness)).toEqual(['Bridge Native', 'Hermes', 'OpenClaw']);
      // Bridge Native reports usage itself, OpenClaw through the metered transport, Hermes not.
      expect(summary[0].tokensPerSuccess).toBeGreaterThan(1000);
      expect(summary[2].tokensPerSuccess).toBeGreaterThan(1000);
      expect(summary[1].tokensPerSuccess).toBeUndefined();
      // File tasks show their tool step on harnesses that report steps.
      const rename = runs.find((r) => r.harness === 'Bridge Native' && r.task === 'files-rename');
      expect(rename?.steps).toBe(1);
      // Multi-turn tasks: every message answered; the fresh turn used a second conversation.
      const recall = runs.filter((r) => r.task === 'recall-last-week');
      expect(recall.map((r) => [r.turns, r.sessions])).toEqual([
        [2, 2],
        [2, 2],
        [2, 2],
      ]);
      const long = runs.find(
        (r) => r.harness === 'Bridge Native' && r.task === 'long-thread-recall',
      );
      expect(long).toMatchObject({ turns: 5, sessions: 1 });
      const md = markdown(runs, { date: '2026-12-08', model: 'mock', mode: 'mock', command: 'x' });
      expect(md).toContain('| Bridge Native | 100% | 100% (k=1)');
      expect(md).toContain('| q-percent | 1/1 | 1/1 | 1/1 |');
    } finally {
      hs.forEach((h) => h.provider.disconnect());
    }
  });

  it('scores wrong answers as failures, per attempt', async () => {
    const hs = await harnesses((task, attempt) => task === 'data-sum' && attempt === 2);
    try {
      const data = tasks.filter((t) => t.id === 'data-sum' || t.id === 'q-weekday');
      const runs = await runArena(hs.slice(0, 1), data, { k: 2, runId: 'fail', timeoutMs: 5000 });
      expect(runs.map((r) => `${r.task}#${r.attempt}:${r.pass}`)).toEqual([
        'q-weekday#1:true',
        'q-weekday#2:true',
        'data-sum#1:true',
        'data-sum#2:false',
      ]);
      expect(summarize(runs)[0]).toMatchObject({ passAt1: 0.75, passHatK: 0.5 });
    } finally {
      hs.forEach((h) => h.provider.disconnect());
    }
  });
});

/** A scripted harness: `answer` decides each reply (`null` never answers). */
function fakeHarness(answer: (session: string, text: string, n: number) => string | null | Error) {
  const listeners = new Set<(e: AgentEvent) => void>();
  const log = {
    created: [] as string[],
    sent: [] as [string, string][],
    cancelled: [] as string[],
    usage: [] as string[],
  };
  const provider = {
    create: async () => {
      const id = `s${log.created.length + 1}`;
      log.created.push(id);
      return { id, messages: [], running: false, approvals: [] };
    },
    submit: async (id: string, _p: string, text: string) => {
      log.sent.push([id, text]);
      const r = answer(id, text, log.sent.length);
      if (r === null) return;
      setTimeout(() => {
        for (const l of listeners)
          l(
            r instanceof Error
              ? { type: 'error', sessionId: id, payload: { message: r.message } }
              : { type: 'message.complete', sessionId: id, payload: { text: r } },
          );
      }, 0);
    },
    cancel: async (id: string) => {
      log.cancelled.push(id);
    },
    usage: async (id: string): Promise<UsageSummary> => {
      log.usage.push(id);
      return { today: { cost: 0, tokens: 0 }, conversation: { cost: 0.01, tokens: 100, calls: 1 } };
    },
    subscribe: (l: (e: AgentEvent) => void) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
  } as unknown as AgentProvider;
  const harness: Harness = { name: 'Fake', provider, profile: 'p', workdir: root };
  return { harness, log, listeners };
}

describe('Arena multi-turn runner', () => {
  const multi: ArenaTask = {
    id: 'multi',
    title: 'multi',
    category: 'question',
    prompt: 'Working folder: {dir}. one',
    fixtures: {},
    turns: [
      { text: 'two' },
      { text: 'Working folder: {dir}. three', fresh: true },
      { text: 'four', check: (o) => ({ pass: o.reply !== 'bad', why: 'turn four said bad' }) },
    ],
    check: (o) => ({ pass: o.reply === 'ok 4', why: 'final reply' }),
    reference: () => ({ reply: 'ok 4', replies: ['ok 1', 'ok 2', 'ok 3'] }),
  };
  const opts = { runId: 'fake', timeoutMs: 2000 };

  it('continues one conversation, opens a fresh one when asked, and counts usage once each', async () => {
    const { harness, log, listeners } = fakeHarness((_s, _t, n) => `ok ${n}`);
    const run = await runTask(harness, multi, 1, opts);
    expect(run).toMatchObject({ pass: true, turns: 4, sessions: 2, tokens: 200, cost: 0.02 });
    expect(log.sent.map(([s]) => s)).toEqual(['s1', 's1', 's2', 's2']);
    expect(log.sent[1][1]).toBe('two');
    expect(log.sent[2][1]).toContain('Working folder: ');
    expect(log.usage).toEqual(['s1', 's2']);
    expect(listeners.size).toBe(0);
  });

  it('stops at a turn whose check fails and sends nothing after it', async () => {
    const { harness, log } = fakeHarness(() => 'bad');
    const [first, ...rest] = multi.turns!;
    const run = await runTask(
      harness,
      {
        ...multi,
        turns: [{ ...first, check: () => ({ pass: false, why: 'step check' }) }, ...rest],
      },
      1,
      opts,
    );
    expect(run).toMatchObject({ pass: false, why: 'turn 2: step check', turns: 2, tokens: 100 });
    expect(log.sent).toHaveLength(2);
    expect(log.created).toEqual(['s1']);
  });

  it('stops at a turn that errors and cancels that conversation', async () => {
    const { harness, log } = fakeHarness((_s, t) => (t === 'two' ? new Error('model down') : 'x'));
    const run = await runTask(harness, multi, 1, opts);
    expect(run).toMatchObject({ pass: false, why: 'turn 2: model down', turns: 1 });
    expect(log.sent).toHaveLength(2);
    expect(log.cancelled).toEqual(['s1']);
  });

  it('times out the whole task, cancels the open conversation and unsubscribes', async () => {
    const { harness, log, listeners } = fakeHarness((_s, t) => (t === 'two' ? null : 'x'));
    const started = Date.now();
    const run = await runTask(harness, multi, 1, { runId: 'fake', timeoutMs: 300 });
    expect(Date.now() - started).toBeLessThan(2000);
    expect(run.pass).toBe(false);
    expect(run.why).toMatch(/^turn 2: no reply within 0.3 s/);
    expect(log.cancelled).toEqual(['s1']);
    expect(listeners.size).toBe(0);
  });

  it('returns at the deadline even when submit and cancel never acknowledge', async () => {
    const { harness, log, listeners } = fakeHarness(() => 'first reply');
    const submit = harness.provider.submit;
    harness.provider.submit = async (...args) => {
      if (args[2] === 'two') return new Promise<void>(() => {});
      return submit(...args);
    };
    const cancel = harness.provider.cancel;
    harness.provider.cancel = async (...args) => {
      await cancel(...args);
      return new Promise<void>(() => {});
    };
    const run = await runTask(harness, multi, 1, { ...opts, timeoutMs: 300 });
    expect(run).toMatchObject({ pass: false, why: 'turn 2: no reply within 0.3 s', turns: 1 });
    expect(log.cancelled).toEqual(['s1']);
    expect(log.created).toEqual(['s1']);
    expect(listeners.size).toBe(0);
  });

  it('ignores replies from other conversations', async () => {
    const { harness, listeners } = fakeHarness((s, _t, n) => {
      // A stray reply for an unrelated conversation arrives first.
      for (const l of listeners)
        l({ type: 'message.complete', sessionId: 'other', payload: { text: 'bad' } });
      return `ok ${n}`;
    });
    expect(await runTask(harness, multi, 1, opts)).toMatchObject({ pass: true });
  });
});
