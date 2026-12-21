import { describe, expect, it } from 'vitest';
import { OpenAIProvider } from './openai';
import { fillEndpoint, platforms, splitAddress } from './platforms';
import { collect, mockHttp, sse } from './testing';

/**
 * Model-API presets on the OpenAI-compatible provider. Response shapes follow the providers'
 * published OpenAI-compatible formats (docs.x.ai / docs.grok.com and dev.meta.ai quickstart);
 * they were not captured from live accounts, because that needs paid API keys.
 */
const presets = [
  {
    id: 'xai',
    origin: 'https://api.x.ai',
    model: 'grok-4.7',
    models: {
      object: 'list',
      data: [
        { id: 'grok-4.7', object: 'model', created: 1796000000, owned_by: 'xai' },
        { id: 'grok-4.7-fast', object: 'model', created: 1796000000, owned_by: 'xai' },
      ],
    },
    // xAI reasoning models stream reasoning_content before the answer.
    chunks: [
      {
        id: 'c1',
        object: 'chat.completion.chunk',
        model: 'grok-4.7',
        choices: [{ index: 0, delta: { role: 'assistant', reasoning_content: 'Thinking' } }],
      },
      {
        id: 'c1',
        object: 'chat.completion.chunk',
        model: 'grok-4.7',
        choices: [{ index: 0, delta: { content: 'Hi from ' } }],
      },
      {
        id: 'c1',
        object: 'chat.completion.chunk',
        model: 'grok-4.7',
        choices: [{ index: 0, delta: { content: 'Grok' }, finish_reason: 'stop' }],
        usage: { prompt_tokens: 9, completion_tokens: 3, total_tokens: 12 },
      },
    ],
    answer: 'Hi from Grok',
  },
  {
    id: 'meta-model-api',
    origin: 'https://api.meta.ai',
    model: 'muse-spark-1.3',
    models: {
      object: 'list',
      data: [{ id: 'muse-spark-1.3', object: 'model', created: 1796000000, owned_by: 'meta' }],
    },
    chunks: [
      {
        id: 'm1',
        object: 'chat.completion.chunk',
        model: 'muse-spark-1.3',
        choices: [{ index: 0, delta: { role: 'assistant', content: 'Hi from ' } }],
      },
      {
        id: 'm1',
        object: 'chat.completion.chunk',
        model: 'muse-spark-1.3',
        choices: [{ index: 0, delta: { content: 'Muse Spark' }, finish_reason: 'stop' }],
      },
    ],
    answer: 'Hi from Muse Spark',
  },
];

describe.each(presets)('$id preset', (preset) => {
  const platform = platforms.find((p) => p.id === preset.id)!;
  it('is an honest, key-required OpenAI-compatible preset', () => {
    expect(platform).toMatchObject({ provider: 'openai', status: 'compatible', auth: 'required' });
    expect(splitAddress(platform.url!)).toEqual({ url: preset.origin, path: '/v1' });
    expect(platform.tagline).toMatch(/This is the model, not the (Grok Bot|Muse) app\./);
  });
  it('lists models and streams a chat answer', async () => {
    const { http, requests } = mockHttp((r) =>
      r.path === '/v1/models'
        ? { body: JSON.stringify(preset.models) }
        : {
            contentType: 'text/event-stream',
            chunks: [
              sse(...preset.chunks).slice(0, 40),
              sse(...preset.chunks).slice(40),
              'data: [DONE]\n\n',
            ],
          },
    );
    const provider = new OpenAIProvider(http, { platform: preset.id, path: '/v1' });
    await provider.connect();
    expect((await provider.profiles()).map((b) => b.id)).toContain(preset.model);
    const session = await provider.create(preset.model);
    const done = collect(provider, session.id);
    await provider.submit(session.id, preset.model, 'hello');
    expect((await done).at(-1)?.payload).toEqual({ text: preset.answer });
    const chat = requests.at(-1)!;
    expect(chat.path).toBe('/v1/chat/completions');
    expect(JSON.parse(chat.body!)).toMatchObject({ model: preset.model, stream: true });
  });
  it('explains a refused key', async () => {
    const { http } = mockHttp(() => ({
      status: 401,
      body: JSON.stringify({
        error: { message: 'Incorrect API key provided', type: 'invalid_request_error' },
      }),
    }));
    const provider = new OpenAIProvider(http, { platform: preset.id, path: '/v1' });
    await expect(provider.connect()).rejects.toThrow(/refused the API key/);
  });
});

describe('platform catalog', () => {
  it('lists Muse Code over ACP and the Agent Link platforms honestly', () => {
    expect(platforms.find((p) => p.id === 'muse-code')).toMatchObject({
      provider: 'acp',
      status: 'compatible',
    });
    for (const id of ['grok-bot', 'openai-dots', 'muse-app'])
      expect(platforms.find((p) => p.id === id)).toMatchObject({
        provider: 'link',
        status: 'compatible',
        note: expect.stringMatching(/[Uu]nverified|not yet verified/),
      });
    expect(platforms.find((p) => p.id === 'acp')?.status).toBe('planned');
  });
  it('never tells anyone to edit Bridge’s own config or code to connect a platform', () => {
    const text = JSON.stringify(platforms);
    for (const forbidden of [
      /runtime\.toml/i,
      /\[agent_link\]/,
      /agent_link\]? ?enabled/i,
      /enabled = true/,
      /restart bridge serve/i,
      /in the code/i,
    ])
      expect(text).not.toMatch(forbidden);
  });
  it('gives every Agent Link platform guided connector steps with an endpoint placeholder to fill', () => {
    for (const id of ['grok-bot', 'openai-dots', 'muse-app']) {
      const connector = platforms.find((p) => p.id === id)?.connector;
      expect(connector?.why).toMatch(/public HTTPS address/);
      expect(connector?.steps.length).toBeGreaterThan(2);
      expect(connector?.messages?.length).toBeGreaterThan(0);
      expect(fillEndpoint('x {endpoint} {endpoint}', 'https://a.test/mcp')).toBe(
        'x https://a.test/mcp https://a.test/mcp',
      );
    }
    const muse = platforms.find((p) => p.id === 'muse-app')!.connector!;
    expect(fillEndpoint(muse.messages![0]!.text, 'https://a.test/mcp')).toContain(
      'https://a.test/mcp (Streamable HTTP)',
    );
  });
});
