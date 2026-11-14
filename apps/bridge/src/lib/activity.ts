import { create } from 'zustand';
export const useActivity = create<{
  items: { id: string; title: string; at: number; sessionId?: string }[];
  push: (title: string, sessionId?: string) => void;
}>((set) => ({
  items: [],
  push: (title, sessionId) =>
    set((s) => ({
      items: [{ id: crypto.randomUUID(), title, at: Date.now(), sessionId }, ...s.items].slice(
        0,
        100,
      ),
    })),
}));
