import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { isMac } from './platform';

export type ShortcutId =
  'palette' | 'newChat' | 'settings' | 'sidebar' | 'composer' | 'stop' | 'plugins' | 'panel';
export type ShortcutGroup = 'Navigation' | 'Chat' | 'Panels';

/** Combos read "Mod+Shift+P": Mod is ⌘ on macOS and Ctrl elsewhere (either works when matching). */
export const shortcutDefs: {
  id: ShortcutId;
  label: string;
  group: ShortcutGroup;
  combo: string;
}[] = [
  { id: 'palette', label: 'Search conversations & actions', group: 'Navigation', combo: 'Mod+K' },
  { id: 'settings', label: 'Open settings', group: 'Navigation', combo: 'Mod+,' },
  { id: 'newChat', label: 'New conversation', group: 'Chat', combo: 'Mod+N' },
  { id: 'composer', label: 'Focus message box', group: 'Chat', combo: 'Mod+/' },
  { id: 'stop', label: 'Stop response', group: 'Chat', combo: 'Escape' },
  { id: 'sidebar', label: 'Toggle sidebar', group: 'Panels', combo: 'Mod+B' },
  { id: 'panel', label: 'Toggle right panel', group: 'Panels', combo: 'Mod+.' },
  { id: 'plugins', label: 'Open plugins', group: 'Panels', combo: 'Mod+Shift+P' },
];

export const useShortcuts = create(
  persist<{ overrides: Partial<Record<ShortcutId, string>> }>(() => ({ overrides: {} }), {
    name: 'bridge.shortcuts.v1',
  }),
);
export const setShortcut = (id: ShortcutId, combo?: string) =>
  useShortcuts.setState((s) => {
    const overrides = { ...s.overrides };
    if (combo) overrides[id] = combo;
    else delete overrides[id];
    return { overrides };
  });
export const resetShortcuts = () => useShortcuts.setState({ overrides: {} });
export const comboFor = (id: ShortcutId, overrides = useShortcuts.getState().overrides) =>
  overrides[id] ?? shortcutDefs.find((d) => d.id === id)!.combo;

export function matches(e: KeyboardEvent, combo: string) {
  const parts = combo.split('+');
  const key = combo.endsWith('++') ? '+' : parts[parts.length - 1];
  const mod = parts.includes('Mod');
  return (
    e.key.toLowerCase() === key.toLowerCase() &&
    (e.metaKey || e.ctrlKey) === mod &&
    e.shiftKey === parts.includes('Shift') &&
    !e.altKey
  );
}

/** The combo a key press records, or undefined while only modifiers are held. */
export function comboFromEvent(e: KeyboardEvent) {
  if (['Meta', 'Control', 'Shift', 'Alt'].includes(e.key)) return undefined;
  const mod = e.metaKey || e.ctrlKey;
  // Bare keys would fire while typing; Escape is the only one allowed.
  if (!mod && e.key !== 'Escape') return undefined;
  return [mod && 'Mod', e.shiftKey && 'Shift', e.key.length === 1 ? e.key.toUpperCase() : e.key]
    .filter(Boolean)
    .join('+');
}

/** Cap labels for a combo, e.g. ['⌘', '⇧', 'P']. */
export function comboKeys(combo: string) {
  return combo.split('+').map((part) => {
    if (part === 'Mod') return isMac ? '⌘' : 'Ctrl';
    if (part === 'Shift') return isMac ? '⇧' : 'Shift';
    if (part === 'Escape') return 'Esc';
    return part;
  });
}
