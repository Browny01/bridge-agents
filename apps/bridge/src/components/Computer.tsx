import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react';
import {
  ClipboardPaste,
  Expand,
  Hand,
  Keyboard,
  LoaderCircle,
  Monitor,
  RefreshCw,
  X,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import type { ComputerStatus } from '@bridge/core';
import { useBridge } from '../lib/store';
import { loadRfb } from '../lib/rfb';
import { NativeDisplay } from '../lib/native';
import type RFB from '@novnc/novnc';
function Viewer() {
  const provider = useBridge((s) => s.provider);
  const gateway = useBridge((s) => s.gateway);
  const profile = useBridge((s) => s.profile);
  const connectionStatus = useBridge((s) => s.status);
  const target = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const rfb = useRef<RFB | null>(null);
  const channel = useRef<NativeDisplay | null>(null);
  const viewer = useRef<string | undefined>(undefined);
  const owns = useRef(false);
  const epoch = useRef(0);
  const [status, setStatus] = useState<ComputerStatus>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [live, setLive] = useState(false);
  const [control, setControl] = useState(false);
  const [clipboard, setClipboard] = useState(false);
  const [clipText, setClipText] = useState('');
  const [setup, setSetup] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  useEffect(() => {
    const update = () => setFullscreen(document.fullscreenElement === frame.current);
    document.addEventListener('fullscreenchange', update);
    return () => document.removeEventListener('fullscreenchange', update);
  }, []);
  async function toggleFullscreen() {
    if (!frame.current) return;
    try {
      if (document.fullscreenElement === frame.current) await document.exitFullscreen();
      else await frame.current.requestFullscreen();
    } catch (error) {
      setError(String(error));
    }
  }
  const dispose = useCallback(() => {
    const instance = rfb.current;
    rfb.current = null;
    instance?.disconnect();
    channel.current?.close();
    channel.current = null;
    setLive(false);
  }, []);
  const refresh = useCallback(async () => {
    if (!provider || connectionStatus !== 'connected') return;
    try {
      setStatus(await provider.computer.status(profile));
      setError('');
    } catch (e) {
      setError(String(e));
    }
  }, [provider, profile, connectionStatus]);
  const invalidate = useCallback(() => {
    epoch.current += 1;
  }, []);
  useEffect(() => {
    void refresh();
    return () => {
      invalidate();
      dispose();
      if (owns.current && viewer.current)
        void provider?.computer.handBack(profile, viewer.current).catch(() => {});
      owns.current = false;
      viewer.current = undefined;
      setControl(false);
      setStatus(undefined);
    };
  }, [refresh, dispose, provider, profile, invalidate]);
  useEffect(
    () =>
      provider?.subscribe((event) => {
        if (event.type === 'display.lease' || event.type === 'display.status') {
          void refresh();
          if (event.type === 'display.lease' && event.payload.lease) {
            const lease = event.payload.lease as ComputerStatus['lease']; // Any externally changed human lease disables local input until reacquired.
            if (lease.holder === 'agent' || (status && lease.epoch !== status.lease.epoch)) {
              owns.current = false;
              setControl(false);
              if (rfb.current) rfb.current.viewOnly = true;
            }
          }
        }
      }),
    [provider, refresh, status],
  );
  async function observe() {
    if (!provider || !target.current) return;
    if (!gateway?.id) {
      setError(
        'The screen stream needs the Bridge app or your Bridge website. This browser preview can’t open it.',
      );
      return;
    }
    const generation = ++epoch.current;
    setBusy(true);
    setError('');
    dispose();
    try {
      let current = await provider.computer.status(profile);
      if (!current.running) current = await provider.computer.start(profile);
      setStatus(current);
      const ticket = await provider.computer.observe(profile, viewer.current);
      if (generation !== epoch.current) return;
      viewer.current = ticket.viewer_id;
      const { default: RFB } = await loadRfb();
      if (generation !== epoch.current || !target.current) return;
      const socket = new NativeDisplay();
      channel.current = socket;
      const instance = new RFB(target.current, socket);
      rfb.current = instance;
      instance.scaleViewport = true;
      instance.resizeSession = false;
      instance.viewOnly = true;
      instance.focusOnClick = false;
      instance.addEventListener('connect', () => {
        if (rfb.current !== instance) return;
        setLive(true);
        setBusy(false);
      });
      instance.addEventListener('disconnect', () => {
        if (rfb.current !== instance) return;
        setLive(false);
        setBusy(false);
        owns.current = false;
        setControl(false);
        setError(
          'Screen disconnected. Reconnect to get a new viewing ticket. If you had control, you still have it.',
        );
      });
      await socket.open(gateway.id, ticket.ticket);
    } catch (e) {
      if (generation === epoch.current) {
        setError(String(e));
        setBusy(false);
        dispose();
      }
    }
  }
  async function changeControl() {
    if (!provider || !viewer.current) return;
    setBusy(true);
    setError('');
    try {
      const next = control
        ? await provider.computer.handBack(profile, viewer.current)
        : await provider.computer.takeOver(profile, viewer.current);
      const taking = next.holder === 'human' && !control;
      owns.current = taking;
      setControl(taking);
      setStatus((s) => (s ? { ...s, lease: next } : s));
      if (rfb.current) {
        rfb.current.viewOnly = !taking;
        rfb.current.focusOnClick = taking;
        if (taking) rfb.current.focus();
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="computer-workspace" ref={frame}>
      {live && (
        <div className="computer-toolbar">
          <div>
            <span className={`status-dot ${live ? 'online' : ''}`} />
            <span>
              {live
                ? control
                  ? 'You have control'
                  : status?.lease.holder === 'human'
                    ? 'A viewer has control'
                    : 'Agent has control'
                : 'Computer disconnected'}
            </span>
          </div>
          <div>
            <IconButton label="Refresh computer status" onClick={() => void refresh()}>
              <RefreshCw size={15} />
            </IconButton>
            <IconButton
              label={fullscreen ? 'Exit fullscreen' : 'Fullscreen computer'}
              onClick={() => void toggleFullscreen()}
            >
              <Expand size={15} />
            </IconButton>
          </div>
        </div>
      )}
      <div className={`computer-screen ${control ? 'controlled' : ''}`}>
        <div ref={target} className="vnc-target" />
        {!live && (
          <div className="computer-empty">
            <Monitor size={22} strokeWidth={1.5} />
            {connectionStatus !== 'connected' ? (
              <Button
                variant="primary"
                onClick={() =>
                  useBridge.setState({
                    settings: true,
                    settingsSection: 'connections',
                    settingsList: false,
                  })
                }
              >
                Connect to view
              </Button>
            ) : (
              <Button
                variant="primary"
                disabled={busy}
                onClick={() => {
                  if (status?.supported === false || status?.installed === false || status?.blocker)
                    setSetup(!setup);
                  else void observe();
                }}
              >
                {busy ? <LoaderCircle size={16} className="spin" /> : <Monitor size={16} />}{' '}
                {busy
                  ? 'Connecting…'
                  : status?.installed === false || status?.supported === false || status?.blocker
                    ? 'Set up screen'
                    : status?.running
                      ? 'Open screen'
                      : 'Start screen'}
              </Button>
            )}
          </div>
        )}
      </div>
      {setup && (
        <div className="notice screen-setup">
          {status?.blocker && status.installed !== false ? (
            <p>{status.blocker}</p>
          ) : status?.supported === false ? (
            <p>
              This host can't stream the agent's screen. Use a Linux host for a streamed desktop.
            </p>
          ) : status?.installed === false && status.blocker ? (
            <p>{status.blocker}</p>
          ) : status?.installed === false ? (
            <p>
              Install Agent Screen on the Hermes host with{' '}
              <code>hermes computer-use screen install</code>.
            </p>
          ) : (
            <p>{status?.blocker || 'Agent Screen is not available on this host.'}</p>
          )}

          <Button variant="ghost" onClick={() => void refresh()}>
            Refresh status
          </Button>
          <Button variant="ghost" onClick={() => setSetup(false)}>
            Close
          </Button>
        </div>
      )}
      {live && (
        <div className="computer-controls">
          <span>
            <Monitor size={15} />
            Agent screen
          </span>
          <div>
            <IconButton
              label="Send Ctrl Alt Delete"
              disabled={!control}
              onClick={() => rfb.current?.sendCtrlAltDel()}
            >
              <Keyboard size={17} />
            </IconButton>
            <IconButton
              label="Send clipboard text"
              disabled={!control}
              onClick={() => setClipboard(!clipboard)}
            >
              <ClipboardPaste size={17} />
            </IconButton>
            <Button onClick={() => void changeControl()} disabled={busy}>
              <Hand size={15} />
              {control ? 'Hand back' : 'Take over'}
            </Button>
          </div>
        </div>
      )}
      {clipboard && control && (
        <div className="clipboard-panel">
          <label>
            Send text to the remote clipboard
            <textarea
              value={clipText}
              onChange={(e) => setClipText(e.target.value)}
              maxLength={65536}
            />
          </label>
          <Button
            onClick={() => {
              rfb.current?.clipboardPasteFrom(clipText);
              setClipText('');
              setClipboard(false);
            }}
          >
            Send text
          </Button>
          <IconButton label="Close clipboard" onClick={() => setClipboard(false)}>
            <X size={15} />
          </IconButton>
        </div>
      )}
      {error && (
        <div className="notice error" role="alert">
          {error}
          {connectionStatus === 'connected' && (
            <Button variant="ghost" onClick={() => void observe()}>
              Reconnect screen
            </Button>
          )}
        </div>
      )}
      {live && (
        <div className="computer-footer">
          <ShieldIcon /> Viewing never grants control. Take over pauses the agent’s computer tools.
        </div>
      )}
    </div>
  );
}
function ShieldIcon() {
  return (
    <svg width="12" height="14" viewBox="0 0 12 14" fill="none" aria-hidden="true">
      <path d="m6 1 5 2v4c0 3-5 6-5 6S1 10 1 7V3l5-2Z" stroke="currentColor" />
    </svg>
  );
}
// The module stays mounted while switching views, keeping its screen session independent of chat.
const LazyViewer = lazy(async () => ({ default: Viewer }));
export function Computer() {
  return (
    <Suspense
      fallback={
        <div className="loading-state">
          <LoaderCircle className="spin" />
          Loading computer…
        </div>
      }
    >
      <LazyViewer />
    </Suspense>
  );
}
