import { useState, type FormEvent } from 'react';
import {
  Bot,
  ChevronRight,
  Cloud,
  Code,
  ExternalLink,
  Laptop,
  Network,
  Radio,
  ShieldCheck,
  Sparkles,
  Trash2,
  Waypoints,
  Inbox,
  type LucideIcon,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import { validateEndpoint, type ConnectionConfig } from '@bridge/core';
import {
  AgentLinkProvider,
  platformFor,
  platforms,
  splitAddress,
  type Platform,
} from '@bridge/agents';
import { useBridge } from '../lib/store';
import { nativeAvailable } from '../lib/native';
import { acpUnavailable } from '../lib/acp-transport';
import { AgentLinkSetup } from './AgentLinkSetup';

const icons: Record<string, LucideIcon> = {
  'bridge-native': Sparkles,
  hermes: Bot,
  openclaw: Waypoints,
  ollama: Laptop,
  lmstudio: Laptop,
  'openai-compatible': Cloud,
  a2a: Network,
  'muse-code': Code,
  xai: Cloud,
  'meta-model-api': Cloud,
  'grok-bot': Inbox,
  'openai-dots': Inbox,
  'muse-app': Inbox,
};

export function Connections() {
  const s = useBridge();
  const [platform, setPlatform] = useState<Platform>();
  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [token, setToken] = useState('');
  const [model, setModel] = useState('');
  const [cwd, setCwd] = useState('');
  const [command, setCommand] = useState('');
  const [remember, setRemember] = useState(true);
  const [error, setError] = useState('');
  const [editing, setEditing] = useState<string>();

  function pick(next?: Platform, existing?: ConnectionConfig) {
    setPlatform(next);
    setEditing(existing?.id);
    setName(existing?.name ?? next?.name ?? '');
    setAddress(existing ? existing.url + (existing.path ?? '') : (next?.url ?? 'https://'));
    setModel(existing?.model ?? '');
    setCwd(existing?.cwd ?? '');
    setCommand(existing?.command ?? '');
    setToken('');
    setError('');
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!platform?.provider) return;
    setError('');
    try {
      if (platform.provider === 'acp') {
        const blocked = acpUnavailable();
        if (blocked) throw new Error(blocked);
        const folder = cwd.trim();
        if (!/^(\/|[A-Za-z]:[\\/])/.test(folder))
          throw new Error('Enter the full path of the project folder.');
        await s.connect(
          {
            id: editing ?? crypto.randomUUID(),
            name: name.trim() || platform.name,
            provider: 'acp',
            url: '',
            platform: platform.id,
            cwd: folder,
            ...(command.trim() ? { command: command.trim() } : {}),
          },
          '',
          false,
        );
        setPlatform(undefined);
        return;
      }
      const { url, path } = splitAddress(address);
      const origin = validateEndpoint(url).origin;
      if (platform.provider === 'hermes' && path)
        throw new Error('Enter the Hermes gateway origin without a path.');
      await s.connect(
        {
          id: editing ?? crypto.randomUUID(),
          name: name.trim() || platform.name,
          provider: platform.provider,
          url: origin,
          ...(platform.provider === 'hermes' ? {} : { platform: platform.id }),
          ...(path ? { path } : {}),
          ...(model.trim() ? { model: model.trim() } : {}),
        },
        token,
        remember,
      );
      setToken('');
      setPlatform(undefined);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }
  async function local() {
    setToken('');
    await s.connect({
      id: 'local-hermes',
      name: 'Local Hermes',
      provider: 'hermes',
      url: 'http://127.0.0.1',
      local: true,
    });
  }
  async function localNative() {
    setToken('');
    await s.connect({
      id: 'local-native',
      name: 'Bridge Native',
      provider: 'native',
      url: 'http://127.0.0.1:9150',
      local: true,
    });
  }
  const label = (c: ConnectionConfig) => platformFor(c)?.name ?? 'Agent';
  return (
    <>
      <h2>Connections</h2>
      <p className="s-lead">
        Bring agents from any platform into one place. Once connected, they can ask each other for
        help from any conversation, whatever they run on.
      </p>
      {!nativeAvailable && (
        <div className="notice">
          You’re in the browser preview. Launch the Tauri app to use secure connections.
        </div>
      )}
      <button
        className="connection-choice"
        disabled={s.status === 'connecting'}
        onClick={() => void local()}
      >
        <span className="connection-icon">
          <Laptop size={22} />
        </span>
        <span>
          <strong>Connect local Hermes</strong>
          <small>Use the running gateway on this computer</small>
        </span>
        <ChevronRight size={18} />
      </button>
      {nativeAvailable && (
        <button
          className="connection-choice"
          disabled={s.status === 'connecting'}
          onClick={() => void localNative()}
        >
          <span className="connection-icon">
            <Laptop size={22} />
          </span>
          <span>
            <strong>Connect local Bridge Native</strong>
            <small>Use the Bridge Native service on this computer</small>
          </span>
          <ChevronRight size={18} />
        </button>
      )}
      {s.connections.map((c) => {
        const live =
          (s.connectionId === c.id && s.status === 'connected') ||
          Boolean(s.backgroundProfiles[c.id]);
        return (
          <div className="saved-connection" key={c.id} data-live={live}>
            <Radio size={18} />
            <span>
              <strong>{c.name}</strong>
              <small>
                {label(c)} ·{' '}
                {c.local
                  ? c.provider === 'native'
                    ? 'This computer'
                    : 'Local gateway'
                  : c.provider === 'acp'
                    ? (c.cwd ?? '')
                    : c.url + (c.path ?? '')}
                {s.backgroundProfiles[c.id] ? ' · Connected' : ''}
              </small>
            </span>
            {live ? (
              <Button variant="ghost" onClick={() => s.disconnect(c.id)}>
                Disconnect
              </Button>
            ) : (
              <Button variant="ghost" onClick={() => void s.connect(c)}>
                Connect
              </Button>
            )}
            {!c.local && (
              <Button variant="ghost" onClick={() => pick(platformFor(c), c)}>
                Edit
              </Button>
            )}
            <IconButton
              label={`Remove ${c.name}`}
              onClick={() => void s.remove(c.id).catch((e) => setError(String(e)))}
            >
              <Trash2 size={15} />
            </IconButton>
          </div>
        );
      })}

      {s.status === 'connected' && s.provider instanceof AgentLinkProvider && (
        <AgentLinkSetup provider={s.provider} />
      )}

      <h3 className="platform-heading">Add an agent platform</h3>
      <div className="platform-grid">
        {platforms.map((p) => {
          const Icon = icons[p.id] ?? Bot;
          const unavailable = p.desktopOnly && acpUnavailable() ? p.desktopOnly : undefined;
          const available = !!p.provider && !unavailable;
          return (
            <button
              key={p.id}
              className="platform-card"
              data-selected={platform?.id === p.id || undefined}
              disabled={!available}
              title={p.blocker ?? unavailable}
              aria-label={
                available
                  ? `Add ${p.name}`
                  : unavailable
                    ? `${p.name} (desktop app only)`
                    : `${p.name} (coming soon)`
              }
              onClick={() => pick(p)}
            >
              <span className="platform-icon">
                <Icon size={19} />
              </span>
              <span className="platform-copy">
                <strong>{p.name}</strong>
                <small>{p.tagline}</small>
              </span>
              <span className="platform-badge" data-status={p.status}>
                {unavailable
                  ? 'Desktop'
                  : p.status === 'native'
                    ? 'Native'
                    : p.status === 'compatible'
                      ? p.provider === 'link'
                        ? 'Agent Link'
                        : 'Compatible'
                      : 'Soon'}
              </span>
            </button>
          );
        })}
      </div>

      {platform?.provider && (
        <form className="connection-form" onSubmit={(e) => void submit(e)}>
          <div className="platform-form-head">
            <strong>{platform.name}</strong>
            {platform.docs && (
              <a href={platform.docs} target="_blank" rel="noreferrer noopener">
                Docs <ExternalLink size={12} />
              </a>
            )}
          </div>
          {!!platform.setup?.length && (
            <ol className="platform-steps">
              {platform.setup.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          )}
          {platform.note && <div className="notice">{platform.note}</div>}
          <label>
            Connection name
            <input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} required />
          </label>
          {platform.provider === 'acp' && (
            <>
              <label>
                Project folder
                <input
                  value={cwd}
                  onChange={(e) => setCwd(e.target.value)}
                  placeholder="/home/you/projects/my-app"
                  required
                  autoComplete="off"
                />
              </label>
              <label>
                Program path (optional)
                <input
                  value={command}
                  onChange={(e) => setCommand(e.target.value)}
                  placeholder="Leave blank to find muse on PATH, or enter its full path"
                  autoComplete="off"
                />
              </label>
            </>
          )}
          {platform.provider !== 'acp' && (
            <label>
              {platform.provider === 'hermes'
                ? 'Gateway origin'
                : platform.provider === 'link'
                  ? 'Bridge Native address'
                  : 'Address'}
              <input
                value={address}
                onChange={(e) => setAddress(e.target.value)}
                placeholder={
                  platform.provider === 'hermes'
                    ? 'https://hermes.example.com'
                    : platform.provider === 'a2a'
                      ? 'https://agent.example.com'
                      : platform.provider === 'link'
                        ? 'Bridge Native address, such as http://127.0.0.1:9150'
                        : 'https://host.example.com/v1'
                }
                required
                type="url"
              />
            </label>
          )}
          {platform.auth !== 'none' && (
            <label>
              {platform.authLabel ?? 'Session token'}
              <input
                type="password"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                placeholder={
                  platform.auth === 'optional'
                    ? 'Leave blank if the server needs no key'
                    : 'Enter a token, or leave blank to use a saved one'
                }
                autoComplete="off"
              />
            </label>
          )}
          {platform.provider === 'openai' && (
            <label>
              Model (optional)
              <input
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="Only if the server cannot list its models"
              />
            </label>
          )}
          {platform.auth !== 'none' && (
            <label className="checkbox-label">
              <input
                type="checkbox"
                checked={remember}
                onChange={(e) => setRemember(e.target.checked)}
              />
              Remember in the system credential store
            </label>
          )}
          {error && (
            <div className="notice error" role="alert">
              {error}
            </div>
          )}
          <div className="form-actions">
            <Button variant="primary" type="submit" disabled={s.status === 'connecting'}>
              {s.status === 'connecting'
                ? 'Connecting…'
                : platform.provider === 'hermes'
                  ? 'Connect to Hermes'
                  : `Connect ${platform.name}`}
            </Button>
            <Button variant="ghost" type="button" onClick={() => pick(undefined)}>
              Cancel
            </Button>
          </div>
        </form>
      )}
      {!platform && (error || s.error) && (
        <div className="notice error" role="alert">
          {error || s.error}
        </div>
      )}
      <div className="security-note">
        <ShieldCheck size={16} />
        <span>
          Credentials stay in this device’s secure store. Conversations with Hermes stay on Hermes;
          for other platforms Bridge keeps your transcripts on this device only.
        </span>
      </div>
    </>
  );
}
