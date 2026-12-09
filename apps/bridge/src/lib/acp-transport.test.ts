import { expect, it, vi } from 'vitest';
import { AcpProvider } from '@bridge/agents';
import { acpTransport } from './acp-transport';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));
vi.mock('./native', () => ({ nativeAvailable: true }));

it('reports a desktop process exit that arrives before the launch command resolves', async () => {
  invoke.mockImplementation(async (command, args) => {
    if (command === 'acp_spawn') {
      args.events.onmessage({ kind: 'exit', code: 7, stderr: 'early failure' });
      return 42;
    }
  });
  const provider = new AcpProvider(
    acpTransport({
      id: 'test',
      name: 'Muse Code',
      provider: 'acp',
      url: '',
      platform: 'muse-code',
      cwd: '/project',
    }),
    { agentId: 'muse-code', name: 'Muse Code', cwd: '/project' },
  );
  await expect(provider.connect()).rejects.toThrow(/exit code 7.*early failure/);
  expect(invoke).toHaveBeenCalledWith('acp_close', { id: 42 });
});
