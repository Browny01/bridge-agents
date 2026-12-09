import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AgentEvent } from '@bridge/core';
import { fileURLToPath } from 'node:url';
import { AcpProvider, type AcpTransport } from './acp';
import { nodeAcpTransport } from './acp-node';
import { collect } from './testing';

const script = fileURLToPath(new URL('./fixtures/fake-acp-agent.mjs', import.meta.url));
const providers: AcpProvider[] = [];

function fake(env: Record<string, string> = {}) {
  const launches: ReturnType<typeof nodeAcpTransport>[] = [];
  const provider = new AcpProvider(
    async () => {
      const launched = nodeAcpTransport(process.execPath, [script], { env });
      launches.push(launched);
      return launched.transport;
    },
    {
      agentId: 'muse-code',
      name: 'Muse Code',
      cwd: '/project',
      loginHint: 'Run `muse login` in a terminal',
    },
  );
  providers.push(provider);
  const sent = () =>
    launches.flatMap((l) =>
      l.sent.map(
        (s) =>
          JSON.parse(s) as {
            method?: string;
            params?: Record<string, unknown>;
            result?: unknown;
            id?: unknown;
          },
      ),
    );
  return { provider, launches, sent };
}
afterEach(() => {
  for (const p of providers.splice(0)) p.disconnect();
});

