import { useEffect, useRef, useState } from 'react';
import { RefreshCw, Server, SquareTerminal } from 'lucide-react';
import {
  BridgeNativeProvider,
  type NativeProviderInfo,
  type NativeProviderList,
  type Probe,
} from '@bridge/native';
import { Badge, Button } from '@bridge/ui';
import { Group } from './settings-ui';
import { ModelChoice, Picker } from './ModelPicker';
import { ProviderLogo } from './ProviderLogo';
import { useBridge } from '../lib/store';
import { nativeAvailable } from '../lib/native';
import { connectLocalNative } from './Connections';
import './providers.css';

type Controls = { client: BridgeNativeProvider; reload: () => Promise<void> };

/** Providers whose model list Bridge can read: the four API providers and Codex. */
const listable = (p: NativeProviderInfo) =>
  (p.managed && p.kind !== 'cli') || (p.kind === 'cli' && p.id === 'codex');

function DefaultModel({ data, client, reload }: Controls & { data: NativeProviderList }) {
  const slash = data.defaultModel.indexOf('/');
  const [id, setId] = useState(data.defaultModel.slice(0, slash));
  const [model, setModel] = useState(data.defaultModel.slice(slash + 1));
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const current = data.providers.find((p) => p.id === id);
  const active = data.providers.find((p) => p.id === data.defaultModel.slice(0, slash));
  async function save() {
    setBusy(true);
    setError('');
    try {
      await client.manageProvider('setDefault', { id, model });
      await reload();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Group
      title="Default model"
      description="Assistant and agents using the default switch on their next turn."
    >
      <div className="provider-card provider-default">
        <div className="provider-current">
          <ProviderLogo id={active?.id ?? ''} size="lg" />
          <div>
            <strong>{data.defaultModel.slice(slash + 1) || 'No default yet'}</strong>
            <small>
              {active?.name ?? 'Choose a provider'} · Current model · {data.defaultModel}
            </small>
          </div>
        </div>
        <div className="provider-pickers">
          <Picker
            label="Provider"
            icon={Server}
            searchable
            searchPlaceholder="Search providers…"
            placeholder="Choose a provider"
            value={id}
            options={data.providers.map((p) => ({
              id: p.id,
              name: p.name,
              detail: p.connected ? undefined : 'Not connected',
              logo: p.id,
              disabled: !p.connected,
            }))}
            onChange={(next) => {
              const p = data.providers.find((p) => p.id === next)!;
              setId(p.id);
              setModel(p.selected || p.models[0] || '');
            }}
          />
          <ModelChoice
            label="Model"
            placeholder="Choose a model"
            value={model}
            models={current?.models ?? []}
            onChange={setModel}
          />
        </div>
        <div className="provider-actions">
          {!current?.connected ? (
            <small>Connect a provider below to start chatting.</small>
          ) : (
            <small>Agents with their own model keep it.</small>
          )}
          <Button
            variant="primary"
            disabled={
              busy || !current?.connected || !model.trim() || id + '/' + model === data.defaultModel
            }
            onClick={() => void save()}
          >
            Set default
          </Button>
        </div>
        {error && <small role="alert">{error}</small>}
      </div>
    </Group>
  );
}

function status(p: NativeProviderInfo, disabled: boolean) {
  if (p.kind !== 'cli')
    return p.source === 'environment'
      ? 'Environment key detected'
      : p.source === 'saved'
        ? 'Key saved'
        : p.source === 'missing'
          ? 'No key'
          : p.source;
  if (disabled) return 'Disabled';
  return `${p.status === 'supported' ? 'Supported' : 'Experimental'} · ${p.enabled ? 'on' : 'off'}`;
}

function ProviderRow({ p, client, reload }: Controls & { p: NativeProviderInfo }) {
  const cli = p.kind === 'cli';
  const [key, setKey] = useState('');
  const [model, setModel] = useState(p.selected || p.models[0] || '');
  const [models, setModels] = useState(p.models);
  const [probe, setProbe] = useState<Partial<Probe>>();
  const [busy, setBusy] = useState('');
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const [risk, setRisk] = useState(false);
  // After the sign-in command is copied, look for the sign-in every few seconds (for a while),
  // so the card updates by itself.
  const [watching, setWatching] = useState(false);
  // Disabled CLIs are only probed when asked: a probe starts the CLI three times.
  const disabled = cli && p.status === 'disabled';
  const canList = listable(p) && p.connected;
  useEffect(() => setModels(p.models), [p.models]);
  useEffect(() => {
    if (!cli || disabled) return;
    let alive = true;
    void client
      .manageProvider('probe', { id: p.id })
      .then((r) => {
        if (alive) setProbe(r);
      })
      .catch((e) => {
        if (alive) setError(String(e));
      });
    return () => {
      alive = false;
    };
  }, [cli, disabled, p.id, client]);
  useEffect(() => {
    if (!watching) return;
    let alive = true;
    let tries = 0;
    const timer = setInterval(() => {
      if (++tries > 36) return setWatching(false);
      void client
        .manageProvider('probe', { id: p.id })
        .then((r) => {
          if (!alive) return;
          setProbe(r);
          if (r.auth === 'Signed in' || r.auth === 'Saved accounts') {
            setWatching(false);
            setMessage(`Signed in to ${p.name}`);
          }
        })
        .catch(() => {});
    }, 5000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [watching, p.id, p.name, client]);
  // A connected provider whose models were never read: read them once, quietly.
  const listed = useRef(false);
  useEffect(() => {
    if (!canList || p.live || listed.current) return;
    listed.current = true;
    void client
      .manageProvider('models', { id: p.id })
      .then((r) => r.models?.length && setModels(r.models))
      .catch(() => {});
  }, [canList, p.live, p.id, client]);
  async function toggle(enabled: boolean) {
    setBusy('save');
    setError('');
    setMessage('');
    try {
      await client.manageProvider('save', {
        id: p.id,
        enabled,
        ...(enabled && p.warning ? { acknowledged: risk || !!p.acknowledged } : {}),
      });
      await reload();
      setMessage(enabled ? 'Enabled' : 'Disabled');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  }
  async function submit(
    action: 'save' | 'test' | 'remove' | 'probe' | 'install' | 'copy' | 'models',
    migrate = false,
  ) {
    setBusy(action);
    setError('');
    setMessage('');
    try {
      if (action === 'copy') {
        await navigator.clipboard.writeText(p.login!);
        setMessage(
          'Command copied. Paste it in a terminal and sign in; this card updates when it sees you signed in.',
        );
        setWatching(true);
        return;
      }
      const result = await client.manageProvider(action, {
        id: p.id,
        ...(action === 'save' ? { model, migrate } : {}),
        ...(!cli && !migrate && (action === 'test' || action === 'save') ? { key } : {}),
      });
      if (action === 'test') {
        setModels([...new Set([...models, ...(result.models ?? [])])]);
        setMessage('Key accepted. Model access may vary.');
      } else if (action === 'models') {
        setModels(result.models ?? models);
        setMessage(`${result.models?.length ?? 0} models listed by ${p.name}`);
      } else if (action === 'probe' || action === 'install') {
        setProbe(result);
      } else {
        setKey('');
        await reload();
        setMessage(action === 'remove' ? 'Saved key removed' : 'Saved');
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  }
  const tone = p.connected ? 'success' : disabled ? 'neutral' : cli ? 'neutral' : 'warning';
  return (
    <fieldset disabled={!!busy} className="provider-card" aria-label={p.name}>
      <div className="provider-head">
        <ProviderLogo id={p.id} size="lg" />
        <div className="provider-title">
          <strong>{p.name}</strong>
          <small>{status(p, disabled)}</small>
        </div>
        <Badge tone={tone}>
          {p.connected ? 'Connected' : disabled ? 'Unavailable' : cli ? 'Off' : 'Not connected'}
        </Badge>
      </div>
      {cli ? (
        <>
          {p.note && <p className="provider-note">{p.note}</p>}
          {p.warning && !disabled && !p.enabled && (
            <div className="provider-warning" role="note">
              <p>{p.warning}</p>
              {!p.acknowledged && (
                <label>
                  <input
                    type="checkbox"
                    checked={risk}
                    onChange={(e) => setRisk(e.target.checked)}
                  />
                  I understand and accept this risk
                </label>
              )}
            </div>
          )}
          <div className="provider-status">
            <small>
              {!probe
                ? disabled
                  ? 'Status not checked'
                  : 'Checking installation…'
                : probe.installed
                  ? [
                      probe.version,
                      probe.auth,
                      probe.compatible ? '' : 'Required flags unavailable',
                    ]
                      .filter(Boolean)
                      .join(' · ')
                  : 'Not installed'}
            </small>
            {probe?.installed === false ? (
              <>
                <code>{p.install}</code>
                <small>
                  Runs this installer locally. It may update executable links or your shell profile.
                </small>
              </>
            ) : (
              <>
                {probe?.auth === 'Sign in required' && (
                  <small>
                    {watching
                      ? `Waiting for you to sign in to ${p.name}. This card updates by itself.`
                      : `${p.name} is installed but not signed in. Copy the sign-in command, run it once in a terminal, and Bridge notices when it is done.`}
                  </small>
                )}
                <code>{p.login}</code>
              </>
            )}
          </div>
          <div className="provider-actions">
            {probe?.installed === false ? (
              <Button onClick={() => void submit('install')}>Install</Button>
            ) : (
              <Button onClick={() => void submit('copy')}>Copy login command</Button>
            )}
            <Button onClick={() => void submit('probe')}>
              {disabled && !probe ? 'Check status' : 'Refresh status'}
            </Button>
            {!disabled &&
              (p.enabled ? (
                <Button variant="ghost" onClick={() => void toggle(false)}>
                  Disable
                </Button>
              ) : (
                <Button
                  variant="primary"
                  disabled={!!p.warning && !p.acknowledged && !risk}
                  onClick={() => void toggle(true)}
                >
                  Enable
                </Button>
              ))}
          </div>
          {probe?.log && <pre>{probe.log}</pre>}
        </>
      ) : (
        <label className="provider-key">
          API key
          <input
            type="password"
            aria-label={p.name + ' API key'}
            autoComplete="off"
            spellCheck={false}
            placeholder={p.source === 'saved' ? 'Enter a replacement key' : 'Paste API key'}
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
        </label>
      )}
      <div className="provider-model">
        <ModelChoice
          label={p.name + ' model'}
          placeholder="Choose a model"
          models={models}
          value={model}
          onChange={setModel}
        />
        {listable(p) && (
          <Button
            variant="ghost"
            className="provider-refresh"
            disabled={!p.connected && !(p.id === 'openrouter')}
            title={`Read the model list from ${p.name}`}
            onClick={() => void submit('models')}
          >
            <RefreshCw size={14} />
            Refresh models
          </Button>
        )}
      </div>
      <div className="provider-actions">
        {!cli && (
          <Button disabled={!key && !p.connected} onClick={() => void submit('test')}>
            Test
          </Button>
        )}
        {!cli && p.source === 'environment' && (
          <Button onClick={() => void submit('save', true)}>Save to Bridge</Button>
        )}
        {!cli && p.source === 'saved' && (
          <Button variant="ghost" onClick={() => void submit('remove')}>
            Remove
          </Button>
        )}
        <Button
          variant="primary"
          disabled={!model.trim() || (!cli && !key && !p.connected)}
          onClick={() => void submit('save')}
        >
          {cli ? 'Save model' : 'Save'}
        </Button>
      </div>
      {(message || busy) && <small role="status">{busy ? 'Working…' : message}</small>}
      {error && <small role="alert">{error}</small>}
    </fieldset>
  );
}

function LocalProviders({ client }: { client: BridgeNativeProvider }) {
  const [data, setData] = useState<NativeProviderList>();
  const [error, setError] = useState('');
  useEffect(() => {
    let alive = true;
    void client
      .listProviders()
      .then((r) => {
        if (alive) setData(r);
      })
      .catch((e) => {
        if (alive) setError(String(e));
      });
    return () => {
      alive = false;
    };
  }, [client]);
  async function reload() {
    setData(await client.listProviders());
    await useBridge.getState().refresh();
  }
  if (!data) return <p role="status">{error || 'Loading providers…'}</p>;
  const connected = data.providers.filter((p) => p.connected).length;
  return (
    <>
      <p className="s-lead">
        {connected} of {data.providers.length} providers ready. Every agent's model picker lists the
        connected ones.
      </p>
      <DefaultModel key={data.defaultModel} data={data} client={client} reload={reload} />
      <Group
        title="API providers"
        description="Keys stay in your local Native home. Test checks your credentials without generating a reply."
      >
        {data.providers
          .filter((p) => p.managed && p.kind !== 'cli')
          .map((p) => (
            <ProviderRow key={p.id} p={p} client={client} reload={reload} />
          ))}
      </Group>
      <Group
        title="CLI providers"
        description="Bridge checks whether each tool is installed, installs it for you, and notices when you have signed in. Codex is on by default. Enable experimental providers individually."
      >
        {data.providers
          .filter((p) => p.kind === 'cli')
          .map((p) => (
            <ProviderRow key={p.id} p={p} client={client} reload={reload} />
          ))}
      </Group>
    </>
  );
}

/** Shown until a current local Bridge Native runtime is connected: say why, and offer the fix. */
function ProvidersEmpty({ local }: { local: boolean }) {
  const connecting = useBridge((s) => s.status === 'connecting');
  const [title, text, action] = !nativeAvailable
    ? ['Providers are managed in the desktop app', 'Open Bridge on your computer to add API keys.']
    : local
      ? [
          'Bridge Native needs an update',
          'This version of Bridge Native can’t manage providers yet. Update Bridge, then reopen this page.',
        ]
      : [
          'Bridge Native isn’t running',
          'Connect it to add API keys and choose a default model.',
          'Connect Bridge Native',
        ];
  return (
    <div className="s-empty-state" role="status">
      <SquareTerminal size={28} strokeWidth={1.5} aria-hidden="true" />
      <strong>{title}</strong>
      <p>{text}</p>
      {action && (
        <Button variant="primary" disabled={connecting} onClick={() => void connectLocalNative()}>
          {connecting ? 'Connecting…' : action}
        </Button>
      )}
    </div>
  );
}

export function Providers() {
  const client = useBridge((s) => s.provider);
  const local = useBridge(
    (s) =>
      s.status === 'connected' &&
      s.connections.some((c) => c.id === s.connectionId && c.local && c.provider === 'native'),
  );
  return (
    <>
      <h2>Providers</h2>
      {nativeAvailable &&
      local &&
      client instanceof BridgeNativeProvider &&
      client.providerManagement ? (
        <LocalProviders client={client} />
      ) : (
        <ProvidersEmpty local={local} />
      )}
    </>
  );
}
