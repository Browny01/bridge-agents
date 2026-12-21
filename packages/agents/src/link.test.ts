import { describe, expect, it } from 'vitest';
import type { AgentEvent } from '@bridge/core';
import { AgentLinkProvider, seenText } from './link';
import { mockHttp } from './testing';

/** In-memory stand-in for Bridge Native's owner API (`/link/...`), same JSON shapes. */
function fakeNative() {
  const state = {
    lastSeen: null as number | null,
    linked: false,
    convos: [] as {
      id: string;
      title: string;
      created: number;
      messages: {
        id: string;
        from: string;
        text: string;
        at: number;
        delivered_at: number | null;
      }[];
    }[],
  };
  let n = 0;
  const { http, requests } = mockHttp((r) => {
    const body = r.body ? (JSON.parse(r.body) as { text?: string; conversation?: string }) : {};
    if (r.path === '/link/status')
      return {
        body: JSON.stringify({
          enabled: true,
          listen: '127.0.0.1:9151',
          path: '/mcp',
          platforms: [
            {
              id: 'grok-bot',
              name: 'Grok Bot',
              linked: state.linked,
              lastSeen: state.lastSeen,
              waiting: 0,
            },
            { id: 'openai-dots', name: 'OpenAI Dots', linked: false, lastSeen: null, waiting: 0 },
            { id: 'muse-app', name: 'Muse', linked: false, lastSeen: null, waiting: 0 },
          ],
        }),
      };
    if (r.path === '/link/platforms/grok-bot/token' && r.method === 'POST') {
      state.linked = true;
      return { body: JSON.stringify({ token: 'bl_secret' }) };
    }
    if (r.path === '/link/platforms/grok-bot/token' && r.method === 'DELETE') {
      state.linked = false;
      return { body: JSON.stringify({ revoked: true }) };
    }
    if (r.path === '/link/platforms/grok-bot/conversations')
      return {
        body: JSON.stringify(
          state.convos.map((c) => ({
            id: c.id,
            title: c.title,
            created: c.created,
            updated: c.messages.at(-1)!.at,
            preview: c.messages.at(-1)!.text,
            waiting: c.messages.some((m) => m.from === 'user' && !m.delivered_at),
          })),
        ),
      };
    if (r.path === '/link/platforms/grok-bot/messages') {
      let c = state.convos.find((x) => x.id === body.conversation);
      if (!c)
        state.convos.push((c = { id: `c${++n}`, title: body.text!, created: 1000, messages: [] }));
      c.messages.push({
        id: `m${++n}`,
        from: 'user',
        text: body.text!,
        at: 1000 + n,
        delivered_at: null,
      });
      return { body: JSON.stringify({ conversation_id: c.id, message_id: `m${n}` }) };
    }
    const convo = /^\/link\/conversations\/(.+)$/.exec(r.path);
    if (convo) {
      const c = state.convos.find((x) => x.id === convo[1]);
      return c
        ? { body: JSON.stringify(c) }
        : { status: 400, body: JSON.stringify({ error: 'no such conversation' }) };
    }
    return { status: 404, body: '{"error":"not found"}' };
  });
  return { http, requests, state };
}

