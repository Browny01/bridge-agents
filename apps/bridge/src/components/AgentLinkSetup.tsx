import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Check, Copy, ExternalLink, Link2, Loader2 } from 'lucide-react';
import { Badge, Button } from '@bridge/ui';
import {
  AgentLinkProvider,
  fillEndpoint,
  platforms,
  seenText,
  type LinkCheck,
  type LinkStatus,
} from '@bridge/agents';

const CLOUDFLARED_DOWNLOAD =
  'https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/';

function CopyButton({
  text,
  label,
  disabled,
}: {
  text: string;
  label: string;
  disabled?: boolean;
}) {
  const [copied, setCopied] = useState(false);
  return (
    <Button
      variant="ghost"
      type="button"
      disabled={disabled}
      aria-label={label}
      onClick={() =>
        void navigator.clipboard
          ?.writeText(text)
          .then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          })
          .catch(() => {})
      }
    >
      {copied ? <Check size={14} /> : <Copy size={14} />} {copied ? 'Copied' : 'Copy'}
    </Button>
  );
}

/** A value to read or paste somewhere else, with its copy button. */
function Copyable({
  label,
  value,
  hint,
  multiline,
}: {
  label: string;
  value: string;
  hint?: string;
  multiline?: boolean;
}) {
  return (
    <div className="link-copy">
      <span className="link-copy-label">{label}</span>
      <span className="link-copy-row">
        {multiline ? (
          <textarea
            readOnly
            rows={3}
            value={value}
            aria-label={label}
            onFocus={(e) => e.target.select()}
            spellCheck={false}
          />
        ) : (
          <input
            readOnly
            value={value}
            aria-label={label}
            onFocus={(e) => e.target.select()}
            spellCheck={false}
          />
        )}
        <CopyButton text={value} label={`Copy ${label.toLowerCase()}`} />
      </span>
      {hint && <small>{hint}</small>}
    </div>
  );
}

function Step({
  n,
  title,
  state,
  children,
}: {
  n: number;
  title: string;
  state: 'done' | 'current' | 'todo';
  children: ReactNode;
}) {
  return (
    <li className="link-step" data-state={state}>
      <span className="link-step-mark" aria-hidden="true">
        {state === 'done' ? <Check size={13} /> : n}
      </span>
      <div className="link-step-body">
        <strong>{title}</strong>
        {children}
      </div>
    </li>
  );
}

/**
 * Guided setup for one Agent Link platform (Grok Bot, OpenAI Dots, Muse): switch Agent Link on,
 * get a public HTTPS address, create the link token, add the connector on the platform's side,
 * then watch for its first check-in. Everything happens here; nothing asks you to edit a file.
 */
