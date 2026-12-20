import { Fragment, useState, type FormEvent, type ReactNode } from 'react';
import { Bot, Cloud, ExternalLink, Radio, ShieldCheck, type LucideIcon } from 'lucide-react';
import { Badge, Button } from '@bridge/ui';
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
import { Group, RowMenu } from './settings-ui';
import { BridgeNativeIcon } from './Brand';
import { logoPlatform, logoUrl, platformLogos, savedConnectionLabel } from './platformLogos';
import { Mark } from './ProviderLogo';

/** Neutral icons for rows without an official mark (see platformLogos.ts). */
const fallbackIcons: Record<string, LucideIcon> = {
  'openai-compatible': Cloud,
};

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

/** Connect (starting if needed) the Bridge Native runtime on this computer. */
export async function connectLocalNative() {
  const s = useBridge.getState();
  const included = s.runtimeStatus && s.runtimeStatus !== 'manual';
  if (included && s.runtimeStatus !== 'ready' && !(await s.prepareNative(true))) return;
  await s.connect({
    id: 'local-native',
    name: 'Bridge Native',
    provider: 'native',
    url: 'http://127.0.0.1:9150',
    local: true,
  });
}

/**
 * Connect (starting if needed) one Agent Link platform through the Bridge Native on this computer.
 * Nothing to type: the app already holds that runtime's credentials.
 */
export async function connectLocalLink(platform: Platform) {
  const s = useBridge.getState();
  const included = s.runtimeStatus && s.runtimeStatus !== 'manual';
  if (included && s.runtimeStatus !== 'ready' && !(await s.prepareNative(true))) return;
  await s.connect({
    id: `local-link-${platform.id}`,
    name: platform.name,
    provider: 'link',
    url: 'http://127.0.0.1:9150',
    local: true,
    platform: platform.id,
  });
}

type ConnState = 'connected' | 'available' | 'disconnected';
const stateLabel: Record<ConnState, string> = {
  connected: 'Connected',
  available: 'Available',
  disconnected: 'Disconnected',
};

