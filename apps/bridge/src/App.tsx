import { useShallow } from 'zustand/react/shallow';
import { lazy, Suspense, useEffect, useState } from 'react';
import * as Tooltip from '@radix-ui/react-tooltip';
import * as Dropdown from '@radix-ui/react-dropdown-menu';
import * as Dialog from '@radix-ui/react-dialog';
import {
  ChevronLeft,
  FolderPlus,
  History,
  Users,
  MessageSquarePlus,
  PanelRight,
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftOpen,
  Plug,
  Plus,
  Search,
  Settings2,
  Settings as Gear,
  SlidersHorizontal,
  WifiOff,
  X,
} from 'lucide-react';
import { Button, IconButton, SegmentedTabs } from '@bridge/ui';
import { useBridge } from './lib/store';
import { BotAvatar, BridgeMark } from './components/Brand';
import { logoPlatform } from './components/platformLogos';
const Plugins = lazy(() => import('./components/Plugins').then((m) => ({ default: m.Plugins })));
import { BotList } from './components/BotList';
import { keepSettingsFocus } from './lib/settingsFocus';
import { useFolders } from './lib/folders';
const Groups = lazy(() => import('./components/Groups').then((m) => ({ default: m.Groups })));
const Settings = lazy(() => import('./components/Settings').then((m) => ({ default: m.Settings })));
import { Chat } from './components/Chat';
import { Computer } from './components/Computer';
import { TaskSummary } from './components/TaskSummary';
import { useActivity } from './lib/activity';
import { comboFor, matches, shortcutDefs, useShortcuts } from './lib/shortcuts';
import { usePreferences } from './lib/preferences';
import { isMac } from './lib/platform';
const NewAgent = lazy(() => import('./components/NewAgent').then((m) => ({ default: m.NewAgent })));
import { AgentPanel } from './components/AgentPanel';
type PanelTab = 'agent' | 'screen' | 'routines';
const panelTabs: { id: PanelTab; label: string }[] = [
  { id: 'agent', label: 'Agent' },
  { id: 'screen', label: 'Screen' },
  { id: 'routines', label: 'Routines' },
];

