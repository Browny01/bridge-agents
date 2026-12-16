import { useShallow } from 'zustand/react/shallow';
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { useActivity } from '../lib/activity';
import { Management } from './Management';
import { Providers } from './Providers';
import { Usage } from './Usage';
import { useNativeUsageClient } from '../lib/nativeUsage';
import { Connections } from './Connections';
import { AccountSettings } from './AccountSettings';
import { AgentScopeSwitcher, agentScopedSections } from './AgentScope';
import { DesktopUpdate } from './DesktopUpdate';
import { accents, defaultPreferences, usePreferences, type Accent } from '../lib/preferences';
import { isMac } from '../lib/platform';
import {
  comboFor,
  comboFromEvent,
  comboKeys,
  resetShortcuts,
  setShortcut,
  shortcutDefs,
  useShortcuts,
  type ShortcutGroup,
  type ShortcutId,
} from '../lib/shortcuts';
import { notifyPermission } from '../lib/notify';
import {
  ArrowLeft,
  Bell,
  BookOpen,
  ChevronLeft,
  X,
  ChevronRight,
  CircleCheck,
  CircleUserRound,
  Clock3,
  Gauge,
  Info,
  Keyboard,
  Link,
  Plug,
  ShieldCheck,
  ShieldQuestion,
  SquareTerminal,
  Sun,
  TriangleAlert,
  Wrench,
  type LucideIcon,
} from 'lucide-react';
import { Badge, Button, ListItem, SearchField } from '@bridge/ui';
import { useBridge } from '../lib/store';
import { restoreSettingsFocus } from '../lib/settingsFocus';
import { BridgeMark } from './Brand';
import { usePeers } from '../lib/peers';
import { Group, Kbd, Row, Segmented, Slider, Swatch, Toggle } from './settings-ui';

/**
 * Settings navigation, grouped like a system settings window. The optional fourth entry holds
 * extra words the sidebar search matches.
 */
const sections: { heading: string; items: [string, string, LucideIcon, string?][] }[] = [
  {
    heading: 'Personal',
    items: [
      ['account', 'Bridge Account', CircleUserRound, 'sync sign in login profile devices'],
      [
        'appearance',
        'Appearance',
        Sun,
        'theme dark light system accent colour color font size width bubbles chat notifications motion',
      ],
      ['shortcuts', 'Shortcuts', Keyboard, 'keyboard keys hotkeys'],
    ],
  },
  {
    heading: 'Agents',
    items: [
      ['connections', 'Connections', Link, 'hermes gateway platform host connect'],
      [
        'providers',
        'Providers',
        SquareTerminal,
        'model key api codex openai claude anthropic grok xai openrouter opencode login',
      ],
      ['capabilities', 'Skills & tools', Wrench, 'toolsets abilities'],
      ['mcp', 'MCP servers', Plug, 'plugins integrations'],
      ['memory', 'Memory', BookOpen, 'remember notes'],
      ['tasks', 'Routines & tasks', Clock3, 'schedule cron jobs'],
    ],
  },
  {
    heading: 'Workspace',
    items: [
      ['usage', 'Usage', Gauge, 'plan billing credits limits'],
      ['activity', 'Activity', Bell, 'events alerts'],
      ['logs', 'Diagnostics', SquareTerminal, 'logs debug'],
      ['about', 'About Bridge', Info, 'version update privacy'],
    ],
  },
];

