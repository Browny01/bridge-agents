import { create } from 'zustand';
import { persist } from 'zustand/middleware';
export const usePreferences = create(
  persist(
    () => ({
      scale: 1,
      textScale: 1,
      streaming: true,
      compactTools: false,
      showToolActivity: true,
      enterToSend: true,
      reduceMotion: false,
      notify: false,
    }),
    { name: 'bridge.preferences.v1' },
  ),
);
