import { useEffect, useState } from 'react';
import { Copy, KeyRound } from 'lucide-react';
import { Button } from '@bridge/ui';
import { AgentLinkProvider, platforms, seenText, type LinkStatus } from '@bridge/agents';

/**
 * Link token and check-in status for one Agent Link platform (Grok Bot, OpenAI Dots, Muse).
 * Shown under Connections while that platform's connection is active.
 */
export function AgentLinkSetup({ provider }: { provider: AgentLinkProvider }) {
  const [status, setStatus] = useState<LinkStatus | undefined>(provider.status);
  const [token, setToken] = useState('');
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const platform = platforms.find((p) => p.id === provider.platform);
  const mine = status?.platforms.find((p) => p.id === provider.platform);
  useEffect(() => {
    let live = true;
    void provider
      .refreshStatus()
      .then((s) => live && setStatus(s))
      .catch((e: unknown) => live && setError(String(e)));
    return () => {
      live = false;
    };
  }, [provider]);
  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError('');
    try {
      await action();
      setStatus(provider.status);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="connection-form agent-link" aria-label={`${provider.name} Agent Link`}>
      <div className="platform-form-head">
        <strong>
          <KeyRound size={15} /> {provider.name} via Agent Link
        </strong>
      </div>
      {status && !status.enabled && (
        <div className="notice" role="status">
          Agent Link is off in Bridge Native. Set <code>[agent_link] enabled = true</code> in
          runtime.toml and restart Bridge or your standalone <code>bridge serve</code> process.
          Until then {provider.name} cannot check in.
        </div>
      )}
      <p className="s-lead">
        {mine?.linked
          ? `Linked. ${provider.name} ${seenText(mine.lastSeen)}.`
          : `Not linked. Create a link token and add it to ${provider.name}.`}
        {mine && mine.waiting > 0 ? ` ${mine.waiting} message(s) waiting for it.` : ''}
      </p>
      <p className="s-lead">
        Endpoint: <code>https://&lt;your tunnel&gt;/mcp</code>, forwarding to{' '}
        <code>{status?.listen ?? '127.0.0.1:9151'}</code> on the Bridge Native computer. It must be
        reachable over public HTTPS through your own tunnel (for example Tailscale Funnel or
        Cloudflare Tunnel); Bridge does not create one.
      </p>
      {!!platform?.setup?.length && (
        <ol className="platform-steps">
          {platform.setup.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
      )}
      {platform?.note && <div className="notice">{platform.note}</div>}
      {token && (
        <label>
          Link token (shown once; paste it as Authorization: Bearer &lt;token&gt;)
          <span className="agent-link-token">
            <input
              readOnly
              value={token}
              aria-label="Link token"
              onFocus={(e) => e.target.select()}
            />
            <Button
              variant="ghost"
              type="button"
              onClick={() =>
                void navigator.clipboard
                  ?.writeText(token)
                  .then(() => setCopied(true))
                  .catch(() => {})
              }
            >
              <Copy size={14} /> {copied ? 'Copied' : 'Copy'}
            </Button>
          </span>
        </label>
      )}
      {error && (
        <div className="notice error" role="alert">
          {error}
        </div>
      )}
      <div className="form-actions">
        <Button
          variant="primary"
          type="button"
          disabled={busy}
          onClick={() =>
            void run(async () => {
              setCopied(false);
              setToken(await provider.issueToken());
            })
          }
        >
          {mine?.linked ? 'Replace link token' : 'Create link token'}
        </Button>
        {mine?.linked && (
          <Button
            variant="ghost"
            type="button"
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await provider.revokeToken();
                setToken('');
              })
            }
          >
            Revoke
          </Button>
        )}
      </div>
    </section>
  );
}
