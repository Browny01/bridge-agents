import { expect, test, vi } from 'vitest';
import type { WireSocket } from '@bridge/core';
import { RpcClient } from './rpc';
import { normalizeMessages } from './index';
function socket(): WireSocket {
  return { send: vi.fn(), close: vi.fn(), onclose: null, onmessage: null };
}
test('correlates concurrent responses and preserves RPC failures', async () => {
  const ws = socket();
  const rpc = new RpcClient();
  await rpc.connect(async () => ws);
  const first = rpc.call('session.list');
  const second = rpc.call('profiles.list');
  rpc.receive('{bad json');
  rpc.receive(JSON.stringify({ id: 2, result: { profiles: [] } }));
  rpc.receive(JSON.stringify({ id: 1, error: { code: 4403, message: 'Permission denied' } }));
  await expect(second).resolves.toEqual({ profiles: [] });
  await expect(first).rejects.toMatchObject({ code: 4403, message: 'Permission denied' });
  rpc.close();
});
test('rejects pending calls immediately on disconnect without resending', async () => {
  const ws = socket();
  const rpc = new RpcClient();
  await rpc.connect(async () => ws);
  const pending = rpc.call('prompt.submit');
  ws.onclose?.();
  await expect(pending).rejects.toThrow('never automatically resent');
  expect(ws.send).toHaveBeenCalledTimes(1);
  rpc.close();
});
test('request deadline releases pending state', async () => {
  vi.useFakeTimers();
  const rpc = new RpcClient();
  await rpc.connect(async () => socket());
  const pending = rpc.call('session.list', {}, 5);
  const assertion = expect(pending).rejects.toThrow('outcome may be unknown');
  await vi.advanceTimersByTimeAsync(6);
  await assertion;
  rpc.close();
  vi.useRealTimers();
});
test('normalizes multimodal history without leaking hidden messages', () => {
  expect(
    normalizeMessages([
      { role: 'system', content: 'secret' },
      { role: 'user', display_kind: 'hidden', content: 'hidden' },
      {
        role: 'user',
        content: [
          { type: 'text', text: 'hello' },
          { type: 'image_url', image_url: { url: 'data:secret' } },
        ],
        _row_id: 42,
      },
    ]),
  ).toEqual([{ id: '42', role: 'user', content: 'hello\n[Image attachment]', attachments: [] }]);
});
