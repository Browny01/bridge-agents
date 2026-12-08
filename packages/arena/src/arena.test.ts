import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { OpenAIProvider } from '@bridge/agents';
import { HermesProvider } from '@bridge/hermes';
import { BridgeNativeProvider } from '@bridge/native';
import {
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
  it('has 20 distinct everyday tasks', () => {
    expect(tasks).toHaveLength(20);
    expect(new Set(tasks.map((t) => t.id)).size).toBe(20);
    for (const t of tasks) expect(t.prompt).toContain('{dir}');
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

  it('runs all 20 tasks on Bridge Native, Hermes and OpenClaw and scores them', async () => {
    const hs = await harnesses();
    try {
      const runs = await runArena(hs, tasks, { k: 1, runId: 'dry', timeoutMs: 5000 });
      expect(runs).toHaveLength(60);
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
