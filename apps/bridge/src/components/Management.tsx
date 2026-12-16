import { useEffect, useState } from 'react';
import {
  RefreshCw,
  Play,
  Pause,
  Trash2,
  Plus,
  Check,
  Shield,
  Plug,
  Gauge,
  Bot,
  Clock3,
} from 'lucide-react';
import { Badge, Button, Chip } from '@bridge/ui';
import { Group, RowMenu } from './settings-ui';
import { Picker } from './ModelPicker';
import { Diagnostics } from './Diagnostics';
import { WorkspaceDialog } from './WorkspaceDialog';
import { McpEditor } from './McpEditor';
import { RoutineEditor } from './RoutineEditor';
import { NativeMemory } from './NativeMemory';
import { useBridge } from '../lib/store';
type Row = Record<string, unknown>;
const rows = (v: unknown): Row[] => (Array.isArray(v) ? (v as Row[]) : []);
/**
 * Skills carry no category yet, so group by name keywords (first match wins). ponytail: swap for
 * the runtime's own category once `skills.list` returns one.
 */
const skillGroups: [string, RegExp][] = [
  [
    'System',
    /imessage|find-?my|computer|desktop|screen|apple|macos|shell|terminal|file|calendar|reminder/i,
  ],
  ['Dev', /git|code|dev|debug|test|review|deploy|docker|sql|lint|build|api\b/i],
  ['Web', /web|browser|search|scrap|http|url|research|news/i],
  ['Finance', /financ|stock|crypto|invoice|bank|trad|price|market/i],
];
const groupOf = (r: Row) =>
  typeof r.category === 'string' && r.category
    ? r.category
    : (skillGroups.find(([, re]) => re.test(String(r.name)))?.[0] ?? 'Other');