/** Sections whose label, group or keywords contain every word of the query. */
function filterSections(query: string) {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return sections;
  return sections
    .map((group) => ({
      ...group,
      items: group.items.filter(([, label, , keywords = '']) => {
        const haystack = `${group.heading} ${label} ${keywords}`.toLowerCase();
        return words.every((word) => haystack.includes(word));
      }),
    }))
    .filter((group) => group.items.length);
}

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
  const peers = usePeers();
  const set = usePreferences.setState;
  const dark =
    s.theme === 'dark' ||
    (s.theme === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
  return (
    <>
      <h2>Appearance</h2>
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
          label="Show agent previews in the sidebar"
          checked={prefs.botPreviews}
          onChange={(botPreviews) => set({ botPreviews })}
        />
      </Group>
      <Group title="Chat">
        <Segmented
          label="Agents asking each other"
          hint="Any agent can ask another connected agent for help, or split a job between several, from a normal chat."
          value={peers.mode}
          options={[
            { value: 'auto', label: 'Automatic' },
            { value: 'ask', label: 'Ask me first' },
            { value: 'off', label: 'Off' },
          ]}
          onChange={(mode) => peers.setMode(mode)}
        />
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
        <SystemNotifications />
      </Group>
      <div className="s-footer">
        <Button onClick={() => set({ ...defaultPreferences })}>
          Reset display & chat preferences
        </Button>
      </div>
    </>
  );
}

/** System notifications: on only once the operating system (or browser) allows them. */
function SystemNotifications() {
  const enabled = usePreferences((p) => p.systemNotify);
  const [note, setNote] = useState<string>();
  const change = async (on: boolean) => {
    if (!on) {
      usePreferences.setState({ systemNotify: false });
      setNote(undefined);
      return;
    }
    const permission = await notifyPermission(true);
    usePreferences.setState({ systemNotify: permission === 'granted' });
    setNote(
      {
        granted: undefined,
        denied: 'Notifications are blocked for Bridge. Allow them in your system settings.',
        prompt: 'Notifications were not allowed. Turn this on again to be asked.',
        unsupported: 'This device or browser can’t show notifications from Bridge.',
      }[permission],
    );
  };
  return (
    <Toggle
      label="System notifications"
      hint={
        note ??
        'When Bridge is in the background: finished replies, approvals and errors. Reply text is never shown.'
      }
      checked={enabled}
      onChange={(on) => void change(on)}
    />
  );
}

