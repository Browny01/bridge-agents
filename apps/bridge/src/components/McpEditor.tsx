import { useState } from 'react';
import { Button } from '@bridge/ui';
import { Plug, ShieldCheck } from 'lucide-react';
import { WorkspaceDialog } from './WorkspaceDialog';
import { useBridge } from '../lib/store';
type Row = Record<string, unknown>;
export function McpEditor({
  server,
  servers,
  onClose,
  onSaved,
}: {
  server: Row;
  servers: Row[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const api = useBridge((s) => s.provider?.management),
    profile = useBridge((s) => s.profile);
  const [token, setToken] = useState(''),
    [envVar, setEnvVar] = useState('');
  const [busy, setBusy] = useState(false),
    [error, setError] = useState('');
  const name = String(server.name);
  async function write(action: string, params: Row) {
    if (!api) return;
    setBusy(true);
    setError('');
    try {
      const result = await api.write(action, profile, params);
      if (result.ok === false || result.error)
        throw Error(String(result.error ?? 'Changes were not applied'));
      onSaved();
      if (action !== 'mcp.test') onClose();
      else setError(`${Array.isArray(result.tools) ? result.tools.length : 0} tools available.`);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <WorkspaceDialog
      compact
      title={`Edit ${name}`}
      description="Manage this agent’s connection and credentials."
      onClose={onClose}
    >
      <div className="popup-body editor-body">
        <div className="editor-summary">
          <Plug size={24} />
          <div>
            <strong>{name}</strong>
            <p>{String(server.url ?? server.command ?? 'MCP server')}</p>
          </div>
        </div>
        <p className="field-hint">
          Connection addresses and command arguments are read-only here. Hermes does not expose an
          individual server update; edit those fields on the host.
        </p>
        {error && (
          <p role="status" className="notice">
            {error}
          </p>
        )}
        <div className="editor-actions">
          <Button
            disabled={busy}
            onClick={() =>
              void write('capabilities.save', {
                enabled_mcp_servers: servers
                  .filter((s) =>
                    s.name === server.name ? server.enabled === false : s.enabled !== false,
                  )
                  .map((s) => s.name),
              })
            }
          >
            {server.enabled === false ? 'Enable server' : 'Disable server'}
          </Button>
          <Button disabled={busy} onClick={() => void write('mcp.test', { name })}>
            Test connection
          </Button>
        </div>
        {server.source !== 'plugin' && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void write('mcp.credential', {
                name,
                value: token,
                ...(envVar ? { env_var: envVar } : {}),
              });
            }}
          >
            <h3>
              <ShieldCheck size={18} /> Update credential
            </h3>
            <label>
              New API key or bearer token
              <input
                type="password"
                autoComplete="off"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                required
              />
            </label>
            {!server.url && (
              <label>
                Environment variable
                <input
                  value={envVar}
                  onChange={(e) => setEnvVar(e.target.value)}
                  placeholder="SERVICE_API_KEY"
                  required
                  pattern="[A-Za-z_][A-Za-z0-9_]*"
                />
              </label>
            )}
            <p className="field-hint">
              Stored securely by Hermes on the host. Existing credentials are never displayed.
            </p>
            <footer>
              <Button onClick={onClose}>Close</Button>
              <Button type="submit" variant="primary" disabled={busy || !token}>
                Save credential
              </Button>
            </footer>
          </form>
        )}
      </div>
    </WorkspaceDialog>
  );
}
