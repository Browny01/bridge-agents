import { create } from 'zustand';
export type ActivityKind = 'done' | 'approval' | 'error' | 'routine';
export const useActivity = create<{
  items: { id: string; title: string; at: number; sessionId?: string; kind: ActivityKind }[];
  push: (title: string, sessionId?: string, kind?: ActivityKind) => void;
}>((set) => ({
  items: [],
  push: (title, sessionId, kind = 'done') =>
    set((s) => ({
      items: [
        { id: crypto.randomUUID(), title, at: Date.now(), sessionId, kind },
        ...s.items,
      ].slice(0, 100),
    })),
}));
