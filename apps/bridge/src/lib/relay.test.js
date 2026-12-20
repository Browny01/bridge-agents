import { test, expect, vi } from 'vitest';
import { once } from 'node:events';
import { randomBytes } from 'node:crypto';
import { accountServer } from '../../../../scripts/accounts/server.mjs';
import { HermesProvider } from '@bridge/hermes';
import { NativeGateway } from './native';
import { Relay, transcript } from './relay';

const key = () => randomBytes(32).toString('base64');

test('relay rejects replay, reflection, tampering and a different agent context', async () => {
  const secret = key();
  const sender = await transcript(secret, 'one', true);
  const receiver = await transcript(secret, 'one', false);
  const data = await sender.seal('private');
  expect(await receiver.read(data)).toBe('private');
  await expect(receiver.read(data)).rejects.toThrow();
  await expect(sender.read(data)).rejects.toThrow();
  await expect((await transcript(secret, 'two', false)).read(data)).rejects.toThrow();
  await expect((await transcript(secret, 'one', false)).read(data.slice(4))).rejects.toThrow();
});

test('two devices connect a real Hermes provider through an opaque relay and revoke it live', async () => {
  const invite = key(),
    password = key(),
    secret = key();
  const server = accountServer(':memory:', invite);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const post = async (path, token, body) => {
    const response = await globalThis.fetch(
      'http://127.0.0.1:' + server.address().port + '/v1/' + path,
      { method: 'POST', headers: { Authorization: 'Bearer ' + token }, body: JSON.stringify(body) },
    );
    if (!response.ok) throw new Error(String(response.status));
    return response.json();
  };
  const frames = [];
  const request = (token) => (body) => {
    if (body.action === 'send') frames.push(body);
    return post('relay', token, body);
  };
  const close = vi.fn();
  const gateway = new NativeGateway();
  gateway.close = close;
  gateway.send = async (text) => {
    const { id, method } = JSON.parse(text);
    gateway.onmessage(
      JSON.stringify({
        id,
        result: method === 'profiles.list' ? { profiles: [{ name: 'private-profile' }] } : {},
      }),
    );
  };
  gateway.queued(
    JSON.stringify({ method: 'event', params: { type: 'gateway.ready', payload: {} } }),
  );
  const open = vi.spyOn(NativeGateway, 'open').mockResolvedValue(gateway);
  try {
    await post('account', password, { invite, email: 'host@example.test' });
    const enroll = async (auth, name) =>
      request((await post('devices/enroll', auth, { name })).token);
    const host = new Relay(await enroll(password, 'Laptop'), secret);
    const call = await enroll(password, 'Phone');
    const client = new Relay(call, secret);
    const other = key();
    await post('account', other, { invite, email: 'other@example.test' });
    const outsider = await enroll(other, 'Other');
    const config = { id: 'test', name: 'Hermes', provider: 'hermes', url: 'https://private.test' };
    await host.share([config]);
    const {
      hosts: [h],
    } = await client.list();
    const target = { host: h.id, agent: h.agents[0].id };
    expect((await outsider({ action: 'list' })).hosts).toEqual([]);
    await expect(outsider({ action: 'ticket', ...target })).rejects.toThrow();
    await expect(outsider({ action: 'revoke', ...target })).rejects.toThrow();
    const expired = await call({ action: 'ticket', ...target });
    const clock = vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 31000);
    try {
      await expect(call({ action: 'open', ...target, ...expired })).rejects.toThrow('403');
    } finally {
      clock.mockRestore();
    }
    const { ticket } = await call({ action: 'ticket', ...target });
    const redeem = { action: 'open', ...target, ticket };
    await expect(call({ ...redeem, agent: 'wrong' })).rejects.toThrow();
    await expect(outsider(redeem)).rejects.toThrow();
    const { id } = await call(redeem);
    await expect(call(redeem)).rejects.toThrow();
    await call({ action: 'close', id });
    const provider = new HermesProvider(() => client.connect('relay:' + h.id + ':' + target.agent));
    const disconnected = vi.fn();
    provider.subscribe((e) => {
      if (e.type === 'connection.closed') disconnected();
    });
    await provider.connect();
    expect(open).toHaveBeenCalledWith(config, '', false, true);
    expect((await provider.profiles())[0].id).toBe('private-profile');
    expect(frames.length).toBeGreaterThan(4);
    expect(JSON.stringify(frames)).not.toMatch(/private|profiles.list|gateway.ready/);
    await client.revoke(h.id);
    await vi.waitFor(() => {
      expect(close).toHaveBeenCalled();
      expect(disconnected).toHaveBeenCalled();
    });
    expect((await client.list()).hosts).toEqual([]);
    host.stop();
    client.stop();
  } finally {
    open.mockRestore();
    server.closeAllConnections();
    server.close();
  }
});

test('host backs off on transient listen failures and stops on revocation', async () => {
  vi.useFakeTimers();
  try {
    const request = vi
      .fn()
      .mockResolvedValueOnce({ id: 'host', agents: [{ id: 'a' }] })
      .mockRejectedValueOnce('relay_busy')
      .mockRejectedValueOnce('relay_busy')
      .mockResolvedValueOnce({})
      .mockRejectedValueOnce('Relay session ended');
    const host = new Relay(request, key());
    await host.share([{ provider: 'hermes', name: 'Local', url: 'http://localhost' }]);
    await vi.advanceTimersByTimeAsync(249);
    expect(request).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(500);
    expect(request).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(5000);
    expect(request).toHaveBeenCalledTimes(5);
    host.stop();
  } finally {
    vi.useRealTimers();
  }
});