/** One connection: icon, name, single-line address (click to copy), status and one primary action. */
function ConnectionRow({
  icon,
  name,
  kind,
  address,
  state,
  note,
  primary,
  menu,
  nested,
}: {
  icon: ReactNode;
  name: string;
  kind: string;
  address?: string;
  state: ConnState;
  note?: ReactNode;
  primary?: { label: string; aria: string; disabled?: boolean; run: () => void };
  menu: { label: string; onSelect: () => void; danger?: boolean }[];
  /** A saved connection shown under its platform. */
  nested?: boolean;
}) {
  const [copied, setCopied] = useState(false);
  return (
    <div
      className="s-row connection-row"
      data-live={state === 'connected'}
      data-nested={nested || undefined}
    >
      {icon}
      <div className="s-row-copy">
        <span>{name}</span>
        <small className="conn-meta">
          <span>{address ? `${kind} · ` : kind}</span>
          {address && (
            <button
              type="button"
              className="conn-url"
              title={copied ? 'Copied' : `${address} (click to copy)`}
              onClick={() => {
                void navigator.clipboard?.writeText(address);
                setCopied(true);
                setTimeout(() => setCopied(false), 1200);
              }}
            >
              {copied ? 'Copied' : address}
            </button>
          )}
        </small>
        {note}
      </div>
      <div className="s-row-control">
        <Badge tone={state === 'connected' ? 'success' : 'neutral'}>{stateLabel[state]}</Badge>
        {primary && (
          <Button aria-label={primary.aria} disabled={primary.disabled} onClick={primary.run}>
            {primary.label}
          </Button>
        )}
        {menu.length > 0 && <RowMenu label={`More actions for ${name}`} items={menu} />}
      </div>
    </div>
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
  const starting = s.runtimeStatus === 'starting';
  const failed = s.runtimeStatus === 'failed';
  async function localNative() {
    setToken('');
    await connectLocalNative();
  }
  /** Agent Link platforms on the desktop app: guided setup, no address or token to type. */
  const guided = (p: Platform) => p.provider === 'link' && nativeAvailable;
  async function openGuide(p: Platform, id = `local-link-${p.id}`) {
    setError('');
    setEditing(undefined);
    setPlatform(p);
    const ready =
      s.connectionId === id &&
      s.status === 'connected' &&
      s.provider instanceof AgentLinkProvider &&
      s.provider.platform === p.id;
    if (!ready) await connectLocalLink(p);
  }
  const guide = (p: Platform) => (
    <div className="s-row-expand">
      {s.status === 'connected' &&
      s.provider instanceof AgentLinkProvider &&
      s.provider.platform === p.id ? (
        <AgentLinkSetup key={s.connectionId} provider={s.provider} />
      ) : (
        <div className="connection-form">
          {s.status === 'error' ? (
            <div className="notice error" role="alert">
              {s.error ?? `Could not start ${p.name}.`}
            </div>
          ) : (
            <p className="s-lead" role="status">
              {starting ? 'Starting Bridge Native…' : `Connecting ${p.name}…`}
            </p>
          )}
        </div>
      )}
      <div className="form-actions">
        <Button variant="ghost" type="button" onClick={() => pick(undefined)}>
          Close
        </Button>
      </div>
    </div>
  );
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
  const isLive = (id: string) =>
    (s.connectionId === id && s.status === 'connected') || Boolean(s.backgroundProfiles[id]);
  const savedIds = new Set(s.connections.map((c) => c.id));
  const nativeNote = (
    <>
      <small role="status">
        {starting
          ? 'Starting Bridge Native…'
          : failed
            ? s.runtimeError
            : s.runtimeStatus === 'ready'
              ? 'Ready on this computer'
              : s.runtimeStatus === 'manual'
                ? 'Not bundled with this build. Run bridge serve on this computer, then click Start.'
                : 'Starts on this computer when you click Start'}
      </small>
      {!savedIds.has('local-native') && (
        <small>
          After connecting, open Settings → Providers to add a key and choose your default model.
        </small>
      )}
    </>
  );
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
      <Group title="Choose a platform">
        {platforms.map((p) => {
          const unavailable = p.desktopOnly && acpUnavailable() ? p.desktopOnly : undefined;
          const available = !!p.provider && !unavailable;
          const selected = platform?.id === p.id && !editing;
          const isNative = p.id === 'bridge-native';
          const isHermes = p.id === 'hermes';
          const saved = s.connections.filter((c) => platformFor(c)?.id === p.id);
          const localLive = isLive('local-native');
          return (
            <Fragment key={p.id}>
              <div className="s-row platform-row" data-selected={selected || undefined}>
                <RowIcon platform={p.id} fallback={Bot} />
                <div className="s-row-copy">
                  <span>{p.name}</span>
                  <small>{p.tagline}</small>
                  {isNative && nativeAvailable && !localLive && nativeNote}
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
                  {/* Start runs the bundled runtime on this computer; phones cannot host it. */}
                  {isNative && nativeAvailable && (
                    <Button
                      className="conn-start"
                      variant="primary"
                      aria-label="Start local Bridge Native"
                      disabled={busy || starting || localLive}
                      onClick={() => void localNative()}
                    >
                      {starting ? 'Starting…' : localLive ? 'Running' : failed ? 'Retry' : 'Start'}
                    </Button>
                  )}
                  {isHermes && !savedIds.has('local-hermes') && (
                    <Button
                      aria-label="Connect local Hermes"
                      disabled={busy}
                      onClick={() => void local()}
                    >
                      This computer
                    </Button>
                  )}
                  {/* Unavailable platforms say why on the (disabled) button itself. */}
                  <Button
                    disabled={!available}
                    title={p.blocker ?? unavailable}
                    aria-label={
                      available
                        ? isNative
                          ? 'Connect to Bridge Native on another device'
                          : `Add ${p.name}`
                        : unavailable
                          ? `${p.name} (desktop app only)`
                          : `${p.name} (coming soon)`
                    }
                    aria-expanded={available ? selected : undefined}
                    onClick={() => (guided(p) ? void openGuide(p) : pick(p))}
                  >
                    {available ? 'Connect' : unavailable ? 'Desktop app only' : 'Coming soon'}
                  </Button>
                </div>
              </div>
              {selected && (guided(p) ? guide(p) : form)}
              {saved.map((c) => {
                const live = isLive(c.id);
                const native = c.id === 'local-native';
                return (
                  <Fragment key={c.id}>
                    <ConnectionRow
                      nested
                      icon={<RowIcon platform={logoPlatform(c)} fallback={Radio} />}
                      name={c.name}
                      kind={
                        c.local
                          ? `${savedConnectionLabel(c)} · ${c.provider === 'native' ? 'This computer' : 'Runs locally'}`
                          : savedConnectionLabel(c)
                      }
                      address={
                        c.local ? undefined : c.provider === 'acp' ? c.cwd : c.url + (c.path ?? '')
                      }
                      state={live ? 'connected' : 'disconnected'}
                      primary={
                        live
                          ? c.provider === 'link' && c.local && guided(p)
                            ? {
                                label: 'Set up',
                                aria: `Set up ${c.name}`,
                                disabled: busy,
                                run: () => void openGuide(p, c.id),
                              }
                            : undefined
                          : {
                              label: native && failed ? 'Retry' : 'Connect',
                              aria: native ? 'Connect local Bridge Native' : `Connect ${c.name}`,
                              disabled: busy || (native && starting),
                              run: () => void (native ? localNative() : s.connect(c)),
                            }
                      }
                      menu={[
                        ...(live
                          ? [{ label: 'Disconnect', onSelect: () => void s.disconnect(c.id) }]
                          : []),
                        ...(!c.local
                          ? [{ label: 'Edit', onSelect: () => pick(platformFor(c), c) }]
                          : []),
                        {
                          label: 'Remove',
                          danger: true,
                          onSelect: () => void s.remove(c.id).catch((e) => setError(String(e))),
                        },
                      ]}
                    />
                    {editing === c.id && form}
                  </Fragment>
                );
              })}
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
