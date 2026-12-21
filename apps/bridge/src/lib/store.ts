import { SharedOpenClaw } from './relay-openclaw';
import { relay } from './relay';
import { useActivity } from './activity';
import { alertFor, showSystemAlert, windowFocused } from './notify';
import { usePreferences } from './preferences';
import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import type {
  AgentAttachment,
  AgentProvider,
  AgentEvent,
  AgentProfile,
  AgentSession,
  ConnectionConfig,
  ConnectionStatus,
} from '@bridge/core';
import { HermesProvider } from '@bridge/hermes';
import { BridgeNativeProvider } from '@bridge/native';
import {
  A2AProvider,
  AcpProvider,
  AgentLinkProvider,
  linkPlatforms,
  OpenAIProvider,
  platformFor,
  type HubAgent,
  type LinkPlatform,
} from '@bridge/agents';
import { acpTransport } from './acp-transport';
import { agentHttp } from './agent-http';
import { deviceSessionStore, forgetDeviceSessions } from './session-store';
import { NativeGateway, nativeAvailable, openRuntimeSocket, prepareLocalRuntime } from './native';
import { applyEvent, type Conversation } from './conversation';
const workspaceKey = 'bridge.workspace.v1';
function savedWorkspace(): {
  connectionId?: string;
  profile?: string;
  sessionId?: string;
  autoConnect?: boolean;
  followLatest?: boolean;
} {
  try {
    return JSON.parse(localStorage.getItem(workspaceKey) ?? '{}') ?? {};
  } catch {
    return {};
  }
}
const configsKey = 'bridge.connections.v1';
const pausedKey = 'bridge.connections.paused.v1';
function pausedConnections(): Set<string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(pausedKey) ?? '[]');
    return new Set(Array.isArray(value) ? value.filter((id) => typeof id === 'string') : []);
  } catch {
    return new Set();
  }
}

function setConnectionPaused(id: string, paused: boolean) {
  const ids = pausedConnections();
  if (paused) ids.add(id);
  else ids.delete(id);
  localStorage.setItem(pausedKey, JSON.stringify([...ids]));
}
function loadConfigs(): ConnectionConfig[] {
  try {
    const value: unknown = JSON.parse(
      localStorage.getItem(configsKey) ?? localStorage.getItem('orbit.connections.v1') ?? '[]',
    );
    return Array.isArray(value)
      ? value
          .filter(
            (c): c is ConnectionConfig =>
              !!c &&
              typeof c === 'object' &&
              typeof c.id === 'string' &&
              typeof c.name === 'string' &&
              typeof c.url === 'string' &&
              ['hermes', 'openai', 'a2a', 'native', 'acp', 'link'].includes(c.provider),
          )
          .map((c) => ({
            id: c.id,
            name: c.name,
            url: c.url,
            provider: c.provider,
            local: c.local === true,
            ...(typeof c.platform === 'string' ? { platform: c.platform } : {}),
            ...(typeof c.path === 'string' ? { path: c.path } : {}),
            ...(typeof c.model === 'string' ? { model: c.model } : {}),
            ...(typeof c.cwd === 'string' ? { cwd: c.cwd } : {}),
            ...(typeof c.command === 'string' ? { command: c.command } : {}),
          }))
      : [];
  } catch {
    return [];
  }
}
const empty = (): Conversation => ({ messages: [], running: false, approvals: [] });
interface BridgeState {
  connections: ConnectionConfig[];
  backgroundProfiles: Record<string, AgentProfile[]>;
  connectionId?: string;
  status: ConnectionStatus;
  error?: string;
  provider?: AgentProvider;
  gateway?: NativeGateway;
  profiles: AgentProfile[];
  profile: string;
  sessions: AgentSession[];
  activeId?: string;
  followLatest: boolean;
  conversations: Record<string, Conversation>;
  busy: boolean;
  view: 'chat' | 'computer' | 'agents';
  settings: boolean;
  settingsSection: string;
  /** Phones show Settings as a section list first; false once a section page is pushed. */
  settingsList: boolean;
  sidebar: boolean;
  search: string;
  theme: 'dark' | 'light' | 'system';
  setTheme: (theme: BridgeState['theme']) => void;
  connect: (
    config: ConnectionConfig,
    token?: string,
    remember?: boolean,
    recovering?: boolean,
  ) => Promise<void>;
  runtimeStatus?: 'manual' | 'included' | 'starting' | 'ready' | 'failed';
  runtimeError?: string;
  prepareNative: (start: boolean) => Promise<boolean>;
  restoreConnection: () => Promise<void>;
  disconnect: (id?: string) => void;
  remove: (id: string) => Promise<void>;
  setProfile: (id: string) => Promise<void>;
  refresh: () => Promise<void>;
  openSession: (id: string, mode?: 'history' | 'latest' | 'sync') => Promise<void>;
  newChat: () => void;
  send: (
    text: string,
    files: File[],
    model?: string,
    modelProvider?: string,
    options?: { reasoning?: string; serviceTier?: string },
  ) => Promise<void>;
  cancel: () => Promise<void>;
}
let unsubscribe: (() => void) | undefined;
let connectionGeneration = 0;
let sessionGeneration = 0;
const resuming = new Map<string, AgentEvent[]>();
let retryTimer: ReturnType<typeof setTimeout> | undefined;
let retryCount = 0;
const sessionTokens = new Map<string, string>();
function clearRetry() {
  clearTimeout(retryTimer);
  retryTimer = undefined;
}
function retryConnection(config: ConnectionConfig) {
  if (config.url.startsWith('relay:')) return;
  clearRetry();
  retryTimer = setTimeout(
    () => {
      retryTimer = undefined;
      void useBridge.getState().connect(config, sessionTokens.get(config.id) ?? '', false, true);
    },
    Math.min(30000, 1000 * 2 ** Math.min(retryCount++, 5)),
  );
}
interface OpenConnection {
  provider: AgentProvider;
  gateway?: NativeGateway;
  stop?: () => void;
}
let activeConnection: OpenConnection | undefined;
const background = new Map<string, OpenConnection>();
function removeBackground(id: string) {
  const entry = background.get(id);
  background.delete(id);
  entry?.stop?.();
  useBridge.setState((state) => {
    const backgroundProfiles = { ...state.backgroundProfiles };
    delete backgroundProfiles[id];
    return { backgroundProfiles };
  });
  return entry;
}

