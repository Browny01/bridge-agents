// The Arena quick run (plan day 13). Skipped unless BRIDGE_ARENA is set:
//
//   BRIDGE_ARENA=mock npm test -- packages/arena/src/run.test.ts
//     Dry run: fake Bridge Native, Hermes and OpenClaw servers answer with the reference
//     solutions through the real adapters. No model, no account, no cost. Writes
//     artifacts/arena/<run>.{json,md} only.
//
//   BRIDGE_ARENA=live BRIDGE_ARENA_MODEL=… npm test -- packages/arena/src/run.test.ts
//     Real run against the configured harnesses (docs/native/benchmarks.md lists every variable).
//     May cost money on paid models. Also updates the results block in docs/native/benchmarks.md.
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from 'vitest';
import { BridgeNativeProvider } from '@bridge/native';
import { HermesProvider } from '@bridge/hermes';
import { OpenAIProvider } from '@bridge/agents';
import {
  markdown,
  metered,
  mockHermes,
  mockNative,
  mockOpenClaw,
  replaceResults,
  runArena,
  summarize,
  tasks,
  type Harness,
} from './index';
import { liveHarnesses } from './live';

const mode = process.env.BRIDGE_ARENA;
const repo = path.resolve(import.meta.dirname, '../../..');

test.skipIf(mode !== 'mock' && mode !== 'live')(
  `Arena quick run (${mode ?? 'off'})`,
  async () => {
    const env = process.env;
    const k = Number(env.BRIDGE_ARENA_K || 3);
    const only = env.BRIDGE_ARENA_TASKS?.split(',');
    const list = tasks.filter(
      (t) => (mode === 'mock' || !t.mockOnly) && (!only || only.includes(t.id)),
    );
    expect(list.length).toBeGreaterThan(0);
    const runId = `${mode}-${new Date().toISOString().replace(/[:.]/g, '-')}`;
    const out = path.join(repo, 'artifacts', 'arena');
    fs.mkdirSync(out, { recursive: true });

    let harnesses: Harness[];
    let model = 'mock (reference answers)';
    if (mode === 'live') {
      const live = await liveHarnesses(env);
      harnesses = live.harnesses;
      model = live.model;
      for (const s of live.skipped) console.warn(`skipped ${s}`);
    } else {
      const work = path.join(out, runId, 'work');
      const http = metered(mockOpenClaw());
      const native = new BridgeNativeProvider(mockNative());
      const hermes = new HermesProvider(mockHermes());
      const openclaw = new OpenAIProvider(http, { platform: 'openclaw' });
      await Promise.all([native.connect(), hermes.connect(), openclaw.connect()]);
      harnesses = [
        { name: 'Bridge Native', provider: native, profile: 'default', workdir: work },
        { name: 'Hermes', provider: hermes, profile: 'default', workdir: work },
        {
          name: 'OpenClaw',
          provider: openclaw,
          profile: 'openclaw/arena',
          workdir: work,
          tokens: http.total,
        },
      ];
    }
    expect(harnesses.length).toBeGreaterThan(0);
    console.info(
      `Arena ${mode}: ${list.length} tasks × ${harnesses.length} harnesses × k=${k} = ${list.length * harnesses.length * k} runs`,
    );
    try {
      const runs = await runArena(harnesses, list, {
        k,
        runId,
        timeoutMs: Number(env.BRIDGE_ARENA_TIMEOUT_S || 300) * 1000,
        onRun: (r) =>
          console.info(
            `${r.harness} ${r.task}#${r.attempt} ${r.pass ? 'pass' : 'FAIL'} ${(r.ms / 1000).toFixed(1)}s${r.tokens ? ` ${r.tokens} tok` : ''}${r.pass ? '' : ` (${r.why})`}`,
          ),
      });
      const command =
        mode === 'live'
          ? `BRIDGE_ARENA=live BRIDGE_ARENA_MODEL=${model} npm test -- packages/arena/src/run.test.ts`
          : 'BRIDGE_ARENA=mock npm test -- packages/arena/src/run.test.ts';
      const md = markdown(runs, {
        date: new Date().toISOString().slice(0, 10),
        model,
        mode: mode!,
        command,
      });
      fs.writeFileSync(path.join(out, `${runId}.json`), JSON.stringify({ model, runs }, null, 2));
      fs.writeFileSync(path.join(out, `${runId}.md`), md + '\n');
      if (mode === 'live') {
        const doc = path.join(repo, 'docs', 'native', 'benchmarks.md');
        fs.writeFileSync(doc, replaceResults(fs.readFileSync(doc, 'utf8'), md));
      }
      console.info(md);
      console.table(summarize(runs));
      // The report is written first, so a failing run still leaves its evidence behind.
      expect(runs).toHaveLength(list.length * harnesses.length * k);
      expect(
        runs.filter((r) => !r.pass).map((r) => `${r.harness} ${r.task}#${r.attempt}: ${r.why}`),
      ).toEqual([]);
    } finally {
      harnesses.forEach((h) => h.provider.disconnect());
    }
  },
  24 * 60 * 60 * 1000,
);
