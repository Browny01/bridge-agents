import { invoke, isTauri } from '@tauri-apps/api/core';
import { create } from 'zustand';

export const desktopUpdates =
  (isTauri() && !/^https?:/.test(globalThis.location?.protocol ?? '')) ||
  (isTauri() &&
    ['tauri.localhost', 'localhost', '127.0.0.1'].includes(globalThis.location?.hostname ?? ''));
export const useDesktopUpdate = create<{ version?: string; checking: boolean; message?: string }>(
  () => ({ checking: false }),
);

export async function checkDesktopUpdate(install?: string, quiet = false) {
  if (useDesktopUpdate.getState().checking) return;
  useDesktopUpdate.setState({ checking: true, message: undefined });
  try {
    const version = await invoke<string | null>('desktop_update', { install: install ?? null });
    useDesktopUpdate.setState({
      version: version ?? undefined,
      message: version || quiet ? undefined : 'Bridge is up to date.',
    });
  } catch (error) {
    // An install rechecks the feed. A changed release needs a fresh check before consent.
    if (!quiet) useDesktopUpdate.setState({ version: undefined, message: String(error) });
  } finally {
    useDesktopUpdate.setState({ checking: false });
  }
}

export function startUpdateChecks() {
  if (!desktopUpdates || /Android|iPhone|iPad/i.test(navigator.userAgent)) return;
  setTimeout(() => void checkDesktopUpdate(undefined, true), 1500);
  setInterval(() => void checkDesktopUpdate(undefined, true), 6 * 60 * 60 * 1000);
}