describe('ACP provider (recorded Muse Code shapes)', () => {
  it('initializes with protocol v1, no fs/terminal client capabilities, and one agent profile', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const init = sent()[0]!;
    expect(init.method).toBe('initialize');
    expect(init.params).toMatchObject({
      protocolVersion: 1,
      clientCapabilities: { fs: { readTextFile: false, writeTextFile: false }, terminal: false },
    });
    expect(provider.info?.authMethods?.[0]?.id).toBe('muse-login');
    const [bot] = await provider.profiles();
    expect(bot).toMatchObject({ id: 'muse-code', name: 'Muse Code', model: 'muse 1.4.25' });
    expect(provider.capabilities).toMatchObject({ chat: true, approvals: true, attachments: true });
  });

  it('refuses an agent that speaks another ACP version', async () => {
    const { provider } = fake({ FAKE_ACP_VERSION: '2' });
    await expect(provider.connect()).rejects.toThrow(/ACP version 2; Bridge supports version 1/);
  });

  it('surfaces auth_required as a muse login instruction', async () => {
    const { provider } = fake({ FAKE_ACP_AUTH: 'required' });
    await provider.connect();
    await expect(provider.create('muse-code')).rejects.toThrow(
      /not signed in \(log in to Muse before opening a session\)\. Run `muse login` in a terminal/,
    );
    expect(provider.auth).toBe('required');
  });

  it('creates a session in the project folder and streams the answer', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    expect(provider.auth).toBe('ok');
    expect(sent().find((m) => m.method === 'session/new')?.params).toEqual({
      cwd: '/project',
      mcpServers: [],
    });
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'hello there');
    const events = await done;
    expect(events.filter((e) => e.type === 'message.delta').map((e) => e.payload.text)).toEqual([
      'echo:',
      ' hello there',
    ]);
    expect(events.at(-1)).toMatchObject({
      type: 'message.complete',
      payload: { text: 'echo: hello there' },
    });
    expect(sent().find((m) => m.method === 'session/prompt')?.params).toEqual({
      sessionId: session.id,
      prompt: [{ type: 'text', text: 'hello there' }],
    });
    const snapshot = await provider.resume(session.id);
    expect(snapshot.messages.map((m) => [m.role, m.content])).toEqual([
      ['user', 'hello there'],
      ['assistant', 'echo: hello there'],
    ]);
  });

  it('maps tool calls and plans to tool rows', async () => {
    const { provider } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'tool please');
    const events = await done;
    const starts = events.filter((e) => e.type === 'tool.start');
    expect(starts.map((e) => e.payload.name)).toEqual(['Plan', 'Edit notes.md']);
    expect(String(starts[1]!.payload.args_text)).toContain('/project/notes.md:3');
    const completes = events.filter((e) => e.type === 'tool.complete');
    expect(completes.find((e) => e.payload.tool_id === 'call-1')?.payload.result_text).toBe(
      'Edited /project/notes.md\nSaved notes.md',
    );
    expect(
      completes
        .filter((e) => String(e.payload.tool_id).startsWith('plan-'))
        .map((e) => e.payload.summary),
    ).toEqual(['1 of 2 done', '2 of 2 done']);
    expect(events.at(-1)?.payload).toEqual({ text: 'Edited the notes.' });
  });

  it('turns a permission request into an approval card and answers with the chosen option', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const events: AgentEvent[] = [];
    provider.subscribe((e) => events.push(e));
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'permission check');
    await expect.poll(() => events.some((e) => e.type === 'approval.request')).toBe(true);
    const request = events.find((e) => e.type === 'approval.request')!;
    expect(request.payload).toMatchObject({
      description: 'Muse Code wants to: Run npm test',
      choices: ['once', 'always', 'deny'],
    });
    expect(String(request.payload.command)).toContain('npm test');
    await provider.approve(
      {
        id: String(request.payload.request_id),
        sessionId: session.id,
        description: '',
        choices: [],
      },
      'muse-code',
      'always',
    );
    expect((await done).at(-1)?.payload.text).toBe('permission: opt-always');
    expect(
      sent().find((m) => m.result && (m.result as { outcome?: unknown }).outcome)?.result,
    ).toEqual({
      outcome: { outcome: 'selected', optionId: 'opt-always' },
    });
    expect(events.some((e) => e.type === 'approval.settled')).toBe(true);
  });

  it('cancel answers open permission requests with cancelled and sends session/cancel', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const events: AgentEvent[] = [];
    provider.subscribe((e) => events.push(e));
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'permission then cancel');
    await expect.poll(() => events.some((e) => e.type === 'approval.request')).toBe(true);
    await provider.cancel(session.id);
    const complete = (await done).at(-1)!;
    expect(complete.payload.error).toBeUndefined();
    expect(
      sent().some(
        (m) => (m.result as { outcome?: { outcome?: string } })?.outcome?.outcome === 'cancelled',
      ),
    ).toBe(true);
    expect(sent().some((m) => m.method === 'session/cancel')).toBe(true);
  });

  it('cancels a running turn', async () => {
    const { provider } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const events: AgentEvent[] = [];
    provider.subscribe((e) => events.push(e));
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'slow job');
    await expect.poll(() => events.some((e) => e.type === 'message.delta')).toBe(true);
    await provider.cancel(session.id);
    expect((await done).at(-1)?.payload).toEqual({ text: 'Working' });
  });

  it('declines permissions requested after cancellation while the prompt is still pending', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const { id } = await provider.create('muse-code');
    const done = collect(provider, id);
    const listener = vi.fn();
    provider.subscribe(listener);
    await provider.submit(id, 'muse-code', 'late permission');
    await expect
      .poll(() => listener.mock.calls.some(([e]) => e.type === 'message.delta'))
      .toBe(true);
    await provider.cancel(id);
    expect((await done).map((event) => event.type)).not.toContain('approval.request');
    expect(sent().find((message) => message.id === 1000)?.result).toEqual({
      outcome: { outcome: 'cancelled' },
    });
  });

  it('ignores malformed and foreign updates and handles each tool only once', async () => {
    const { provider, launches, sent } = fake();
    await provider.connect();
    const { id } = await provider.create('muse-code');
    const done = collect(provider, id);
    await provider.submit(id, 'muse-code', 'slow job');
    const receive = launches[0]!.transport.onLine!;
    const update = (sessionId: string, update: object) =>
      receive(
        JSON.stringify({ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update } }),
      );
    receive('{bad json');
    const promptId = sent().at(-1)!.id;
    receive(JSON.stringify({ id: promptId, result: {} }));
    receive(JSON.stringify({ jsonrpc: '2.0', id: promptId, result: {}, error: 'malformed' }));
    update('other-session', {
      sessionUpdate: 'agent_message_chunk',
      content: { type: 'text', text: 'wrong session' },
    });
    update(id, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 1 } });
    update(id, { sessionUpdate: 'plan', entries: [null] });
    const complete = {
      sessionUpdate: 'tool_call_update',
      toolCallId: 't',
      status: 'completed',
      content: [null],
    };
    update(id, complete);
    update(id, { sessionUpdate: 'tool_call', toolCallId: 't', title: 'Late start' });
    update(id, complete);
    await provider.cancel(id);
    const events = await done;
    expect(events.filter((e) => e.payload.tool_id === 't').map((e) => e.type)).toEqual([
      'tool.start',
      'tool.complete',
    ]);
    expect(events.at(-1)?.payload).toEqual({ text: 'Working' });
  });

  it('sends only one prompt when concurrent submits race', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const { id } = await provider.create('muse-code');
    const results = await Promise.allSettled([
      provider.submit(id, 'muse-code', 'slow first'),
      provider.submit(id, 'muse-code', 'slow second'),
    ]);
    expect(results.map((result) => result.status)).toEqual(['fulfilled', 'rejected']);
    expect(sent().filter((message) => message.method === 'session/prompt')).toHaveLength(1);
  });

  it('waits for initialization before sending a concurrent session request', async () => {
    let reply!: () => void;
    const transport: AcpTransport = {
      onLine: null,
      onExit: null,
      close: vi.fn(),
      send: vi.fn(async (line: string) => {
        const message = JSON.parse(line);
        const respond = (result: object) =>
          transport.onLine?.(JSON.stringify({ jsonrpc: '2.0', id: message.id, result }));
        if (message.method === 'initialize') reply = () => respond({ protocolVersion: 1 });
        else respond({ sessionId: 'session' });
      }),
    };
    const provider = new AcpProvider(async () => transport, { agentId: 'x', name: 'X', cwd: '/p' });
    providers.push(provider);
    const connecting = provider.connect();
    await expect.poll(() => reply).toBeTypeOf('function');
    const creating = provider.create('x');
    await new Promise<void>((resolve) => setImmediate(resolve));
    expect(transport.send).toHaveBeenCalledTimes(1);
    reply();
    await connecting;
    await expect(creating).resolves.toMatchObject({ id: 'session' });
  });

  it('closes a process whose launch completes after disconnect', async () => {
    const close = vi.fn();
    let finish!: (transport: AcpTransport) => void;
    const factory = vi.fn(
      () =>
        new Promise<AcpTransport>((resolve) => {
          finish = resolve;
        }),
    );
    const provider = new AcpProvider(factory, { agentId: 'x', name: 'X', cwd: '/p' });
    const connecting = provider.connect();
    await expect.poll(() => factory.mock.calls.length).toBe(1);
    provider.disconnect();
    finish({ onLine: null, onExit: null, send: vi.fn(), close });
    await expect(connecting).rejects.toThrow('disconnected');
    expect(close).toHaveBeenCalledOnce();
  });

  it('reports a refusal as an explicit error', async () => {
    const { provider } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'refuse this');
    expect((await done).at(-1)?.payload.error).toBe('Muse Code refused this request.');
  });

  it('a crash mid-turn ends the turn with an explicit error and never resubmits', async () => {
    const { provider, sent, launches } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'crash now');
    const complete = (await done).at(-1)!;
    expect(complete.payload.text).toBe('About to');
    expect(String(complete.payload.error)).toMatch(
      /Muse Code stopped unexpectedly \(exit code 3\)\. panic: fake crash in the agent Your message was not sent again/,
    );
    await new Promise((r) => setTimeout(r, 100));
    expect(launches).toHaveLength(1);
    expect(sent().filter((m) => m.method === 'session/prompt')).toHaveLength(1);
    // The next explicit action starts a fresh process and reloads the conversation first.
    const snapshot = await provider.resume(session.id);
    expect(launches).toHaveLength(2);
    expect(snapshot.running).toBe(false);
    expect(sent().filter((m) => m.method === 'session/prompt')).toHaveLength(1);
  });

  it('lists agent sessions and loads a transcript the agent replays', async () => {
    const { provider } = fake();
    await provider.connect();
    const sessions = await provider.sessions('muse-code');
    expect(sessions.find((s) => s.id === 'seeded-session')?.title).toBe('Seeded review');
    const snapshot = await provider.resume('seeded-session');
    expect(snapshot.messages.map((m) => [m.role, m.content])).toEqual([
      ['user', 'What changed?'],
      ['assistant', 'Two files changed.'],
    ]);
  });

  it('sends text files as embedded resources', async () => {
    const { provider, sent } = fake();
    await provider.connect();
    const session = await provider.create('muse-code');
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'muse-code', 'hello file', [
      { name: 'a.md', mime: 'text/markdown', text: '# A' },
    ]);
    await done;
    expect(sent().find((m) => m.method === 'session/prompt')?.params?.prompt).toEqual([
      { type: 'text', text: 'hello file' },
      {
        type: 'resource',
        resource: { uri: 'bridge-attachment:///a.md', mimeType: 'text/markdown', text: '# A' },
      },
    ]);
  });

  it('refuses unsupported agent requests with method-not-found', async () => {
    let transport!: AcpTransport;
    const lines: string[] = [];
    const provider = new AcpProvider(
      async () => {
        transport = {
          onLine: null,
          onExit: null,
          async send(line) {
            lines.push(line);
            const m = JSON.parse(line) as { id?: number; method?: string };
            if (m.method === 'initialize')
              queueMicrotask(() =>
                transport.onLine?.(
                  JSON.stringify({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: 1 } }),
                ),
              );
          },
          close() {},
        };
        return transport;
      },
      { agentId: 'x', name: 'X', cwd: '/p' },
    );
    await provider.connect();
    transport.onLine!(
      JSON.stringify({
        jsonrpc: '2.0',
        id: 7,
        method: 'fs/read_text_file',
        params: { path: '/etc/passwd' },
      }),
    );
    await expect.poll(() => lines.length).toBe(2);
    expect(JSON.parse(lines[1]!)).toEqual({
      jsonrpc: '2.0',
      id: 7,
      error: { code: -32601, message: 'Bridge does not support fs/read_text_file.' },
    });
    expect(provider.capabilities.attachments).toBe(false);
    provider.disconnect();
  });
});