/** A key-cap row; click it to record a new combo (Esc cancels, a taken combo is refused). */
function ShortcutRow({
  id,
  label,
  conflict,
}: {
  id: ShortcutId;
  label: string;
  conflict: (id: ShortcutId, combo: string) => string | undefined;
}) {
  const overrides = useShortcuts((s) => s.overrides);
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState('');
  const combo = comboFor(id, overrides);
  useEffect(() => {
    if (!recording) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      // Captured first so neither Settings' Esc handler nor the app's shortcuts see the press.
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') return setRecording(false);
      const next = comboFromEvent(e);
      if (!next) return;
      const taken = conflict(id, next);
      if (taken) return setError(`Already used by “${taken}”.`);
      setShortcut(id, next);
      setRecording(false);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [recording, id, conflict]);
  return (
    <Row
      title={label}
      hint={recording ? error || 'Press the new keys, or Esc to cancel.' : undefined}
    >
      <button
        type="button"
        className="keys keys-button"
        aria-label={`${label}: ${comboKeys(combo).join(' ')}. Change shortcut`}
        data-recording={recording || undefined}
        onClick={() => {
          setError('');
          setRecording((v) => !v);
        }}
        onBlur={() => setRecording(false)}
      >
        {recording ? (
          <span className="keys-hint">Press keys…</span>
        ) : (
          comboKeys(combo).map((k) => <Kbd key={k}>{k}</Kbd>)
        )}
      </button>
    </Row>
  );
}

function Shortcuts() {
  const overrides = useShortcuts((s) => s.overrides);
  const mod = isMac ? '⌘' : 'Ctrl';
  const conflict = (id: ShortcutId, combo: string) =>
    shortcutDefs.find((d) => d.id !== id && comboFor(d.id, overrides) === combo)?.label;
  const fixed: Record<ShortcutGroup, [string, string[]][]> = {
    Navigation: [['Switch agent', [mod, '1–9']]],
    Chat: [
      ['Send message', ['Enter']],
      ['New line', ['Shift', 'Enter']],
    ],
    Panels: [],
  };
  return (
    <>
      <h2>Shortcuts</h2>
      <p className="s-lead">
        Move around Bridge without leaving the keyboard. Click a shortcut to record a new one.
      </p>
      {(['Navigation', 'Chat', 'Panels'] as const).map((group) => (
        <Group key={group} title={group}>
          {shortcutDefs
            .filter((d) => d.group === group)
            .map((d) => (
              <ShortcutRow key={d.id} id={d.id} label={d.label} conflict={conflict} />
            ))}
          {fixed[group].map(([label, keys]) => (
            <Row key={label} title={label} hint="Fixed">
              <span className="keys">
                {keys.map((k) => (
                  <Kbd key={k}>{k}</Kbd>
                ))}
              </span>
            </Row>
          ))}
        </Group>
      ))}
      <div className="s-footer">
        <Button variant="ghost" disabled={!Object.keys(overrides).length} onClick={resetShortcuts}>
          Reset to defaults
        </Button>
      </div>
    </>
  );
}

const activityIcons = {
  done: [CircleCheck, 'success'],
  approval: [ShieldQuestion, 'warning'],
  error: [TriangleAlert, 'danger'],
  routine: [Clock3, 'neutral'],
} as const;
const dayFormat = new Intl.DateTimeFormat(undefined, {
  weekday: 'long',
  month: 'short',
  day: 'numeric',
});
function dayLabel(at: number) {
  const day = new Date(at).toDateString();
  if (day === new Date().toDateString()) return 'Today';
  if (day === new Date(Date.now() - 864e5).toDateString()) return 'Yesterday';
  return dayFormat.format(at);
}

function ActivitySection() {
  const activity = useActivity((state) => state.items);
  // Newest first. Group by day; consecutive identical events collapse into one row with a count.
  const days: { label: string; rows: ((typeof activity)[number] & { count: number })[] }[] = [];
  for (const item of activity) {
    const label = dayLabel(item.at);
    if (days.at(-1)?.label !== label) days.push({ label, rows: [] });
    const rows = days.at(-1)!.rows;
    const last = rows.at(-1);
    if (last && last.title === item.title && last.kind === item.kind) last.count += 1;
    else rows.push({ ...item, count: 1 });
  }
  const open = (id: string) => {
    useBridge.setState({ settings: false });
    void useBridge.getState().openSession(id, 'history');
  };
  return (
    <>
      <h2>Activity</h2>
      <p className="s-lead">
        Recent events from this connection. Approval requests remain in their conversations.
      </p>
      {days.map((day) => (
        <Group key={day.label} title={day.label}>
          {day.rows.map((item) => {
            const [Icon, tone] = activityIcons[item.kind ?? 'done'];
            return (
              <div className="s-row activity-row" key={item.id}>
                <Icon size={16} className={`activity-icon tone-${tone}`} aria-hidden="true" />
                <div className="s-row-copy">
                  <span>
                    {item.title}
                    {item.count > 1 && <em className="activity-count"> ×{item.count}</em>}
                  </span>
                </div>
                <div className="s-row-control">
                  <time dateTime={new Date(item.at).toISOString()}>
                    {new Date(item.at).toLocaleTimeString([], {
                      hour: 'numeric',
                      minute: '2-digit',
                    })}
                  </time>
                  {item.sessionId && (
                    <Button variant="ghost" onClick={() => open(item.sessionId!)}>
                      Open
                    </Button>
                  )}
                </div>
              </div>
            );
          })}
        </Group>
      ))}
      {!activity.length && (
        <Group title="Recent events">
          <p className="s-row s-empty">No recent events.</p>
        </Group>
      )}
    </>
  );
}

function About() {
  return (
    <>
      <div className="about-hero">
        <BridgeMark />
        <div>
          <h2>About Bridge</h2>
          <p>An independent, open-source workspace for your AI agents.</p>
        </div>
      </div>
      <DesktopUpdate />
      <Group title="Support">
        <Row
          title="Hermes chat & Agent Screen"
          hint="Management features depend on the connected Hermes version."
        >
          <Badge tone="success">Supported</Badge>
        </Row>
        <Row title="Voice & native mobile extras" hint="Planned for a later release.">
          <Badge>Later</Badge>
        </Row>
      </Group>
      <Group title="Privacy">
        <Row
          title="No telemetry"
          hint="Conversations stay on your Hermes gateway. Optional Bridge Accounts can sync your appearance preferences."
        >
          <ShieldCheck size={18} aria-hidden="true" />
        </Row>
      </Group>
    </>
  );
}

/** Esc closes Settings unless a field, dialog or menu should handle the key itself. */
function closesOnEscape(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== 'Escape') return false;
  const target = e.target as HTMLElement;
  if (target.closest('[role="dialog"], [role="menu"], [role="listbox"]')) return false;
  if (
    document.querySelector('[role="dialog"][data-state="open"], [role="menu"][data-state="open"]')
  )
    return false;
  if (target.isContentEditable) return false;
  const field = target.closest('input, textarea, select') as HTMLInputElement | null;
  // The settings search clears itself first (and prevents default); empty, Esc leaves Settings.
  if (field) return field.type === 'search' && !field.value && !e.defaultPrevented;
  // Outside fields, e.defaultPrevented is not a reason to stay: a Radix tooltip that is still
  // animating closed keeps its layer mounted and marks every Esc as handled.
  return true;
}

