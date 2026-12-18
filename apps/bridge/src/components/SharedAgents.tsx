import { useState } from 'react';
import { Button } from '@bridge/ui';
import { Group, Row } from './settings-ui';
import { sharedConfig, shareKind, relay, useSharing, type Host } from '../lib/relay';
import { nativeAvailable } from '../lib/native';
import { useBridge } from '../lib/store';

export function SharedAgents() {
  const connections = useBridge((s) => s.connections);
  const sharing = useSharing();
  const [hosts, setHosts] = useState<Host[]>();
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const choices = connections.filter(shareKind);
  async function run(action?: () => Promise<void>) {
    setBusy(true);
    setError('');
    try {
      await action?.();
      setHosts((await relay().list()).hosts);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Group
      title="Shared agents"
      description="Sharing gives signed-in devices control of the selected Hermes, OpenClaw and Bridge Native connections, including all profiles. Keep Bridge open on this computer. Gateway tokens stay here."
    >
      {nativeAvailable &&
        !sharing.host &&
        choices.map((c) => (
          <Row
            key={c.id}
            title={c.name}
            hint={
              c.local ? (c.provider === 'native' ? 'Local Bridge Native' : 'Local Hermes') : c.url
            }
          >
            <input
              aria-label={'Share ' + c.name}
              type="checkbox"
              checked={selected.includes(c.id)}
              disabled={busy}
              onChange={(e) =>
                setSelected(
                  e.target.checked ? [...selected, c.id] : selected.filter((id) => id !== c.id),
                )
              }
            />
          </Row>
        ))}
      {nativeAvailable && (sharing.host || choices.length > 0) && (
        <Row
          title={sharing.host ? 'Sharing from this computer' : 'Share from this computer'}
          hint="Remote gateways need a saved token."
        >
          {sharing.host ? (
            <Button disabled={busy} onClick={() => void run(() => relay().revoke(sharing.host!))}>
              Stop sharing
            </Button>
          ) : (
            <Button
              disabled={busy || !selected.length}
              onClick={() =>
                void run(() => relay().share(choices.filter((c) => selected.includes(c.id))))
              }
            >
              Share selected
            </Button>
          )}
        </Row>
      )}
      <Row title="Online computers">
        <Button variant="ghost" disabled={busy} onClick={() => void run()}>
          Refresh agents
        </Button>
      </Row>
      {hosts
        ?.filter((h) => !h.current)
        .map((h) => (
          <section key={h.id}>
            <Row title={h.name}>
              <Button
                disabled={busy}
                variant="ghost"
                onClick={() => void run(() => relay().revoke(h.id))}
              >
                Revoke host
              </Button>
            </Row>
            {h.agents.map((a) => (
              <Row
                key={a.id}
                title={a.name}
                hint={
                  a.kind === 'native'
                    ? 'Bridge Native'
                    : a.kind === 'openclaw'
                      ? 'OpenClaw'
                      : 'Hermes'
                }
              >
                <Button
                  disabled={busy}
                  onClick={() => {
                    void useBridge.getState().connect(sharedConfig(h.id, a), '', false);
                  }}
                >
                  Connect
                </Button>
              </Row>
            ))}
          </section>
        ))}
      {hosts && !hosts.some((h) => !h.current) && (
        <p className="s-row s-empty">No other computers are sharing agents.</p>
      )}
      {(error || sharing.error) && (
        <p className="s-row" role="alert">
          {error || sharing.error}
        </p>
      )}
    </Group>
  );
}
