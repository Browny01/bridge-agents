import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import {
  askAgent,
  askPrompt,
  findAgent,
  parseAskRequests,
  peerBrief,
  peerReplyText,
  rosterText,
} from '@bridge/agents';
import { connectedAgents, promptHooks, turnListeners, useBridge } from './store';

export type PeerMode = 'auto' | 'ask' | 'off';
export interface PeerNote {
  id: string;
  sessionId: string;
  from: string;
  to: string;
  task: string;
  status: 'waiting' | 'running';
}
interface PeersState {
  /** Whether agents may ask each other: freely, with your OK, or never. */
  mode: PeerMode;
  /** In-flight asks for the open conversation. Not persisted. */
  notes: PeerNote[];
  setMode: (mode: PeerMode) => void;
  answer: (id: string, ok: boolean) => void;
}
const decisions = new Map<string, (ok: boolean) => void>();
const MAX_ROUNDS = 4;

export const usePeers = create<PeersState>()(
  persist(
    (set) => ({
      mode: 'auto',
      notes: [],
      setMode: (mode) => set({ mode }),
      answer: (id, ok) => {
        decisions.get(id)?.(ok);
        decisions.delete(id);
        set((s) => ({
          notes: s.notes.map((n) => (n.id === id ? { ...n, status: 'running' as const } : n)),
        }));
      },
    }),
    { name: 'bridge.peers.v1', partialize: ({ mode }) => ({ mode }) },
  ),
);

// Bridge Native agents ask other platforms' agents with agent.ask; Bridge carries the request.
type NativeRelay = {
  setRelay(agents: { name: string; platform: string; description?: string }[]): Promise<void>;
  onAgentRequest?: (r: { id: string; to: string; from: string; task: string }) => Promise<string>;
};
const isNative = (p: unknown): p is NativeRelay =>
  !!p && typeof (p as Partial<NativeRelay>).setRelay === 'function';
const announced = new WeakMap<object, string>();

function serveNativeAgents() {
  const agents = connectedAgents();
  for (const provider of new Set(agents.map((a) => a.provider))) {
    if (!isNative(provider)) continue;
    const others = agents.filter((a) => a.provider !== provider);
    const roster = usePeers.getState().mode === 'off' ? [] : others;
    const key = JSON.stringify(roster.map((a) => [a.label, a.platform]));
    if (announced.get(provider) !== key) {
      announced.set(provider, key);
      void provider
        .setRelay(
          roster.map((a) => ({ name: a.label, platform: a.platform, description: a.description })),
        )
        .catch(() => announced.delete(provider));
    }
    provider.onAgentRequest = async (request) => {
      const { mode } = usePeers.getState();
      if (mode === 'off')
        throw new Error('The user has turned off agents asking each other in Bridge.');
      const current = connectedAgents().filter((a) => a.provider !== provider);
      const target = findAgent(current, request.to);
      if (!target)
        throw new Error(
          `No agent named "${request.to}" is connected in Bridge. Available:\n${rosterText(current)}`,
        );
      const id = crypto.randomUUID();
      const sessionId = useBridge.getState().activeId ?? '';
      usePeers.setState((s) => ({
        notes: [
          ...s.notes,
          {
            id,
            sessionId,
            from: request.from,
            to: target.label,
            task: request.task,
            status: mode === 'ask' ? 'waiting' : 'running',
          },
        ],
      }));
      try {
        if (mode === 'ask') {
          const ok = await new Promise<boolean>((resolve) => decisions.set(id, resolve));
          if (!ok) throw new Error('The user declined this request.');
        }
        const from = {
          key: `native:${request.from}`,
          label: request.from,
          platform: 'Bridge Native',
          provider: target.provider,
          profile: '',
        };
        return await askAgent(target, askPrompt(from, request.task));
      } finally {
        decisions.delete(id);
        usePeers.setState((s) => ({ notes: s.notes.filter((n) => n.id !== id) }));
      }
    };
  }
}
// Re-announce only when connections, agents or the setting change (not on every streamed word).
let lastSeen: unknown[] = [];
const onChange = () => {
  const s = useBridge.getState();
  const seen = [s.provider, s.status, s.profiles, s.backgroundProfiles, usePeers.getState().mode];
  if (seen.every((v, i) => v === lastSeen[i])) return;
  lastSeen = seen;
  serveNativeAgents();
};
useBridge.subscribe(onChange);
usePeers.subscribe(onChange);

