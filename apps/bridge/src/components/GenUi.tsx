import {
  lazy,
  Suspense,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import { ArrowDown, ArrowUp, Check, ChevronLeft, ChevronRight, LoaderCircle } from 'lucide-react';
import type { UiBlock, UiNode, UiPage } from '@bridge/core';
import { useBridge } from '../lib/store';
import { metricValue, niceTicks, numberFormat, str } from '../lib/genui';

const Markdown = lazy(() => import('./Markdown'));

/** Generative UI an agent showed with `ui.show`: rendered from its spec, with table and chart
 * rows fetched from the runtime as they're needed. */
export function GenUi({ blocks, sessionId }: { blocks: UiBlock[]; sessionId?: string }) {
  return (
    <div className="genui">
      {blocks.map((b) => (
        <Node key={b.id} node={b.spec} block={b} sessionId={sessionId} />
      ))}
    </div>
  );
}

interface Ctx {
  block: UiBlock;
  sessionId?: string;
}

function Node({ node, ...ctx }: { node: UiNode } & Ctx) {
  const children = Array.isArray(node.children) ? (node.children as UiNode[]) : [];
  switch (node.kind) {
    case 'metric':
      return <Metric node={node} />;
    case 'text':
      return (
        <div className="genui-text">
          <Suspense fallback={<p>{str(node.text)}</p>}>
            <Markdown text={str(node.text)} />
          </Suspense>
        </div>
      );
    case 'table':
      return (
        <Card title={str(node.title)}>
          <Table node={node} />
        </Card>
      );
    case 'chart':
      return <Chart node={node} />;
    case 'form':
      return <Form node={node} {...ctx} />;
    case 'diagram':
      return (
        <Card title={str(node.title)}>
          <Diagram code={str(node.mermaid)} />
        </Card>
      );
    case 'tabs':
      return <Tabs tabs={children} {...ctx} />;
    case 'row':
    case 'column':
    case 'grid':
      return (
        <div className={`genui-${node.kind}`}>
          {children.map((c, i) => (
            <Node key={i} node={c} {...ctx} />
          ))}
        </div>
      );
    default:
      return null;
  }
}

const compactFormat = new Intl.NumberFormat(undefined, {
  notation: 'compact',
  maximumFractionDigits: 1,
});
function show(v: unknown) {
  return typeof v === 'number' ? numberFormat.format(v) : str(v);
}

function Card({
  title,
  children,
  actions,
}: {
  title?: string;
  children: React.ReactNode;
  actions?: React.ReactNode;
}) {
  return (
    <section className="genui-card">
      {(title || actions) && (
        <header>
          {title && <h3>{title}</h3>}
          {actions}
        </header>
      )}
      {children}
    </section>
  );
}

function Metric({ node }: { node: UiNode }) {
  const delta = str(node.delta).trim();
  const down = delta.startsWith('-') || delta.startsWith('−');
  const up = delta.startsWith('+');
  return (
    <section className="genui-card genui-metric">
      <span className="genui-label">{str(node.label)}</span>
      <strong>{metricValue(node)}</strong>
      {delta && (
        <span className={`genui-delta ${up ? 'up' : down ? 'down' : ''}`}>
          {up && <ArrowUp size={13} aria-hidden />}
          {down && <ArrowDown size={13} aria-hidden />}
          {delta}
        </span>
      )}
      {!!node.hint && <small>{str(node.hint)}</small>}
    </section>
  );
}

function useData(handle: string, query: Record<string, unknown> | null) {
  const provider = useBridge((s) => s.provider);
  const [page, setPage] = useState<UiPage | null>(null);
  const [error, setError] = useState('');
  const key = query ? JSON.stringify(query) : '';
  useEffect(() => {
    if (!key) return;
    if (!provider?.uiData) {
      setError('This platform does not serve generative UI data.');
      return;
    }
    let live = true;
    provider.uiData(handle, JSON.parse(key)).then(
      (p) => {
        if (live) {
          setPage(p);
          setError('');
        }
      },
      (e) => live && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [provider, handle, key]);
  return { page, error };
}

function useWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(el.clientWidth);
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return { ref, width };
}

// ---------------- Table ----------------

function Table({ node }: { node: UiNode }) {
  const handle = str(node.data);
  const size = 20;
  const [offset, setOffset] = useState(0);
  const [sort, setSort] = useState<{ key: string; desc: boolean } | null>(null);
  const [typed, setTyped] = useState('');
  const [filter, setFilter] = useState('');
  useEffect(() => {
    // Only a changed filter goes back to the first page (not the first render).
    if (typed === filter) return;
    const t = setTimeout(() => {
      setFilter(typed);
      setOffset(0);
    }, 250);
    return () => clearTimeout(t);
  }, [typed, filter]);
  const { page, error } = useData(handle, {
    offset,
    limit: size,
    ...(sort ? { sort: sort.key, desc: sort.desc } : {}),
    ...(filter ? { filter } : {}),
  });
  if (error) return <p className="genui-error">{error}</p>;
  if (!page) return <Loading />;
  const named = Array.isArray(node.columns)
    ? (node.columns as unknown[]).map((c) =>
        typeof c === 'string'
          ? { key: c, label: c }
          : {
              key: str((c as { key?: unknown }).key),
              label: str((c as { label?: unknown }).label ?? (c as { key?: unknown }).key),
            },
      )
    : page.columns.map((c) => ({ key: c, label: c }));
  const index = named.map((c) => page.columns.indexOf(c.key));
  const numeric = index.map((i) => page.kinds?.[i] === 'number');
  const end = Math.min(page.total, offset + page.rows.length);
  return (
    <>
      {(page.total > size || filter) && (
        <input
          className="genui-filter"
          type="search"
          placeholder="Filter rows"
          aria-label="Filter rows"
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
        />
      )}
      <div className="genui-table-wrap" tabIndex={0}>
        <table>
          <thead>
            <tr>
              {named.map((c, i) => (
                <th
                  key={c.key}
                  className={numeric[i] ? 'num' : undefined}
                  aria-sort={
                    sort?.key === c.key ? (sort.desc ? 'descending' : 'ascending') : undefined
                  }
                >
                  <button
                    onClick={() => {
                      setSort((s) =>
                        s?.key === c.key
                          ? s.desc
                            ? null
                            : { key: c.key, desc: true }
                          : { key: c.key, desc: false },
                      );
                      setOffset(0);
                    }}
                  >
                    {c.label}
                    {sort?.key === c.key &&
                      (sort.desc ? (
                        <ArrowDown size={12} aria-hidden />
                      ) : (
                        <ArrowUp size={12} aria-hidden />
                      ))}
                  </button>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {page.rows.map((r, n) => (
              <tr key={offset + n}>
                {index.map((i, k) => (
                  <td key={k} className={numeric[k] ? 'num' : undefined}>
                    {show(r[i])}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <footer className="genui-pager">
        <span>
          {page.total
            ? `${numberFormat.format(offset + 1)}–${numberFormat.format(end)} of ${numberFormat.format(page.total)}`
            : 'No rows'}
        </span>
        {page.total > size && (
          <span>
            <button
              aria-label="Previous rows"
              disabled={offset === 0}
              onClick={() => setOffset(Math.max(0, offset - size))}
            >
              <ChevronLeft size={16} />
            </button>
            <button
              aria-label="Next rows"
              disabled={end >= page.total}
              onClick={() => setOffset(offset + size)}
            >
              <ChevronRight size={16} />
            </button>
          </span>
        )}
      </footer>
    </>
  );
}

function Loading() {
  return (
    <div className="genui-loading" role="status" aria-label="Loading">
      <LoaderCircle className="spin" size={18} />
    </div>
  );
}

// ---------------- Chart ----------------

const dayMs = 86_400_000;
function dateTicks(min: number, max: number, count: number) {
  const span = max - min;
  const fmt =
    span > 3 * 365 * dayMs
      ? { year: 'numeric' as const }
      : span > 60 * dayMs
        ? { month: 'short' as const, year: '2-digit' as const }
        : span > 2 * dayMs
          ? { month: 'short' as const, day: 'numeric' as const }
          : { hour: '2-digit' as const, minute: '2-digit' as const };
  const f = new Intl.DateTimeFormat(undefined, { ...fmt, timeZone: 'UTC' });
  const n = Math.max(2, count);
  return Array.from({ length: n }, (_, i) => {
    const v = min + (span * i) / (n - 1);
    return { v, label: f.format(v) };
  });
}

function parseX(v: unknown, kind: string | undefined, i: number) {
  if (kind === 'number') return typeof v === 'number' ? v : Number(v);
  if (kind === 'date') return Date.parse(str(v).length === 10 ? `${str(v)}T00:00:00Z` : str(v));
  return i;
}

interface Hover {
  i: number;
  left: number;
  top: number;
}

function Chart({ node }: { node: UiNode }) {
  const handle = str(node.data);
  const type = str(node.type) || 'line';
  const ys = Array.isArray(node.y) ? (node.y as string[]) : [str(node.y)];
  const { ref, width } = useWidth<HTMLDivElement>();
  const [asTable, setAsTable] = useState(false);
  // Ask for about one point per two pixels, in steps, so small resizes don't refetch.
  const points = width ? Math.min(600, Math.max(60, Math.round(width / 100) * 50)) : 0;
  const { page, error } = useData(
    handle,
    points && !asTable ? { chart: type, x: str(node.x), y: ys, points } : null,
  );
  const legend = type !== 'pie' && ys.length > 1;
  return (
    <Card
      title={str(node.title) || undefined}
      actions={
        <button
          className="genui-toggle"
          onClick={() => setAsTable(!asTable)}
          aria-pressed={asTable}
        >
          {asTable ? 'Chart' : 'Table'}
        </button>
      }
    >
      <div ref={ref} className="genui-chart">
        {asTable ? (
          <Table node={{ kind: 'table', data: handle }} />
        ) : error ? (
          <p className="genui-error">{error}</p>
        ) : !page || !width ? (
          <Loading />
        ) : type === 'pie' ? (
          <Pie page={page} width={width} />
        ) : (
          <Plot page={page} width={width} type={type} />
        )}
      </div>
      {!asTable && legend && (
        <ul className="genui-legend">
          {ys.map((y, i) => (
            <li key={y}>
              <i style={{ background: `var(--viz-${(i % 8) + 1})` }} />
              {y}
            </li>
          ))}
        </ul>
      )}
      {!asTable && page?.note && <p className="genui-note">{page.note}</p>}
    </Card>
  );
}

function Plot({ page, width, type }: { page: UiPage; width: number; type: string }) {
  const [hover, setHover] = useState<Hover | null>(null);
  const height = width < 480 ? 200 : 260;
  const series = page.columns.length - 1;
  const bar = type === 'bar';
  const xKind = bar ? 'text' : page.xKind;
  const xs = page.rows.map((r, i) => parseX(r[0], xKind, i));
  const values = page.rows.flatMap((r) =>
    r.slice(1).filter((v): v is number => typeof v === 'number'),
  );
  let lo = Math.min(...values);
  let hi = Math.max(...values);
  if (bar || type === 'area') {
    lo = Math.min(0, lo);
    hi = Math.max(0, hi);
  }
  const ticks = niceTicks(lo, hi, height < 240 ? 4 : 5);
  const [y0, y1] = [ticks[0], ticks[ticks.length - 1]];
  const tickLabels = ticks.map((t) => compactFormat.format(t));
  const left = Math.max(...tickLabels.map((t) => t.length)) * 7 + 12;
  const box = { l: left, r: 10, t: 10, b: 26 };
  const pw = Math.max(10, width - box.l - box.r);
  const ph = height - box.t - box.b;
  const yAt = (v: number) => box.t + ph - ((v - y0) / (y1 - y0 || 1)) * ph;
  const [xmin, xmax] = [Math.min(...xs), Math.max(...xs)];
  const band = pw / Math.max(1, page.rows.length);
  const xAt = (i: number) =>
    bar || xKind === 'text'
      ? box.l + band * (i + 0.5)
      : box.l + ((xs[i] - xmin) / (xmax - xmin || 1)) * pw;
  // X labels: dates and numbers on a scale; categories thinned so they never collide.
  const xLabels: { x: number; label: string }[] = useMemo(() => {
    const n = Math.max(2, Math.floor(pw / 80));
    if (xKind === 'date')
      return dateTicks(xmin, xmax, n).map((t) => ({
        x: box.l + ((t.v - xmin) / (xmax - xmin || 1)) * pw,
        label: t.label,
      }));
    if (xKind === 'number')
      return niceTicks(xmin, xmax, n)
        .filter((v) => v >= xmin && v <= xmax)
        .map((v) => ({
          x: box.l + ((v - xmin) / (xmax - xmin || 1)) * pw,
          label: compactFormat.format(v),
        }));
    const every = Math.ceil(page.rows.length / n);
    return page.rows
      .map((r, i) => ({ x: xAt(i), label: str(r[0]).slice(0, 12), i }))
      .filter((t) => t.i % every === 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page, pw, xKind, xmin, xmax]);
  const paths = Array.from({ length: series }, (_, s) => {
    let d = '';
    let pen = false;
    page.rows.forEach((r, i) => {
      const v = r[s + 1];
      if (typeof v !== 'number') {
        pen = false;
        return;
      }
      d += `${pen ? 'L' : 'M'}${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}`;
      pen = true;
    });
    return d;
  });
  function move(e: ReactPointerEvent<SVGSVGElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const px = e.clientX - rect.left;
    let best = 0;
    for (let i = 1; i < page.rows.length; i++)
      if (Math.abs(xAt(i) - px) < Math.abs(xAt(best) - px)) best = i;
    setHover({ i: best, left: xAt(best), top: e.clientY - rect.top });
  }
  const barW = Math.max(1, (band - 2) / series - (series > 1 ? 2 : 0));
  const zero = yAt(Math.max(y0, Math.min(0, y1)));
  return (
    <div className="genui-plot" style={{ height }}>
      <svg
        width={width}
        height={height}
        role="img"
        aria-label={`${type} chart of ${page.columns.slice(1).join(', ')} by ${page.columns[0]}`}
        onPointerMove={move}
        onPointerDown={move}
        onPointerLeave={() => setHover(null)}
      >
        {ticks.map((t, i) => (
          <g key={t}>
            <line className="grid" x1={box.l} x2={width - box.r} y1={yAt(t)} y2={yAt(t)} />
            <text className="tick" x={box.l - 6} y={yAt(t)} dy="0.32em" textAnchor="end">
              {tickLabels[i]}
            </text>
          </g>
        ))}
        <line className="axis" x1={box.l} x2={width - box.r} y1={zero} y2={zero} />
        {xLabels.map((t, i) => (
          <text
            key={i}
            className="tick"
            x={t.x}
            y={height - 8}
            textAnchor={
              i === 0 && !bar ? 'start' : i === xLabels.length - 1 && !bar ? 'end' : 'middle'
            }
          >
            {t.label}
          </text>
        ))}
        {bar &&
          page.rows.map((r, i) =>
            r.slice(1).map((v, s) => {
              if (typeof v !== 'number') return null;
              const x = box.l + band * i + 1 + s * (barW + 2);
              const top = Math.min(yAt(v), zero);
              const h = Math.max(1, Math.abs(yAt(v) - zero));
              const rr = Math.min(4, barW / 2, h);
              const d =
                v >= 0
                  ? `M${x},${top + h}V${top + rr}Q${x},${top} ${x + rr},${top}H${x + barW - rr}Q${x + barW},${top} ${x + barW},${top + rr}V${top + h}Z`
                  : `M${x},${top}V${top + h - rr}Q${x},${top + h} ${x + rr},${top + h}H${x + barW - rr}Q${x + barW},${top + h} ${x + barW},${top + h - rr}V${top}Z`;
              return (
                <path
                  key={`${i}-${s}`}
                  d={d}
                  fill={`var(--viz-${(s % 8) + 1})`}
                  opacity={hover && hover.i !== i ? 0.55 : 1}
                />
              );
            }),
          )}
        {!bar &&
          paths.map((d, s) => (
            <g key={s}>
              {type === 'area' && d && (
                <path
                  d={`${d}L${xAt(page.rows.length - 1).toFixed(1)},${zero}L${xAt(0).toFixed(1)},${zero}Z`}
                  fill={`var(--viz-${(s % 8) + 1})`}
                  opacity={0.14}
                />
              )}
              {type === 'scatter' ? (
                page.rows.map((r, i) =>
                  typeof r[s + 1] === 'number' ? (
                    <circle
                      key={i}
                      cx={xAt(i)}
                      cy={yAt(r[s + 1] as number)}
                      r={3.5}
                      fill={`var(--viz-${(s % 8) + 1})`}
                      className="dot"
                    />
                  ) : null,
                )
              ) : (
                <path d={d} className="line" stroke={`var(--viz-${(s % 8) + 1})`} />
              )}
            </g>
          ))}
        {hover && !bar && (
          <g>
            <line
              className="crosshair"
              x1={hover.left}
              x2={hover.left}
              y1={box.t}
              y2={box.t + ph}
            />
            {page.rows[hover.i]
              .slice(1)
              .map((v, s) =>
                typeof v === 'number' ? (
                  <circle
                    key={s}
                    cx={hover.left}
                    cy={yAt(v)}
                    r={4.5}
                    fill={`var(--viz-${(s % 8) + 1})`}
                    className="dot"
                  />
                ) : null,
              )}
          </g>
        )}
      </svg>
      {hover && (
        <Tooltip
          left={hover.left}
          top={hover.top}
          width={width}
          title={xKind === 'date' ? dateLabel(page.rows[hover.i][0]) : show(page.rows[hover.i][0])}
          rows={page.columns
            .slice(1)
            .map((c, s) => ({ name: c, value: page.rows[hover.i][s + 1], s }))}
        />
      )}
    </div>
  );
}

function dateLabel(v: unknown) {
  const t = parseX(v, 'date', 0);
  return Number.isFinite(t)
    ? new Intl.DateTimeFormat(undefined, {
        dateStyle: 'medium',
        ...(str(v).length > 10 ? { timeStyle: 'short' } : {}),
        timeZone: 'UTC',
      }).format(t)
    : str(v);
}

function Tooltip({
  left,
  top,
  width,
  title,
  rows,
}: {
  left: number;
  top: number;
  width: number;
  title: string;
  rows: { name: string; value: unknown; s: number }[];
}) {
  // Keep it inside the chart: flip to the left of the pointer past the middle.
  const style =
    left > width / 2
      ? { right: width - left + 12, top: Math.max(0, top - 30) }
      : { left: left + 12, top: Math.max(0, top - 30) };
  return (
    <div className="genui-tooltip" style={style} role="status">
      <strong>{title}</strong>
      {rows.map((r) => (
        <span key={r.name}>
          <i style={{ background: `var(--viz-${(r.s % 8) + 1})` }} />
          {r.name}
          <b>{show(r.value)}</b>
        </span>
      ))}
    </div>
  );
}

function Pie({ page, width }: { page: UiPage; width: number }) {
  const [hover, setHover] = useState<number | null>(null);
  const size = Math.min(width, 220);
  const r = size / 2 - 4;
  const inner = r * 0.58;
  const values = page.rows.map((row) => Math.max(0, typeof row[1] === 'number' ? row[1] : 0));
  const total = values.reduce((a, b) => a + b, 0) || 1;
  const starts = values.reduce<number[]>(
    (acc, v) => [...acc, acc[acc.length - 1] + (v / total) * Math.PI * 2],
    [-Math.PI / 2],
  );
  const arcs = values.map((v, i) => {
    const [a0, a1] = [starts[i], starts[i + 1]];
    const big = a1 - a0 > Math.PI ? 1 : 0;
    const p = (rad: number, a: number) =>
      `${(size / 2 + rad * Math.cos(a)).toFixed(2)},${(size / 2 + rad * Math.sin(a)).toFixed(2)}`;
    const d =
      v >= total
        ? `M${size / 2 - r},${size / 2}a${r},${r} 0 1,0 ${2 * r},0a${r},${r} 0 1,0 ${-2 * r},0M${size / 2 - inner},${size / 2}a${inner},${inner} 0 1,1 ${2 * inner},0a${inner},${inner} 0 1,1 ${-2 * inner},0`
        : `M${p(r, a0)}A${r},${r} 0 ${big},1 ${p(r, a1)}L${p(inner, a1)}A${inner},${inner} 0 ${big},0 ${p(inner, a0)}Z`;
    return { d, i };
  });
  const shown = hover ?? null;
  return (
    <div className="genui-pie">
      <svg
        width={size}
        height={size}
        role="img"
        aria-label={`Pie chart of ${page.columns[1]} by ${page.columns[0]}`}
      >
        {arcs.map((a) => (
          <path
            key={a.i}
            d={a.d}
            fill={`var(--viz-${(a.i % 8) + 1})`}
            className="slice"
            opacity={shown !== null && shown !== a.i ? 0.5 : 1}
            onPointerEnter={() => setHover(a.i)}
            onPointerDown={() => setHover(a.i)}
            onPointerLeave={() => setHover(null)}
          />
        ))}
        <text className="pie-total" x={size / 2} y={size / 2} dy="0.32em" textAnchor="middle">
          {shown === null
            ? compactFormat.format(total)
            : `${Math.round((values[shown] / total) * 100)}%`}
        </text>
      </svg>
      <ul className="genui-legend genui-pie-legend">
        {page.rows.map((row, i) => (
          <li
            key={i}
            className={shown === i ? 'active' : undefined}
            onPointerEnter={() => setHover(i)}
            onPointerLeave={() => setHover(null)}
          >
            <i style={{ background: `var(--viz-${(i % 8) + 1})` }} />
            <span>{str(row[0])}</span>
            <b>{show(row[1])}</b>
            <small>{Math.round((values[i] / total) * 100)}%</small>
          </li>
        ))}
      </ul>
    </div>
  );
}

// ---------------- Form ----------------

interface Field {
  name: string;
  label?: string;
  type?: string;
  options?: (string | { value: string; label?: string })[];
  required?: boolean;
  value?: unknown;
  min?: number;
  max?: number;
  placeholder?: string;
}

function Form({ node, block, sessionId }: { node: UiNode } & Ctx) {
  const provider = useBridge((s) => s.provider);
  const fields = (Array.isArray(node.fields) ? node.fields : []) as Field[];
  const formId = str(node.id);
  const [values, setValues] = useState<Record<string, unknown>>(() =>
    Object.fromEntries(
      fields.map((f) => [f.name, f.value ?? (f.type === 'checkbox' ? false : '')]),
    ),
  );
  const [sentNow, setSentNow] = useState<Record<string, unknown> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const sent = sentNow ?? block.sent?.[formId];
  const uid = useId();
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!provider?.uiSubmit || !sessionId) return;
    setBusy(true);
    setError('');
    try {
      await provider.uiSubmit(sessionId, block.id, formId, values);
      setSentNow(values);
    } catch (err) {
      setError((err instanceof Error ? err.message : String(err)).replace(/^Error: /, ''));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card title={str(node.title) || undefined}>
      <form className="genui-form" onSubmit={(e) => void submit(e)}>
        <fieldset disabled={!!sent || busy}>
          {fields.map((f) => {
            const id = `${uid}-${f.name}`;
            const v = sent ? sent[f.name] : values[f.name];
            const set = (x: unknown) => setValues((s) => ({ ...s, [f.name]: x }));
            const label = (
              <label htmlFor={id}>
                {f.label ?? f.name}
                {f.required ? ' *' : ''}
              </label>
            );
            if (f.type === 'checkbox')
              return (
                <div className="genui-check" key={f.name}>
                  <input
                    id={id}
                    type="checkbox"
                    checked={!!v}
                    onChange={(e) => set(e.target.checked)}
                  />
                  {label}
                </div>
              );
            return (
              <div className="genui-field" key={f.name}>
                {label}
                {f.type === 'textarea' ? (
                  <textarea
                    id={id}
                    rows={3}
                    value={str(v)}
                    required={f.required}
                    placeholder={f.placeholder}
                    onChange={(e) => set(e.target.value)}
                  />
                ) : f.type === 'select' ? (
                  <select
                    id={id}
                    value={str(v)}
                    required={f.required}
                    onChange={(e) => set(e.target.value)}
                  >
                    <option value="">Choose…</option>
                    {(f.options ?? []).map((o) => {
                      const opt = typeof o === 'string' ? { value: o, label: o } : o;
                      return (
                        <option key={opt.value} value={opt.value}>
                          {opt.label ?? opt.value}
                        </option>
                      );
                    })}
                  </select>
                ) : (
                  <input
                    id={id}
                    type={f.type === 'number' ? 'number' : f.type === 'date' ? 'date' : 'text'}
                    value={str(v)}
                    required={f.required}
                    min={f.min}
                    max={f.max}
                    step={f.type === 'number' ? 'any' : undefined}
                    placeholder={f.placeholder}
                    onChange={(e) => set(e.target.value)}
                  />
                )}
              </div>
            );
          })}
        </fieldset>
        {error && (
          <p className="genui-error" role="alert">
            {error}
          </p>
        )}
        {sent ? (
          <p className="genui-sent">
            <Check size={15} /> Sent to the agent
          </p>
        ) : (
          <button className="genui-submit" type="submit" disabled={busy || !provider?.uiSubmit}>
            {busy && <LoaderCircle className="spin" size={15} />}
            {str(node.submit) || 'Send'}
          </button>
        )}
      </form>
    </Card>
  );
}

// ---------------- Diagram and tabs ----------------

function Diagram({ code }: { code: string }) {
  const [svg, setSvg] = useState('');
  const [error, setError] = useState('');
  const id = `mmd${useId().replace(/[^a-zA-Z0-9]/g, '')}`;
  const pref = useBridge((s) => s.theme);
  const light =
    pref === 'light' || (pref === 'system' && !matchMedia('(prefers-color-scheme: dark)').matches);
  useEffect(() => {
    let live = true;
    import('mermaid')
      .then(async ({ default: mermaid }) => {
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: 'strict',
          theme: light ? 'default' : 'dark',
        });
        const out = await mermaid.render(id, code);
        if (live) setSvg(out.svg);
      })
      .catch((e) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [code, id, light]);
  if (error)
    return (
      <>
        <p className="genui-error">This diagram couldn't be drawn.</p>
        <pre className="genui-code">{code}</pre>
      </>
    );
  if (!svg) return <Loading />;
  // Mermaid's strict mode sanitizes the SVG it returns.
  return <div className="genui-diagram" dangerouslySetInnerHTML={{ __html: svg }} />;
}

function Tabs({ tabs, ...ctx }: { tabs: UiNode[] } & Ctx) {
  const [at, setAt] = useState(0);
  const uid = useId();
  const current = tabs[Math.min(at, tabs.length - 1)];
  return (
    <div className="genui-tabs">
      <div role="tablist">
        {tabs.map((t, i) => (
          <button
            key={i}
            role="tab"
            id={`${uid}-tab-${i}`}
            aria-selected={i === at}
            aria-controls={`${uid}-panel`}
            onClick={() => setAt(i)}
          >
            {str(t.label)}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`${uid}-panel`} aria-labelledby={`${uid}-tab-${at}`}>
        {current && <Node node={current} {...ctx} />}
      </div>
    </div>
  );
}
