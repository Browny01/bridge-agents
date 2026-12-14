import { describe, expect, it } from 'vitest';
import type { AgentEvent, WireSocket } from '@bridge/core';
import { BridgeNativeProvider, snapshotFromEvents, type NativeEvent } from './index';

const ev = (seq: number, kind: string, data: Record<string, unknown>): NativeEvent => ({
  seq,
  session: 's1',
  kind,
  data,
  at: 0,
});

const call = { id: 'c1', name: 'run', args: JSON.stringify({ code: "print('hi')" }) };

describe('Bridge Native provider', () => {
  it('rebuilds a transcript with tool rows from journal events', () => {
    const snap = snapshotFromEvents(
      's1',
      [
        ev(1, 'user.message', { text: 'hello' }),
        ev(2, 'assistant.message', { text: 'Checking.', calls: [call] }),
        ev(3, 'cell.result', { call: 'c1', receipt: 'run → hi [h:1]', content: 'hi' }),
        ev(4, 'assistant.message', { text: 'It says hi.', calls: [] }),
        ev(5, 'turn.done', {}),
      ],
      false,
    );
    expect(snap.lastSeq).toBe(5);
    expect(snap.messages.map((m) => m.role)).toEqual(['user', 'assistant', 'tool', 'assistant']);
    expect(snap.messages[2].tool).toMatchObject({ status: 'complete', name: 'run' });
    expect(snap.messages[2].tool?.detail).toContain("print('hi')");
    expect(snap.messages[2].content).toBe('run → hi [h:1]');
  });

  it('maps live events to the conversation vocabulary and finishes with the final text', () => {
    const socket: WireSocket = { send() {}, close() {}, onmessage: null, onclose: null };
    const provider = new BridgeNativeProvider(async () => socket);
    const seen: AgentEvent[] = [];
    provider.subscribe((e) => seen.push(e));
    provider.handle(ev(0, 'turn.state', { state: 'thinking' }));
    provider.handle(ev(0, 'assistant.delta', { text: 'Che' }));
    provider.handle(ev(10, 'assistant.message', { text: 'Checking.', calls: [call] }));
    provider.handle(ev(0, 'cell.start', { call: 'c1', code: "print('hi')" }));
    provider.handle(ev(11, 'cell.result', { call: 'c1', receipt: 'run → hi', content: 'hi' }));
    provider.handle(ev(12, 'assistant.message', { text: 'It says hi.', calls: [] }));
    provider.handle(ev(13, 'turn.done', {}));
    expect(seen.map((e) => e.type)).toEqual([
      'message.start',
      'message.delta',
      'message.interim',
      'tool.start',
      'tool.complete',
      'message.complete',
    ]);
    expect(seen.at(-1)?.payload.text).toBe('It says hi.');
    expect(seen.at(-1)).toMatchObject({ seq: 13, sessionId: 's1' });
  });

  it('ignores event kinds it does not know (summaries, side calls, commands)', () => {
    const socket: WireSocket = { send() {}, close() {}, onmessage: null, onclose: null };
    const provider = new BridgeNativeProvider(async () => socket);
    const seen: AgentEvent[] = [];
    provider.subscribe((e) => seen.push(e));
    provider.handle(ev(20, 'context.omitted', { before: 3, turns: 2, summary: 's', manual: true }));
    provider.handle(ev(21, 'llm.call', { purpose: 'summary', cost: 0 }));
    expect(seen).toEqual([]);
    // /compact's reply finishes the turn like any reply.
    provider.handle(
      ev(22, 'assistant.message', {
        text: 'Compacted 2 earlier turns',
        calls: [],
        command: 'compact',
      }),
    );
    provider.handle(ev(23, 'turn.done', {}));
    expect(seen.map((e) => [e.type, e.payload.text])).toEqual([
      ['message.complete', 'Compacted 2 earlier turns'],
    ]);
  });

  it('turns approval requests and staged sends into approval cards until settled', () => {
    const card = {
      id: 'ap1',
      kind: 'send',
      title: 'Send a POST request to hooks.example.com',
      target: 'https://hooks.example.com/x',
      choices: ['send', 'undo'],
      expires: 1234,
      preview: '{"a":1}',
    };
    const events = [
      ev(1, 'user.message', { text: 'post it' }),
      ev(2, 'assistant.message', { text: '', calls: [call] }),
      ev(3, 'approval.request', card),
    ];
    const open = snapshotFromEvents('s1', events, true);
    expect(open.approvals).toEqual([
      expect.objectContaining({
        id: 'ap1',
        kind: 'send',
        choices: ['send', 'undo'],
        expiresAt: 1234,
        command: 'https://hooks.example.com/x',
      }),
    ]);
    const settled = snapshotFromEvents(
      's1',
      [...events, ev(4, 'approval.settled', { id: 'ap1', choice: 'undo' })],
      true,
    );
    expect(settled.approvals).toEqual([]);

    const socket: WireSocket = { send() {}, close() {}, onmessage: null, onclose: null };
    const provider = new BridgeNativeProvider(async () => socket);
    const seen: AgentEvent[] = [];
    provider.subscribe((e) => seen.push(e));
    provider.handle(ev(3, 'approval.request', card));
    provider.handle(ev(4, 'approval.settled', { id: 'ap1' }));
    expect(seen[0]).toMatchObject({
      type: 'approval.request',
      payload: { prompt_id: 'ap1', kind: 'send', expires: 1234 },
    });
    expect(seen[1]).toMatchObject({ type: 'approval.settled', payload: { prompt_id: 'ap1' } });
  });

  it('marks steps that changed files as undoable', () => {
    const snap = snapshotFromEvents(
      's1',
      [
        ev(1, 'assistant.message', { text: '', calls: [call] }),
        ev(2, 'cell.result', {
          call: 'c1',
          receipt: 'run',
          content: '',
          checkpoint: 'abc1234',
          changedCount: 2,
        }),
      ],
      false,
    );
    expect(snap.messages[0].tool?.undoFiles).toBe(2);
  });

  it('shows attachments on user messages and shared files with the next reply', () => {
    const photo = {
      name: 'photo.png',
      mime: 'image/png',
      size: 10,
      handle: 'h:p',
      view: 'h:v',
      path: 'uploads/photo.png',
    };
    const report = { name: 'report.csv', mime: 'text/csv', size: 8, handle: 'h:r' };
    const snap = snapshotFromEvents(
      's1',
      [
        ev(1, 'user.message', { text: 'make a report', attachments: [photo] }),
        ev(2, 'assistant.message', { text: '', calls: [call] }),
        ev(3, 'cell.result', { call: 'c1', receipt: 'run', content: '', files: [report] }),
        ev(4, 'assistant.message', { text: 'Here it is.', calls: [] }),
        ev(5, 'turn.done', {}),
        ev(6, 'user.message', { text: 'again' }),
        ev(7, 'assistant.message', { text: '', calls: [call] }),
        ev(8, 'cell.result', { call: 'c1', receipt: 'run', content: '', files: [report] }),
      ],
      false,
    );
    expect(snap.messages[0].attachments).toEqual([
      { name: 'photo.png', handle: 'h:p', mime: 'image/png', size: 10, thumb: 'h:v' },
    ]);
    expect(snap.messages[2]).toMatchObject({
      role: 'assistant',
      content: 'Here it is.',
      attachments: [{ name: 'report.csv', handle: 'h:r', mime: 'text/csv' }],
    });
    // A file shared without a reply after it still shows.
    expect(snap.messages.at(-1)).toMatchObject({
      role: 'assistant',
      content: '',
      attachments: [{ handle: 'h:r' }],
    });
  });

  it('uploads attachments in pieces and passes them with the message', async () => {
    const sent: { method: string; params: Record<string, unknown> }[] = [];
    const socket: WireSocket = {
      send(text: string) {
        const req = JSON.parse(text);
        sent.push(req);
        const result =
          req.method === 'blobs.write'
            ? req.params.more
              ? { upload: 'u1' }
              : { handle: 'h:f', size: 4 * 1024 * 1024 }
            : { ok: true };
        queueMicrotask(() =>
          socket.onmessage?.(JSON.stringify({ jsonrpc: '2.0', id: req.id, result })),
        );
      },
      close() {},
      onmessage: null,
      onclose: null,
    };
    const provider = new BridgeNativeProvider(async () => socket);
    await provider.connect();
    const file = new File([new Uint8Array(4 * 1024 * 1024)], 'big.bin');
    const a = await provider.attach('s1', 'a', file);
    expect(a).toMatchObject({ name: 'big.bin', handle: 'h:f' });
    const writes = sent.filter((r) => r.method === 'blobs.write');
    expect(writes.map((w) => [w.params.more, w.params.upload])).toEqual([
      [true, undefined],
      [false, 'u1'],
    ]);
    await provider.submit('s1', 'a', 'see file', [a]);
    expect(sent.at(-1)).toMatchObject({
      method: 'turn.submit',
      params: { attachments: [{ handle: 'h:f', name: 'big.bin' }] },
    });
  });

  describe('slash commands through Bridge', () => {
    /** A runtime that answers `runtime.describe` with `describe` and records every request. */
    async function runtime(describe: Record<string, unknown>) {
      const sent: { method: string; params: Record<string, unknown> }[] = [];
      const socket: WireSocket = {
        send(text: string) {
          const req = JSON.parse(text);
          sent.push(req);
          const result =
            req.method === 'runtime.describe'
              ? { seq: 0, journal: 'j', ...describe }
              : req.method === 'blobs.write'
                ? { handle: 'h:f', size: 3 }
                : { ok: true };
          queueMicrotask(() =>
            socket.onmessage?.(JSON.stringify({ jsonrpc: '2.0', id: req.id, result })),
          );
        },
        close() {},
        onmessage: null,
        onclose: null,
      };
      const provider = new BridgeNativeProvider(async () => socket);
      await provider.connect();
      return { provider, sent };
    }

    /** What Bridge's store does with a message (apps/bridge/src/lib/store.ts), unchanged. */
    async function send(
      provider: BridgeNativeProvider,
      text: string,
      attachments: Parameters<BridgeNativeProvider['submit']>[3] = [],
    ) {
      if (text.startsWith('/')) {
        const match = /^\/([^\s]+)(?:\s+([\s\S]*))?$/.exec(text);
        if (match) {
          const result = await provider.management.write('command', 'a', {
            session_id: 's1',
            name: match[1],
            arg: match[2] ?? '',
          });
          expect(result.type).toBe('send');
          text = String(result.message ?? text);
        }
      }
      await provider.submit('s1', 'a', text, attachments);
    }

    it('lists the commands the runtime handles for the slash menu', async () => {
      const { provider } = await runtime({
        commands: [['compact', 'Summarise older turns'], ['broken'], 7],
      });
      expect(await provider.management.read('commands', 'a')).toEqual({
        pairs: [['compact', 'Summarise older turns']],
      });
    });

    it('lists no commands on an older runtime', async () => {
      const { provider } = await runtime({});
      expect(await provider.management.read('commands', 'a')).toEqual({ pairs: [] });
    });

    it.each([
      '/compact keep the launch details',
      '/etc/hosts  has two   spaces here\nand a second line',
      '/unknown-command with words',
      '/compactly \t is an unknown command  ',
      '/compact\n  keep   this  \n',
      '/',
      '/tmp/report.csv',
    ])('sends %j to the runtime exactly as typed', async (text) => {
      const { provider, sent } = await runtime({ commands: [['compact', 'x']] });
      await send(provider, text);
      expect(sent.at(-1)).toMatchObject({ method: 'turn.submit', params: { session: 's1', text } });
    });

    it.each(['/etc/hosts is attached', '/compact  keep the attached file  '])(
      'keeps attachments on %j with an older runtime',
      async (text) => {
        const { provider, sent } = await runtime({});
        const a = await provider.attach('s1', 'a', new File(['abc'], 'a.txt'));
        await send(provider, text, [a]);
        expect(sent.at(-1)).toMatchObject({
          method: 'turn.submit',
          params: { text, attachments: [{ handle: 'h:f', name: 'a.txt' }] },
        });
      },
    );
  });

  it('shows generative UI with the next reply and marks sent forms', () => {
    const spec = { kind: 'form', id: 'form1', fields: [{ name: 'city' }] };
    const snap = snapshotFromEvents(
      's1',
      [
        ev(1, 'user.message', { text: 'plan' }),
        ev(2, 'assistant.message', { text: '', calls: [call] }),
        ev(3, 'cell.result', { call: 'c1', receipt: 'run', content: '', ui: [{ id: 'u1', spec }] }),
        ev(4, 'assistant.message', { text: 'Where to?', calls: [] }),
        ev(5, 'turn.done', {}),
        ev(6, 'ui.submitted', { ui: 'u1', form: 'form1', values: { city: 'Paris' } }),
        ev(7, 'user.message', { text: 'Form — city: Paris', form: { ui: 'u1' } }),
      ],
      false,
    );
    expect(snap.messages[2]).toMatchObject({
      role: 'assistant',
      content: 'Where to?',
      ui: [{ id: 'u1', spec, sent: { form1: { city: 'Paris' } } }],
    });
    expect(snap.messages.at(-1)).toMatchObject({ role: 'user', content: 'Form — city: Paris' });
  });

  describe('reconnect reconciliation', () => {
    /** A fake runtime: answers describe/subscribe from `state` and records subscribe params. */
    function runtime(state: { journal?: string; seq: number; reset?: boolean }) {
      const subscribes: Record<string, unknown>[] = [];
      let current: WireSocket | undefined;
      const factory = async () => {
        const socket: WireSocket = {
          send(text: string) {
            const req = JSON.parse(text);
            let result: unknown = { ok: true };
            if (req.method === 'runtime.describe')
              result = { seq: state.seq, ...(state.journal ? { journal: state.journal } : {}) };
            if (req.method === 'events.subscribe') {
              subscribes.push(req.params);
              result = { seq: req.params.fromSeq, reset: state.reset ?? false };
            }
            queueMicrotask(() =>
              socket.onmessage?.(JSON.stringify({ jsonrpc: '2.0', id: req.id, result })),
            );
          },
          close() {},
          onmessage: null,
          onclose: null,
        };
        current = socket;
        return socket;
      };
      const push = (e: NativeEvent) =>
        current?.onmessage?.(JSON.stringify({ jsonrpc: '2.0', method: 'event', params: e }));
      const drop = () => current?.onclose?.();
      return { factory, subscribes, push, drop };
    }

    it('delivers each durable event once when a replay overlaps the live feed', () => {
      const socket: WireSocket = { send() {}, close() {}, onmessage: null, onclose: null };
      const provider = new BridgeNativeProvider(async () => socket);
      const seen: AgentEvent[] = [];
      provider.subscribe((e) => seen.push(e));
      provider.handle(ev(5, 'assistant.message', { text: 'Hi.', calls: [] }));
      provider.handle(ev(6, 'turn.done', {}));
      provider.handle(ev(6, 'turn.done', {}));
      provider.handle(ev(5, 'assistant.message', { text: 'Hi.', calls: [] }));
      provider.handle(ev(0, 'assistant.delta', { text: 'live' }));
      expect(seen.map((e) => e.type)).toEqual(['message.complete', 'message.delta']);
    });

    it('resumes from the last event it saw after the connection drops', async () => {
      const state = { journal: 'j1', seq: 3 };
      const rt = runtime(state);
      const provider = new BridgeNativeProvider(rt.factory);
      const seen: AgentEvent[] = [];
      provider.subscribe((e) => seen.push(e));
      await provider.connect();
      expect(rt.subscribes[0]).toEqual({ fromSeq: 3 });
      rt.push(ev(4, 'user.message', { text: 'hi' }));
      rt.push(ev(7, 'turn.done', {}));
      rt.drop();
      expect(seen.at(-1)?.type).toBe('connection.closed');
      state.seq = 9; // the agent kept working while we were away
      await provider.connect();
      expect(rt.subscribes[1]).toEqual({ fromSeq: 7 });
      expect(seen.some((e) => e.payload.reason === 'runtime-reset')).toBe(false);
      expect(seen.find((e) => e.seq === 7)?.epoch).toBe('bridge-native:j1');
    });

    it('remembers a zero subscription cursor even if the connection drops before an event', async () => {
      const state = { journal: 'j1', seq: 0 };
      const rt = runtime(state);
      const provider = new BridgeNativeProvider(rt.factory);
      await provider.connect();
      rt.drop();
      state.seq = 3;
      await provider.connect();
      expect(rt.subscribes).toEqual([{ fromSeq: 0 }, { fromSeq: 0 }]);
    });

    it('starts over when the runtime has a different journal', async () => {
      const state = { journal: 'j1', seq: 40 };
      const rt = runtime(state);
      const provider = new BridgeNativeProvider(rt.factory);
      const seen: AgentEvent[] = [];
      provider.subscribe((e) => seen.push(e));
      await provider.connect();
      rt.push(ev(41, 'turn.done', {}));
      // The runtime home was replaced: a new journal that has only reached seq 2.
      Object.assign(state, { journal: 'j2', seq: 2 });
      await provider.connect();
      expect(rt.subscribes[1]).toEqual({ fromSeq: 2 });
      expect(seen.at(-1)).toMatchObject({ type: 'sessions.changed' });
      // New events below the old seq are delivered, with an epoch the old transcript can't hide.
      rt.push(ev(3, 'assistant.message', { text: 'Fresh.', calls: [] }));
      rt.push(ev(4, 'turn.done', {}));
      expect(seen.at(-1)).toMatchObject({
        type: 'message.complete',
        seq: 4,
        epoch: 'bridge-native:j2',
        payload: { text: 'Fresh.' },
      });
    });

    it('starts over when the runtime says the remembered seq is from elsewhere', async () => {
      const state = { seq: 10, reset: false };
      const rt = runtime(state);
      const provider = new BridgeNativeProvider(rt.factory);
      const seen: AgentEvent[] = [];
      provider.subscribe((e) => seen.push(e));
      await provider.connect();
      rt.push(ev(12, 'turn.done', {}));
      // An older runtime without journal ids, restored from a backup at seq 20.
      Object.assign(state, { seq: 20, reset: true });
      await provider.connect();
      expect(rt.subscribes[1]).toEqual({ fromSeq: 12 });
      expect(seen.at(-1)).toMatchObject({ type: 'sessions.changed' });
      rt.push(ev(5, 'turn.done', {}));
      expect(seen.at(-1)).toMatchObject({ type: 'message.complete', seq: 5 });
    });
  });
});

it('honors provider availability and keeps nested model IDs and legacy catalogs', async () => {
  const socket: WireSocket = {
    send(text) {
      const req = JSON.parse(text);
      const result =
        req.method === 'runtime.describe'
          ? {
              seq: 0,
              providerManagement: true,
              providers: [
                { id: 'one', models: ['vendor/nested'], connected: false },
                { id: 'legacy', models: [] },
              ],
            }
          : req.method === 'agents.list'
            ? [{ id: 'a', model: 'one/vendor/nested', meta: { modelSource: 'default' } }]
            : {};
      queueMicrotask(() =>
        socket.onmessage?.(JSON.stringify({ jsonrpc: '2.0', id: req.id, result })),
      );
    },
    onmessage: null,
    onclose: null,
    close() {},
  };
  const provider = new BridgeNativeProvider(async () => socket);
  await provider.connect();
  expect(provider.providerManagement).toBe(true);
  expect((await provider.models()).providers).toMatchObject([
    { connected: false, models: ['vendor/nested'] },
    { connected: true },
  ]);
  expect(await provider.describeProfile('a')).toMatchObject({ model: '', provider: '' });
});
