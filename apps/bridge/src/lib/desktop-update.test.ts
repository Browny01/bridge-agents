import { invoke } from '@tauri-apps/api/core';
import { expect, it, vi } from 'vitest';
import { checkDesktopUpdate, startUpdateChecks, useDesktopUpdate } from './desktop-update';

vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: vi.fn() }));

it('allows a fresh check if the release changed before installation', async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce('1.2.3')
    .mockRejectedValueOnce('The available update changed.')
    .mockResolvedValueOnce('1.2.4');
  await checkDesktopUpdate(undefined, true);
  expect(useDesktopUpdate.getState().version).toBe('1.2.3');
  await checkDesktopUpdate(useDesktopUpdate.getState().version);
  expect(invoke).toHaveBeenLastCalledWith('desktop_update', { install: '1.2.3' });
  expect(useDesktopUpdate.getState()).toMatchObject({
    checking: false,
    version: undefined,
    message: 'The available update changed.',
  });
  await checkDesktopUpdate(useDesktopUpdate.getState().version);
  expect(invoke).toHaveBeenLastCalledWith('desktop_update', { install: null });
  expect(useDesktopUpdate.getState().version).toBe('1.2.4');
});

it('checks quietly at startup and every six hours without installing', async () => {
  vi.useFakeTimers();
  vi.stubGlobal('navigator', { userAgent: 'Linux' });
  try {
    vi.mocked(invoke).mockReset().mockRejectedValueOnce('offline').mockResolvedValueOnce('1.2.5');
    useDesktopUpdate.setState(useDesktopUpdate.getInitialState(), true);
    startUpdateChecks();
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledExactlyOnceWith('desktop_update', { install: null });
    expect(useDesktopUpdate.getState().message).toBeUndefined();
    await vi.advanceTimersByTimeAsync(6 * 60 * 60 * 1000);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith('desktop_update', { install: null });
    expect(useDesktopUpdate.getState().version).toBe('1.2.5');
  } finally {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
