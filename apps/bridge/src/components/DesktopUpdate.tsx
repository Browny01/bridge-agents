import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { Button } from '@bridge/ui';
import { checkDesktopUpdate, desktopUpdates, useDesktopUpdate } from '../lib/desktop-update';
import { useBridge } from '../lib/store';

export function DesktopUpdate() {
  const update = useDesktopUpdate();
  const [version, setVersion] = useState('');
  const mobile = /Android|iPhone|iPad/i.test(navigator.userAgent);
  const busy = useBridge(
    (s) => s.busy || Boolean(s.activeId && s.conversations[s.activeId]?.running),
  );
  useEffect(() => {
    if (desktopUpdates)
      void getVersion()
        .then(setVersion)
        .catch(() => {});
  }, []);
  if (!desktopUpdates || mobile) return null;
  return (
    <div className="connection-form">
      {version && <p className="version">Version {version}</p>}
      {update.version && <p role="status">Bridge {update.version} is available.</p>}
      {update.message && <p role="status">{update.message}</p>}
      <Button
        disabled={update.checking || Boolean(update.version && busy)}
        onClick={() => void checkDesktopUpdate(update.version)}
      >
        {update.checking
          ? update.version
            ? 'Installing…'
            : 'Checking…'
          : update.version
            ? 'Install update and restart'
            : 'Check for updates'}
      </Button>
    </div>
  );
}
