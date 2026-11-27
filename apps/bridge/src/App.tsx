import type { AgentProfile } from '@bridge/core';
import { useShallow } from 'zustand/react/shallow';
import { lazy, Suspense, useEffect, useState } from 'react';
import * as Tooltip from '@radix-ui/react-tooltip';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import * as Dialog from '@radix-ui/react-dialog';
import {
  ChevronLeft,
  History,
  Users,
  MessageSquarePlus,
  Monitor,
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  Plug,
  Plus,
  Search,
  Settings2,
  Paintbrush,
  Pin,
  PinOff,
  WifiOff,
  X,
} from 'lucide-react';
import { Button, IconButton } from '@bridge/ui';
import { useBridge } from './lib/store';
import { BotAvatar, BridgeMark } from './components/Brand';
const Plugins = lazy(() => import('./components/Plugins').then((m) => ({ default: m.Plugins })));
import { SidebarPreview } from './components/SidebarPreview';
const Groups = lazy(() => import('./components/Groups').then((m) => ({ default: m.Groups })));
const Settings = lazy(() => import('./components/Settings').then((m) => ({ default: m.Settings })));
import { Chat } from './components/Chat';
import { Computer } from './components/Computer';
import { TaskSummary } from './components/TaskSummary';
import { useActivity } from './lib/activity';
import { usePreferences } from './lib/preferences';
const AddBot = lazy(() => import('./components/AddBot').then((m) => ({ default: m.AddBot })));

