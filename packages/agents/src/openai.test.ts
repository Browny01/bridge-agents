import { describe, expect, it } from 'vitest';
import { OpenAIProvider } from './openai';
import { SseParser } from './http';
import { collect, mockHttp, sse } from './testing';

const models = { data: [{ id: 'llama3.2' }, { id: 'qwen3' }] };
const delta = (content: string) => ({ choices: [{ delta: { content } }] });

describe('SSE parser', () => {
  it('survives arbitrary chunk boundaries and CRLF', () => {
    const parser = new SseParser();
    const raw = 'event: x\r\ndata: {"a":1}\r\n\r\ndata: one\ndata: two\n\n: ping\n\n';
    const out = [];
    for (const ch of raw) out.push(...parser.push(ch));
    expect(out).toEqual([
      { event: 'x', data: '{"a":1}' },
      { event: undefined, data: 'one\ntwo' },
    ]);
  });
});

describe('OpenAI-compatible provider', () => {
  it('lists models as agents and streams a reply with history', async () => {
    const { http, requests } = mockHttp((r) =>
      r.path === '/v1/models'
        ? { body: JSON.stringify(models) }
        : {
            contentType: 'text/event-stream',
            chunks: [
              sse(delta('Hel')).slice(0, 12),
              sse(delta('Hel')).slice(12) + sse(delta('lo'), { choices: [{ delta: {} }] }),
              'data: [DONE]\n\n',
            ],
          },
    );
    const provider = new OpenAIProvider(http);
    await provider.connect();
    const bots = await provider.profiles();
    expect(bots.map((b) => b.id)).toEqual(['llama3.2', 'qwen3']);
    const session = await provider.create('llama3.2');
    const done = collect(provider, session.id);
    await provider.submit(session.id, 'llama3.2', 'hi');
    const events = await done;
    expect(events.map((e) => e.type)).toEqual([
      'message.start',
      'message.delta',
      'message.delta',
      'message.complete',
    ]);
    expect(events.at(-1)!.payload.text).toBe('Hello');
    const next = collect(provider, session.id);
    await provider.submit(session.id, 'llama3.2', 'again');
    await next;
    const body = JSON.parse(requests.at(-1)!.body!);
    expect(body.messages.map((m: { role: string }) => m.role)).toEqual([
      'user',
      'assistant',
      'user',
    ]);
    expect((await provider.resume(session.id)).messages).toHaveLength(4);
    expect((await provider.sessions('llama3.2'))[0]!.title).toBe('hi');
  });

  it('routes OpenClaw agents with a stable session key and only the new turn', async () => {
    const { http, requests } = mockHttp((r) =>
      r.path === '/v1/models'
        ? {
            body: JSON.stringify({
              data: [{ id: 'openclaw' }, { id: 'openclaw/default' }, { id: 'openclaw/ops' }],
            }),
          }
        : { contentType: 'text/event-stream', chunks: [sse(delta('ok'))] },
    );
    const provider = new OpenAIProvider(http, { platform: 'openclaw' });
    await provider.connect();
    expect((await provider.profiles()).map((b) => b.name)).toEqual(['ops']);
    const s = await provider.create('openclaw/ops');
    for (const text of ['one', 'two']) {
      const done = collect(provider, s.id);
      await provider.submit(s.id, 'openclaw/ops', text);
      await done;
    }
    const last = requests.at(-1)!;
    expect(last.headers!['x-openclaw-session-key']).toBe(`bridge-${s.id}`);
    expect(JSON.parse(last.body!).messages).toEqual([{ role: 'user', content: 'two' }]);
    expect(JSON.parse(last.body!).model).toBe('openclaw/ops');
  });

  it('explains how to enable OpenClaw’s endpoint and refuses bad keys', async () => {
    const off = new OpenAIProvider(mockHttp(() => ({ status: 404, body: '{}' })).http, {
      platform: 'openclaw',
    });
    await expect(off.connect()).rejects.toThrow(/chatCompletions\.enabled/);
    const denied = new OpenAIProvider(mockHttp(() => ({ status: 401, body: '{}' })).http);
    await expect(denied.connect()).rejects.toThrow(/refused the API key/);
    const html = new OpenAIProvider(
      mockHttp(() => ({ contentType: 'text/html', body: '<html>' })).http,
    );
    await expect(html.connect()).rejects.toThrow(/model list/);
  });

  it('accepts servers that ignore streaming, and reports failures as a completed error', async () => {
    let fail = false;
    const { http } = mockHttp((r) =>
      r.path.endsWith('/models')
        ? { body: JSON.stringify(models) }
        : fail
          ? { status: 500, body: JSON.stringify({ error: { message: 'model crashed' } }) }
          : { body: JSON.stringify({ choices: [{ message: { content: 'whole answer' } }] }) },
    );
    const provider = new OpenAIProvider(http);
    await provider.connect();
    const s = await provider.create('qwen3');
    let done = collect(provider, s.id);
    await provider.submit(s.id, 'qwen3', 'x');
    expect((await done).at(-1)!.payload.text).toBe('whole answer');
    fail = true;
    done = collect(provider, s.id);
    await provider.submit(s.id, 'qwen3', 'y');
    expect((await done).at(-1)!.payload.error).toContain('model crashed');
  });

  it('surfaces errors that arrive inside a 200 stream (recorded from a live OpenClaw gateway)', async () => {
    const { http } = mockHttp((r) =>
      r.path.endsWith('/models')
        ? { body: JSON.stringify(models) }
        : {
            contentType: 'text/event-stream; charset=utf-8',
            chunks: [
              sse({
                object: 'chat.completion.chunk',
                choices: [{ index: 0, delta: { role: 'assistant' }, finish_reason: null }],
              }),
              sse({
                error: {
                  message: 'No API key found for provider "openai".',
                  type: 'authentication_error',
                  code: 'missing-provider-auth',
                },
              }),
              'data: [DONE]\n\n',
            ],
          },
    );
    const provider = new OpenAIProvider(http, { platform: 'openclaw' });
    await provider.connect();
    const s = await provider.create('qwen3');
    const done = collect(provider, s.id);
    await provider.submit(s.id, 'qwen3', 'hi');
    const complete = (await done).at(-1)!;
    expect(complete.payload.error).toContain('No API key found');
    expect(complete.payload.text).toBe('');
  });

  it('sends images as vision parts and inlines text files', async () => {
    const { http, requests } = mockHttp((r) =>
      r.path.endsWith('/models')
        ? { body: JSON.stringify(models) }
        : { contentType: 'text/event-stream', chunks: [sse(delta('seen'))] },
    );
    const provider = new OpenAIProvider(http);
    await provider.connect();
    const s = await provider.create('qwen3');
    const done = collect(provider, s.id);
    await provider.submit(s.id, 'qwen3', 'look', [
      { name: 'a.png', mime: 'image/png', dataUrl: 'data:image/png;base64,AAAA' },
      { name: 'n.txt', mime: 'text/plain', text: 'notes' },
    ]);
    await done;
    const content = JSON.parse(requests.at(-1)!.body!).messages[0].content;
    expect(content[0].text).toContain('--- n.txt ---\nnotes');
    expect(content[1]).toEqual({
      type: 'image_url',
      image_url: { url: 'data:image/png;base64,AAAA' },
    });
  });

  it('cancels an in-flight answer', async () => {
    const { http } = mockHttp((r) =>
      r.path.endsWith('/models')
        ? { body: JSON.stringify(models) }
        : {
            contentType: 'text/event-stream',
            chunks: Array.from({ length: 50 }, () => sse(delta('x'))),
          },
    );
    const provider = new OpenAIProvider(http);
    await provider.connect();
    const s = await provider.create('qwen3');
    const done = collect(provider, s.id);
    await provider.submit(s.id, 'qwen3', 'long');
    await provider.cancel(s.id);
    const events = await done;
    expect(events.at(-1)!.type).toBe('message.complete');
    expect(String(events.at(-1)!.payload.text).length).toBeLessThan(50);
  });
});