function makeConnection(config: ConnectionConfig, token: string, remember: boolean) {
  if (
    config.url.startsWith('relay:') &&
    config.provider === 'openai' &&
    config.platform === 'openclaw'
  )
    return {
      provider: new SharedOpenClaw(() => relay().connect(config.url, 'openclaw')),
    } as OpenConnection;
  if (config.provider === 'hermes' && config.url.startsWith('relay:'))
    return {
      provider: new HermesProvider(() => relay().connect(config.url), undefined, true),
    } as OpenConnection;
  if (config.provider === 'openai')
    return {
      provider: new OpenAIProvider(
        agentHttp(config, token, remember),
        { platform: config.platform, path: config.path, model: config.model },
        deviceSessionStore(config.id),
      ),
    } as OpenConnection;
  if (config.provider === 'native') {
    // The screen viewer opens its stream through the runtime socket, so keep the current one.
    const entry = {} as OpenConnection;
    entry.provider = new BridgeNativeProvider(async () => {
      const socket = config.url.startsWith('relay:')
        ? await relay().connect(config.url, 'native')
        : await openRuntimeSocket(config, token, remember);
      remember = false;
      entry.gateway = socket instanceof NativeGateway ? socket : undefined;
      if (useBridge.getState().provider === entry.provider)
        useBridge.setState({ gateway: entry.gateway });
      return socket;
    });
    return entry;
  }
  if (config.provider === 'acp')
    return {
      provider: new AcpProvider(
        acpTransport(config),
        {
          agentId: config.platform ?? 'acp',
          name: platformFor(config)?.name ?? 'Coding agent',
          cwd: config.cwd ?? '',
          loginHint: config.platform === 'muse-code' ? 'Run `muse login` in a terminal' : undefined,
        },
        deviceSessionStore(config.id),
      ),
    } as OpenConnection;
  if (config.provider === 'link')
    return {
      provider: new AgentLinkProvider(
        agentHttp(config, token, remember),
        (config.platform && config.platform in linkPlatforms
          ? config.platform
          : 'grok-bot') as LinkPlatform,
        undefined,
        config.local === true,
      ),
    } as OpenConnection;
  if (config.provider === 'a2a')
    return {
      provider: new A2AProvider(
        agentHttp(config, token, remember),
        { path: config.path },
        deviceSessionStore(config.id),
      ),
    } as OpenConnection;
  const entry: OpenConnection = {
    provider: new HermesProvider(
      async () => (entry.gateway = await NativeGateway.open(config, token, remember)),
      (route, method, query, body) => {
        if (!entry.gateway) throw new Error('Gateway unavailable');
        return entry.gateway.http(route, method, query, body);
      },
    ),
  };
  return entry;
}