const briefed = new Set<string>();
const handled = new Set<string>();
const rounds = new Map<string, number>();

function selfKey() {
  const s = useBridge.getState();
  return `${s.connectionId}:${s.profile}`;
}

// Add the peer note to the first message of a conversation, and restart the round counter.
promptHooks.add((sessionId, prompt) => {
  rounds.set(sessionId, 0);
  if (usePeers.getState().mode === 'off' || briefed.has(sessionId)) return prompt;
  const agents = connectedAgents();
  const me = agents.find((a) => a.key === selfKey());
  // Bridge Native agents ask others with agent.ask; they don't need the text protocol.
  if (!me || isNative(me.provider)) return prompt;
  const brief = peerBrief(me, agents);
  if (!brief) return prompt;
  briefed.add(sessionId);
  return brief + prompt;
});

// When an agent finishes and asked for help, route the requests and hand the answers back.
turnListeners.add((sessionId) => {
  void route(sessionId).catch((e) => {
    useBridge.setState((s) => ({
      conversations: {
        ...s.conversations,
        [sessionId]: {
          ...s.conversations[sessionId]!,
          running: false,
          error: `Agent request failed: ${String(e)}`,
        },
      },
    }));
  });
});

async function route(sessionId: string) {
  const { mode } = usePeers.getState();
  const start = useBridge.getState();
  if (mode === 'off' || start.activeId !== sessionId || !start.provider) return;
  const conversation = start.conversations[sessionId];
  const last = conversation?.messages.findLast((m) => m.role === 'assistant');
  if (!last || conversation?.error || handled.has(last.id)) return;
  handled.add(last.id);
  const requests = parseAskRequests(last.content);
  if (!requests.length) return;
  const round = (rounds.get(sessionId) ?? 0) + 1;
  if (round > MAX_ROUNDS) return;
  rounds.set(sessionId, round);

  const { provider, profile, connectionId } = start;
  const agents = connectedAgents();
  const me = agents.find((a) => a.key === `${connectionId}:${profile}`);
  if (!me) return;
  const others = agents.filter((a) => a.key !== me.key);

  const results = await Promise.all(
    requests.map(async (request) => {
      const target = findAgent(others, request.to);
      const base = { agent: target?.label ?? request.to, task: request.task };
      if (!target)
        return {
          ...base,
          output: '',
          error: `No agent named "${request.to}". Available:\n${rosterText(others)}`,
        };
      const id = crypto.randomUUID();
      usePeers.setState((s) => ({
        notes: [
          ...s.notes,
          {
            id,
            sessionId,
            from: me.label,
            to: target.label,
            task: request.task,
            status: mode === 'ask' ? 'waiting' : 'running',
          },
        ],
      }));
      try {
        if (mode === 'ask') {
          const ok = await new Promise<boolean>((resolve) => decisions.set(id, resolve));
          if (!ok) return { ...base, output: '', error: 'The user declined this request.' };
        }
        return { ...base, output: await askAgent(target, askPrompt(me, request.task)) };
      } catch (e) {
        return { ...base, output: '', error: e instanceof Error ? e.message : String(e) };
      } finally {
        decisions.delete(id);
        usePeers.setState((s) => ({ notes: s.notes.filter((n) => n.id !== id) }));
      }
    }),
  );

  const now = useBridge.getState();
  if (now.activeId !== sessionId || now.provider !== provider || now.profile !== profile) return;
  const text = peerReplyText(results);
  useBridge.setState((s) => ({
    conversations: {
      ...s.conversations,
      [sessionId]: {
        ...s.conversations[sessionId]!,
        running: true,
        messages: [
          ...(s.conversations[sessionId]?.messages ?? []),
          { id: crypto.randomUUID(), role: 'user' as const, content: text },
        ],
      },
    },
  }));
  await provider.submit(sessionId, profile, text);
}
