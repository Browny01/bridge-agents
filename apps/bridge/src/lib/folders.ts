import { create } from 'zustand';
import { persist } from 'zustand/middleware';

export type Folder = { id: string; name: string; collapsed: boolean };
type FolderState = {
  folders: Folder[];
  /** botKey (`gateway:id`) → folder id */
  assign: Record<string, string>;
  /** Folder currently being renamed (transient, not persisted). */
  editing?: string;
  addFolder: (name?: string) => string;
  renameFolder: (id: string, name: string) => void;
  removeFolder: (id: string) => void;
  toggleFolder: (id: string) => void;
  moveBot: (botKey: string, folderId?: string) => void;
  setEditing: (id?: string) => void;
};

export const useFolders = create<FolderState>()(
  persist(
    (set) => ({
      folders: [],
      assign: {},
      addFolder: (name = 'New folder') => {
        const id = crypto.randomUUID();
        set((s) => ({
          folders: [...s.folders, { id, name, collapsed: false }],
          editing: id,
        }));
        return id;
      },
      renameFolder: (id, name) =>
        set((s) => ({
          folders: s.folders.map((f) => (f.id === id ? { ...f, name: name.trim() || f.name } : f)),
          editing: undefined,
        })),
      removeFolder: (id) =>
        set((s) => ({
          folders: s.folders.filter((f) => f.id !== id),
          assign: Object.fromEntries(
            Object.entries(s.assign).filter(([, folder]) => folder !== id),
          ),
        })),
      toggleFolder: (id) =>
        set((s) => ({
          folders: s.folders.map((f) => (f.id === id ? { ...f, collapsed: !f.collapsed } : f)),
        })),
      moveBot: (botKey, folderId) =>
        set((s) => {
          const assign = { ...s.assign };
          if (folderId) assign[botKey] = folderId;
          else delete assign[botKey];
          return {
            assign,
            // Dropping into a collapsed folder should reveal the bot.
            folders: s.folders.map((f) => (f.id === folderId ? { ...f, collapsed: false } : f)),
          };
        }),
      setEditing: (editing) => set({ editing }),
    }),
    {
      name: 'bridge.folders.v1',
      partialize: ({ folders, assign }) => ({ folders, assign }),
    },
  ),
);
