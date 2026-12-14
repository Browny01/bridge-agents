import { Fragment, useState, type FormEvent } from 'react';
import {
  Bot,
  Cloud,
  ExternalLink,
  Laptop,
  Radio,
  ShieldCheck,
  Trash2,
  type LucideIcon,
} from 'lucide-react';
import { Badge, Button, IconButton } from '@bridge/ui';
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
import { Group } from './settings-ui';
import { BridgeNativeIcon } from './Brand';
import { logoPlatform, logoUrl, platformLogos, type LogoMark } from './platformLogos';

/** Neutral icons for rows without an official mark (see platformLogos.ts). */
const fallbackIcons: Record<string, LucideIcon> = {
  'openai-compatible': Cloud,
};

function Mark({ mark }: { mark: LogoMark }) {
  const url = logoUrl(mark.file);
  const scale = mark.scale ? { scale: String(mark.scale) } : {};
  if (mark.mode !== 'mono')
    return <img className="platform-mark" src={url} alt="" draggable={false} style={scale} />;
  const mask = `url("${url}")`;
  return (
    <span
      className="platform-mark"
      style={{ WebkitMaskImage: mask, maskImage: mask, backgroundColor: mark.color, ...scale }}
    />
  );
}

/**
 * A row's leading tile: the platform's official mark, or a neutral icon when there is none.
 * App icons (Bridge Native, Muse Code) fill the tile edge to edge.
 */
function RowIcon({ platform, fallback }: { platform?: string; fallback: LucideIcon }) {
  if (platform === 'bridge-native')
    return (
      <span className="s-row-icon s-row-icon-logo" data-logo="bridge-native" aria-hidden="true">
        <BridgeNativeIcon />
      </span>
    );
  const marks = platformLogos[platform ?? ''];
  if (marks?.length === 1 && marks[0]!.mode === 'tile')
    return (
      <span className="s-row-icon s-row-icon-logo" data-logo={platform} aria-hidden="true">
        <img src={logoUrl(marks[0]!.file)} alt="" draggable={false} />
      </span>
    );
  if (marks)
    return (
      <span
        className="s-row-icon platform-logo"
        data-logo={platform}
        data-marks={marks.length}
        aria-hidden="true"
      >
        {marks.map((m) => (
          <Mark key={m.file} mark={m} />
        ))}
      </span>
    );
  const Icon = fallbackIcons[platform ?? ''] ?? fallback;
  return (
    <span className="s-row-icon" data-logo="fallback" aria-hidden="true">
      <Icon size={18} strokeWidth={1.5} aria-hidden="true" />
    </span>
  );
}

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
  const included = s.runtimeStatus && s.runtimeStatus !== 'manual';
  const starting = s.runtimeStatus === 'starting';
  const failed = s.runtimeStatus === 'failed';
  async function localNative() {
    if (included && s.runtimeStatus !== 'ready' && !(await s.prepareNative(true))) return;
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
  const form = platform?.provider && (
    <div className="s-row-expand">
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
    </div>
  );
  const busy = s.status === 'connecting';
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
      {s.connections.length > 0 && (
        <Group title="Saved connections">
          {s.connections.map((c) => {
            const live =
              (s.connectionId === c.id && s.status === 'connected') ||
              Boolean(s.backgroundProfiles[c.id]);
            return (
              <Fragment key={c.id}>
                <div className="s-row connection-row" data-live={live}>
                  <RowIcon platform={logoPlatform(c)} fallback={Radio} />
                  <div className="s-row-copy">
                    <span>{c.name}</span>
                    <small>
                      {label(c)} ·{' '}
                      {c.local
                        ? c.provider === 'native'
                          ? 'This computer'
                          : 'Local gateway'
                        : c.provider === 'acp'
                          ? (c.cwd ?? '')
                          : c.url + (c.path ?? '')}
                    </small>
                  </div>
                  <div className="s-row-control">
                    {live && <Badge tone="success">Connected</Badge>}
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
                </div>
                {editing === c.id && form}
              </Fragment>
            );
          })}
        </Group>
      )}
      {s.status === 'connected' && s.provider instanceof AgentLinkProvider && (
        <Group title="Agent Link">
          <AgentLinkSetup provider={s.provider} />
        </Group>
      )}
      <Group title="This computer">
        <div className="s-row">
          <RowIcon platform="hermes" fallback={Laptop} />
          <div className="s-row-copy">
            <span>Local Hermes</span>
            <small>Use the running gateway on this computer</small>
          </div>
          <div className="s-row-control">
            <Button aria-label="Connect local Hermes" disabled={busy} onClick={() => void local()}>
              Connect
            </Button>
          </div>
        </div>
        {nativeAvailable && (
          <div className="s-row">
            <RowIcon platform="bridge-native" fallback={Bot} />
            <div className="s-row-copy">
              <span>Bridge Native{included && ' — Included with Bridge'}</span>
              <small role="status">
                {starting
                  ? 'Starting Bridge Native…'
                  : failed
                    ? s.runtimeError
                    : s.runtimeStatus === 'ready'
                      ? 'Ready on this computer'
                      : included
                        ? 'Starts when you connect'
                        : 'Run bridge serve on this computer, then connect.'}
              </small>
              <small>
                Configure a model provider before your first request. For the default agent, set
                OPENROUTER_API_KEY in ~/.bridge-native/env and restart Bridge Native.
              </small>
            </div>
            <div className="s-row-control">
              <Button
                aria-label="Connect local Bridge Native"
                disabled={busy || starting}
                onClick={() => void localNative()}
              >
                {failed ? 'Retry' : 'Connect'}
              </Button>
            </div>
          </div>
        )}
      </Group>
      <Group title="Add an agent platform">
        {platforms.map((p) => {
          const unavailable = p.desktopOnly && acpUnavailable() ? p.desktopOnly : undefined;
          const available = !!p.provider && !unavailable;
          const selected = platform?.id === p.id && !editing;
          return (
            <Fragment key={p.id}>
              <div className="s-row platform-row" data-selected={selected || undefined}>
                <RowIcon platform={p.id} fallback={Bot} />
                <div className="s-row-copy">
                  <span>{p.name}</span>
                  <small>{p.tagline}</small>
                </div>
                <div className="s-row-control">
                  {available && (
                    <span className="platform-badge" data-status={p.status}>
                      {p.status === 'native'
                        ? 'Native'
                        : p.status === 'compatible'
                          ? p.provider === 'link'
                            ? 'Agent Link'
                            : 'Compatible'
                          : 'Soon'}
                    </span>
                  )}
                  {/* Unavailable platforms say why on the (disabled) button itself. */}
                  <Button
                    disabled={!available}
                    title={p.blocker ?? unavailable}
                    aria-label={
                      available
                        ? `Add ${p.name}`
                        : unavailable
                          ? `${p.name} (desktop app only)`
                          : `${p.name} (coming soon)`
                    }
                    aria-expanded={available ? selected : undefined}
                    onClick={() => pick(p)}
                  >
                    {available ? 'Connect' : unavailable ? 'Desktop app only' : 'Coming soon'}
                  </Button>
                </div>
              </div>
              {selected && form}
            </Fragment>
          );
        })}
      </Group>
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
