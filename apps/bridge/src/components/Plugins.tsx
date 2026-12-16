import { useEffect, useMemo, useState } from 'react';
import { Plug, Search, ArrowUpRight, Plus } from 'lucide-react';
import { Button } from '@bridge/ui';
import { WorkspaceDialog } from './WorkspaceDialog';
import { Management } from './Management';
const displayNames: Record<string, string> = {
  'com.notion/mcp': 'Notion',
  'com.stripe/mcp': 'Stripe',
  'io.github.brave/brave-search-mcp-server': 'Brave Search',
  'io.github.microsoft/playwright-mcp': 'Playwright',
};
type Server = {
  name: string;
  title?: string;
  description: string;
  version: string;
  logo?: string;
  websiteUrl?: string;
  repository?: { url: string };
  remotes?: { type: string; url: string }[];
  packages?: {
    registryType: string;
    identifier: string;
    version?: string;
    packageArguments?: { value?: string }[];
    environmentVariables?: { name: string; isRequired?: boolean }[];
  }[];
};
export function Plugins({ onClose }: { onClose: () => void }) {
  const [customRevision, setCustomRevision] = useState(0);
  const [tab, setTab] = useState('featured'),
    [query, setQuery] = useState(''),
    [servers, setServers] = useState<Server[]>([]),
    [error, setError] = useState(''),
    [updated, setUpdated] = useState(''),
    [limit, setLimit] = useState(48),
    [selected, setSelected] = useState<Server>();
  const needsDirectory = tab === 'directory' || Boolean(query);
  useEffect(() => {
    const abort = new AbortController();
    void fetch(needsDirectory ? '/catalog/mcp.json' : '/catalog/featured.json', {
      signal: abort.signal,
    })
      .then((r) => {
        if (!r.ok) throw Error('Unable to load the plugin directory');
        return r.json();
      })
      .then((data) => {
        setServers(data.servers);
        setUpdated(data.updated);
      })
      .catch((e) => {
        if (!abort.signal.aborted) setError(String(e));
      });
    return () => abort.abort();
  }, [needsDirectory]);
  const featured = [
    'io.github.github/github-mcp-server',
    'io.github.microsoft/playwright-mcp',
    'com.notion/mcp',
    'io.github.upstash/context7',
    'io.github.brave/brave-search-mcp-server',
    'io.github.getsentry/sentry-mcp',
    'com.stripe/mcp',
    'app.linear/linear',
  ];
  const filtered = useMemo(
    () =>
      servers.filter((s) =>
        `${s.title ?? ''} ${s.name} ${s.description}`.toLowerCase().includes(query.toLowerCase()),
      ),
    [servers, query],
  );
  const shown =
    tab === 'featured' && !query
      ? featured.flatMap((name) => filtered.filter((s) => s.name === name))
      : filtered;
  const remote = selected?.remotes?.find(
    (r) => r.type === 'streamable-http' && r.url.startsWith('https://') && !r.url.includes('{'),
  );
  const pkg = selected?.packages?.find(
    (p) =>
      (p.registryType === 'npm' || p.registryType === 'pypi') &&
      typeof p.identifier === 'string' &&
      /^[@a-zA-Z0-9][a-zA-Z0-9@/_.-]*$/.test(p.identifier),
  );
  const config = selected
    ? {
        name: selected.name
          .split('/')
          .pop()!
          .replace(/[^a-zA-Z0-9_-]/g, '-'),
        url: remote?.url ?? '',
        command: remote
          ? ''
          : pkg?.registryType === 'npm'
            ? 'npx'
            : pkg?.registryType === 'pypi'
              ? 'uvx'
              : '',
        args: remote
          ? ''
          : pkg
            ? [
                ...(pkg.registryType === 'npm' ? ['-y'] : []),
                `${pkg.identifier}${pkg.version && pkg.version !== 'latest' ? (pkg.registryType === 'npm' ? '@' : '==') + pkg.version : ''}`,
                ...(pkg.packageArguments ?? []).map((a) => a.value ?? ''),
              ].join('\n')
            : '',
        token: '',
        env: Object.fromEntries((pkg?.environmentVariables ?? []).map((v) => [v.name, ''])),
      }
    : undefined;
  return (
    <WorkspaceDialog
      title="Plugins"
      description="Give your agents access to the tools you use."
      onClose={onClose}
    >
      <div className="plugin-toolbar">
        <div className="plugin-tabs" role="tablist" aria-label="Plugin views">
          {['featured', 'directory', 'connected'].map((t) => (
            <button
              key={t}
              role="tab"
              aria-selected={tab === t}
              onClick={() => {
                setTab(t);
                setSelected(undefined);
                setLimit(48);
              }}
            >
              {t === 'directory' ? 'All servers' : t[0].toUpperCase() + t.slice(1)}
            </button>
          ))}
        </div>
        <Button
          onClick={() => {
            setCustomRevision((v) => v + 1);
            setTab('custom');
            setSelected(undefined);
          }}
        >
          <Plus size={17} />
          Custom server
        </Button>
      </div>
      <div className="popup-body">
        {tab === 'connected' || tab === 'custom' || selected ? (
          <>
            {selected && (
              <div className="plugin-install">
                <Button variant="ghost" onClick={() => setSelected(undefined)}>
                  ← Back to directory
                </Button>
                <h3>{selected.title ?? displayNames[selected.name] ?? selected.name}</h3>
                <p>{selected.description}</p>
                <p className="field-hint">Registry ID: {selected.name}</p>
                <p className="field-hint">
                  Review this server’s configuration before adding it. Commands run on your Hermes
                  host. Authentication or additional configuration may be required.
                </p>
                {pkg?.environmentVariables?.length ? (
                  <p>
                    Environment variables required by this package:{' '}
                    {pkg.environmentVariables.map((v) => v.name).join(', ')}. Configure these
                    securely on the Hermes host before use.
                  </p>
                ) : null}
                {(selected.repository?.url ?? selected.websiteUrl)?.startsWith('https://') && (
                  <a
                    href={selected.repository?.url ?? selected.websiteUrl}
                    target="_blank"
                    rel="noreferrer"
                  >
                    Publisher documentation <ArrowUpRight size={15} />
                  </a>
                )}
              </div>
            )}
            <Management
              key={selected?.name ?? `${tab}:${customRevision}`}
              section="mcp"
              autoCreate={tab === 'custom'}
              initialMcp={config}
              logos={Object.fromEntries(
                servers.filter((s) => s.logo).map((s) => [s.name.split('/').pop()!, s.logo!]),
              )}
            />
          </>
        ) : (
          <>
            <label className="plugin-search">
              <Search size={19} />
              <input
                aria-label="Search plugins"
                placeholder="Search tools, services, and servers"
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setLimit(48);
                }}
              />
            </label>
            <p className="directory-caption">
              {tab === 'featured' && !query
                ? 'Featured from the MCP Registry'
                : `${filtered.length.toLocaleString()} servers`}
            </p>
            {error && <p role="alert">{error}</p>}
            {!servers.length && !error && <p>Loading directory…</p>}
            <div className="plugin-grid">
              {shown.slice(0, limit).map((s) => (
                <button className="plugin-card" key={s.name} onClick={() => setSelected(s)}>
                  <span className="plugin-logo">
                    {s.logo ? <img src={s.logo} alt="" loading="lazy" /> : <Plug size={24} />}
                  </span>
                  <span>
                    <strong>{s.title ?? displayNames[s.name] ?? s.name.split('/').pop()}</strong>
                    <p>{s.description}</p>
                  </span>
                  <span className="plugin-add">Add</span>
                </button>
              ))}
            </div>
            {shown.length > limit && (
              <Button onClick={() => setLimit((v) => v + 48)}>Show more servers</Button>
            )}
            {!!servers.length && !shown.length && <p>No servers match your search.</p>}
            {updated && (
              <p className="directory-footer">
                Updated{' '}
                {new Date(updated).toLocaleDateString([], { month: 'short', day: 'numeric' })}
              </p>
            )}
          </>
        )}
      </div>
    </WorkspaceDialog>
  );
}
