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
});
