import { BridgeNativeProvider } from '@bridge/native';
import * as native from './native';
import * as agent from './agent-http';
import { openClawHost, SharedOpenClaw } from './relay-openclaw';
import { shareKind, sharedConfig } from './relay';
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

test('only direct OpenClaw, Native and Hermes connections can be registered', () => {
  for (const [provider, platform] of [
    ['openai', 'ollama'],
    ['link', 'grok-bot'],
    ['link', 'muse'],
    ['acp', 'muse-code'],
  ]) {
    expect(shareKind({ provider, platform, url: 'https://example.test' })).toBeUndefined();
  }
  expect(shareKind({ provider: 'native', url: 'relay:host:agent' })).toBeUndefined();
  expect(sharedConfig('h', { id: 'a', name: 'legacy' }).provider).toBe('hermes');
});

test('one host streams OpenClaw and routes Native RPCs until revoked', async () => {
  const invite = key(),
    password = key(),
    secret = key();
  const server = accountServer(':memory:', invite);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const wire = [];
  async function post(path, token, body) {
    const data = JSON.stringify(body);
    if (path === 'relay') wire.push(data);
    const response = await globalThis.fetch(
      'http://127.0.0.1:' + server.address().port + '/v1/' + path,
      { method: 'POST', headers: { Authorization: 'Bearer ' + token }, body: data },
    );
    if (!response.ok) throw new Error(String(response.status));
    return response.json();
  }
  const device = async (name) => {
    const { token } = await post('devices/enroll', password, { name });
    return new Relay((body) => post('relay', token, body), secret);
  };
  const runtime = new NativeGateway();
  runtime.close = vi.fn();
  runtime.send = vi.fn(async (text) => {
    const { method, id } = JSON.parse(text);
    const results = {
      'runtime.describe': { seq: 0 },
      'events.subscribe': {},
      'agents.list': [{ id: 'bot', name: 'Private bot' }],
    };
    runtime.onmessage(JSON.stringify({ id, result: results[method] }));
  });
  const open = vi.spyOn(native, 'openRuntimeSocket').mockResolvedValue(runtime);
  const request = vi.fn(async () => ({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify({ data: [{ id: 'openclaw/ops' }] }),
  }));
  let active;
  const stream = vi.fn(async (req, chunk, signal) => {
    if (JSON.parse(req.body).messages[0].content === 'wait') {
      active = signal;
      await new Promise((resolve) => signal.addEventListener('abort', resolve));
    } else {
      chunk('data: {"choices":[{"delta":');
      chunk('{"content":"private reply"}}]}\n\ndata: [DONE]\n\n');
    }
    return { status: 200, contentType: 'text/event-stream', body: '' };
  });
  const http = vi.spyOn(agent, 'agentHttp').mockReturnValue({ request, stream });
  let host, client;
  try {
    await post('account', password, { invite, email: 'mixed@example.test' });
    host = await device('Laptop');
    client = await device('Phone');
    const local = { provider: 'native', local: true, url: 'http://127.0.0.1', name: 'Runtime' };
    const claw = {
      provider: 'openai',
      platform: 'openclaw',
      url: 'https://private.test',
      path: '/prefix/v1',
      name: 'Claw',
    };
    await expect(post('relay', password, { action: 'list' })).rejects.toThrow('401');
    await host.share([local, claw]);
    const {
      hosts: [h],
    } = await client.list();
    expect(h.agents.map((a) => a.kind)).toEqual(['native', 'openclaw']);
    const [n, c] = h.agents.map((a) => sharedConfig(h.id, a));
    await expect(client.connect(c.url, 'native')).rejects.toThrow();
    const bridge = new BridgeNativeProvider(() => client.connect(n.url, 'native'));
    await bridge.connect();
    expect(open).toHaveBeenCalledWith(local, '', false, true);
    expect((await bridge.profiles())[0].name).toBe('Private bot');
    const provider = new SharedOpenClaw(() => client.connect(c.url, 'openclaw'));
    const events = [];
    provider.subscribe((e) => events.push(e));
    await provider.connect();
    expect(http).toHaveBeenCalledWith(claw, '', false);
    expect(request.mock.calls[0][0].path).toBe('/prefix/v1/models');
    const profile = (await provider.profiles())[0].id;
    const { id } = await provider.create(profile);
    await provider.submit(id, profile, 'secret prompt');
    await vi.waitFor(() =>
      expect(events.find((e) => e.type === 'message.complete')?.payload.text).toBe('private reply'),
    );
    expect(stream.mock.calls[0][0]).toMatchObject({
      path: '/prefix/v1/chat/completions',
      method: 'POST',
      headers: { 'x-openclaw-session-key': 'bridge-' + id },
    });
    expect(wire.join('')).not.toMatch(
      /private|secret prompt|runtime.describe|openclaw\/ops|agents.list/,
    );
    await provider.submit(id, profile, 'wait');
    await vi.waitFor(() => expect(active).toBeDefined());
    await provider.cancel(id);
    await vi.waitFor(() => expect(active.aborted).toBe(true));
    active = undefined;
    await provider.submit(id, profile, 'wait');
    await vi.waitFor(() => expect(active).toBeDefined());
    await client.revoke(h.id);
    await vi.waitFor(() => {
      expect(active.aborted).toBe(true);
      expect(runtime.close).toHaveBeenCalled();
      expect(events.some((e) => e.type === 'connection.closed')).toBe(true);
    });
  } finally {
    host?.stop();
    client?.stop();
    http.mockRestore();
    open.mockRestore();
    server.closeAllConnections();
    server.close();
  }
});

test('OpenClaw accepts only host-defined routes and ignores peer headers', async () => {
  const request = vi.fn(async () => ({ status: 404, body: '', contentType: 'text/plain' }));
  const stream = vi.fn();
  const http = vi.spyOn(agent, 'agentHttp').mockReturnValue({ request, stream });
  try {
    const socket = openClawHost({
      url: 'https://gateway.test',
      path: '/proxy',
      model: 'openclaw/default',
    });
    const replies = [];
    socket.onmessage = (text) => replies.push(JSON.parse(text));
    socket.send(
      JSON.stringify({
        op: 'models',
        id: 1,
        path: '/admin',
        headers: { authorization: 'untrusted' },
      }),
    );
    socket.send(JSON.stringify({ op: 'delete', id: 2, path: '/admin' }));
    socket.send(JSON.stringify({ op: 'chat', id: 3, session: 'invalid', body: '{}' }));
    socket.send(
      JSON.stringify({
        id: 4,
        op: 'chat',
        session: 'bridge-' + globalThis.crypto.randomUUID(),
        body: JSON.stringify({
          model: 'openclaw',
          messages: [
            {
              role: 'user',
              content: [{ type: 'image_url', image_url: { url: 'https://example.test' } }],
            },
          ],
        }),
      }),
    );
    await vi.waitFor(() => expect(replies).toHaveLength(4));
    expect(request).toHaveBeenCalledTimes(1);
    expect(request.mock.calls[0][0]).toEqual({ path: '/proxy/v1/models' });
    expect(stream).not.toHaveBeenCalled();
    expect(replies.filter((r) => r.error)).toHaveLength(3);
    expect(JSON.parse(replies.find((r) => r.id === 1).result.body).data).toEqual([
      { id: 'openclaw/default' },
    ]);
  } finally {
    http.mockRestore();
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
