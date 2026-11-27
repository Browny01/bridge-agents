import { useShallow } from 'zustand/react/shallow';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useActivity } from '../lib/activity';
import { Management } from './Management';
import { AccountSettings } from './AccountSettings';
import { DesktopUpdate } from './DesktopUpdate';
import { accents, defaultPreferences, usePreferences, type Accent } from '../lib/preferences';
import { isMac } from '../lib/platform';
import {
  Activity,
  Brain,
  Clock3,
  Gauge,
  ScrollText,
  Sparkles,
  Plug,
  ChevronRight,
  CircleHelp,
  Keyboard,
  Laptop,
  Palette,
  Plus,
  Radio,
  Server,
  ShieldCheck,
  Trash2,
  X,
  type LucideIcon,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import { validateEndpoint, type ConnectionConfig } from '@bridge/core';
import { useBridge } from '../lib/store';
import { nativeAvailable } from '../lib/native';
import { BridgeMark } from './Brand';
import { Group, Kbd, Row, Segmented, Slider, Swatch, Toggle } from './settings-ui';

const sections: { heading: string; items: [string, string, LucideIcon][] }[] = [
  {
    heading: 'General',
    items: [
      ['connections', 'Connections', Server],
      ['appearance', 'Appearance', Palette],
      ['account', 'Bridge Account', ShieldCheck],
    ],
  },
  {
    heading: 'Agent',
    items: [
      ['capabilities', 'Skills & tools', Sparkles],
      ['mcp', 'MCP servers', Plug],
      ['memory', 'Memory', Brain],
      ['tasks', 'Routines & tasks', Clock3],
    ],
  },
  {
    heading: 'System',
    items: [
      ['usage', 'Usage', Gauge],
      ['logs', 'Diagnostics', ScrollText],
      ['activity', 'Activity', Activity],
      ['shortcuts', 'Shortcuts', Keyboard],
      ['about', 'About Bridge', CircleHelp],
    ],
  },
];

function ThemeCard({
  theme,
  active,
  onClick,
}: {
  theme: 'dark' | 'light' | 'system';
  active: boolean;
  onClick: () => void;
}) {
  return (
    <button className="theme-card" aria-pressed={active} onClick={onClick}>
      <span className={`theme-preview theme-preview-${theme}`} aria-hidden="true">
        <i />
        <b />
        <b />
        <em />
      </span>
      <span className="theme-label">{theme[0].toUpperCase() + theme.slice(1)}</span>
    </button>
  );
}

function Appearance() {
  const theme = useBridge((state) => state.theme);
  const setTheme = useBridge((state) => state.setTheme);
  const s = { theme, setTheme };
  const prefs = usePreferences();
  const set = usePreferences.setState;
  const dark =
    s.theme === 'dark' ||
    (s.theme === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
  return (
    <>
      <h2>Appearance & behavior</h2>
      <p className="s-lead">Choose how Bridge looks and feels on this device.</p>
      <Group title="Theme">
        <div className="theme-grid">
          {(['dark', 'light', 'system'] as const).map((theme) => (
            <ThemeCard
              key={theme}
              theme={theme}
              active={s.theme === theme}
              onClick={() => s.setTheme(theme)}
            />
          ))}
        </div>
        <Row title="Accent color" hint="Used for links, focus rings and highlights.">
          <div className="swatches">
            {(Object.keys(accents) as Accent[]).map((key) => (
              <Swatch
                key={key}
                label={accents[key].label}
                color={dark ? accents[key].dark : accents[key].light}
                active={prefs.accent === key}
                onClick={() => set({ accent: key })}
              />
            ))}
          </div>
        </Row>
      </Group>
      <Group title="Display">
        <Slider
          label="Interface size"
          value={prefs.scale}
          min={0.75}
          max={1.5}
          step={0.05}
          onChange={(scale) => set({ scale })}
        />
        <Slider
          label="Chat text size"
          value={prefs.textScale}
          min={0.8}
          max={1.5}
          step={0.05}
          onChange={(textScale) => set({ textScale })}
        />
        <Segmented
          label="Chat width"
          hint="How wide conversations can grow on large screens."
          value={prefs.chatWidth}
          options={[
            { value: 'narrow', label: 'Narrow' },
            { value: 'normal', label: 'Normal' },
            { value: 'wide', label: 'Wide' },
          ]}
          onChange={(chatWidth) => set({ chatWidth })}
        />
        <Segmented
          label="Message spacing"
          value={prefs.density}
          options={[
            { value: 'comfortable', label: 'Comfortable' },
            { value: 'compact', label: 'Compact' },
          ]}
          onChange={(density) => set({ density })}
        />
        <Segmented
          label="Chat font"
          value={prefs.font}
          options={[
            { value: 'sans', label: 'Sans' },
            { value: 'serif', label: 'Serif' },
            { value: 'mono', label: 'Mono' },
          ]}
          onChange={(font) => set({ font })}
        />
        <Toggle
          label="Message bubbles"
          hint="Turn off for a flat, document-style transcript."
          checked={prefs.bubbles}
          onChange={(bubbles) => set({ bubbles })}
        />
        <Toggle
          label="Show bot previews in the sidebar"
          checked={prefs.botPreviews}
          onChange={(botPreviews) => set({ botPreviews })}
        />
      </Group>
      <Group title="Chat">
        <Toggle
          label="Stream response text"
          hint="Show words as they arrive."
          checked={prefs.streaming}
          onChange={(streaming) => set({ streaming })}
        />
        <Toggle
          label="Show tool activity in chats"
          hint="Display commands and tool results inline."
          checked={prefs.showToolActivity}
          onChange={(showToolActivity) => set({ showToolActivity })}
        />
        <Toggle
          label="Compact tool activity"
          checked={prefs.compactTools}
          onChange={(compactTools) => set({ compactTools })}
        />
        <Toggle
          label="Enter sends messages"
          hint="Use Shift+Enter for a new line."
          checked={prefs.enterToSend}
          onChange={(enterToSend) => set({ enterToSend })}
        />
        <Toggle
          label="Follow new messages"
          hint="Keep the latest reply in view while it streams."
          checked={prefs.autoScroll}
          onChange={(autoScroll) => set({ autoScroll })}
        />
        <Toggle
          label="Wrap long code lines"
          checked={prefs.wrapCode}
          onChange={(wrapCode) => set({ wrapCode })}
        />
        <Toggle
          label="Suggest starter prompts"
          hint="Show quick ideas in empty conversations."
          checked={prefs.starterPrompts}
          onChange={(starterPrompts) => set({ starterPrompts })}
        />
      </Group>
      <Group title="Motion & alerts">
        <Toggle
          label="Reduce animation"
          hint="Turns off transitions and motion effects."
          checked={prefs.reduceMotion}
          onChange={(reduceMotion) => set({ reduceMotion })}
        />
        <Toggle
          label="Show in-app activity alerts"
          checked={prefs.notify}
          onChange={(notify) => set({ notify })}
        />
      </Group>
      <div className="s-footer">
        <Button onClick={() => set({ ...defaultPreferences })}>
          Reset display & chat preferences
        </Button>
      </div>
    </>
  );
}

function Shortcuts() {
  const mod = isMac ? '⌘' : 'Ctrl';
  const rows: [string, string[]][] = [
    ['Search conversations & actions', [mod, 'K']],
    ['New conversation', [mod, 'N']],
    ['Open settings', [mod, ',']],
    ['Toggle sidebar', [mod, 'B']],
    ['Send message', ['Enter']],
    ['New line', ['Shift', 'Enter']],
  ];
  return (
    <>
      <h2>Keyboard shortcuts</h2>
      <p className="s-lead">Move around Bridge without leaving the keyboard.</p>
      <Group>
        {rows.map(([label, keys]) => (
          <Row key={label} title={label}>
            <span className="keys">
              {keys.map((k) => (
                <Kbd key={k}>{k}</Kbd>
              ))}
            </span>
          </Row>
        ))}
      </Group>
    </>
  );
}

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
  const nav = useRef<HTMLElement>(null);
  useEffect(() => {
    // On phones the section list scrolls sideways; keep the active pill in view.
    nav.current
      ?.querySelector('[aria-current="page"]')
      ?.scrollIntoView({ inline: 'center', block: 'nearest', behavior: 'smooth' });
  }, [tab, s.settings]);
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
  if (!s.settings) return null;
  return (
    <section className="settings-page" aria-label="Settings page">
      <header className="settings-top" data-tauri-drag-region>
        <h1>Settings</h1>
        <IconButton label="Close settings" onClick={() => useBridge.setState({ settings: false })}>
          <X size={18} />
        </IconButton>
      </header>
      <p className="sr-only">Manage agent connections, appearance, and Bridge information.</p>
      <div className="settings-layout">
        <nav aria-label="Settings" ref={nav}>
          {sections.map((group) => (
            <div className="settings-nav-group" key={group.heading}>
              <span className="settings-nav-label">{group.heading}</span>
              {group.items.map(([key, label, Icon]) => (
                <button
                  key={key}
                  className={tab === key ? 'selected' : ''}
                  aria-current={tab === key ? 'page' : undefined}
                  onClick={() => setTab(key)}
                >
                  <Icon size={18} />
                  {label}
                </button>
              ))}
            </div>
          ))}
        </nav>
        <div className="settings-body">
          <div className="settings-content" key={tab}>
            {tab === 'connections' ? (
              <>
                <h2>Connections</h2>
                <p className="s-lead">Connect to Hermes on this computer or a server you trust.</p>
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
                {s.connections.map((c) => {
                  const live =
                    (s.connectionId === c.id && s.status === 'connected') ||
                    Boolean(s.backgroundProfiles[c.id]);
                  return (
                    <div className="saved-connection" key={c.id} data-live={live}>
                      <Radio size={18} />
                      <span>
                        <strong>{c.name}</strong>
                        <small>
                          {c.local ? 'Local gateway' : c.url}
                          {s.backgroundProfiles[c.id] ? ' · Connected' : ''}
                        </small>
                      </span>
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
                  );
                })}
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
              <Appearance />
            ) : tab === 'account' ? (
              <AccountSettings />
            ) : tab === 'shortcuts' ? (
              <Shortcuts />
            ) : tab === 'activity' ? (
              <section>
                <h2>Agent activity</h2>
                <p className="s-lead">
                  Recent events from this connection. Approval requests remain in their
                  conversations.
                </p>
                {activity.map((item) => (
                  <div className="management-row" key={item.id}>
                    <time>{new Date(item.at).toLocaleTimeString()}</time>
                    <strong>{item.title}</strong>
                  </div>
                ))}
                {!activity.length && <p className="muted">No recent events.</p>}
              </section>
            ) : tab !== 'about' ? (
              <Management key={`${s.profile}:${tab}`} section={tab} />
            ) : (
              <>
                <div className="about-hero">
                  <BridgeMark />
                  <div>
                    <h2>Bridge</h2>
                    <p>An independent, open-source workspace for your AI agents.</p>
                  </div>
                </div>
                <DesktopUpdate />
                <Group>
                  <Row
                    title="Hermes chat & Bot Screen"
                    hint="Management features depend on the connected Hermes version."
                  >
                    <span className="pill">Supported</span>
                  </Row>
                  <Row title="Voice & native mobile extras" hint="Planned for a later release.">
                    <span className="pill pill-muted">Later</span>
                  </Row>
                  <Row
                    title="Privacy"
                    hint="No telemetry. Conversations stay on your Hermes gateway. Optional Bridge Accounts can sync your appearance preferences."
                  >
                    <ShieldCheck size={18} />
                  </Row>
                </Group>
              </>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
