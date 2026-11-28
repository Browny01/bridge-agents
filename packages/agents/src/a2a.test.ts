import { describe, expect, it } from 'vitest';
import { A2AProvider, normalizeState, partsText, pickBinding } from './a2a';
import { collect, mockHttp, sse } from './testing';

const cardV03 = {
  name: 'Research Agent',
  description: 'Finds things',
  url: 'http://internal-host:9000/a2a',
  protocolVersion: '0.3.0',
  preferredTransport: 'JSONRPC',
  capabilities: { streaming: false },
  skills: [{ id: 'search', name: 'Search' }],
};
const rpc = (result: unknown) => JSON.stringify({ jsonrpc: '2.0', id: '1', result });

describe('A2A helpers', () => {
  it('normalizes v0.3 and v1.0 states and parts', () => {
    expect(normalizeState('input-required')).toBe('input-required');
    expect(normalizeState('TASK_STATE_INPUT_REQUIRED')).toBe('input-required');
    expect(normalizeState('cancelled')).toBe('canceled');
    expect(
      partsText([{ kind: 'text', text: 'a' }, { text: 'b' }, { kind: 'data', data: {} }]),
    ).toBe('a\nb');
  });
  it('uses only the path of card URLs, never their host', () => {
    expect(pickBinding(cardV03)).toEqual({ kind: 'jsonrpc', path: '/a2a', v1: false });
    expect(
      pickBinding({
        supportedInterfaces: [
          { url: 'https://evil.example/a2a/v1', protocolBinding: 'JSONRPC' },
          { url: 'https://evil.example/a2a/v1', protocolBinding: 'HTTP+JSON' },
        ],
      }),
    ).toEqual({ kind: 'rest', path: '/a2a/v1' });
    expect(() => pickBinding({ url: '/x', preferredTransport: 'GRPC' })).toThrow(/GRPC/);
  });
});

