import { describe, expect, it } from 'vitest';
import type { NativeUsageReport } from '@bridge/native';
import { summarize, tokens, until } from './usage';

const DAY = 86_400_000;
const since = 20_000 * DAY;
const report = (rows: NativeUsageReport['rows']): NativeUsageReport => ({
  now: since + 29 * DAY + 3600_000,
  days: 30,
  since,
  rows,
  providers: ['openrouter', 'openai', 'codex'].map((id) => ({
    id,
    name: id,
    kind: 'openai',
    connected: true,
    limits: null,
    note: 'Not reported by provider',
  })),
});
const row = (day: number, provider: string, model: string, input: number) => ({
  day: since + day * DAY,
  provider,
  model,
  calls: 1,
  input,
  cached: 10,
  output: 5,
  cost: 0,
});

describe('usage report', () => {
  it('totals tokens per day, provider and model, with colours in provider order', () => {
    const s = summarize(
      report([
        row(0, 'codex', 'gpt-6.2-sol', 100),
        row(29, 'codex', 'gpt-6.2-sol', 200),
        row(29, 'openrouter', 'anthropic/claude', 50),
      ]),
    );
    // Series follow the catalog order, not the amount, so colours stay with providers.
    expect(s.series).toEqual(['openrouter', 'codex']);
    expect(s.days).toHaveLength(30);
    expect(s.perDay[29]!.values).toEqual({ codex: 215, openrouter: 65 });
    expect(s.today).toBe(280);
    expect(s.week).toBe(280);
    expect(s.month).toBe(395);
    expect(s.calls).toBe(3);
    expect(s.models[0]).toMatchObject({
      provider: 'codex',
      model: 'gpt-6.2-sol',
      calls: 2,
      today: 215,
    });
  });

  it('folds a ninth provider into Other instead of inventing a colour', () => {
    const rows = Array.from({ length: 9 }, (_, i) => row(1, `p${i}`, 'm', 1));
    const s = summarize(report(rows));
    expect(s.series).toHaveLength(8);
    expect(s.series.at(-1)).toBe('other');
    expect(s.perDay[1]!.values.other).toBe(32);
  });

  it('formats token counts and reset times', () => {
    expect(tokens(950)).toBe('950');
    expect(tokens(1500)).toBe('1.5k');
    expect(tokens(48_000)).toBe('48k');
    expect(tokens(2_400_000)).toBe('2.4M');
    expect(until(10 * 60000, 0)).toBe('in 10 min');
    expect(until(5 * 3600_000, 0)).toBe('in 5 h');
    expect(until(4 * DAY, 0)).toBe('in 4 d');
  });
});
