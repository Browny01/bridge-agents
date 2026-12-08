import type { TaskRun } from './runner';

export interface HarnessSummary {
  harness: string;
  tasks: number;
  runs: number;
  /** Share of all runs that passed. */
  passAt1: number;
  /** Share of tasks where every attempt passed. */
  passHatK: number;
  k: number;
  /** Mean tokens per passing run, when tokens were reported for all of them. */
  tokensPerSuccess?: number;
  /** Mean dollars per passing run, when reported. */
  costPerSuccess?: number;
  medianMs: number;
  meanSteps: number;
  errors: number;
}

const mean = (xs: number[]) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : 0);
const median = (xs: number[]) => {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};

export function summarize(runs: TaskRun[]): HarnessSummary[] {
  const byHarness = new Map<string, TaskRun[]>();
  for (const r of runs) byHarness.set(r.harness, [...(byHarness.get(r.harness) ?? []), r]);
  return [...byHarness].map(([harness, rows]) => {
    const byTask = new Map<string, TaskRun[]>();
    for (const r of rows) byTask.set(r.task, [...(byTask.get(r.task) ?? []), r]);
    const passed = rows.filter((r) => r.pass);
    const tokens = passed.map((r) => r.tokens);
    const costs = passed.map((r) => r.cost);
    return {
      harness,
      tasks: byTask.size,
      runs: rows.length,
      passAt1: rows.length ? passed.length / rows.length : 0,
      passHatK: byTask.size
        ? [...byTask.values()].filter((t) => t.every((r) => r.pass)).length / byTask.size
        : 0,
      k: Math.max(0, ...[...byTask.values()].map((t) => t.length)),
      ...(passed.length && tokens.every((t) => t !== undefined)
        ? { tokensPerSuccess: mean(tokens as number[]) }
        : {}),
      ...(passed.length && costs.every((c) => c !== undefined)
        ? { costPerSuccess: mean(costs as number[]) }
        : {}),
      medianMs: median(rows.map((r) => r.ms)),
      meanSteps: mean(rows.map((r) => r.steps)),
      errors: rows.filter((r) => r.error).length,
    };
  });
}

const pct = (x: number) => `${Math.round(x * 100)}%`;
const num = (x?: number) => (x === undefined ? 'not reported' : Math.round(x).toLocaleString('en'));

/** Markdown for benchmarks.md: a summary per harness and a pass matrix per task. */
export function markdown(
  runs: TaskRun[],
  meta: { date: string; model: string; mode: string; command: string },
): string {
  const summary = summarize(runs);
  const harnesses = summary.map((s) => s.harness);
  const tasks = [...new Set(runs.map((r) => r.task))];
  const out = [
    `Run ${meta.date}, mode **${meta.mode}**, model \`${meta.model}\` for every harness.`,
    '',
    '| Harness | pass@1 | pass^k | Tokens per success | $ per success | Median time | Steps | Errors |',
    '| ------- | ------ | ------ | ------------------ | ------------- | ----------- | ----- | ------ |',
    ...summary.map(
      (s) =>
        `| ${s.harness} | ${pct(s.passAt1)} | ${pct(s.passHatK)} (k=${s.k}) | ${num(s.tokensPerSuccess)} | ${
          s.costPerSuccess === undefined ? 'not reported' : `$${s.costPerSuccess.toFixed(4)}`
        } | ${(s.medianMs / 1000).toFixed(1)} s | ${s.meanSteps.toFixed(1)} | ${s.errors} |`,
    ),
    '',
    `| Task | ${harnesses.join(' | ')} |`,
    `| ---- | ${harnesses.map(() => '---').join(' | ')} |`,
    ...tasks.map((t) => {
      const cells = harnesses.map((h) => {
        const rs = runs.filter((r) => r.harness === h && r.task === t);
        return `${rs.filter((r) => r.pass).length}/${rs.length}`;
      });
      return `| ${t} | ${cells.join(' | ')} |`;
    }),
    '',
    `Reproduce: \`${meta.command}\``,
  ];
  return out.join('\n');
}

export const START = '<!-- arena:results:start -->';
export const END = '<!-- arena:results:end -->';

/** Replaces the Arena results block in benchmarks.md, leaving the rest of the file alone. */
export function replaceResults(doc: string, block: string): string {
  const a = doc.indexOf(START);
  const b = doc.indexOf(END);
  if (a < 0 || b < a) throw new Error('benchmarks.md has no Arena results markers');
  return `${doc.slice(0, a + START.length)}\n\n${block.trim()}\n\n${doc.slice(b)}`;
}
