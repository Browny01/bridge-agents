import { create } from 'zustand';
import { persist } from 'zustand/middleware';
export type Accent = 'neutral' | 'blue' | 'violet' | 'green' | 'amber' | 'rose';
export const accents: Record<Accent, { label: string; dark: string; light: string }> = {
  neutral: { label: 'Graphite', dark: '#eeeeee', light: '#171717' },
  blue: { label: 'Blue', dark: '#6ea8ff', light: '#2563eb' },
  violet: { label: 'Violet', dark: '#a78bfa', light: '#7c3aed' },
  green: { label: 'Green', dark: '#4ade80', light: '#16a34a' },
  amber: { label: 'Amber', dark: '#fbbf24', light: '#d97706' },
  rose: { label: 'Rose', dark: '#fb7185', light: '#e11d48' },
};
export const defaultPreferences = {
  scale: 1,
  textScale: 1,
  streaming: true,
  compactTools: false,
  showToolActivity: false,
  enterToSend: true,
  reduceMotion: false,
  notify: false,
  /** System notifications while Bridge is in the background (asks the OS for permission). */
  systemNotify: false,
  accent: 'neutral' as Accent,
  chatWidth: 'normal' as 'narrow' | 'normal' | 'wide',
  density: 'comfortable' as 'comfortable' | 'compact',
  font: 'sans' as 'sans' | 'serif' | 'mono',
  bubbles: false,
  wrapCode: true,
  autoScroll: true,
  starterPrompts: true,
  botPreviews: true,
};
export const usePreferences = create(
  persist(() => ({ ...defaultPreferences }), {
    name: 'bridge.preferences.v1',
    version: 2,
    // v2 makes assistant replies flat by default (Grok-style); the toggle in Settings restores bubbles.
    migrate: (state) => ({ ...(state as object), bubbles: false }),
  }),
);
