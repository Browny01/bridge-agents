import type { NativeCountedUsage, NativeUsageReport } from '@bridge/native';

const DAY = 86_400_000;
/** Categorical slots (validated default palette), assigned to providers in a fixed order. */
const SLOTS = 8;

export function tokens(n: number) {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e4) return `${Math.round(n / 1e3)}k`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(n);
}
export const total = (r: Pick<NativeCountedUsage, 'input' | 'cached' | 'output'>) =>
  r.input + r.cached + r.output;
export const money = (n: number) => `$${n.toFixed(n >= 100 ? 0 : 2)}`;

/** "in 3 h", "in 2 d", relative to now. */
export function until(at: number, now: number) {
  const m = Math.max(0, Math.round((at - now) / 60000));
  if (m < 60) return `in ${m} min`;
  const h = Math.round(m / 60);
  return h < 48 ? `in ${h} h` : `in ${Math.round(h / 24)} d`;
}
export const when = (at: number) =>
  new Date(at).toLocaleString([], {
    weekday: 'short',
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  });

/** Per-provider totals and per-day series for the chart, from the counted rows. */
export function summarize(report: NativeUsageReport) {
  const days = Array.from({ length: report.days }, (_, i) => report.since + i * DAY);
  const order = report.providers.map((p) => p.id);
  const used = [...new Set(report.rows.map((r) => r.provider))].sort(
    (a, b) =>
      (order.indexOf(a) < 0 ? 99 : order.indexOf(a)) -
      (order.indexOf(b) < 0 ? 99 : order.indexOf(b)),
  );
  // Color follows the provider; a ninth provider and later fold into "Other".
  const series = used.slice(0, SLOTS - 1).concat(used.length > SLOTS - 1 ? ['other'] : []);
  const seriesOf = (provider: string) =>
    series.includes(provider) ? provider : used.length ? 'other' : provider;
  const perDay = days.map((day) => {
    const values: Record<string, number> = {};
    for (const r of report.rows)
      if (r.day === day)
        values[seriesOf(r.provider)] = (values[seriesOf(r.provider)] ?? 0) + total(r);
    return { day, values };
  });
  const today = Math.floor(report.now / DAY) * DAY;
  const sum = (from: number) =>
    report.rows.filter((r) => r.day >= from).reduce((n, r) => n + total(r), 0);
  const models = new Map<string, NativeCountedUsage & { today: number }>();
  for (const r of report.rows) {
    const key = `${r.provider}/${r.model}`;
    const m = models.get(key) ?? {
      ...r,
      calls: 0,
      input: 0,
      cached: 0,
      output: 0,
      cost: 0,
      today: 0,
    };
    m.calls += r.calls;
    m.input += r.input;
    m.cached += r.cached;
    m.output += r.output;
    m.cost += r.cost;
    if (r.day === today) m.today += total(r);
    models.set(key, m);
  }
  return {
    days,
    series,
    perDay,
    today: sum(today),
    week: sum(today - 6 * DAY),
    month: sum(report.since),
    calls: report.rows.reduce((n, r) => n + r.calls, 0),
    cost: report.rows.reduce((n, r) => n + r.cost, 0),
    models: [...models.values()].sort((a, b) => total(b) - total(a)),
  };
}
