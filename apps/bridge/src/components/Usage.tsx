import { useCallback, useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import {
  BridgeNativeProvider,
  type NativeProviderLimits,
  type NativeUsageReport,
} from '@bridge/native';
import { Button, ProgressBar } from '@bridge/ui';
import { Group } from './settings-ui';
import { ProviderLogo } from './ProviderLogo';
import { money, summarize, tokens, total, until, when } from '../lib/usage';
import './usage.css';

function Chart({
  summary,
  names,
}: {
  summary: ReturnType<typeof summarize>;
  names: Record<string, string>;
}) {
  const max = Math.max(
    1,
    ...summary.perDay.map((d) => Object.values(d.values).reduce((a, b) => a + b, 0)),
  );
  const W = 720,
    H = 180,
    gap = 4,
    bar = W / summary.perDay.length - gap;
  const label = (id: string) => (id === 'other' ? 'Other' : (names[id] ?? id));
  return (
    <figure className="usage-chart">
      <div className="usage-legend" aria-label="Providers">
        {summary.series.map((id, i) => (
          <span key={id}>
            <i style={{ background: `var(--series-${i + 1})` }} />
            {id !== 'other' && <ProviderLogo id={id} size="sm" />}
            {label(id)}
          </span>
        ))}
      </div>
      <svg
        viewBox={`0 0 ${W} ${H + 22}`}
        role="img"
        aria-label={`Tokens per day for the last ${summary.perDay.length} days, by provider. Peak ${tokens(max)}.`}
      >
        <line x1="0" x2={W} y1={H} y2={H} className="usage-axis" />
        <text x="0" y="12" className="usage-tick">
          {tokens(max)}
        </text>
        {summary.perDay.map((d, i) => {
          let y = H;
          const x = i * (bar + gap) + gap / 2;
          const last = i === summary.perDay.length - 1;
          const day = new Date(d.day).toLocaleDateString([], { month: 'short', day: 'numeric' });
          return (
            <g key={d.day}>
              {summary.series.map((id, s) => {
                const v = d.values[id] ?? 0;
                if (!v) return null;
                const h = Math.max(2, (v / max) * (H - 20) - 2);
                y -= h + 2;
                return (
                  <rect
                    key={id}
                    x={x}
                    y={y + 2}
                    width={bar}
                    height={h}
                    rx={Math.min(3, bar / 2)}
                    style={{ fill: `var(--series-${s + 1})` }}
                  >
                    <title>{`${day} · ${label(id)}: ${tokens(v)} tokens`}</title>
                  </rect>
                );
              })}
              {(i === 0 || last || (i % 7 === 0 && i < summary.perDay.length - 4)) && (
                <text
                  x={i === 0 ? x : last ? x + bar : x + bar / 2}
                  y={H + 16}
                  textAnchor={i === 0 ? 'start' : last ? 'end' : 'middle'}
                  className="usage-tick"
                >
                  {day}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </figure>
  );
}

function Limits({ limits, now }: { limits: NativeProviderLimits; now: number }) {
  return (
    <div className="usage-limits">
      {limits.windows.map((w) => (
        <div className="usage-window" key={w.label}>
          <div className="usage-window-head">
            <strong>{w.label}</strong>
            <span>
              {w.usedPercent == null
                ? (w.status ?? 'Share used not reported')
                : `${Math.round(w.usedPercent)}% used · ${Math.max(0, 100 - Math.round(w.usedPercent))}% left`}
            </span>
          </div>
          {w.usedPercent != null && (
            <ProgressBar
              className={w.usedPercent >= 80 ? 'usage-high' : undefined}
              value={w.usedPercent / 100}
              label={`${w.label} limit used`}
            />
          )}
          <small>
            {w.resetsAt
              ? `Resets ${when(w.resetsAt)} (${until(w.resetsAt, now)})`
              : 'Reset time not reported'}
          </small>
        </div>
      ))}
      {limits.credits && (
        <div className="usage-window">
          <div className="usage-window-head">
            <strong>{limits.credits.unit === 'USD' ? 'Key credit' : 'Credits'}</strong>
            <span>
              {limits.credits.unlimited
                ? limits.credits.unit === 'USD'
                  ? `${money(limits.credits.used ?? 0)} used · no limit on this key`
                  : 'Unlimited'
                : limits.credits.unit === 'USD'
                  ? `${money(limits.credits.used ?? 0)} of ${money(limits.credits.limit ?? 0)} used · ${money(limits.credits.remaining ?? 0)} left`
                  : `${limits.credits.remaining ?? 0} credits left`}
            </span>
          </div>
          {!limits.credits.unlimited && limits.credits.limit ? (
            <ProgressBar
              value={(limits.credits.used ?? 0) / limits.credits.limit}
              label="Credit used"
            />
          ) : null}
          {limits.credits.resets && <small>Limit resets {limits.credits.resets}</small>}
        </div>
      )}
      {limits.spend && (
        <p className="usage-spend">
          Spend today {money(limits.spend.day ?? 0)} · this week {money(limits.spend.week ?? 0)} ·
          this month {money(limits.spend.month ?? 0)}
        </p>
      )}
      {!limits.windows.length && !limits.credits && (
        <small>No 5-hour or weekly window reported.</small>
      )}
    </div>
  );
}

export function NativeUsageView({
  report,
  onRefresh,
  busy,
}: {
  report: NativeUsageReport;
  onRefresh?: () => void;
  busy?: boolean;
}) {
  const summary = summarize(report);
  const names = Object.fromEntries(report.providers.map((p) => [p.id, p.name]));
  const counted = new Set(report.rows.map((r) => r.provider));
  const shown = report.providers.filter((p) => p.connected || p.limits || counted.has(p.id));
  const hidden = report.providers.filter((p) => !shown.includes(p));
  return (
    <section className="usage-page">
      <div className="management-heading">
        <div>
          <h2>Usage</h2>
          <p>
            Limits each provider reports, and the tokens Bridge counted in the last {report.days}{' '}
            days.
          </p>
        </div>
        {onRefresh && (
          <Button onClick={onRefresh} disabled={busy}>
            <RefreshCw size={15} />
            Refresh
          </Button>
        )}
      </div>
      <Group
        title="Provider limits"
        description="As reported by each provider. Bridge never estimates a limit."
      >
        {shown.map((p) => (
          <div className="usage-provider" key={p.id} aria-label={`${p.name} limits`} role="group">
            <div className="usage-provider-head">
              <ProviderLogo id={p.id} size="lg" />
              <div>
                <strong>{p.name}</strong>
                <small>
                  {p.limits
                    ? [
                        p.limits.source,
                        p.limits.plan ? `${p.limits.plan} plan` : '',
                        p.limits.asOf ? `as of ${when(p.limits.asOf)}` : '',
                      ]
                        .filter(Boolean)
                        .join(' · ')
                    : p.connected
                      ? 'Connected'
                      : 'Not connected'}
                </small>
              </div>
            </div>
            {p.limits ? (
              <Limits limits={p.limits} now={report.now} />
            ) : (
              <p className="usage-note">{p.note ?? 'Not reported by provider'}</p>
            )}
          </div>
        ))}
        {hidden.length > 0 && (
          <p className="s-row s-empty">Not connected: {hidden.map((p) => p.name).join(', ')}</p>
        )}
      </Group>
      <Group
        title="Counted by Bridge"
        description="Prompt, cached and output tokens of every model call Bridge made."
      >
        <div className="usage-tiles">
          {(
            [
              ['Today', tokens(summary.today)],
              ['Last 7 days', tokens(summary.week)],
              [`Last ${report.days} days`, tokens(summary.month)],
              ['Model calls', summary.calls.toLocaleString()],
            ] as const
          ).map(([label, value]) => (
            <div className="usage-tile" key={label}>
              <small>{label}</small>
              <strong>{value}</strong>
              <span>{label === 'Model calls' ? 'calls' : 'tokens'}</span>
            </div>
          ))}
        </div>
        {summary.series.length ? (
          <Chart summary={summary} names={names} />
        ) : (
          <p className="s-row s-empty">No model calls in the last {report.days} days.</p>
        )}
      </Group>
      {summary.models.length > 0 && (
        <Group title="By provider and model">
          <div className="usage-table-wrap">
            <table className="usage-table">
              <thead>
                <tr>
                  <th scope="col">Provider and model</th>
                  <th scope="col">Calls</th>
                  <th scope="col">Input</th>
                  <th scope="col">Cached</th>
                  <th scope="col">Output</th>
                  <th scope="col">Today</th>
                  <th scope="col">{report.days} days</th>
                </tr>
              </thead>
              <tbody>
                {summary.models.map((m) => (
                  <tr key={`${m.provider}/${m.model}`}>
                    <th scope="row">
                      <ProviderLogo id={m.provider} size="sm" />
                      <span>
                        {m.model}
                        <small>{names[m.provider] ?? m.provider}</small>
                      </span>
                    </th>
                    <td>{m.calls.toLocaleString()}</td>
                    <td>{tokens(m.input)}</td>
                    <td>{tokens(m.cached)}</td>
                    <td>{tokens(m.output)}</td>
                    <td>{tokens(m.today)}</td>
                    <td>
                      <strong>{tokens(total(m))}</strong>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {summary.cost > 0 && (
            <p className="s-row s-empty">
              Priced API calls: {money(summary.cost)} in {report.days} days. CLI subscriptions
              report no cost.
            </p>
          )}
        </Group>
      )}
    </section>
  );
}

function NativeUsage({ client }: { client: BridgeNativeProvider }) {
  const [report, setReport] = useState<NativeUsageReport>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    setBusy(true);
    setError('');
    try {
      setReport(await client.providerUsage());
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [client]);
  useEffect(() => {
    void load();
  }, [load]);
  if (!report)
    return (
      <>
        <h2>Usage</h2>
        <p role={error ? 'alert' : 'status'}>{error || 'Reading usage from your providers…'}</p>
      </>
    );
  return (
    <>
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      <NativeUsageView report={report} busy={busy} onRefresh={() => void load()} />
    </>
  );
}

export function Usage({ client }: { client: BridgeNativeProvider }) {
  return <NativeUsage client={client} />;
}
