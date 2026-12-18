import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { openRuntimeSocket } from './native';

vi.mock('@tauri-apps/api/core', () => ({
  isTauri: () => true,
  Channel: class {},
  invoke: vi.fn(async () => 1),
}));

it('marks relayed runtime sockets without changing direct IPC options', async () => {
  const config = {
    id: 'local-native',
    url: 'http://127.0.0.1:9150',
    name: 'Native',
    local: true,
    provider: 'native' as const,
  };
  const options = { url: config.url, local: true, token: '', remember: false };
  await openRuntimeSocket(config, '', false);
  await openRuntimeSocket(config, '', false, true);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.map(([command, args]) => [command, (args as { options: unknown }).options]),
  ).toEqual([
    ['open_runtime', options],
    ['open_runtime', { ...options, relay: true }],
  ]);
});
