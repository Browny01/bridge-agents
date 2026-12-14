import { useEffect, useState, useId } from 'react';
import {
  BridgeNativeProvider,
  type NativeProviderInfo,
  type NativeProviderList,
  type Probe,
} from '@bridge/native';
import { Button } from '@bridge/ui';
import { Group } from './settings-ui';
import { useBridge } from '../lib/store';
import { nativeAvailable } from '../lib/native';
import './providers.css';

function Model({
  label,
  value,
  models,
  change,
}: {
  label: string;
  value: string;
  models: string[];
  change: (v: string) => void;
}) {
  const id = useId();
  return (
    <label>
      {label}
      <input
        list={id}
        value={value}
        onChange={(e) => change(e.target.value)}
        placeholder="Choose or enter a model ID"
      />
      <datalist id={id}>
        {models.map((m) => (
          <option key={m} value={m} />
        ))}
      </datalist>
    </label>
  );
}
type Controls = { client: BridgeNativeProvider; reload: () => Promise<void> };

function DefaultModel({ data, client, reload }: Controls & { data: NativeProviderList }) {
  const slash = data.defaultModel.indexOf('/');
  const [id, setId] = useState(data.defaultModel.slice(0, slash));
  const [model, setModel] = useState(data.defaultModel.slice(slash + 1));
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const current = data.providers.find((p) => p.id === id);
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
      <div className="provider-fields">
        <label>
          Provider
          <select
            value={id}
            onChange={(e) => {
              const p = data.providers.find((p) => p.id === e.target.value)!;
              setId(p.id);
              setModel(p.selected || p.models[0] || '');
            }}
          >
            {data.providers.map((p) => (
              <option key={p.id} value={p.id} disabled={!p.connected}>
                {p.name}
                {!p.connected ? ' · unavailable' : ''}
              </option>
            ))}
          </select>
        </label>
        <Model
          label="Default model ID"
          value={model}
          models={current?.models ?? []}
          change={setModel}
        />
        <div className="provider-actions">
          <small>Current model · {data.defaultModel}</small>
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
        {!current?.connected && <small>Connect a provider below to start chatting.</small>}
        {error && <small role="alert">{error}</small>}
      </div>
    </Group>
  );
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
  // Disabled CLIs are only probed when asked: a probe starts the CLI three times.
  const disabled = cli && p.status === 'disabled';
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
    action: 'save' | 'test' | 'remove' | 'probe' | 'install' | 'copy',
    migrate = false,
  ) {
    setBusy(action);
    setError('');
    setMessage('');
    try {
      if (action === 'copy') {
        await navigator.clipboard.writeText(p.login!);
        setMessage('Command copied');
        return;
      }
      const result = await client.manageProvider(action, {
        id: p.id,
        ...(action === 'save' ? { model, migrate } : {}),
        ...(!cli && !migrate && (action === 'test' || action === 'save') ? { key } : {}),
      });
      if (action === 'test') {
        setModels([...new Set([...p.models, ...(result.models ?? [])])]);
        setMessage('Key accepted. Model access may vary.');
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
  const source =
    p.source === 'environment'
      ? 'Environment key detected'
      : p.source === 'saved'
        ? 'Key saved'
        : p.source === 'missing'
          ? 'No key'
          : p.source;
  return (
    <fieldset disabled={!!busy} className="provider-fields" aria-label={p.name}>
      <div className="provider-actions">
        <strong>{p.name}</strong>
        <small>
          {!cli
            ? source
            : disabled
              ? 'Disabled'
              : `${p.status === 'supported' ? 'Supported' : 'Experimental'} · ${p.enabled ? 'on' : 'off'}`}
        </small>
      </div>
      {cli ? (
        <>
          <small>{p.note}</small>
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
          <small>
            {!probe
              ? disabled
                ? 'Status not checked'
                : 'Checking installation…'
              : probe.installed
                ? [probe.version, probe.auth, probe.compatible ? '' : 'Required flags unavailable']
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
            <code>{p.login}</code>
          )}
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
        <label>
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
      <Model label={p.name + ' model'} models={models} value={model} change={setModel} />
      <div className="provider-actions">
        {!cli && (
          <Button disabled={!key && !p.connected} onClick={() => void submit('test')}>
            Test
          </Button>
        )}
        <Button
          variant="primary"
          disabled={!model.trim() || (!cli && !key && !p.connected)}
          onClick={() => void submit('save')}
        >
          {cli ? 'Save model' : 'Save'}
        </Button>
        {!cli && p.source === 'environment' && (
          <Button onClick={() => void submit('save', true)}>Save to Bridge</Button>
        )}
        {!cli && p.source === 'saved' && (
          <Button variant="ghost" onClick={() => void submit('remove')}>
            Remove
          </Button>
        )}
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
  return (
    <>
      <DefaultModel data={data} client={client} reload={reload} />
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
        description="Sign in from your terminal, then refresh status. Codex is on by default. Enable experimental providers individually."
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
        <p className="s-lead">
          Connect to an up-to-date local Bridge Native runtime in the desktop app to manage
          providers.
        </p>
      )}
    </>
  );
}