export default function App() {
  const s = useBridge(
    useShallow(({ conversations, ...rest }) => {
      void conversations;
      return rest;
    }),
  );
  const prefs = usePreferences();
  const [pins, setPins] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem('bridge.pins.v1') ?? '[]');
    } catch {
      return [];
    }
  });
  const sidebarBots = [
    ...s.profiles.map((profile) => ({ ...profile, gatewayId: s.connectionId })),
    ...Object.entries(s.backgroundProfiles).flatMap(([gatewayId, profiles]) =>
      profiles.map((profile) => ({ ...profile, gatewayId })),
    ),
  ];
  const pinKey = (bot: (typeof sidebarBots)[number]) => `${bot.gatewayId}:${bot.id}`;
  const gatewayName = (id?: string) => s.connections.find((c) => c.id === id)?.name;
  const isSelected = (bot: (typeof sidebarBots)[number]) =>
    s.connectionId === bot.gatewayId && s.profile === bot.id;
  const togglePin = (bot: (typeof sidebarBots)[number]) => {
    const key = pinKey(bot);
    const next = pins.includes(key) ? pins.filter((p) => p !== key) : [...pins, key];
    setPins(next);
    localStorage.setItem('bridge.pins.v1', JSON.stringify(next));
  };
  useEffect(() => {
    document.documentElement.style.setProperty('--ui-scale', String(prefs.scale));
    document.documentElement.style.setProperty('--text-scale', String(prefs.textScale));
    const root = document.documentElement;
    root.dataset.reduceMotion = String(prefs.reduceMotion);
    root.dataset.accent = prefs.accent;
    root.dataset.width = prefs.chatWidth;
    root.dataset.density = prefs.density;
    root.dataset.font = prefs.font;
    root.dataset.bubbles = String(prefs.bubbles);
    root.dataset.wrapCode = String(prefs.wrapCode);
  }, [
    prefs.scale,
    prefs.textScale,
    prefs.reduceMotion,
    prefs.accent,
    prefs.chatWidth,
    prefs.density,
    prefs.font,
    prefs.bubbles,
    prefs.wrapCode,
  ]);
  const [plugins, setPlugins] = useState(false);
  const [palette, setPalette] = useState(false);
  const [query, setQuery] = useState('');
  const [historyLimit, setHistoryLimit] = useState(200);
  const [historyResults, setHistoryResults] = useState<typeof s.sessions>();
  useEffect(() => {
    if (!palette || !s.provider) return;
    let current = true;
    const timer = setTimeout(() => {
      void Promise.all([
        s.provider!.sessions(s.profile, { limit: historyLimit }),
        query ? s.provider!.sessions(s.profile, { title: query, limit: 1 }) : Promise.resolve([]),
      ])
        .then(([rows, exact]) => {
          if (current)
            setHistoryResults([
              ...new Map([...rows, ...exact].map((row) => [row.id, row])).values(),
            ]);
        })
        .catch((e) => {
          if (current) useBridge.setState({ error: String(e) });
        });
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [palette, query, historyLimit, s.provider, s.profile]);
  const [inspector, setInspector] = useState(() => innerWidth >= 1100);
  const latestActivity = useActivity((s) => s.items[0]);
  const [dismissedActivity, setDismissedActivity] = useState<string>();
  const [adding, setAdding] = useState(false);
  const [groups, setGroups] = useState(false);
  const [editing, setEditing] = useState<AgentProfile>();
  const [inspectorWidth, setInspectorWidth] = useState(() =>
    Math.min(440, Math.round(innerWidth * 0.312)),
  );
  const bot = s.profiles.find((p) => p.id === s.profile);
  const connection = s.connections.find((c) => c.id === s.connectionId);
  const report = (e: unknown) => useBridge.setState({ error: String(e) });
  const settings = () =>
    useBridge.setState({ settings: true, ...(innerWidth < 760 ? { sidebar: false } : {}) });

  useEffect(() => {
    const mq = matchMedia('(prefers-color-scheme: dark)');
    const update = () => {
      document.documentElement.dataset.theme =
        s.theme === 'system' ? (mq.matches ? 'dark' : 'light') : s.theme;
    };
    update();
    mq.addEventListener('change', update);
    return () => mq.removeEventListener('change', update);
  }, [s.theme]);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (!(e.metaKey || e.ctrlKey)) return;
      if (e.key === 'k') {
        e.preventDefault();
        setPalette((v) => !v);
      }
      if (e.key === 'n') {
        e.preventDefault();
        useBridge.getState().newChat();
      }
      if (e.key === ',') {
        e.preventDefault();
        useBridge.setState({ settings: true });
      }
      if (e.key === 'b') {
        e.preventDefault();
        useBridge.setState((state) => ({ sidebar: !state.sidebar }));
      }
    }
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);
  useEffect(() => {
    // Edge swipe opens the bot list on phones; swiping it back to the left closes it.
    let start: { x: number; y: number; open: boolean } | undefined;
    const down = (e: TouchEvent) => {
      if (innerWidth >= 760 || e.touches.length !== 1) return;
      const t = e.touches[0];
      const open = useBridge.getState().sidebar;
      start = t.clientX < 24 || open ? { x: t.clientX, y: t.clientY, open } : undefined;
    };
    const up = (e: TouchEvent) => {
      if (!start) return;
      const t = e.changedTouches[0];
      const dx = t.clientX - start.x;
      const dy = Math.abs(t.clientY - start.y);
      if (dy < 60 && !start.open && dx > 70) useBridge.setState({ sidebar: true });
      if (dy < 60 && start.open && dx < -70) useBridge.setState({ sidebar: false });
      start = undefined;
    };
    window.addEventListener('touchstart', down, { passive: true });
    window.addEventListener('touchend', up, { passive: true });
    return () => {
      window.removeEventListener('touchstart', down);
      window.removeEventListener('touchend', up);
    };
  }, []);
  async function selectBot(id: string, gatewayId?: string) {
    if (s.busy) return;
    if (innerWidth < 760) useBridge.setState({ sidebar: false });
    try {
      if (gatewayId !== s.connectionId) {
        const connection = s.connections.find((c) => c.id === gatewayId);
        if (!connection) return;
        await s.connect(connection);
        if (useBridge.getState().status !== 'connected') return;
      }
      await s.setProfile(id);
    } catch (e) {
      report(e);
    }
  }
  const commands = [
    { label: 'New conversation', run: () => s.newChat() },
    { label: 'Add bot', run: () => setAdding(true) },
    { label: 'Open computer', run: () => setInspector(true) },
    { label: 'Manage connections', run: settings },
    { label: 'Toggle appearance', run: () => s.setTheme(s.theme === 'dark' ? 'light' : 'dark') },
    ...(historyResults ?? s.sessions).map((c) => ({
      label: c.title,
      run: () => void s.openSession(c.id),
    })),
  ].filter((c) => c.label.toLowerCase().includes(query.toLowerCase()));
  return (
    <Tooltip.Provider delayDuration={350}>
      <Suspense
        fallback={
          <div role="status" className="notice">
            Loading workspace…
          </div>
        }
      >
        <div
          className={`app-shell ${s.sidebar ? 'sidebar-open' : 'sidebar-closed'} ${inspector ? 'inspector-open' : ''}`}
        >
          <aside
            className="sidebar"
            aria-label="Bots"
            data-open={s.sidebar}
            aria-hidden={!s.sidebar}
            inert={!s.sidebar}
          >
            <div className="sidebar-inner">
              <div className="sidebar-toolbar" data-tauri-drag-region>
                <IconButton
                  label="Collapse sidebar"
                  onClick={() => useBridge.setState({ sidebar: false })}
                >
                  <PanelLeftClose size={18} />
                </IconButton>
                <Dropdown.Root>
                  <Dropdown.Trigger asChild>
                    <button className="icon-button" aria-label="Add bot or group">
                      <Plus size={21} strokeWidth={1.5} />
                    </button>
                  </Dropdown.Trigger>
                  <Dropdown.Portal>
                    <Dropdown.Content className="dropdown-content" align="end" sideOffset={6}>
                      <Dropdown.Item onSelect={() => setAdding(true)}>
                        <Plus size={17} />
                        New bot
                      </Dropdown.Item>
                      <Dropdown.Item onSelect={() => setGroups(true)}>
                        <Users size={17} />
                        Group chats
                      </Dropdown.Item>
                    </Dropdown.Content>
                  </Dropdown.Portal>
                </Dropdown.Root>
              </div>
              <label className="bot-search">
                <Search size={16} />
                <input
                  aria-label="Search bots"
                  placeholder="Search"
                  value={s.search}
                  onChange={(e) => useBridge.setState({ search: e.target.value })}
                />
              </label>
              <nav className="bot-list" aria-label="Bots">
                <div className="pinned-bots">
                  {sidebarBots
                    .filter(
                      (p) =>
                        pins.includes(pinKey(p)) &&
                        p.name.toLowerCase().includes(s.search.toLowerCase()),
                    )
                    .map((p) => (
                      <div className="pinned-tile" key={pinKey(p)}>
                        <button
                          className="pinned-select"
                          aria-label={p.name}
                          title={gatewayName(p.gatewayId)}
                          aria-current={isSelected(p) ? 'true' : undefined}
                          onClick={() => void selectBot(p.id, p.gatewayId)}
                        >
                          <BotAvatar id={p.id} appearance={p.appearance} />
                          <span>{p.name}</span>
                        </button>
                        <button
                          className="pin-bot"
                          aria-label={`Unpin ${p.name}`}
                          aria-pressed="true"
                          onClick={() => togglePin(p)}
                        >
                          <PinOff size={13} />
                        </button>
                      </div>
                    ))}
                </div>
                {sidebarBots
                  .toSorted(
                    (a, b) =>
                      Number(pins.includes(pinKey(b))) - Number(pins.includes(pinKey(a))) ||
                      (b.lastActive ?? 0) - (a.lastActive ?? 0),
                  )
                  .filter(
                    (p) =>
                      !pins.includes(pinKey(p)) &&
                      p.name.toLowerCase().includes(s.search.toLowerCase()),
                  )
                  .map((p) => (
                    <div className="bot-row-wrap" key={pinKey(p)}>
                      <button
                        className={`bot-row ${isSelected(p) ? 'selected' : ''}`}
                        aria-current={isSelected(p) ? 'true' : undefined}
                        disabled={s.busy}
                        key={pinKey(p)}
                        onClick={() => void selectBot(p.id, p.gatewayId)}
                      >
                        <BotAvatar id={p.id} appearance={p.appearance} />
                        <span className="bot-copy">
                          <span className="bot-line">
                            <strong>{p.name}</strong>
                            {Object.keys(s.backgroundProfiles).length > 0 && (
                              <small title={gatewayName(p.gatewayId)}>
                                {gatewayName(p.gatewayId)}
                              </small>
                            )}
                            {!!p.lastActive && (
                              <time dateTime={new Date(p.lastActive * 1000).toISOString()}>
                                {new Date(p.lastActive * 1000).toLocaleTimeString([], {
                                  hour: 'numeric',
                                  minute: '2-digit',
                                })}
                              </time>
                            )}
                          </span>
                          {prefs.botPreviews && (
                            <span className="bot-preview">
                              <SidebarPreview text={p.preview || 'No messages yet'} />
                            </span>
                          )}
                        </span>
                      </button>
                      <button
                        className="pin-bot"
                        aria-pressed={pins.includes(pinKey(p))}
                        aria-label={`${pins.includes(pinKey(p)) ? 'Unpin' : 'Pin'} ${p.name}`}
                        onClick={() => togglePin(p)}
                      >
                        {pins.includes(pinKey(p)) ? <PinOff size={14} /> : <Pin size={14} />}
                      </button>
                    </div>
                  ))}
                {!sidebarBots.length && (
                  <button className="first-bot" onClick={() => setAdding(true)}>
                    <span className="add-avatar">
                      <Plus size={22} />
                    </span>
                    <span>Connect your first bot</span>
                  </button>
                )}
                {sidebarBots.length > 0 &&
                  !sidebarBots.some((p) =>
                    p.name.toLowerCase().includes(s.search.toLowerCase()),
                  ) && <p className="sidebar-empty">No bots found</p>}
              </nav>
              <div className="sidebar-bottom">
                <button onClick={() => setPlugins(true)}>
                  <span className="footer-icon">
                    <Plug size={19} />
                  </span>
                  Plugins
                </button>
                <button onClick={settings}>
                  <BridgeMark />
                  <span>Settings</span>
                </button>
              </div>
            </div>
          </aside>
          <button
            className="sidebar-scrim"
            aria-label="Close navigation"
            data-open={s.sidebar}
            tabIndex={s.sidebar ? 0 : -1}
            aria-hidden={!s.sidebar}
            onClick={() => useBridge.setState({ sidebar: false })}
          />
          <main className="main-workspace">
            <Settings />
            {plugins && <Plugins onClose={() => setPlugins(false)} />}
            <div className={`main-chat-view ${s.settings ? 'hidden' : ''}`}>
              <header className="chat-header" data-tauri-drag-region>
                <div>
                  {!s.sidebar && (
                    <IconButton
                      label="Show bots"
                      onClick={() => useBridge.setState({ sidebar: true })}
                    >
                      <PanelLeftOpen size={18} />
                    </IconButton>
                  )}
                  {bot ? (
                    <BotAvatar id={bot.id} appearance={bot.appearance} small />
                  ) : (
                    <BridgeMark />
                  )}
                  <span>{bot?.name ?? 'Bridge'}</span>
                  {s.status === 'connecting' && <span className="header-status">Connecting…</span>}
                </div>
                <div>
                  <Dropdown.Root>
                    <Dropdown.Trigger asChild>
                      <button className="icon-button" aria-label="Conversation options">
                        <MoreHorizontal size={19} />
                      </button>
                    </Dropdown.Trigger>
                    <Dropdown.Portal>
                      <Dropdown.Content className="dropdown-content" align="end" sideOffset={6}>
                        <Dropdown.Item
                          disabled={s.status !== 'connected'}
                          onSelect={() => s.newChat()}
                        >
                          <MessageSquarePlus size={16} />
                          New conversation
                        </Dropdown.Item>
                        <Dropdown.Item
                          onSelect={() => {
                            setQuery('');
                            setPalette(true);
                          }}
                        >
                          <History size={16} />
                          Conversation history
                        </Dropdown.Item>
                        <Dropdown.Item disabled={!bot} onSelect={() => setEditing(bot)}>
                          <Paintbrush size={16} />
                          Customize bot
                        </Dropdown.Item>
                        <Dropdown.Item onSelect={settings}>
                          <Settings2 size={16} />
                          Connection settings
                        </Dropdown.Item>
                      </Dropdown.Content>
                    </Dropdown.Portal>
                  </Dropdown.Root>
                  <IconButton
                    label={inspector ? 'Hide bot details' : 'Show bot details'}
                    aria-expanded={inspector}
                    onClick={() => setInspector(!inspector)}
                  >
                    <Monitor size={18} />
                  </IconButton>
                </div>
              </header>
              {prefs.notify && latestActivity && latestActivity.id !== dismissedActivity && (
                <div className="activity-alert" role="status">
                  <button
                    onClick={() =>
                      useBridge.setState({ settings: true, settingsSection: 'activity' })
                    }
                  >
                    {latestActivity.title}
                  </button>
                  <IconButton
                    label="Dismiss activity"
                    onClick={() => setDismissedActivity(latestActivity.id)}
                  >
                    <X size={14} />
                  </IconButton>
                </div>
              )}
              {s.error && (
                <div className="connection-error" role="alert">
                  <WifiOff size={16} />
                  <span>{s.error}</span>
                  {connection && s.status !== 'connected' && (
                    <Button variant="ghost" onClick={() => void s.connect(connection)}>
                      Reconnect
                    </Button>
                  )}
                  <IconButton
                    label="Dismiss error"
                    onClick={() => useBridge.setState({ error: undefined })}
                  >
                    <X size={14} />
                  </IconButton>
                </div>
              )}
              <Chat />
            </div>
          </main>
          <aside
            className={`bot-inspector ${inspector && !s.settings ? '' : 'hidden'}`}
            style={{ width: inspectorWidth }}
            aria-label="Bot details"
          >
            <div
              className="panel-resize"
              role="separator"
              aria-label="Resize bot details"
              aria-orientation="vertical"
              aria-valuenow={inspectorWidth}
              aria-valuemin={290}
              aria-valuemax={520}
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
                  e.preventDefault();
                  setInspectorWidth((v) =>
                    Math.max(290, Math.min(520, v + (e.key === 'ArrowLeft' ? 20 : -20))),
                  );
                }
              }}
              onPointerDown={(e) => {
                e.currentTarget.setPointerCapture(e.pointerId);
              }}
              onPointerMove={(e) => {
                if (e.currentTarget.hasPointerCapture(e.pointerId))
                  setInspectorWidth(Math.max(290, Math.min(520, innerWidth - e.clientX)));
              }}
              onPointerUp={(e) => e.currentTarget.releasePointerCapture(e.pointerId)}
            />
            <header className="inspector-header">
              <IconButton label="Close bot details" onClick={() => setInspector(false)}>
                <ChevronLeft size={19} />
              </IconButton>
              <IconButton label="Bot connection settings" onClick={settings}>
                <Settings2 size={18} />
              </IconButton>
            </header>
            <div className="inspector-content">
              <Computer />
              <p className="screen-caption">{bot ? `${bot.name}’s screen` : 'Bot screen'}</p>
              <TaskSummary key={s.profile} />
            </div>
          </aside>
        </div>
        {groups && (
          <Suspense fallback={null}>
            <Groups onClose={() => setGroups(false)} />
          </Suspense>
        )}
        {adding && <AddBot open onOpenChange={setAdding} />}
        {editing && (
          <AddBot
            key={editing.id}
            open
            profile={editing}
            onOpenChange={(open) => {
              if (!open) setEditing(undefined);
            }}
          />
        )}
        <Dialog.Root open={palette} onOpenChange={setPalette}>
          <Dialog.Portal>
            <Dialog.Overlay className="dialog-overlay" />
            <Dialog.Content className="command-dialog">
              <Dialog.Title className="sr-only">Conversation history and commands</Dialog.Title>
              <Dialog.Description className="sr-only">
                Find a conversation for the selected bot or choose an action.
              </Dialog.Description>
              <div className="command-input">
                <Search size={19} />
                <input
                  autoFocus
                  placeholder="Search conversations and actions"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
                <IconButton label="Close command palette" onClick={() => setPalette(false)}>
                  <X size={16} />
                </IconButton>
              </div>
              <p className="field-hint">
                Search loaded titles · Load more to include older conversations
              </p>
              <div className="command-results">
                {commands.map((c, i) => (
                  <button
                    key={i}
                    onClick={() => {
                      c.run();
                      setPalette(false);
                      setQuery('');
                    }}
                  >
                    {c.label}
                  </button>
                ))}
                {!commands.length && <p>No matching conversations or actions.</p>}
                <button onClick={() => setHistoryLimit((n) => n + 200)}>
                  Load more conversations
                </button>
              </div>
            </Dialog.Content>
          </Dialog.Portal>
        </Dialog.Root>
      </Suspense>
    </Tooltip.Provider>
  );
}