export function Settings() {
  const usageClient = useNativeUsageClient();
  const s = useBridge(
    useShallow((state) => ({
      settings: state.settings,
      settingsSection: state.settingsSection,
      settingsList: state.settingsList,
      profile: state.profile,
    })),
  );
  const tab = s.settingsSection ?? 'connections';
  const root = useRef<HTMLElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const nav = useRef<HTMLElement>(null);
  const sidebar = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const listScroll = useRef(0);
  const shown = useRef<{ open: boolean; list: boolean; tab: string }>(undefined);
  const [query, setQuery] = useState('');
  const visible = filterSections(query);
  const setTab = (tab: string) => {
    // Phones hide the list while a page is open (display: none drops its scroll position).
    listScroll.current = sidebar.current?.scrollTop ?? 0;
    useBridge.setState({ settingsSection: tab, settingsList: false });
  };
  const showList = () => useBridge.setState({ settingsList: true });
  const close = () => {
    useBridge.setState({ settings: false });
    // Settings hid the control that opened it; focus it again once the app is back.
    requestAnimationFrame(restoreSettingsFocus);
  };
  /** The visible heading of what Settings shows: the phone list title or the page title. */
  const focusHeading = (list: boolean) => {
    const heading = list
      ? title.current
      : root.current?.querySelector<HTMLElement>('.settings-content h2');
    if (!heading) return;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  };
  const phone = () => !matchMedia('(min-width: 760px)').matches;
  useLayoutEffect(() => {
    const before = shown.current;
    shown.current = { open: s.settings, list: s.settingsList, tab };
    if (!s.settings) return;
    if (!before?.open) {
      // Entering Settings (any path, including menus and deep links) moves focus inside it, so
      // Esc and the keyboard work at once. Overlays that opened Settings are told not to restore
      // focus (keepSettingsFocus); if one still drops it on <body>, take it back.
      const list = phone() && s.settingsList;
      focusHeading(list);
      const reclaim = () => {
        const active = document.activeElement;
        if (useBridge.getState().settings && (!active || active === document.body))
          focusHeading(phone() && useBridge.getState().settingsList);
      };
      requestAnimationFrame(reclaim);
      const timer = setTimeout(reclaim, 300);
      return () => clearTimeout(timer);
    }
    if (before.list === s.settingsList && before.tab === tab) return;
    // A new section or view starts at the top instead of the previous page's scroll position.
    if (body.current) body.current.scrollTop = 0;
    // Phones swap between the section list and a section page, which hides whatever had focus
    // (a row, the back button, the search). Move focus with the view. On desktop both stay
    // visible: the back button is hidden, so focus() on it is a no-op and focus stays put.
    if (s.settingsList) {
      if (!phone()) return;
      if (sidebar.current) sidebar.current.scrollTop = listScroll.current;
      const row = nav.current?.querySelector<HTMLElement>('[aria-current="page"]');
      // The active row may be filtered out by the search; then the list title takes focus.
      if (row) row.focus({ preventScroll: true });
      else focusHeading(true);
    } else back.current?.focus();
  }, [s.settings, s.settingsList, tab]);
  if (!s.settings) return null;
  return (
    <section
      ref={root}
      className="settings-page"
      aria-label="Settings page"
      data-view={s.settingsList ? 'list' : 'page'}
      onKeyDown={(e) => {
        if (!closesOnEscape(e)) return;
        e.preventDefault();
        close();
      }}
    >
      <div className="settings-frame">
        <div className="settings-sidebar" ref={sidebar}>
          <div className="settings-sidebar-top" data-tauri-drag-region>
            <button type="button" className="settings-back-app" onClick={close}>
              <ArrowLeft size={16} aria-hidden="true" />
              Back to app
            </button>
          </div>
          <h1 className="settings-title" ref={title}>
            Settings
          </h1>
          <SearchField
            className="settings-search"
            label="Search settings"
            placeholder="Search settings..."
            value={query}
            onValueChange={setQuery}
            onKeyDown={(e) => {
              const first = visible[0]?.items[0];
              if (e.key !== 'Enter' || !first) return;
              // Focus moves to the page's back button on phones; stop this Enter from pressing it.
              e.preventDefault();
              setTab(first[0]);
            }}
          />
          <nav aria-label="Settings" ref={nav}>
            {visible.map((group) => (
              <div className="settings-nav-group" key={group.heading}>
                <span className="settings-nav-label">{group.heading}</span>
                {group.items.map(([key, label, Icon]) => (
                  <ListItem
                    key={key}
                    selected={tab === key}
                    aria-current={tab === key ? 'page' : undefined}
                    icon={<Icon size={18} strokeWidth={1.75} aria-hidden="true" />}
                    trailing={<ChevronRight size={16} aria-hidden="true" />}
                    onClick={() => setTab(key)}
                  >
                    {label}
                  </ListItem>
                ))}
              </div>
            ))}
            {!visible.length && (
              <p className="settings-nav-empty" role="status">
                No settings match “{query.trim()}”.
              </p>
            )}
          </nav>
        </div>
        <div className="settings-body" ref={body}>
          <header className="settings-top" data-tauri-drag-region>
            <button
              ref={back}
              type="button"
              className="settings-list-back"
              aria-label="All settings"
              onClick={showList}
            >
              <ChevronLeft size={20} aria-hidden="true" />
              Settings
            </button>
            <button
              type="button"
              className="settings-close-phone"
              aria-label="Back to app"
              onClick={close}
            >
              <X size={18} aria-hidden="true" />
            </button>
          </header>
          <div className="settings-content" key={tab}>
            {(agentScopedSections.includes(tab) || (tab === 'usage' && !usageClient)) && (
              <AgentScopeSwitcher />
            )}
            {tab === 'connections' ? (
              <Connections />
            ) : tab === 'providers' ? (
              <Providers />
            ) : tab === 'usage' && usageClient ? (
              <Usage client={usageClient} />
            ) : tab === 'appearance' ? (
              <Appearance />
            ) : tab === 'account' ? (
              <AccountSettings />
            ) : tab === 'shortcuts' ? (
              <Shortcuts />
            ) : tab === 'activity' ? (
              <ActivitySection />
            ) : tab === 'about' ? (
              <About />
            ) : (
              <Management key={`${s.profile}:${tab}`} section={tab} />
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