/** Skills that reach outside the sandbox: flagged so they aren't toggled by accident. */
const sensitive = /imessage|find-?my|computer|desktop|screen|keychain|password|ssh/i;
/** Example routines that prefill the editor. Hermes expects cron; Bridge Native reads plain English. */
const routineExamples = (native: boolean) => [
  {
    label: 'Summarise my inbox every weekday at 8am',
    name: 'Inbox summary',
    schedule: native ? 'every weekday at 8am' : '0 8 * * 1-5',
    prompt: 'Summarise my unread email and flag anything that needs a reply today.',
  },
  {
    label: 'Weekly report every Friday at 5pm',
    name: 'Weekly report',
    schedule: native ? 'every friday at 5pm' : '0 17 * * 5',
    prompt: 'Write a short report of what got done this week and what is planned for next week.',
  },
  {
    label: 'Check my site is up every hour',
    name: 'Site check',
    schedule: native ? 'every hour' : '0 * * * *',
    prompt: 'Check that my website loads and tell me if it is down or slow.',
  },
];
export function Management({
  section,
  initialMcp,
  autoCreate = false,
  logos = {},
}: {
  section: string;
  autoCreate?: boolean;
  logos?: Record<string, string>;
  initialMcp?: {
    name: string;
    url: string;
    command: string;
    args: string;
    token: string;
    env?: Record<string, string>;
  };
}) {
  const provider = useBridge((s) => s.provider),
    profile = useBridge((s) => s.profile),
    profiles = useBridge((s) => s.profiles);
  const [data, setData] = useState<Row>({}),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false),
    [notice, setNotice] = useState('');
  const [selected, setSelected] = useState('memory'),
    [memory, setMemory] = useState(''),
    [baseline, setBaseline] = useState(''),
    [memoryPath, setMemoryPath] = useState('');
  const [creatingRoutine, setCreatingRoutine] = useState(false);
  const [routineSeed, setRoutineSeed] = useState<{
    name: string;
    schedule: string;
    prompt: string;
  }>();
  const [mcpOpen, setMcpOpen] = useState(Boolean(initialMcp) || autoCreate);
  const [mcp, setMcp] = useState(
    initialMcp ?? { name: '', url: '', command: '', args: '', token: '' },
  );
  const [transport, setTransport] = useState(initialMcp?.command ? 'local' : 'remote');
  const [environment, setEnvironment] = useState<Record<string, string>>(initialMcp?.env ?? {});
  const [search, setSearch] = useState('');
  const [editingRoutine, setEditingRoutine] = useState<string>();
  const [editingMcp, setEditingMcp] = useState<Row>();
  const [runs, setRuns] = useState<Row[]>([]);
  const [cap, setCap] = useState<Row>({});
  const [onlyEnabled, setOnlyEnabled] = useState(false);
  const [tested, setTested] = useState<Record<string, { at: number; ok: boolean }>>({});
  async function load() {
    if (!provider?.management) return;
    setBusy(true);
    setError('');
    try {
      const r = await provider.management.read(section, profile);
      setData(r);
      if (section === 'capabilities') setCap(r);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    let current = true;
    setData({});
    setError('');
    setNotice('');
    if (!provider?.management) return;
    setBusy(true);
    void provider.management
      .read(section, profile)
      .then((r) => {
        if (current) {
          setData(r);
          if (section === 'capabilities') setCap(r);
        }
      })
      .catch((e) => {
        if (current) setError(String(e));
      })
      .finally(() => {
        if (current) setBusy(false);
      });
    return () => {
      current = false;
    };
  }, [section, profile, provider]);
  async function act(action: string, params: Row) {
    if (!provider?.management) return;
    setBusy(true);
    setError('');
    try {
      const r = await provider.management.write(action, profile, params);
      if (r.error || r.success === false || r.ok === false)
        throw Error(String(r.error ?? 'The operation was refused'));
      setNotice(action === 'mcp.test' ? `${rows(r.tools).length} tools available.` : 'Saved.');
      await load();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }
  async function readMemory() {
    if (!provider?.management) return;
    setBusy(true);
    setError('');
    try {
      const r = await provider.management.read('memory.file', profile, { kind: selected });
      setMemory(String(r.text ?? ''));
      setBaseline(String(r.text ?? ''));
      setMemoryPath(String(r.path ?? ''));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function saveMemory() {
    if (!provider?.management) return;
    try {
      const r = await provider.management.read('memory.file', profile, { kind: selected });
      if (String(r.text ?? '') !== baseline)
        throw Error('Memory changed on Hermes. Reload before saving.');
      if (await act('memory.save', { path: memoryPath, content: memory })) setBaseline(memory);
    } catch (e) {
      setError(String(e));
    }
  }
  if (!provider?.management)
    return (
      <div className="management-empty">
        <Shield />
        <h2>Connect an agent</h2>
        <p>Management is available when a supported Hermes connection is active.</p>
      </div>
    );
  const toggle = (key: string, name: string) =>
    setCap((c) => ({
      ...c,
      [key]: rows(c[key]).map((row) =>
        row.name === name ? { ...row, enabled: !row.enabled } : row,
      ),
    }));
  return (
    <section className="management">
      {editingMcp && (
        <McpEditor
          server={editingMcp}
          servers={rows(data.servers)}
          onClose={() => setEditingMcp(undefined)}
          onSaved={() => void load()}
        />
      )}
      {(editingRoutine || creatingRoutine) && (
        <RoutineEditor
          advanced={data.native === true}
          id={editingRoutine}
          initial={routineSeed}
          onClose={() => {
            setEditingRoutine(undefined);
            setCreatingRoutine(false);
            setRoutineSeed(undefined);
          }}
          onSaved={() => void load()}
        />
      )}
      <div className="management-heading">
        <div>
          <h2>
            {{
              capabilities: 'Skills & tools',
              mcp: 'MCP servers',
              memory: 'Memory',
              tasks: 'Routines & tasks',
              usage: 'Usage',
              logs: 'Diagnostics',
            }[section] ?? section}
          </h2>
        </div>
        <Button onClick={() => void load()} disabled={busy}>
          <RefreshCw size={15} />
          Refresh
        </Button>
      </div>
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          <Check size={15} /> {notice}
        </p>
      )}
      {busy && (
        <p className="working" role="status">
          Loading…
        </p>
      )}
      {section === 'capabilities' && (
        <>
          <input
            type="search"
            className="management-search"
            aria-label="Search skills and tools"
            placeholder="Search skills and tools"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <div className="segmented" role="group" aria-label="Show">
            {(
              [
                ['All', false],
                [
                  `Enabled (${[...rows(cap.skills), ...rows(cap.toolsets)].filter((r) => r.enabled !== false).length})`,
                  true,
                ],
              ] as const
            ).map(([label, only]) => (
              <button
                key={label}
                type="button"
                aria-pressed={onlyEnabled === only}
                onClick={() => setOnlyEnabled(only)}
              >
                {label}
              </button>
            ))}
          </div>
          {['skills', 'toolsets'].map((key) => {
            const list = rows(cap[key]).filter(
              (r) =>
                String(r.name).toLowerCase().includes(search.toLowerCase()) &&
                (!onlyEnabled || r.enabled !== false),
            );
            const names = key === 'skills' ? [...new Set(list.map(groupOf))].sort() : [''];
            return (
              <div key={key}>
                <h3>{key === 'skills' ? 'Skills' : 'Toolsets'}</h3>
                {names.map((group) => (
                  <section key={group}>
                    {group && <h4 className="management-group">{group}</h4>}
                    {list
                      .filter((r) => !group || groupOf(r) === group)
                      .map((r) => (
                        <label className="management-toggle" key={String(r.name)}>
                          <span>
                            <strong>
                              {String(r.label ?? r.name)}
                              {sensitive.test(String(r.name)) && (
                                <Badge tone="warning">Sensitive access</Badge>
                              )}
                            </strong>
                            <small>{String(r.description ?? '')}</small>
                          </span>
                          <input
                            type="checkbox"
                            checked={r.enabled !== false}
                            onChange={() => toggle(key, String(r.name))}
                          />
                        </label>
                      ))}
                  </section>
                ))}
              </div>
            );
          })}
          <Button
            variant="primary"
            disabled={busy}
            onClick={() =>
              void act('capabilities.save', {
                disabled_skills: rows(cap.skills)
                  .filter((r) => r.enabled === false)
                  .map((r) => r.name),
                enabled_toolsets: rows(cap.toolsets)
                  .filter((r) => r.enabled !== false)
                  .map((r) => r.name),
              })
            }
          >
            Save enabled capabilities
          </Button>
        </>
      )}
      {section === 'mcp' && (
        <>
          {!rows(data.servers).length && !busy && (
            <p>No MCP servers connected to this agent yet.</p>
          )}
          {(['Enabled', 'Disabled'] as const).map((label) => {
            const group = rows(data.servers).filter(
              (r) => (r.enabled === false) === (label === 'Disabled'),
            );
            return (
              group.length > 0 && (
                <section key={label}>
                  <h3>
                    {label} ({group.length})
                  </h3>
                  {group.map((r) => {
                    const name = String(r.name);
                    const on = r.enabled !== false;
                    const last = tested[name];
                    const address = String(r.url ?? r.command ?? 'Configured server');
                    return (
                      <div className="management-row mcp-connected-row" key={name}>
                        <span className="plugin-logo">
                          {logos[name] ? <img src={logos[name]} alt="" /> : <Plug size={24} />}
                        </span>
                        <div className="mcp-copy">
                          <strong>{name}</strong>
                          <p className="mcp-status">
                            <i
                              className="status-dot"
                              data-state={!on ? 'off' : last?.ok === false ? 'error' : 'on'}
                              aria-hidden="true"
                            />
                            {!on
                              ? 'Disabled'
                              : last
                                ? last.ok
                                  ? `Tested ${new Date(last.at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`
                                  : 'Last test failed'
                                : 'Enabled · not tested yet'}
                          </p>
                          <p className="mcp-url" title={address}>
                            {address}
                          </p>
                        </div>
                        <input
                          type="checkbox"
                          className="switch"
                          aria-label={`${on ? 'Disable' : 'Enable'} ${name}`}
                          checked={on}
                          disabled={busy}
                          onChange={() =>
                            void act('capabilities.save', {
                              enabled_mcp_servers: rows(data.servers)
                                .filter((server) =>
                                  server.name === r.name
                                    ? server.enabled === false
                                    : server.enabled !== false,
                                )
                                .map((server) => server.name),
                            })
                          }
                        />
                        <RowMenu
                          label={`More actions for ${name}`}
                          items={[
                            { label: 'Edit', onSelect: () => setEditingMcp(r) },
                            {
                              label: 'Test connection',
                              disabled: busy,
                              onSelect: () =>
                                void act('mcp.test', { name: r.name }).then((ok) =>
                                  setTested((t) => ({
                                    ...t,
                                    [name]: { at: Date.now(), ok: !!ok },
                                  })),
                                ),
                            },
                            {
                              label: 'Remove',
                              danger: true,
                              disabled: busy,
                              onSelect: () => {
                                if (confirm(`Remove MCP server ${name}?`))
                                  void act('mcp.remove', { name: r.name });
                              },
                            },
                          ]}
                        />
                      </div>
                    );
                  })}
                </section>
              )
            );
          })}
          <Button onClick={() => setMcpOpen(true)}>
            <Plus size={17} />
            Add MCP server
          </Button>
          {mcpOpen && (
            <WorkspaceDialog
              compact
              title="Add MCP server"
              description="Connect a tool or service to this bot."
              onClose={() => setMcpOpen(false)}
            >
              <div className="popup-body editor-body">
                {error && (
                  <p role="alert" className="notice error">
                    {error}
                  </p>
                )}
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    void act('mcp.add', {
                      name: mcp.name,
                      ...(mcp.token ? { bearer_token: mcp.token } : {}),
                      config:
                        transport === 'remote'
                          ? { url: mcp.url }
                          : {
                              command: mcp.command,
                              args: mcp.args.split('\n').filter(Boolean),
                              ...(Object.keys(environment).length ? { env: environment } : {}),
                            },
                    }).then((saved) => {
                      if (saved) setMcpOpen(false);
                    });
                  }}
                >
                  <div
                    className="plugin-tabs transport-tabs"
                    role="group"
                    aria-label="Connection type"
                  >
                    <button
                      type="button"
                      aria-pressed={transport === 'remote'}
                      onClick={() => setTransport('remote')}
                    >
                      Remote URL
                    </button>
                    <button
                      type="button"
                      aria-pressed={transport === 'local'}
                      onClick={() => setTransport('local')}
                    >
                      Local command
                    </button>
                  </div>
                  {(['name', 'url', 'command', 'args'] as const)
                    .filter(
                      (key) =>
                        key === 'name' || (transport === 'remote' ? key === 'url' : key !== 'url'),
                    )
                    .map((key) => (
                      <label key={key}>
                        {
                          {
                            name: 'Name',
                            url: 'HTTP URL',
                            command: 'Local command (stdio)',
                            args: 'Arguments (one per line)',
                          }[key]
                        }
                        {key === 'args' ? (
                          <textarea
                            value={mcp[key]}
                            onChange={(e) => setMcp({ ...mcp, [key]: e.target.value })}
                          />
                        ) : (
                          <input
                            value={mcp[key]}
                            onChange={(e) => setMcp({ ...mcp, [key]: e.target.value })}
                            required
                            type={key === 'url' ? 'url' : 'text'}
                          />
                        )}
                      </label>
                    ))}
                  {(transport === 'local' ? Object.entries(environment) : []).map(
                    ([name, value]) => (
                      <label key={name}>
                        {name}
                        <input
                          type="password"
                          autoComplete="off"
                          value={value}
                          onChange={(e) =>
                            setEnvironment({ ...environment, [name]: e.target.value })
                          }
                        />
                      </label>
                    ),
                  )}
                  <label>
                    Bearer token (optional)
                    <input
                      type="password"
                      autoComplete="off"
                      value={mcp.token}
                      onChange={(e) => setMcp({ ...mcp, token: e.target.value })}
                    />
                  </label>
                  <footer>
                    <Button onClick={() => setMcpOpen(false)}>Cancel</Button>
                    <Button
                      variant="primary"
                      type="submit"
                      disabled={
                        busy || !mcp.name || !(transport === 'remote' ? mcp.url : mcp.command)
                      }
                    >
                      <Plus size={15} />
                      Add server
                    </Button>
                  </footer>
                </form>
              </div>
            </WorkspaceDialog>
          )}
          <p className="field-hint">
            Server commands run on your Hermes host. Only add servers you trust. OAuth and
            credential provisioning remain subject to the host’s authentication requirements.
          </p>
        </>
      )}
      {section === 'memory' && data.native === true && <NativeMemory data={data} reload={load} />}
      {section === 'memory' && Object.keys(data).length > 0 && data.native !== true && (
        <>
          <p>
            Active provider: <strong>{String(data.active || 'Built-in')}</strong>
          </p>
          <label>
            Memory file
            <select
              value={selected}
              onChange={(e) => {
                setSelected(e.target.value);
                setMemoryPath('');
              }}
            >
              <option value="memory">Agent memory</option>
              <option value="user">User memory</option>
            </select>
          </label>
          <Button onClick={() => void readMemory()} disabled={busy}>
            Open memory
          </Button>
          {memoryPath && (
            <>
              <textarea
                className="memory-editor"
                aria-label="Memory contents"
                rows={16}
                value={memory}
                onChange={(e) => setMemory(e.target.value)}
              />
              <Button
                variant="primary"
                disabled={busy || memory === baseline}
                onClick={() => void saveMemory()}
              >
                Save memory
              </Button>
            </>
          )}
          <h3>Memory providers</h3>
          {rows(data.providers).map((r) => (
            <div className="management-row" key={String(r.name)}>
              <span>
                {String(r.label ?? r.name)} · {String(r.status ?? '')}
              </span>
              <Button
                disabled={busy || r.available === false}
                onClick={() => void act('memory.provider', { provider: r.name })}
              >
                Use provider
              </Button>
            </div>
          ))}
        </>
      )}
      {section === 'tasks' && (
        <>
          {rows(data.jobs).map((r) => (
            <div className="task-row" key={String(r.job_id ?? r.id)}>
              <div>
                <strong>{String(r.name || r.job_id || r.id)}</strong>
                <p>
                  {typeof r.schedule === 'string'
                    ? r.schedule
                    : String((r.schedule as Row)?.display ?? (r.schedule as Row)?.expr ?? '')}{' '}
                  ·{' '}
                  {String(
                    r.state ?? r.last_status ?? (r.enabled === false ? 'Paused' : 'Scheduled'),
                  )}
                </p>
                {r.next_run_at ? <small>Next: {String(r.next_run_at)}</small> : null}
                {r.last_error ? <p className="error">{String(r.last_error)}</p> : null}
              </div>
              <div className="row-actions">
                <Button
                  disabled={busy}
                  aria-label={r.enabled === false ? 'Resume routine' : 'Pause routine'}
                  onClick={() =>
                    void act(r.enabled === false ? 'tasks.resume' : 'tasks.pause', {
                      id: r.job_id ?? r.id,
                    })
                  }
                >
                  {r.enabled === false ? <Play size={14} /> : <Pause size={14} />}
                </Button>
                <Button
                  disabled={busy}
                  onClick={() => {
                    if (confirm('Run this routine now?'))
                      void act('tasks.trigger', { id: r.job_id ?? r.id });
                  }}
                >
                  Run now
                </Button>
                <Button
                  disabled={busy}
                  onClick={() => void act('tasks.cancel', { id: r.job_id ?? r.id })}
                >
                  Cancel run
                </Button>
                <Button onClick={() => setEditingRoutine(String(r.job_id ?? r.id))}>Edit</Button>
                <Button
                  disabled={busy}
                  onClick={async () => {
                    setError('');
                    try {
                      const result = await provider.management!.read('runs', profile, {
                        id: r.job_id ?? r.id,
                      });
                      setRuns(rows(result.runs));
                      setNotice('Loaded execution history.');
                    } catch (e) {
                      setError(String(e));
                    }
                  }}
                >
                  History
                </Button>
                <Button
                  disabled={busy}
                  onClick={() => {
                    if (confirm('Delete this routine?'))
                      void act('tasks.delete', { id: r.job_id ?? r.id });
                  }}
                >
                  <Trash2 size={14} />
                </Button>
              </div>
            </div>
          ))}
          {!rows(data.jobs).length && !busy && (
            <div className="routine-empty-card routine-empty-page">
              <Clock3 size={22} />
              <strong>No routines yet</strong>
              <span>
                Routines run on their own. Create one here, ask your agent in chat, or start from an
                example.
              </span>
              <div className="routine-examples">
                {routineExamples(data.native === true).map((example) => (
                  <Chip
                    key={example.label}
                    onClick={() => {
                      setRoutineSeed(example);
                      setCreatingRoutine(true);
                    }}
                  >
                    {example.label}
                  </Chip>
                ))}
              </div>
            </div>
          )}
          {runs.length > 0 && (
            <section>
              <h3>Execution history</h3>
              {runs.map((run, i) => (
                <div className="management-row" key={i}>
                  <strong>{String(run.status ?? run.state ?? 'Run')}</strong>
                  <span>{String(run.started_at ?? run.timestamp ?? '')}</span>
                  <p>{String(run.error ?? run.summary ?? run.output_preview ?? '')}</p>
                </div>
              ))}
            </section>
          )}
          <Button onClick={() => setCreatingRoutine(true)}>
            <Plus size={17} />
            Create routine
          </Button>
        </>
      )}
      {section === 'usage' &&
        (data.available === false ? (
          <div className="s-empty-state">
            <Gauge size={28} strokeWidth={1.5} aria-hidden="true" />
            <strong>Usage isn’t available for this provider yet</strong>
            <p>
              Hermes doesn’t report usage for this agent’s account or provider. Check the provider’s
              own dashboard for plan limits and spend.
            </p>
          </div>
        ) : (
          <Group title={String(data.plan_name ?? 'Provider usage')}>
            {([data.plan_bar, data.topup_bar].filter(Boolean) as Row[]).map((r, i) => (
              <div className="s-row usage-row" key={i}>
                <div className="s-row-copy">
                  <span>{String(r.kind)}</span>
                  <small>
                    {String(r.remaining_display ?? '')} remaining of {String(r.total_display ?? '')}
                  </small>
                </div>
                <progress
                  max={1}
                  value={Number(r.fill_fraction ?? 0)}
                  aria-label={`${String(r.kind)} remaining`}
                />
              </div>
            ))}
          </Group>
        ))}
      {section === 'logs' && (
        <Diagnostics
          text={(Array.isArray(data.lines)
            ? data.lines.map(String).join('\n')
            : String(data.content ?? 'No log entries.')
          ).replace(
            /(bearer\s+|(?:api[_-]?key|token|password|secret)\s*[=:]\s*)[^\s,;]+/gi,
            '$1[redacted]',
          )}
        />
      )}
    </section>
  );
}