describe('A2A provider (v0.3 JSON-RPC)', () => {
  it('sends a blocking message and keeps the context across turns', async () => {
    let turn = 0;
    const { http, requests } = mockHttp((r) => {
      if (r.path === '/.well-known/agent-card.json') return { body: JSON.stringify(cardV03) };
      turn++;
      return {
        body: rpc({
          kind: 'task',
          id: `t${turn}`,
          contextId: 'ctx-1',
          status: { state: 'completed' },
          artifacts: [{ artifactId: 'a', parts: [{ kind: 'text', text: `answer ${turn}` }] }],
        }),
      };
    });
    const provider = new A2AProvider(http);
    await provider.connect();
    const [bot] = await provider.profiles();
    expect(bot).toMatchObject({ id: 'research-agent', name: 'Research Agent' });
    const s = await provider.create(bot!.id);
    for (const text of ['first', 'second']) {
      const done = collect(provider, s.id);
      await provider.submit(s.id, bot!.id, text);
      const events = await done;
      expect(events.at(-1)!.payload.text).toBe(`answer ${turn}`);
    }
    const [, first, second] = requests;
    expect(first!.path).toBe('/a2a');
    const sent = JSON.parse(first!.body!);
    expect(sent.method).toBe('message/send');
    expect(sent.params.message).toMatchObject({
      kind: 'message',
      role: 'user',
      parts: [{ kind: 'text', text: 'first' }],
    });
    expect(sent.params.message.contextId).toBeUndefined();
    expect(JSON.parse(second!.body!).params.message.contextId).toBe('ctx-1');
    expect(JSON.parse(second!.body!).params.message.taskId).toBeUndefined();
  });

  it('continues an input-required task, then streams artifacts', async () => {
    const stream = { ...cardV03, capabilities: { streaming: true } };
    let call = 0;
    const { http, requests } = mockHttp((r) => {
      if (r.path.startsWith('/.well-known')) return { body: JSON.stringify(stream) };
      call++;
      if (call === 1)
        return {
          contentType: 'text/event-stream',
          chunks: [
            sse({
              jsonrpc: '2.0',
              id: '1',
              result: { kind: 'task', id: 't1', contextId: 'c', status: { state: 'submitted' } },
            }),
            sse({
              jsonrpc: '2.0',
              id: '1',
              result: {
                kind: 'status-update',
                taskId: 't1',
                contextId: 'c',
                final: true,
                status: {
                  state: 'input-required',
                  message: {
                    kind: 'message',
                    role: 'agent',
                    parts: [{ kind: 'text', text: 'Which year?' }],
                  },
                },
              },
            }),
          ],
        };
      const update = (text: string, extra = {}) =>
        sse({
          jsonrpc: '2.0',
          id: '1',
          result: {
            kind: 'artifact-update',
            taskId: 't1',
            contextId: 'c',
            artifact: { artifactId: 'a', parts: [{ kind: 'text', text }] },
            ...extra,
          },
        });
      return {
        contentType: 'text/event-stream',
        chunks: [
          update('2024 ').slice(0, 20),
          update('2024 ').slice(20),
          update('results', { append: true }),
          sse({
            jsonrpc: '2.0',
            id: '1',
            result: {
              kind: 'status-update',
              taskId: 't1',
              contextId: 'c',
              final: true,
              status: { state: 'completed' },
            },
          }),
        ],
      };
    });
    const provider = new A2AProvider(http);
    await provider.connect();
    const s = await provider.create('research-agent');
    let done = collect(provider, s.id);
    await provider.submit(s.id, 'research-agent', 'find stats');
    expect((await done).at(-1)!.payload.text).toBe('Which year?');
    done = collect(provider, s.id);
    await provider.submit(s.id, 'research-agent', '2024');
    const events = await done;
    expect(events.at(-1)!.payload.text).toBe('2024 results');
    const body = JSON.parse(requests.at(-1)!.body!);
    expect(body.method).toBe('message/stream');
    expect(body.params.message).toMatchObject({ taskId: 't1', contextId: 'c' });
  });

  it('turns task failures and JSON-RPC errors into a visible error', async () => {
    let mode = 'failed';
    const { http } = mockHttp((r) => {
      if (r.path.startsWith('/.well-known')) return { body: JSON.stringify(cardV03) };
      return mode === 'failed'
        ? {
            body: rpc({
              kind: 'task',
              id: 't',
              contextId: 'c',
              status: {
                state: 'failed',
                message: { parts: [{ kind: 'text', text: 'quota exceeded' }] },
              },
            }),
          }
        : {
            body: JSON.stringify({
              jsonrpc: '2.0',
              id: '1',
              error: { code: -32001, message: 'Task not found' },
            }),
          };
    });
    const provider = new A2AProvider(http);
    await provider.connect();
    const s = await provider.create('research-agent');
    let done = collect(provider, s.id);
    await provider.submit(s.id, 'research-agent', 'x');
    expect((await done).at(-1)!.payload.error).toBe('quota exceeded');
    mode = 'rpc';
    done = collect(provider, s.id);
    await provider.submit(s.id, 'research-agent', 'y');
    expect((await done).at(-1)!.payload.error).toBe('Task not found');
  });

  it('reports a missing agent card clearly', async () => {
    const provider = new A2AProvider(mockHttp(() => ({ status: 404, body: '' })).http);
    await expect(provider.connect()).rejects.toThrow(/agent-card\.json/);
  });
});

describe('A2A provider (v1.0 HTTP+JSON)', () => {
  it('posts to message:send with ROLE_USER parts and reads wrapped tasks', async () => {
    const card = {
      name: 'Modern',
      supportedInterfaces: [
        { url: 'https://x.example/a2a/v1', protocolBinding: 'HTTP+JSON', protocolVersion: '1.0' },
      ],
      capabilities: { streaming: false },
    };
    const { http, requests } = mockHttp((r) =>
      r.path === '/.well-known/agent-card.json'
        ? { body: JSON.stringify(card) }
        : {
            body: JSON.stringify({
              task: {
                id: 't',
                contextId: 'c',
                status: {
                  state: 'TASK_STATE_COMPLETED',
                  message: { role: 'ROLE_AGENT', parts: [{ text: 'done' }] },
                },
              },
            }),
          },
    );
    const provider = new A2AProvider(http);
    await provider.connect();
    const s = await provider.create('modern');
    const done = collect(provider, s.id);
    await provider.submit(s.id, 'modern', 'hello');
    expect((await done).at(-1)!.payload.text).toBe('done');
    const request = requests.at(-1)!;
    expect(request.path).toBe('/a2a/v1/message:send');
    expect(JSON.parse(request.body!).message).toMatchObject({
      role: 'ROLE_USER',
      parts: [{ text: 'hello' }],
    });
  });
});
