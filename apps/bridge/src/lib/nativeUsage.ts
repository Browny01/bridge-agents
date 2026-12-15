import { BridgeNativeProvider } from '@bridge/native';
import { useBridge } from './store';
import { nativeAvailable } from './native';

/** Settings → Usage on the local Bridge Native runtime; undefined elsewhere. */
export function useNativeUsageClient() {
  const client = useBridge((s) => s.provider);
  const local = useBridge(
    (s) =>
      s.status === 'connected' &&
      s.connections.some((c) => c.id === s.connectionId && c.local && c.provider === 'native'),
  );
  return nativeAvailable &&
    local &&
    client instanceof BridgeNativeProvider &&
    client.providerManagement
    ? client
    : undefined;
}
