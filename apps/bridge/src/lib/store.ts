import { useActivity } from './activity';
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
import { NativeGateway, nativeAvailable } from './native';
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
              c.provider === 'hermes',
          )
          .map((c) => ({
            id: c.id,
            name: c.name,
            url: c.url,
            provider: 'hermes',
            local: c.local === true,
          }))
      : [];
  } catch {
    return [];
  }
}
const empty = (): Conversation => ({ messages: [], running: false, approvals: [] });
interface BridgeState {
  connections: ConnectionConfig[];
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
  restoreConnection: () => Promise<void>;
  disconnect: () => void;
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
  clearRetry();
  retryTimer = setTimeout(
    () => {
      retryTimer = undefined;
      void useBridge.getState().connect(config, sessionTokens.get(config.id) ?? '', false, true);
    },
    Math.min(30000, 1000 * 2 ** Math.min(retryCount++, 5)),
  );
}
export const useBridge = create<BridgeState>((set, get) => ({
  connections: loadConfigs(),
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
  sidebar: matchMedia('(min-width: 760px)').matches,
  search: '',
  theme:
    ((localStorage.getItem('bridge.theme') ??
      localStorage.getItem('orbit.theme')) as BridgeState['theme']) || 'dark',
  setTheme: (theme) => {
    localStorage.setItem('bridge.theme', theme);
    set({ theme });
  },
  restoreConnection: async () => {
    if (!nativeAvailable || get().status !== 'disconnected') return;
    const saved = savedWorkspace();
    if (saved.autoConnect === false) return;
    const config =
      get().connections.find((c) => c.id === saved.connectionId) ?? get().connections.at(-1);
    if (config) await get().connect(config, '', false, true);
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
    if (!recovering) retryCount = 0;
    ++connectionGeneration;
    ++sessionGeneration;
    unsubscribe?.();
    get().provider?.disconnect();
    if (!recovering)
      set({
        provider: undefined,
        gateway: undefined,
        profiles: [],
        sessions: [],
        activeId: undefined,
        conversations: {},
        busy: false,
      });
    if (token) sessionTokens.set(config.id, token);
    token = token || sessionTokens.get(config.id) || '';
    const generation = ++connectionGeneration;
    set({ status: 'connecting', busy: false, error: undefined, connectionId: config.id });
    let gateway: NativeGateway | undefined;
    const provider = new HermesProvider(
      async () => {
        gateway = await NativeGateway.open(config, token, remember);
        return gateway;
      },
      (route, method, query, body) => {
        if (!gateway) throw new Error('Gateway unavailable');
        return gateway.http(route, method, query, body);
      },
    );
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
        const label = get().profiles.find((p) => p.id === get().profile)?.name ?? 'Bot';
        useActivity.getState().push(
          label +
            ({
              'message.complete': ' finished a response',
              'approval.request': ' needs approval',
              error: ' reported an error',
            }[event.type] ?? ' routine activity'),
          event.sessionId,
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
          error: 'Connection lost. Reconnecting automatically… Your agents continue on Hermes.',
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
      await provider.connect();
      const profiles = await provider.profiles();
      if (generation !== connectionGeneration) {
        provider.disconnect();
        return;
      }
      const connections = [...get().connections.filter((c) => c.id !== config.id), config];
      localStorage.setItem(configsKey, JSON.stringify(connections));
      set({
        provider,
        gateway,
        profiles,
        connections,
        status: 'connected',
        settings: false,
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
  disconnect: () => {
    clearRetry();
    retryCount = 0;
    localStorage.setItem(workspaceKey, JSON.stringify({ autoConnect: false }));
    sessionTokens.clear();
    ++connectionGeneration;
    ++sessionGeneration;
    unsubscribe?.();
    get().provider?.disconnect();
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
  },
  remove: async (id) => {
    const config = get().connections.find((c) => c.id === id);
    sessionTokens.delete(id);
    if (!config) return;
    if (config.local !== true) {
      await invoke('forget_credential', { url: config.url });
    }
    if (get().connectionId === id) get().disconnect();
    const connections = get().connections.filter((c) => c.id !== id);
    localStorage.setItem(configsKey, JSON.stringify(connections));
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
      const attachments: AgentAttachment[] = [];
      for (const file of files) {
        const ref = await provider.attach(id, profile, file);
        if (!stillCurrent()) throw new Error('Connection changed before the message was sent.');
        attachments.push(ref);
        if (ref.reference) prompt += `\n${ref.reference}`;
      }
      const previews = await Promise.all(
        files.map(async (file) => ({
          name: file.name,
          ...(file.type.startsWith('image/')
            ? {
                url: await new Promise<string>((resolve, reject) => {
                  const reader = new FileReader();
                  reader.onload = () => resolve(String(reader.result));
                  reader.onerror = () => reject(Error('Unable to preview image'));
                  reader.readAsDataURL(file);
                }),
              }
            : {}),
        })),
      );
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
