import { useShallow } from 'zustand/react/shallow';
import { useState, type FormEvent } from 'react';
import { useActivity } from '../lib/activity';
import { Management } from './Management';
import { usePreferences } from '../lib/preferences';
import {
  Activity,
  Brain,
  Clock3,
  Gauge,
  ScrollText,
  Sparkles,
  Plug,
  Check,
  ChevronRight,
  CircleHelp,
  Laptop,
  Moon,
  Plus,
  Radio,
  Server,
  ShieldCheck,
  Sun,
  Trash2,
  X,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import { validateEndpoint, type ConnectionConfig } from '@bridge/core';
import { useBridge } from '../lib/store';
import { nativeAvailable } from '../lib/native';
export function Settings() {
  const s = useBridge(
    useShallow((state) => {
      const { conversations, ...rest } = state;
      void conversations;
      return rest;
    }),
  );
  const tab = s.settingsSection ?? 'connections';
  const setTab = (tab: string) => useBridge.setState({ settingsSection: tab });
  const activity = useActivity((state) => state.items);
  const [name, setName] = useState('My Hermes');
  const [url, setUrl] = useState('https://');
  const [token, setToken] = useState('');
  const [remember, setRemember] = useState(true);
  const [error, setError] = useState('');
  const [editing, setEditing] = useState<string>();
  const [adding, setAdding] = useState(false);
  async function submit(e: FormEvent) {
    e.preventDefault();
    setError('');
    try {
      const endpoint = validateEndpoint(url).origin;
      await s.connect(
        {
          id: editing ?? crypto.randomUUID(),
          name: name.trim() || 'Hermes',
          provider: 'hermes',
          url: endpoint,
        },
        token,
        remember,
      );
      setToken('');
    } catch (e) {
      setError(String(e));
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
  function edit(c: ConnectionConfig) {
    setEditing(c.id);
    setName(c.name);
    setUrl(c.url);
    setToken('');
    setAdding(true);
  }
  const prefs = usePreferences();
  if (!s.settings) return null;
  return (
    <section className="settings-page" aria-label="Settings page">
      <div className="dialog-heading">
        <h1>Settings</h1>
        <IconButton label="Close settings" onClick={() => useBridge.setState({ settings: false })}>
          <X size={18} />
        </IconButton>
      </div>
      <p className="sr-only">Manage agent connections, appearance, and Bridge information.</p>
      <div className="settings-layout">
        <nav aria-label="Settings">
          <button
            className={tab === 'connections' ? 'selected' : ''}
            onClick={() => setTab('connections')}
          >
            <Server size={17} />
            Connections
          </button>
          <button
            className={tab === 'appearance' ? 'selected' : ''}
            onClick={() => setTab('appearance')}
          >
            <Sun size={17} />
            Appearance
          </button>
          {Object.entries({
            capabilities: ['Skills & tools', Sparkles],
            mcp: ['MCP servers', Plug],
            memory: ['Memory', Brain],
            tasks: ['Routines & tasks', Clock3],
            usage: ['Usage', Gauge],
            logs: ['Diagnostics', ScrollText],
            activity: ['Activity', Activity],
          } satisfies Record<string, [string, typeof Activity]>).map(([key, [label, Icon]]) => (
            <button key={key} className={tab === key ? 'selected' : ''} onClick={() => setTab(key)}>
              <Icon size={19} />
              {label}
            </button>
          ))}
          <button className={tab === 'about' ? 'selected' : ''} onClick={() => setTab('about')}>
            <CircleHelp size={17} />
            About Bridge
          </button>
        </nav>
        <div className="settings-body">
          {tab === 'connections' ? (
            <>
              <h2>Connections</h2>
              <p>Connect to Hermes on this computer or a server you trust.</p>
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
              {s.connections.map((c) => (
                <div className="saved-connection" key={c.id}>
                  <Radio size={18} />
                  <span>
                    <strong>{c.name}</strong>
                    <small>{c.local ? 'Local gateway' : c.url}</small>
                  </span>
                  {s.connectionId === c.id && s.status === 'connected' ? (
                    <Button variant="ghost" onClick={s.disconnect}>
                      Disconnect
                    </Button>
                  ) : (
                    <Button variant="ghost" onClick={() => void s.connect(c)}>
                      Connect
                    </Button>
                  )}
                  {!c.local && (
                    <Button variant="ghost" onClick={() => edit(c)}>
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
              ))}
              <Button
                variant="ghost"
                className="add-connection"
                onClick={() => {
                  setAdding(!adding);
                  setEditing(undefined);
                  setUrl('https://');
                  setToken('');
                }}
              >
                <Plus size={16} />
                Add remote connection
              </Button>
              {adding && (
                <form className="connection-form" onSubmit={(e) => void submit(e)}>
                  <label>
                    Connection name
                    <input
                      value={name}
                      onChange={(e) => setName(e.target.value)}
                      maxLength={80}
                      required
                    />
                  </label>
                  <label>
                    Gateway origin
                    <input
                      value={url}
                      onChange={(e) => setUrl(e.target.value)}
                      placeholder="https://hermes.example.com"
                      required
                      type="url"
                    />
                  </label>
                  <label>
                    Session token
                    <input
                      type="password"
                      value={token}
                      onChange={(e) => setToken(e.target.value)}
                      placeholder="Enter a token, or leave blank to use a saved one"
                      autoComplete="off"
                    />
                  </label>
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={remember}
                      onChange={(e) => setRemember(e.target.checked)}
                    />
                    Remember in the system credential store
                  </label>
                  <Button variant="primary" type="submit" disabled={s.status === 'connecting'}>
                    {s.status === 'connecting' ? 'Connecting…' : 'Connect to Hermes'}
                  </Button>
                </form>
              )}
              {(error || s.error) && (
                <div className="notice error" role="alert">
                  {error || s.error}
                </div>
              )}
              <div className="security-note">
                <ShieldCheck size={16} />
                <span>
                  Credentials stay on this device. Agent work and conversations stay on Hermes.
                </span>
              </div>
            </>
          ) : tab === 'appearance' ? (
            <>
              <h2>Appearance & behavior</h2>
              <p>Choose how Bridge looks on this device.</p>
              <div className="theme-options">
                {(['dark', 'light', 'system'] as const).map((theme) => (
                  <button
                    key={theme}
                    className={s.theme === theme ? 'selected' : ''}
                    onClick={() => s.setTheme(theme)}
                  >
                    {theme === 'dark' ? <Moon /> : theme === 'light' ? <Sun /> : <Laptop />}
                    <span>{theme[0].toUpperCase() + theme.slice(1)}</span>
                    {s.theme === theme && <Check size={16} />}
                  </button>
                ))}
              </div>
              <div className="preference-list">
                <label>
                  Interface size <span>{Math.round(prefs.scale * 100)}%</span>
                  <input
                    aria-label="Interface size"
                    type="range"
                    min="0.75"
                    max="1.5"
                    step="0.05"
                    value={prefs.scale}
                    onChange={(e) => usePreferences.setState({ scale: Number(e.target.value) })}
                  />
                </label>
                <label>
                  Chat text size <span>{Math.round(prefs.textScale * 100)}%</span>
                  <input
                    aria-label="Chat text size"
                    type="range"
                    min="0.8"
                    max="1.5"
                    step="0.05"
                    value={prefs.textScale}
                    onChange={(e) => usePreferences.setState({ textScale: Number(e.target.value) })}
                  />
                </label>
                {(
                  [
                    ['streaming', 'Stream response text'],
                    ['showToolActivity', 'Show tool activity in chats'],
                    ['compactTools', 'Compact tool activity'],
                    ['enterToSend', 'Enter sends messages'],
                    ['reduceMotion', 'Reduce animation'],
                    ['notify', 'Show in-app activity alerts'],
                  ] as const
                ).map(([key, label]) => (
                  <label className="management-toggle" key={key}>
                    <span>{label}</span>
                    <input
                      type="checkbox"
                      checked={prefs[key]}
                      onChange={(e) => usePreferences.setState({ [key]: e.target.checked })}
                    />
                  </label>
                ))}
                <Button
                  onClick={() =>
                    usePreferences.setState({
                      scale: 1,
                      textScale: 1,
                      streaming: true,
                      compactTools: false,
                      showToolActivity: true,
                      enterToSend: true,
                      reduceMotion: false,
                    })
                  }
                >
                  Reset display & chat preferences
                </Button>
              </div>
            </>
          ) : tab === 'activity' ? (
            <section>
              <h2>Agent activity</h2>
              <p>
                Recent events from this connection. Approval requests remain in their conversations.
              </p>
              {activity.map((item) => (
                <div className="management-row" key={item.id}>
                  <time>{new Date(item.at).toLocaleTimeString()}</time>
                  <strong>{item.title}</strong>
                </div>
              ))}
              {!activity.length && <p>No recent events.</p>}
            </section>
          ) : tab !== 'about' ? (
            <Management key={`${s.profile}:${tab}`} section={tab} />
          ) : (
            <>
              <h2>Bridge</h2>
              <p>An independent, open-source workspace for your AI agents.</p>
              <p className="version">Version 0.1.0 · Desktop foundation</p>
              <p>
                This build supports Hermes chat and Bot Screen integration. Voice and mobile native
                integrations remain in later phases. Management features depend on the connected
                Hermes version.
              </p>
              <p>
                Connections and history are private. Bridge has no telemetry and no sync service;
                Hermes is the source of truth across devices.
              </p>
            </>
          )}
        </div>
      </div>
    </section>
  );
}