describe('Agent Link provider', () => {
  it('shows the linked platform as one agent with honest check-in status', async () => {
    const { http, state } = fakeNative();
    const provider = new AgentLinkProvider(http, 'grok-bot', 0);
    await provider.connect();
    let [bot] = await provider.profiles();
    expect(bot).toMatchObject({ id: 'grok-bot', name: 'Grok Bot', model: 'Agent Link' });
    expect(bot!.preview).toMatch(/Not linked yet/);
    expect(await provider.issueToken()).toBe('bl_secret');
    state.lastSeen = Date.now() - 5 * 60_000;
    await provider.refreshStatus();
    [bot] = await provider.profiles();
    expect(bot!.preview).toBe('Grok Bot checked in 5 min ago');
    await provider.revokeToken();
    expect(provider.status?.platforms[0]?.linked).toBe(false);
  });

  it('queues a message, shows it waiting, then shows the reply when the agent posts it', async () => {
    const { http, state } = fakeNative();
    const provider = new AgentLinkProvider(http, 'grok-bot', 0);
    await provider.connect();
    await provider.issueToken();
    const events: AgentEvent[] = [];
    provider.subscribe((e) => events.push(e));
    const draft = await provider.create();
    await provider.submit(draft.id, 'grok-bot', 'What is on my calendar?');
    // The turn ends at once: no fake streaming, no pretend answer.
    expect(events.map((e) => e.type)).toEqual(['message.complete', 'sessions.changed']);
    expect(events[0]!.payload).toEqual({ text: '' });
    let snap = await provider.resume(draft.id);
    expect(snap.id).toBe('c1');
    expect(snap.running).toBe(false);
    expect(snap.messages.map((m) => m.role)).toEqual(['user', 'tool']);
    expect(snap.messages[1]!.tool!.name).toBe(
      'Waiting for Grok Bot to check in · has not checked in yet',
    );

    // Grok Bot fetches the inbox.
    state.convos[0]!.messages[0]!.delivered_at = Date.now();
    state.lastSeen = Date.now();
    snap = await provider.resume('c1');
    expect(snap.messages[1]!.tool!.name).toMatch(
      /^Grok Bot read your message at .* · waiting for its reply$/,
    );

    // It replies; polling notices and the store reloads.
    state.convos[0]!.messages.push({
      id: 'r1',
      from: 'agent',
      text: 'Two meetings.',
      at: 5000,
      delivered_at: null,
    });
    events.length = 0;
    await provider.poll();
    expect(events.map((e) => e.type)).toEqual(['sessions.changed']);
    snap = await provider.resume('c1');
    expect(snap.messages.map((m) => [m.role, m.content])).toEqual([
      ['user', 'What is on my calendar?'],
      ['assistant', 'Two meetings.'],
    ]);
    // Follow-ups go to the same conversation.
    await provider.submit('c1', 'grok-bot', 'Thanks');
    expect(state.convos).toHaveLength(1);
    expect((await provider.sessions('grok-bot'))[0]).toMatchObject({ id: 'c1', running: false });
  });

  it('refuses attachments, recalls and approvals explicitly', async () => {
    const { http } = fakeNative();
    const provider = new AgentLinkProvider(http, 'grok-bot', 0);
    await provider.connect();
    await expect(provider.attach()).rejects.toThrow(/only receive text/);
    await expect(provider.cancel()).rejects.toThrow(/cannot be recalled/);
    await expect(provider.approve()).rejects.toThrow(/do not request approvals/);
    const draft = await provider.create();
    await expect(
      provider.submit(draft.id, 'grok-bot', 'x', [
        { name: 'a.png', mime: 'image/png', dataUrl: 'data:' },
      ]),
    ).rejects.toThrow(/only receive text/);
  });

  it('explains an old Bridge Native and a wrong pairing token', async () => {
    const old = new AgentLinkProvider(
      mockHttp(() => ({ status: 404, body: '' })).http,
      'muse-app',
      0,
    );
    await expect(old.connect()).rejects.toThrow(/has no Agent Link/);
    const wrong = new AgentLinkProvider(
      mockHttp(() => ({ status: 401, body: '{"error":"x"}' })).http,
      'muse-app',
      0,
    );
    await expect(wrong.connect()).rejects.toThrow(/refused the pairing token/);
  });

  it('turns Agent Link on and off, runs the tunnel and checks the address from this computer only', async () => {
    const status = {
      enabled: false,
      listening: false,
      listen: '127.0.0.1:9151',
      path: '/mcp',
      publicUrl: null as string | null,
      endpoint: null as string | null,
      tunnel: { status: 'stopped' },
      platforms: [{ id: 'grok-bot', name: 'Grok Bot', linked: false, lastSeen: null, waiting: 0 }],
    };
    const { http, requests } = mockHttp((r) => {
      const body = r.body ? (JSON.parse(r.body) as Record<string, unknown>) : {};
      if (r.path === '/link/admin/enabled') {
        status.enabled = status.listening = body.enabled === true;
      } else if (r.path === '/link/admin/tunnel/start') {
        status.tunnel = { status: 'running' };
        status.publicUrl = 'https://abc.trycloudflare.com';
        status.endpoint = 'https://abc.trycloudflare.com/mcp';
      } else if (r.path === '/link/admin/tunnel/stop') {
        status.tunnel = { status: 'stopped' };
        status.publicUrl = status.endpoint = null;
      } else if (r.path === '/link/admin/public-url') {
        status.publicUrl = (body.url as string | null) ?? null;
      } else if (r.path === '/link/admin/check')
        return {
          body: JSON.stringify({ url: status.publicUrl, reachable: true, detail: 'ok' }),
        };
      return { body: JSON.stringify(status) };
    });
    const provider = new AgentLinkProvider(http, 'grok-bot', 0, true);
    expect((await provider.setEnabled(true)).enabled).toBe(true);
    expect((await provider.startTunnel()).endpoint).toBe('https://abc.trycloudflare.com/mcp');
    expect(await provider.checkPublic()).toMatchObject({ reachable: true });
    expect((await provider.stopTunnel()).endpoint).toBeNull();
    expect((await provider.setPublicUrl('https://me.example.com')).publicUrl).toBe(
      'https://me.example.com',
    );
    expect((await provider.setEnabled(false)).enabled).toBe(false);
    expect(requests.map((r) => `${r.method} ${r.path}`)).toEqual([
      'POST /link/admin/enabled',
      'POST /link/admin/tunnel/start',
      'POST /link/admin/check',
      'POST /link/admin/tunnel/stop',
      'POST /link/admin/public-url',
      'POST /link/admin/enabled',
    ]);
    expect(JSON.parse(requests[1]!.body!)).toEqual({ tool: 'cloudflared' });

    // A Bridge Native on another computer cannot be reconfigured from here: no request is sent.
    const remote = mockHttp(() => ({ body: '{}' }));
    const elsewhere = new AgentLinkProvider(remote.http, 'grok-bot', 0);
    await expect(elsewhere.setEnabled(true)).rejects.toThrow(/computer that runs Bridge Native/);
    expect(remote.requests).toHaveLength(0);
  });

  it('formats check-in times', () => {
    expect(seenText(null)).toBe('has not checked in yet');
    expect(seenText(1000, 31_000)).toBe('checked in just now');
    expect(seenText(0 + 1, 3 * 3600_000)).toBe('checked in 3 h ago');
  });
});