export default function App() {
  const s = useBridge(
    useShallow(({ conversations, ...rest }) => {
      void conversations;
      return rest;
    }),
  );
  const openChatStatus = useBridge((st) => {
    const chat = st.conversations[st.activeId ?? ''];
    return chat?.running ? 'running' : chat?.error ? 'error' : undefined;
  });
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
  const gatewayPlatform = (id?: string) => {
    const c = s.connections.find((c) => c.id === id);
    return c && logoPlatform(c);
  };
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
  const [tab, setTab] = useState<PanelTab>(() => {
    try {
      const saved = localStorage.getItem('bridge.panel-tab');
      return saved === 'screen' || saved === 'routines' ? saved : 'agent';
    } catch {
      return 'agent';
    }
  });
  const openPanel = (next: PanelTab) => {
    setTab(next);
    try {
      localStorage.setItem('bridge.panel-tab', next);
    } catch {
      /* private mode */
    }
    setInspector(true);
    useBridge.setState({ settings: false });
  };
  // "Open screen" on a handoff card shows the agent's screen panel.
  useEffect(() => {
    const open = () => openPanel('screen');
    const openAgent = () => openPanel('agent');
    window.addEventListener('bridge:open-computer', open);
    window.addEventListener('bridge:open-agent', openAgent);
    return () => {
      window.removeEventListener('bridge:open-computer', open);
      window.removeEventListener('bridge:open-agent', openAgent);
    };
  }, []);
  const latestActivity = useActivity((s) => s.items[0]);
  const [dismissedActivity, setDismissedActivity] = useState<string>();
  const [adding, setAdding] = useState(false);
  const [groups, setGroups] = useState(false);
  const [inspectorWidth, setInspectorWidth] = useState(() =>
    Math.min(440, Math.round(innerWidth * 0.312)),
  );
  const bot = s.profiles.find((p) => p.id === s.profile);
  const connection = s.connections.find((c) => c.id === s.connectionId);
  const report = (e: unknown) => useBridge.setState({ error: String(e) });
  // Settings is a full surface with its own sidebar, so the agent list steps aside while it is open.
  const agentList = s.sidebar && !s.settings;
  // Opening Settings starts on the section list on phones; desktop shows list and page together.
  const settings = () =>
    useBridge.setState({
      settings: true,
      settingsList: true,
      ...(innerWidth < 760 ? { sidebar: false } : {}),
    });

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
      const state = useBridge.getState();
      const { overrides } = useShortcuts.getState();
      const hit = shortcutDefs.find((d) => matches(e, comboFor(d.id, overrides)))?.id;
      if (hit === 'stop') {
        // Esc only stops a running reply when nothing else (menu, dialog, field) claimed it.
        const running = state.activeId && state.conversations[state.activeId]?.running;
        if (
          e.defaultPrevented ||
          state.settings ||
          !running ||
          document.querySelector('[role="dialog"][data-state="open"], [role="menu"]')
        )
          return;
        void state.cancel().catch((err) => useBridge.setState({ error: String(err) }));
        return;
      }
      if (!hit) {
        // ⌘1–9 switch between the agents in the sidebar.
        if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && /^[1-9]$/.test(e.key)) {
          const bot = state.profiles[Number(e.key) - 1];
          if (bot && !state.busy) {
            e.preventDefault();
            useBridge.setState({ settings: false });
            void state.setProfile(bot.id);
          }
        }
        return;
      }
      e.preventDefault();
      if (hit === 'palette') setPalette((v) => !v);
      if (hit === 'newChat') state.newChat();
      if (hit === 'settings') useBridge.setState({ settings: true, settingsList: true });
      if (hit === 'sidebar') useBridge.setState((st) => ({ sidebar: !st.sidebar }));
      if (hit === 'panel') setInspector((v) => !v);
      if (hit === 'plugins') setPlugins(true);
      if (hit === 'composer') {
        useBridge.setState({ settings: false });
        requestAnimationFrame(() =>
          document.querySelector<HTMLTextAreaElement>('.composer-row textarea')?.focus(),
        );
      }
    }
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);
  useEffect(() => {
    // Edge swipe opens the agent list on phones; swiping it back to the left closes it.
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
    { label: 'Add agent', run: () => setAdding(true) },
    { label: 'Agent settings', run: () => openPanel('agent') },
    { label: 'Open computer', run: () => openPanel('screen') },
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
          className={`app-shell ${agentList ? 'sidebar-open' : 'sidebar-closed'} ${inspector ? 'inspector-open' : ''} ${s.settings ? 'settings-open' : ''}`}
        >
          <aside
            className="sidebar"
            aria-label="Agents"
            data-open={agentList}
            aria-hidden={!agentList}
            inert={!agentList}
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
                    <button className="icon-button" aria-label="Add agent or group">
                      <Plus size={21} strokeWidth={1.5} />
                    </button>
                  </Dropdown.Trigger>
                  <Dropdown.Portal>
                    <Dropdown.Content className="dropdown-content" align="end" sideOffset={6}>
                      <Dropdown.Item aria-label="New agent" onSelect={() => setAdding(true)}>
                        <span className="menu-icon">
                          <Plus size={17} />
                        </span>
                        <span className="menu-text">
                          <strong>New agent</strong>
                          <small>Create an agent on your host</small>
                        </span>
                      </Dropdown.Item>
                      <Dropdown.Item aria-label="Group chats" onSelect={() => setGroups(true)}>
                        <span className="menu-icon">
                          <Users size={17} />
                        </span>
                        <span className="menu-text">
                          <strong>Group chats</strong>
                          <small>Put several agents in one room</small>
                        </span>
                      </Dropdown.Item>
                      <Dropdown.Separator className="menu-separator" />
                      <Dropdown.Item
                        aria-label="New folder"
                        onSelect={() => useFolders.getState().addFolder()}
                      >
                        <span className="menu-icon">
                          <FolderPlus size={17} />
                        </span>
                        <span className="menu-text">
                          <strong>New folder</strong>
                          <small>Organise the sidebar</small>
                        </span>
                      </Dropdown.Item>
                    </Dropdown.Content>
                  </Dropdown.Portal>
                </Dropdown.Root>
              </div>
              <label className="bot-search">
                <Search size={16} />
                <input
                  aria-label="Search agents"
                  placeholder="Search"
                  value={s.search}
                  onChange={(e) => useBridge.setState({ search: e.target.value })}
                />
              </label>
              <nav className="bot-list" aria-label="Agents">
                <BotList
                  bots={sidebarBots}
                  pins={pins}
                  search={s.search}
                  busy={s.busy}
                  showGateway={Object.keys(s.backgroundProfiles).length > 0}
                  showPreviews={prefs.botPreviews}
                  isSelected={isSelected}
                  statusOf={(bot) => (isSelected(bot) ? openChatStatus : undefined)}
                  gatewayName={gatewayName}
                  gatewayPlatform={gatewayPlatform}
                  togglePin={togglePin}
                  select={(bot) => void selectBot(bot.id, bot.gatewayId)}
                  onAdd={() => setAdding(true)}
                />
              </nav>
              <div className="sidebar-bottom">
                <button onClick={() => setPlugins(true)}>
                  <span className="footer-icon">
                    <Plug size={19} />
                  </span>
                  Plugins
                </button>
                <button onClick={settings} data-settings-trigger>
                  <span className="footer-icon">
                    <Gear size={19} />
                  </span>
                  Settings
                </button>
              </div>
            </div>
          </aside>
          <button
            className="sidebar-scrim"
            aria-label="Close navigation"
            data-open={agentList}
            tabIndex={agentList ? 0 : -1}
            aria-hidden={!agentList}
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
                      label="Show agents"
                      onClick={() => useBridge.setState({ sidebar: true })}
                    >
                      <PanelLeftOpen size={18} />
                    </IconButton>
                  )}
                  {bot ? (
                    <button
                      type="button"
                      className="chat-header-agent"
                      aria-label={`${bot.name} settings`}
                      title="Open agent panel"
                      onClick={() => openPanel('agent')}
                    >
                      <BotAvatar id={bot.id} appearance={bot.appearance} small />
                      <span>{bot.name}</span>
                    </button>
                  ) : (
                    <>
                      <BridgeMark />
                      <span>Bridge</span>
                    </>
                  )}
                  {s.status === 'connecting' && <span className="header-status">Connecting…</span>}
                </div>
                <div>
                  <Dropdown.Root>
                    <Dropdown.Trigger asChild>
                      <button
                        className="icon-button"
                        aria-label="Conversation options"
                        title="Conversation options"
                      >
                        <MoreHorizontal size={19} />
                      </button>
                    </Dropdown.Trigger>
                    <Dropdown.Portal>
                      <Dropdown.Content
                        className="dropdown-content"
                        align="end"
                        sideOffset={6}
                        onCloseAutoFocus={keepSettingsFocus}
                      >
                        <Dropdown.Label className="menu-label">Conversation</Dropdown.Label>
                        <Dropdown.Item
                          disabled={s.status !== 'connected'}
                          aria-keyshortcuts={`${isMac ? 'Meta' : 'Control'}+N`}
                          onSelect={() => s.newChat()}
                        >
                          <MessageSquarePlus size={16} />
                          New conversation
                          <kbd className="menu-shortcut" aria-hidden="true">
                            {isMac ? '⌘N' : 'Ctrl+N'}
                          </kbd>
                        </Dropdown.Item>
                        <Dropdown.Item
                          aria-keyshortcuts={`${isMac ? 'Meta' : 'Control'}+K`}
                          onSelect={() => {
                            setQuery('');
                            setPalette(true);
                          }}
                        >
                          <History size={16} />
                          Conversation history
                          <kbd className="menu-shortcut" aria-hidden="true">
                            {isMac ? '⌘K' : 'Ctrl+K'}
                          </kbd>
                        </Dropdown.Item>
                        <Dropdown.Separator className="menu-separator" />
                        <Dropdown.Label className="menu-label">Configure</Dropdown.Label>
                        <Dropdown.Item disabled={!bot} onSelect={() => openPanel('agent')}>
                          <SlidersHorizontal size={16} />
                          Agent settings
                        </Dropdown.Item>
                        <Dropdown.Item onSelect={settings}>
                          <Settings2 size={16} />
                          Connection settings
                        </Dropdown.Item>
                      </Dropdown.Content>
                    </Dropdown.Portal>
                  </Dropdown.Root>
                  <IconButton
                    label={inspector ? 'Hide agent details' : 'Show agent details'}
                    aria-expanded={inspector}
                    onClick={() => setInspector(!inspector)}
                  >
                    <PanelRight size={18} />
                  </IconButton>
                </div>
              </header>
              {prefs.notify && latestActivity && latestActivity.id !== dismissedActivity && (
                <div className="activity-alert" role="status">
                  <button
                    onClick={() =>
                      useBridge.setState({
                        settings: true,
                        settingsSection: 'activity',
                        settingsList: false,
                      })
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
            aria-label="Agent details"
          >
            <div
              className="panel-resize"
              role="separator"
              aria-label="Resize agent details"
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
              <IconButton label="Close agent details" onClick={() => setInspector(false)}>
                <ChevronLeft size={19} />
              </IconButton>
              <SegmentedTabs
                className="panel-tabs"
                label="Agent details"
                items={panelTabs}
                value={tab}
                onChange={openPanel}
                tabId={(id) => `panel-tab-${id}`}
                panelId={(id) => `panel-${id}`}
              />
              <IconButton label="Agent connection settings" onClick={settings}>
                <Settings2 size={18} />
              </IconButton>
            </header>
            {/* Every tab stays mounted so a live screen keeps streaming while you edit. */}
            <div
              className="inspector-content"
              role="tabpanel"
              id="panel-agent"
              aria-labelledby="panel-tab-agent"
              hidden={tab !== 'agent'}
            >
              <AgentPanel />
            </div>
            <div
              className="inspector-content"
              role="tabpanel"
              id="panel-screen"
              aria-labelledby="panel-tab-screen"
              hidden={tab !== 'screen'}
            >
              <Computer />
              <p className="screen-caption">
                {bot
                  ? `${bot.name}’s own screen. It opens apps and browses here, apart from yours.`
                  : 'Agent screen'}
              </p>
            </div>
            <div
              className="inspector-content"
              role="tabpanel"
              id="panel-routines"
              aria-labelledby="panel-tab-routines"
              hidden={tab !== 'routines'}
            >
              <TaskSummary key={s.profile} />
            </div>
          </aside>
        </div>
        {groups && (
          <Suspense fallback={null}>
            <Groups onClose={() => setGroups(false)} />
          </Suspense>
        )}
        {adding && <NewAgent onClose={() => setAdding(false)} />}
        <Dialog.Root open={palette} onOpenChange={setPalette}>
          <Dialog.Portal>
            <Dialog.Overlay className="dialog-overlay" />
            <Dialog.Content className="command-dialog">
              <Dialog.Title className="sr-only">Conversation history and commands</Dialog.Title>
              <Dialog.Description className="sr-only">
                Find a conversation for the selected agent or choose an action.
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