export function AgentLinkSetup({ provider }: { provider: AgentLinkProvider }) {
  const [status, setStatus] = useState<LinkStatus | undefined>(provider.status);
  const [token, setToken] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');
  const [check, setCheck] = useState<LinkCheck>();
  const [checking, setChecking] = useState(false);
  const [custom, setCustom] = useState('');
  const platform = platforms.find((p) => p.id === provider.platform);
  const connector = platform?.connector;
  const mine = status?.platforms.find((p) => p.id === provider.platform);
  const local = provider.local;
  const on = status?.enabled === true && status.listening !== false;
  const endpoint = status?.endpoint ?? '';
  const tunnel = status?.tunnel;
  const cloudflared = status?.tools?.cloudflared?.installed === true;
  const tailscale = status?.tools?.tailscale?.installed === true;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    try {
      const next = await provider.refreshStatus();
      if (mounted.current) setStatus(next);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    }
  }, [provider]);
  // Keep the status fresh while this is open: the tunnel coming up and the first check-in both
  // show up within a few seconds.
  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => clearInterval(timer);
  }, [refresh]);

  const verify = useCallback(async () => {
    if (!local) return;
    setChecking(true);
    try {
      const result = await provider.checkPublic();
      if (mounted.current) setCheck(result);
    } catch (e) {
      if (mounted.current)
        setCheck({
          url: '',
          reachable: false,
          detail: e instanceof Error ? e.message : String(e),
        });
    } finally {
      if (mounted.current) setChecking(false);
    }
  }, [provider, local]);
  // Whenever the public address changes, check it, and keep checking until it answers.
  const address = status?.publicUrl ?? '';
  useEffect(() => {
    setCheck(undefined);
    if (!address || !on) return;
    void verify();
    const timer = setInterval(() => void verify(), 6000);
    return () => clearInterval(timer);
  }, [address, on, verify]);
  // Only the Bridge Native on this computer can probe the address; elsewhere an address that is
  // set counts as set.
  const reachable = local ? check?.reachable === true && check.url === address : !!address;

  async function run(name: string, action: () => Promise<unknown>) {
    setBusy(name);
    setError('');
    try {
      await action();
      if (mounted.current) setStatus(provider.status);
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (mounted.current) setBusy('');
    }
  }

  const linked = mine?.linked === true;
  const seen = mine?.lastSeen ?? null;
  const step1 = on ? 'done' : 'current';
  const step2 = !on ? 'todo' : reachable ? 'done' : 'current';
  const step3 = !on ? 'todo' : linked ? 'done' : 'current';
  const step4 = !linked ? 'todo' : seen ? 'done' : 'current';
  const header = token ? `Authorization: Bearer ${token}` : '';

  return (
    <section className="connection-form agent-link" aria-label={`${provider.name} Agent Link`}>
      <div className="platform-form-head">
        <strong>
          <Link2 size={15} /> Connect {provider.name}
        </strong>
        {platform?.docs && (
          <a href={platform.docs} target="_blank" rel="noreferrer noopener">
            {provider.name} docs <ExternalLink size={12} />
          </a>
        )}
      </div>
      {connector && <p className="s-lead">{connector.why}</p>}
      {platform?.note && <div className="notice">{platform.note}</div>}
      <ol className="link-steps">
        <Step n={1} title="Turn on Agent Link" state={step1}>
          {local ? (
            <>
              <p>
                {on
                  ? `On. It listens on this computer only (${status?.address ?? status?.listen}), so nothing reaches Bridge until you add a public address and a token.`
                  : 'Off. Nothing can reach Bridge. Turning it on takes effect right away; you do not need to restart Bridge.'}
              </p>
              <div className="form-actions">
                {on ? (
                  <Button
                    variant="ghost"
                    type="button"
                    disabled={!!busy}
                    onClick={() => void run('enabled', () => provider.setEnabled(false))}
                  >
                    Turn off Agent Link
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    type="button"
                    disabled={!!busy || !status}
                    onClick={() => void run('enabled', () => provider.setEnabled(true))}
                  >
                    {busy === 'enabled' ? 'Turning on…' : 'Turn on Agent Link'}
                  </Button>
                )}
              </div>
            </>
          ) : on ? (
            <p>On, on the computer that runs Bridge Native.</p>
          ) : (
            <div className="notice" role="status">
              Agent Link is off on the computer that runs Bridge Native. Open the Bridge desktop app
              on that computer, go to Connections and choose {provider.name} to turn it on. This
              device cannot switch it on for you.
            </div>
          )}
        </Step>

        <Step n={2} title="Give it a public HTTPS address" state={step2}>
          {!on ? (
            <p>Turn on Agent Link first.</p>
          ) : endpoint ? (
            <>
              <Copyable
                label="Public address"
                value={endpoint}
                hint={
                  status?.publicSource === 'tunnel'
                    ? 'This address changes each time the free tunnel starts, so add it to ' +
                      `${provider.name} again if you restart the tunnel.`
                    : 'The address of the tunnel you already run.'
                }
              />
              {local && (
                <p className="link-status" data-ok={reachable || undefined} role="status">
                  {checking && !check ? (
                    <>
                      <Loader2 size={13} className="spin" /> Checking that {provider.name} can reach
                      it…
                    </>
                  ) : reachable ? (
                    <>
                      <Check size={13} /> Reachable from the internet.
                    </>
                  ) : (
                    (check?.detail ?? 'Checking…')
                  )}
                </p>
              )}
              <div className="form-actions">
                {local && (
                  <Button
                    variant="ghost"
                    type="button"
                    disabled={checking}
                    onClick={() => void verify()}
                  >
                    Check again
                  </Button>
                )}
                {local && status?.publicSource === 'tunnel' && (
                  <Button
                    variant="ghost"
                    type="button"
                    disabled={!!busy}
                    onClick={() => void run('tunnel', () => provider.stopTunnel())}
                  >
                    Stop tunnel
                  </Button>
                )}
                {local && status?.publicSource === 'custom' && (
                  <Button
                    variant="ghost"
                    type="button"
                    disabled={!!busy}
                    onClick={() => void run('url', () => provider.setPublicUrl(null))}
                  >
                    Remove address
                  </Button>
                )}
              </div>
            </>
          ) : tunnel?.status === 'starting' ? (
            <p className="link-status" role="status">
              <Loader2 size={13} className="spin" /> Starting the free tunnel. This takes a few
              seconds.
            </p>
          ) : (
            <>
              {tunnel?.error && (
                <div className="notice error" role="alert">
                  {tunnel.error}
                </div>
              )}
              {local && cloudflared ? (
                <>
                  <p>
                    cloudflared is installed on this computer. Bridge can start a free Cloudflare
                    tunnel for you: no account, and only Agent Link is shared (every request still
                    needs your link token).
                  </p>
                  <div className="form-actions">
                    <Button
                      variant="primary"
                      type="button"
                      disabled={!!busy}
                      onClick={() => void run('tunnel', () => provider.startTunnel())}
                    >
                      Start free tunnel
                    </Button>
                  </div>
                </>
              ) : local ? (
                <p>
                  Bridge can start a free Cloudflare tunnel for you once <b>cloudflared</b> is
                  installed. It is a small free program; Bridge notices it as soon as it is
                  installed.{' '}
                  <a href={CLOUDFLARED_DOWNLOAD} target="_blank" rel="noreferrer noopener">
                    Get cloudflared <ExternalLink size={12} />
                  </a>
                </p>
              ) : (
                <p>Set the public address in the Bridge desktop app on that computer.</p>
              )}
              {local && (
                <form
                  className="link-custom"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void run('url', async () => {
                      await provider.setPublicUrl(custom);
                      setCustom('');
                    });
                  }}
                >
                  <label>
                    {tailscale
                      ? 'Or paste the address of a tunnel you already run (Tailscale is installed here, so a Funnel address works)'
                      : 'Or paste the address of a tunnel you already run'}
                    <span className="link-copy-row">
                      <input
                        value={custom}
                        onChange={(e) => setCustom(e.target.value)}
                        placeholder="https://my-bridge.example.com"
                        type="url"
                        spellCheck={false}
                        autoComplete="off"
                      />
                      <Button type="submit" disabled={!!busy || !custom.trim()}>
                        Use this address
                      </Button>
                    </span>
                  </label>
                </form>
              )}
            </>
          )}
        </Step>

        <Step n={3} title="Create a link token" state={step3}>
          {!on ? (
            <p>Turn on Agent Link first.</p>
          ) : (
            <>
              <p>
                {linked
                  ? `A link token exists for ${provider.name}. It is shown only once, when you create it; make a new one if you need to see it again (the old one stops working).`
                  : `The token is ${provider.name}'s password for Agent Link. Bridge keeps only a fingerprint of it.`}
              </p>
              {token && <Copyable label="Link token" value={token} />}
              <div className="form-actions">
                <Button
                  variant={linked ? 'ghost' : 'primary'}
                  type="button"
                  disabled={!!busy}
                  onClick={() =>
                    void run('token', async () => {
                      setToken(await provider.issueToken());
                    })
                  }
                >
                  {linked ? 'Replace link token' : 'Create link token'}
                </Button>
                {linked && (
                  <Button
                    variant="ghost"
                    type="button"
                    disabled={!!busy}
                    onClick={() =>
                      void run('revoke', async () => {
                        await provider.revokeToken();
                        setToken('');
                      })
                    }
                  >
                    Revoke
                  </Button>
                )}
              </div>
            </>
          )}
        </Step>

        <Step n={4} title={`Add it to ${provider.name}`} state={step4}>
          {!connector ? null : !endpoint || !linked ? (
            <p>Finish steps 2 and 3 and the exact details to paste appear here.</p>
          ) : (
            <>
              <ol className="platform-steps">
                {connector.steps.map((step) => (
                  <li key={step}>{fillEndpoint(step, endpoint)}</li>
                ))}
              </ol>
              <Copyable label="Server address" value={endpoint} />
              {connector.header &&
                (header ? (
                  <Copyable
                    label="Authorization header"
                    value={header}
                    hint="Contains your token: paste it only into the connector settings."
                  />
                ) : (
                  <small className="link-hint">
                    The header with your token appears here right after you create a link token.
                  </small>
                ))}
              {connector.messages?.map((m) => (
                <Copyable
                  key={m.label}
                  label={m.label}
                  value={fillEndpoint(m.text, endpoint)}
                  multiline
                />
              ))}
            </>
          )}
        </Step>
      </ol>

      <div className="link-checkin" data-state={seen ? 'linked' : linked ? 'waiting' : 'idle'}>
        {seen ? (
          <Badge tone="success">Linked</Badge>
        ) : linked ? (
          <Badge tone="warning">Waiting for first check-in</Badge>
        ) : (
          <Badge>Not linked</Badge>
        )}
        <span role="status">
          {seen
            ? `${provider.name} ${seenText(seen)}.`
            : linked
              ? `Waiting for ${provider.name} to check in for the first time. This page updates by itself.`
              : `Not linked yet. Create a link token (step 3) and add it to ${provider.name}.`}
          {mine && mine.waiting > 0 ? ` ${mine.waiting} message(s) waiting for it.` : ''}
        </span>
      </div>
      {error && (
        <div className="notice error" role="alert">
          {error}
        </div>
      )}
    </section>
  );
}