function park(id: string, entry: OpenConnection, profiles: AgentProfile[]) {
  background.set(id, entry);
  let revision = 0;
  entry.stop = entry.provider.subscribe((event) => {
    if (background.get(id) !== entry) return;
    if (event.type === 'connection.closed') {
      removeBackground(id);
      entry.provider.disconnect();
    } else if (event.type === 'sessions.changed' || event.type === 'message.complete') {
      const latest = ++revision;
      void entry.provider
        .profiles()
        .then((rows) => {
          if (background.get(id) === entry && latest === revision)
            useBridge.setState((state) => ({
              backgroundProfiles: { ...state.backgroundProfiles, [id]: rows },
            }));
        })
        .catch(() => {});
    }
  });
  useBridge.setState((state) => ({
    backgroundProfiles: { ...state.backgroundProfiles, [id]: profiles },
  }));
}
/** Every connected agent across all platforms, for multi-agent features. */
export type ConnectedAgent = HubAgent & { appearance?: AgentProfile['appearance'] };
/** Lets features such as agent-to-agent asks react when an agent finishes a turn. */
export const turnListeners = new Set<(sessionId: string) => void>();
/** Rewrites an outgoing prompt, for example to add Bridge's peer note. */
export const promptHooks = new Set<(sessionId: string, prompt: string) => string>();
export function connectedAgents(): ConnectedAgent[] {
  const state = useBridge.getState();
  const rows: { config?: ConnectionConfig; provider: AgentProvider; profiles: AgentProfile[] }[] =
    [];
  if (state.provider && state.status === 'connected')
    rows.push({
      config: state.connections.find((c) => c.id === state.connectionId),
      provider: state.provider,
      profiles: state.profiles,
    });
  for (const [id, entry] of background)
    rows.push({
      config: state.connections.find((c) => c.id === id),
      provider: entry.provider,
      profiles: state.backgroundProfiles[id] ?? [],
    });
  const names = new Map<string, number>();
  for (const row of rows)
    for (const p of row.profiles) names.set(p.name, (names.get(p.name) ?? 0) + 1);
  return rows.flatMap((row) =>
    row.profiles.map((p) => {
      const platform = (row.config && platformFor(row.config)?.name) ?? 'Agent';
      return {
        key: `${row.config?.id ?? 'connection'}:${p.id}`,
        label:
          (names.get(p.name) ?? 0) > 1 ? `${p.name} (${row.config?.name ?? platform})` : p.name,
        platform,
        description: p.appearance?.description,
        appearance: p.appearance,
        provider: row.provider,
        profile: p.id,
      };
    }),
  );
}
export const useBridge = create<BridgeState>((set, get) => ({
  connections: loadConfigs(),
  backgroundProfiles: {},
  status: 'disconnected',
  followLatest: true,
  profiles: [],
  profile: 'default',
  sessions: [],
  conversations: {},
  busy: false,
  view: 'chat',
  settings: false,
  settingsSection: 'connections',
  settingsList: true,
  sidebar: matchMedia('(min-width: 760px)').matches,
  search: '',
  theme:
    ((localStorage.getItem('bridge.theme') ??
      localStorage.getItem('orbit.theme')) as BridgeState['theme']) || 'dark',
  setTheme: (theme) => {
    localStorage.setItem('bridge.theme', theme);
    set({ theme });
  },
  prepareNative: async (start) => {
    if (start) set({ runtimeStatus: 'starting', runtimeError: undefined });
    try {
      const result = await prepareLocalRuntime(start);
      set({ runtimeStatus: !result.bundled ? 'manual' : result.ready ? 'ready' : 'included' });
      return true;
    } catch (error) {
      set({
        runtimeStatus: 'failed',
        runtimeError: error instanceof Error ? error.message : String(error),
      });
      return false;
    }
  },
  restoreConnection: async () => {
    if (!nativeAvailable || get().status !== 'disconnected') return;
    const saved = savedWorkspace();
    const paused = pausedConnections();
    const candidates = get().connections.filter((c) => !paused.has(c.id));
    const start =
      saved.autoConnect !== false &&
      (get().connections.length === 0 ||
        candidates.some((c) => c.provider === 'native' && c.local));
    const prepared = await get().prepareNative(start);
    if (saved.autoConnect === false || get().status !== 'disconnected') return;
    const config = candidates.find((c) => c.id === saved.connectionId) ?? candidates.at(-1);
    if (!config || (!prepared && config.local && config.provider === 'native')) return;
    await get().connect(config, '', false, true);
    const generation = connectionGeneration;
    await Promise.all(
      candidates
        .filter((c) => c.id !== config.id && (prepared || !c.local || c.provider !== 'native'))
        .map(async (other) => {
          const entry = makeConnection(other, '', false);
          try {
            await entry.provider.connect();
            const profiles = await entry.provider.profiles();
            if (
              generation === connectionGeneration &&
              !pausedConnections().has(other.id) &&
              get().connections.some((c) => c.id === other.id)
            )
              park(other.id, entry, profiles);
            else entry.provider.disconnect();
          } catch {
            entry.provider.disconnect();
          }
        }),
    );
    // A failed remote Native connection must never change the selected host to local.
    if (config.provider === 'native' && !config.local) return;
    if (generation === connectionGeneration && get().status === 'error') {
      const next = candidates.find((c) => background.has(c.id));
      if (next) await get().connect(next, '', false);
    }
  },
  connect: async (config, token = '', remember = true, recovering = false) => {
    const previous = get();
    const saved = savedWorkspace();
    const workspace =
      previous.connectionId === config.id && previous.profiles.length
        ? {
            profile: previous.profile,
            sessionId: previous.activeId,
            followLatest: previous.followLatest,
          }
        : saved.connectionId === config.id
          ? saved
          : {};
    clearRetry();
    if (!recovering) {
      retryCount = 0;
      setConnectionPaused(config.id, false);
    }
    ++connectionGeneration;
    ++sessionGeneration;
    unsubscribe?.();
    const parked = removeBackground(config.id);
    const savedConnection = previous.connections.find((c) => c.id === config.id);
    const reused =
      parked &&
      !token &&
      savedConnection?.url === config.url &&
      savedConnection.local === config.local &&
      savedConnection.path === config.path &&
      savedConnection.platform === config.platform
        ? parked
        : undefined;
    if (parked && !reused) parked.provider.disconnect();
    if (
      previous.connectionId &&
      previous.connectionId !== config.id &&
      previous.status === 'connected' &&
      previous.provider
    ) {
      park(
        previous.connectionId,
        { provider: previous.provider, gateway: previous.gateway },
        previous.profiles,
      );
    } else previous.provider?.disconnect();
    if (!recovering) {
      activeConnection = undefined;
      set({
        provider: undefined,
        gateway: undefined,
        profiles: [],
        sessions: [],
        activeId: undefined,
        conversations: {},
        busy: false,
      });
    }
    if (token) sessionTokens.set(config.id, token);
    token = token || sessionTokens.get(config.id) || '';
    const generation = ++connectionGeneration;
    set({ status: 'connecting', busy: false, error: undefined, connectionId: config.id });
    // Recover the Native adapter with its journal cursor and the same socket factory.
    const resumeNative =
      recovering &&
      previous.connectionId === config.id &&
      previous.provider instanceof BridgeNativeProvider &&
      activeConnection?.provider === previous.provider
        ? activeConnection
        : undefined;
    const entry = reused ?? resumeNative ?? makeConnection(config, token, remember);
    const { provider } = entry;
    let frameHandle: number | undefined;
    let pending: AgentEvent[] = [];
    const flush = () => {
      if (frameHandle !== undefined) cancelAnimationFrame(frameHandle);
      frameHandle = undefined;
      if (generation !== connectionGeneration) {
        pending = [];
        return;
      }
      const events = pending;
      pending = [];
      if (events.length)
        set((state) => {
          const conversations = { ...state.conversations };
          for (const event of events)
            if (event.sessionId)
              conversations[event.sessionId] = applyEvent(
                conversations[event.sessionId] ?? empty(),
                event,
              );
          return { conversations };
        });
    };
    let syncTimer: ReturnType<typeof setTimeout> | undefined;
    let syncing = false;
    let syncPending = false;
    const scheduleSync = () => {
      syncPending = true;
      if (syncTimer !== undefined || syncing) return;
      syncTimer = setTimeout(async () => {
        syncTimer = undefined;
        if (generation !== connectionGeneration || get().status !== 'connected') return;
        if (get().busy) {
          scheduleSync();
          return;
        }
        syncing = true;
        syncPending = false;
        const { profile, activeId } = get();
        try {
          await get().refresh();
          const state = get();
          if (
            generation !== connectionGeneration ||
            state.profile !== profile ||
            state.activeId !== activeId ||
            state.busy
          )
            return;
          const latest =
            state.profiles.find((bot) => bot.id === profile)?.sessionId ?? state.sessions[0]?.id;
          // Leave an unsent new draft and explicit history selections where the user put them.
          const id = state.followLatest ? (latest ?? activeId) : activeId;
          if (id && !state.conversations[activeId ?? '']?.running)
            await state.openSession(id, 'sync');
        } catch {
          // The live socket keeps delivering events if a background refresh fails.
        } finally {
          syncing = false;
          if (syncPending && generation === connectionGeneration) scheduleSync();
        }
      }, 450);
    };
    const onVisible = () => {
      if (document.visibilityState === 'visible') scheduleSync();
    };
    globalThis.document?.addEventListener('visibilitychange', onVisible);
    const stop = provider.subscribe((event) => {
      if (generation !== connectionGeneration) return;
      if (
        ['message.complete', 'approval.request', 'error'].includes(event.type) ||
        event.type.startsWith('cron.')
      ) {
        const label = get().profiles.find((p) => p.id === get().profile)?.name ?? 'Agent';
        const alert = alertFor(event, label, {
          enabled: usePreferences.getState().systemNotify,
          focused: windowFocused(),
        });
        if (alert) showSystemAlert(alert);
        const kind =
          ({ 'message.complete': 'done', 'approval.request': 'approval', error: 'error' } as const)[
            event.type as 'error'
          ] ?? 'routine';
        useActivity.getState().push(
          label +
            ({
              'message.complete': ' finished a response',
              'approval.request': ' needs approval',
              error: ' reported an error',
            }[event.type] ?? ' ran a routine'),
          event.sessionId,
          kind,
        );
      }
      if (event.sessionId && resuming.has(event.sessionId))
        resuming.get(event.sessionId)!.push(event);
      if (event.type === 'message.delta') {
        pending.push(event);
        if (pending.length >= 256) flush();
        else if (frameHandle === undefined) frameHandle = requestAnimationFrame(flush);
        return;
      }
      flush();
      if (event.type === 'connection.closed') {
        set({
          status: 'error',
          error: config.url.startsWith('relay:')
            ? 'Sharing ended. Refresh agents in Account settings to reconnect.'
            : 'Connection lost. Reconnecting automatically… Your agents keep running on their host.',
        });
        retryConnection(config);
        return;
      }
      if (event.sessionId)
        set((state) => ({
          conversations: {
            ...state.conversations,
            [event.sessionId!]: applyEvent(state.conversations[event.sessionId!] ?? empty(), event),
          },
        }));
      if (event.type === 'message.complete' && event.sessionId) {
        const done = event.sessionId;
        queueMicrotask(() => turnListeners.forEach((listener) => listener(done)));
      }
      if (event.type === 'message.complete')
        set((state) => ({
          profiles: state.profiles.map((p) =>
            p.sessionId === event.sessionId ||
            (state.activeId === event.sessionId && p.id === state.profile)
              ? {
                  ...p,
                  lastActive: Date.now() / 1000,
                  preview:
                    typeof event.payload.text === 'string'
                      ? event.payload.text.slice(0, 160)
                      : p.preview,
                }
              : p,
          ),
        }));
      if (event.type === 'sessions.changed' || event.type === 'message.complete') scheduleSync();
    });
    unsubscribe = () => {
      stop();
      clearTimeout(syncTimer);
      globalThis.document?.removeEventListener('visibilitychange', onVisible);
      if (frameHandle !== undefined) cancelAnimationFrame(frameHandle);
      pending = [];
    };
    try {
      if (!reused) await provider.connect();
      if (config.url.startsWith('relay:') && provider instanceof BridgeNativeProvider) {
        provider.providerManagement = false;
        Object.assign(provider.capabilities, {
          memory: false,
          mcp: false,
          tasks: false,
          computer: false,
          attachments: false,
        });
      }
      const profiles = await provider.profiles();
      if (generation !== connectionGeneration) {
        provider.disconnect();
        return;
      }
      const connections = [...get().connections.filter((c) => c.id !== config.id), config];
      localStorage.setItem(
        configsKey,
        JSON.stringify(connections.filter((c) => !c.url.startsWith('relay:'))),
      );
      activeConnection = entry;
      set({
        provider,
        gateway: entry.gateway,
        profiles,
        connections,
        status: 'connected',
        // Setting up an Agent Link platform happens in Settings, so keep it open there.
        settings: config.provider === 'link' && config.local ? get().settings : false,
        followLatest: workspace.followLatest !== false,
        profile:
          profiles.find((p) => p.id === workspace.profile)?.id ?? profiles[0]?.id ?? 'default',
      });
      localStorage.setItem(
        workspaceKey,
        JSON.stringify({
          connectionId: config.id,
          profile: get().profile,
          sessionId: workspace.sessionId,
          followLatest: get().followLatest,
        }),
      );
      await get().refresh();
      if (generation === connectionGeneration) {
        retryCount = 0;
        const id =
          (!get().followLatest
            ? get().sessions.find((s) => s.id === workspace.sessionId)?.id
            : undefined) ??
          get().profiles.find((p) => p.id === get().profile)?.sessionId ??
          get().sessions[0]?.id;
        if (id) await get().openSession(id, get().followLatest ? 'latest' : 'history');
      }
    } catch (e) {
      if (generation === connectionGeneration) {
        ++connectionGeneration;
        unsubscribe?.();
        provider.disconnect();
        const error = e instanceof Error ? e.message : String(e);
        set({ status: 'error', error, busy: false });
        if (
          !/token|credential|unauthorized|forbidden|401|403|authentication|access policy/i.test(
            error,
          )
        )
          retryConnection(config);
      } else provider.disconnect();
    }
  },
  disconnect: (id) => {
    if (id) {
      setConnectionPaused(id, true);
      sessionTokens.delete(id);
      if (id !== get().connectionId) {
        removeBackground(id)?.provider.disconnect();
        return;
      }
    } else {
      for (const key of background.keys()) removeBackground(key)?.provider.disconnect();
      sessionTokens.clear();
    }
    clearRetry();
    retryCount = 0;
    localStorage.setItem(workspaceKey, JSON.stringify({ autoConnect: false }));
    ++connectionGeneration;
    ++sessionGeneration;
    unsubscribe?.();
    get().provider?.disconnect();
    activeConnection = undefined;
    set({
      provider: undefined,
      gateway: undefined,
      status: 'disconnected',
      sessions: [],
      profiles: [],
      activeId: undefined,
      conversations: {},
      busy: false,
    });
    if (id) {
      const next = get().connections.find((c) => background.has(c.id));
      if (next) void get().connect(next, '', false);
    }
  },
  remove: async (id) => {
    const config = get().connections.find((c) => c.id === id);
    sessionTokens.delete(id);
    if (!config) return;
    if (
      !config.url.startsWith('relay:') &&
      config.local !== true &&
      !get().connections.some((c) => c.id !== id && c.url === config.url)
    ) {
      const command = (
        {
          hermes: 'forget_credential',
          native: 'forget_runtime_credential',
          openai: 'forget_agent_credential',
          a2a: 'forget_agent_credential',
          link: 'forget_agent_credential',
          acp: undefined,
        } as Record<string, string | undefined>
      )[config.provider];
      if (command) await invoke(command, { url: config.url });
      if (config.provider === 'openai' || config.provider === 'a2a' || config.provider === 'acp')
        await forgetDeviceSessions(config.id);
    }
    get().disconnect(id);
    setConnectionPaused(id, false);
    const connections = get().connections.filter((c) => c.id !== id);
    localStorage.setItem(
      configsKey,
      JSON.stringify(connections.filter((c) => !c.url.startsWith('relay:'))),
    );
    set({ connections });
  },
  setProfile: async (profile) => {
    if (get().busy || get().profile === profile) return;
    const generation = ++sessionGeneration;
    set({
      profile,
      followLatest: true,
      activeId: undefined,
      sessions: [],
    });
    await get().refresh();
    if (generation !== sessionGeneration) return;
    const state = get();
    const id = state.profiles.find((p) => p.id === profile)?.sessionId ?? state.sessions[0]?.id;
    if (id) await get().openSession(id, 'latest');
  },
  refresh: async () => {
    const { provider, profile } = get();
    if (!provider) return;
    const generation = connectionGeneration;
    const [sessions, profiles] = await Promise.all([
      provider.sessions(profile),
      provider.profiles(),
    ]);
    if (generation === connectionGeneration && get().profile === profile)
      set({ sessions, profiles });
  },
  openSession: async (id, mode = 'history') => {
    if (get().busy) return;
    const { provider, profile } = get();
    if (!provider) return;
    const generation = ++sessionGeneration;
    const connection = connectionGeneration;
    const background = mode === 'sync';
    const activeId = get().activeId;
    const initial = activeId ? get().conversations[activeId] : undefined;
    if (!background) set({ busy: true, error: undefined, followLatest: mode === 'latest' });
    const resumeEvents: AgentEvent[] = [];
    resuming.set(id, resumeEvents);
    try {
      const snapshot = await provider.resume(id, profile);
      const duringResume = resumeEvents;
      if (resuming.get(id) === resumeEvents) resuming.delete(id);
      if (
        generation !== sessionGeneration ||
        connection !== connectionGeneration ||
        (background &&
          (get().busy ||
            get().activeId !== activeId ||
            (activeId && initial !== get().conversations[activeId] && !resumeEvents.length)))
      )
        return;
      set((s) => ({
        activeId: snapshot.id,
        ...(background ? {} : { view: 'chat' as const }),
        conversations: {
          ...s.conversations,
          [snapshot.id]: duringResume.reduce(
            (c, event) =>
              event.seq !== undefined &&
              event.epoch === snapshot.epoch &&
              event.seq > (snapshot.lastSeq ?? -1)
                ? applyEvent(c, event)
                : c,
            { ...snapshot } as Conversation,
          ),
        },
        busy: false,
      }));
    } catch (e) {
      if (resuming.get(id) === resumeEvents) resuming.delete(id);
      if (!background && generation === sessionGeneration && connection === connectionGeneration)
        set({ busy: false, error: String(e) });
    }
  },
  newChat: () => {
    if (get().busy) return;
    ++sessionGeneration;
    set({ activeId: undefined, followLatest: false, view: 'chat', error: undefined, busy: false });
  },
  send: async (text, files, model, modelProvider, options) => {
    const { provider, profile, status } = get();
    if (!provider || status !== 'connected')
      throw new Error('Connect to an agent to start a conversation.');
    if (get().busy) throw new Error('Wait for the current request.');
    set({ busy: true, error: undefined });
    const operationGeneration = connectionGeneration;
    const stillCurrent = () => operationGeneration === connectionGeneration;
    let id = get().activeId;
    try {
      if (!id) {
        const snapshot = await provider.create(profile, model, modelProvider, {
          reasoning: get().profiles.find((p) => p.id === profile)?.appearance?.reasoning,
          serviceTier: get().profiles.find((p) => p.id === profile)?.appearance?.serviceTier,
          ...(options?.reasoning ? { reasoning: options.reasoning } : {}),
          ...(options?.serviceTier ? { serviceTier: options.serviceTier } : {}),
        });
        if (!stillCurrent()) throw new Error('Connection changed before the message was sent.');
        id = snapshot.id;
        set((s) => ({
          activeId: id,
          followLatest: true,
          conversations: { ...s.conversations, [id!]: { ...snapshot } },
        }));
      }
      if (text.startsWith('/') && provider.management) {
        const match = /^\/([^\s]+)(?:\s+([\s\S]*))?$/.exec(text);
        if (match) {
          const result = await provider.management.write('command', profile, {
            session_id: id,
            name: match[1],
            arg: match[2] ?? '',
          });
          if (result.type === 'send' || result.type === 'skill') {
            text = String(result.message ?? text);
          } else if (result.type === 'prefill') {
            window.dispatchEvent(
              new CustomEvent('bridge:compose', { detail: String(result.message ?? '') }),
            );
            return;
          } else {
            set((s) => ({
              conversations: {
                ...s.conversations,
                [id!]: {
                  ...(s.conversations[id!] ?? empty()),
                  messages: [
                    ...(s.conversations[id!]?.messages ?? []),
                    {
                      id: crypto.randomUUID(),
                      role: 'assistant',
                      content: String(
                        result.output ?? result.notice ?? result.target ?? 'Command completed.',
                      ),
                    },
                  ],
                },
              },
            }));
            await get().refresh();
            return;
          }
        }
      }
      let prompt = text;
      // Upload in parallel; previews use object URLs so large photos are never re-encoded.
      const uploaded = await Promise.all(files.map((file) => provider.attach(id!, profile, file)));
      if (!stillCurrent()) throw new Error('Connection changed before the message was sent.');
      const attachments: AgentAttachment[] = uploaded;
      for (const ref of uploaded) if (ref.reference) prompt += `\n${ref.reference}`;
      const previews = files.map((file) => ({
        name: file.name,
        ...(file.type.startsWith('image/') ? { url: URL.createObjectURL(file) } : {}),
      }));
      const target = id;
      set((s) => ({
        conversations: {
          ...s.conversations,
          [target]: {
            ...(s.conversations[target] ?? empty()),
            running: true,
            messages: [
              ...(s.conversations[target]?.messages ?? []),
              {
                id: crypto.randomUUID(),
                role: 'user',
                at: Date.now(),
                attachments: previews,
                content:
                  text +
                  (files.length
                    ? `\n${files.map((f) => `[Attachment: ${f.name}]`).join('\n')}`
                    : ''),
              },
            ],
          },
        },
      }));
      for (const hook of promptHooks) prompt = hook(target, prompt);
      await provider.submit(target, profile, prompt, attachments);
      if (stillCurrent()) await get().refresh();
    } catch (e) {
      if (id && stillCurrent())
        set((s) => ({
          conversations: {
            ...s.conversations,
            [id!]: {
              ...(s.conversations[id!] ?? empty()),
              running: false,
              error: `${String(e)} Reopen this conversation to check delivery before retrying.`,
            },
          },
        }));
      throw e;
    } finally {
      if (stillCurrent()) set({ busy: false });
    }
  },
  cancel: async () => {
    const { provider, activeId, profile } = get();
    if (provider && activeId) await provider.cancel(activeId, profile);
  },
}));

// Keep only navigation metadata here; credentials stay in the native credential store.
useBridge.subscribe((state, previous) => {
  if (
    state.status === 'connected' &&
    state.connectionId &&
    (state.profile !== previous.profile ||
      state.activeId !== previous.activeId ||
      state.followLatest !== previous.followLatest)
  )
    localStorage.setItem(
      workspaceKey,
      JSON.stringify({
        connectionId: state.connectionId,
        profile: state.profile,
        sessionId: state.activeId,
        followLatest: state.followLatest,
      }),
    );
});
