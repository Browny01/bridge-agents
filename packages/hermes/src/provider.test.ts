import { expect, test } from 'vitest';
import type { WireSocket } from '@bridge/core';
import { HermesProvider } from './index';
async function fixture(canonical = true) {
  const frames: Record<string, unknown>[] = [];
  const ws: WireSocket = {
    onmessage: null,
    onclose: null,
    close: () => {},
    send(text) {
      const f = JSON.parse(text);
      frames.push(f);
      let result: unknown = {};
      switch (f.method) {
        case 'runtime.describe':
          result = { capabilities: ['durable-admission-v1'] };
          break;
        case 'display.status':
          result = {
            supported: true,
            installed: true,
            running: false,
            missing: [],
            lease: { holder: 'agent', epoch: 0 },
          };
          break;
        case 'profiles.list':
          result = {
            profiles: [
              {
                name: 'chief',
                display_name: 'Chief of Staff',
                canonical_session: {
                  id: 'root',
                  resolved_id: 'tip',
                  preview: 'Latest update',
                  last_active: 123,
                },
                last_session: { id: 'worker', preview: 'Background task' },
              },
            ],
          };
          break;
        case 'profiles.describe':
          result = {
            description: 'Research assistant',
            soul: 'Be precise',
            model: { default: 'model-id', provider: 'provider-id' },
          };
          break;
        case 'profiles.configure':
          result = { ok: true, applied: { ui_meta: true, soul: true, description: true } };
          break;
        case 'profiles.create':
          result = { name: f.params.name, warnings: ['Check your provider configuration'] };
          break;
        case 'session.list':
          result = {
            sessions:
              f.params.scope === 'stored'
                ? [{ id: 'legacy', title: 'Old history', started_at: 1 }]
                : [{ id: 'live', title: 'Active history', started_at: 2 }],
          };
          break;
        case 'session.create':
          result = { session_id: 's', messages: [], info: {}, execution_generation: 3 };
          break;
        case 'image.attach_bytes':
          result = { attached: true, path: '/server/staged/image.png', mime: 'image/png' };
          break;
        case 'client.capabilities':
          result = { server_requests: ['approval'] };
          break;
        case 'display.lease.acquire':
        case 'display.lease.release':
          result = {
            lease: { holder: f.method.endsWith('acquire') ? 'human' : 'agent', epoch: 1 },
          };
          break;
      }
      queueMicrotask(() => ws.onmessage?.(JSON.stringify({ id: f.id, result })));
    },
  };
  const provider = new HermesProvider(async () => {
    setTimeout(
      () =>
        ws.onmessage?.(
          JSON.stringify({
            method: 'event',
            params: { type: 'gateway.ready', payload: { session_authority: canonical } },
          }),
        ),
      0,
    );
    return ws;
  });
  await provider.connect();
  return { provider, frames, ws };
}
test('canonical history combines live sessions and legacy stored history', async () => {
  const { provider } = await fixture();
  try {
    expect((await provider.sessions('default')).map((s) => s.id)).toEqual(['live', 'legacy']);
  } finally {
    provider.disconnect();
  }
});
test('canonical image upload is explicitly included in prompt admission', async () => {
  const { provider, frames } = await fixture();
  try {
    await provider.create('default');
    const attachment = await provider.attach(
      's',
      'default',
      new File([new Uint8Array([1])], 'image.png', { type: 'image/png' }),
    );
    await provider.submit('s', 'default', 'Describe this', [attachment]);
    const submit = frames.find((f) => f.method === 'prompt.submit');
    expect(submit?.params).toMatchObject({
      attachments: [{ path: '/server/staged/image.png', mime: 'image/png' }],
      text: 'Describe this',
    });
    expect(frames.find((f) => f.method === 'session.create')?.params).toMatchObject({
      source: 'gui',
    });
  } finally {
    provider.disconnect();
  }
});
test('standalone create does not receive canonical-only fields', async () => {
  const { provider, frames } = await fixture(false);
  try {
    await provider.create('default');
    const params = frames.find((f) => f.method === 'session.create')?.params as Record<
      string,
      unknown
    >;
    expect(params.source).toBe('desktop');
    expect(params.request_id).toBeUndefined();
    expect(params.close_on_disconnect).toBe(false);
  } finally {
    provider.disconnect();
  }
});
test('control uses a server viewer identity and never force-releases another viewer', async () => {
  const { provider, frames } = await fixture();
  try {
    await provider.computer.takeOver('default', 'minted-viewer');
    await provider.computer.handBack('default', 'minted-viewer');
    expect(frames.find((f) => f.method === 'display.lease.release')?.params).toEqual({
      profile: 'default',
      viewer_id: 'minted-viewer',
    });
  } finally {
    provider.disconnect();
  }
});

test('text-only canonical submissions omit the attachments field', async () => {
  const { provider, frames } = await fixture();
  try {
    await provider.submit('s', 'default', 'Hello');
    expect(
      (frames.find((f) => f.method === 'prompt.submit')?.params as Record<string, unknown>)
        .attachments,
    ).toBeUndefined();
  } finally {
    provider.disconnect();
  }
});

test('bot roster uses canonical conversation previews and display names', async () => {
  const { provider } = await fixture();
  try {
    expect(await provider.profiles()).toMatchObject([
      {
        id: 'chief',
        name: 'Chief of Staff',
        model: undefined,
        preview: 'Latest update',
        lastActive: 123,
        sessionId: 'tip',
      },
    ]);
  } finally {
    provider.disconnect();
  }
});
test('bot creation validates names and preserves Hermes warnings', async () => {
  const { provider, frames } = await fixture();
  try {
    await expect(provider.createProfile('../invalid')).rejects.toThrow('agent name');
    expect(frames.some((f) => f.method === 'profiles.create')).toBe(false);
    expect(await provider.createProfile('research')).toEqual({
      id: 'research',
      warnings: ['Check your provider configuration'],
    });
    expect(frames.find((f) => f.method === 'profiles.create')?.params).toEqual({
      name: 'research',
    });
  } finally {
    provider.disconnect();
  }
});

test('bot customization uses server configuration and revision checks', async () => {
  const { provider, frames } = await fixture();
  try {
    expect(await provider.describeProfile('chief')).toMatchObject({
      soul: 'Be precise',
      model: 'model-id',
      provider: 'provider-id',
    });
    await provider.configureProfile(
      'chief',
      {
        title: 'Chief',
        description: 'Assistant',
        soul: 'Be concise',
        model: '',
        provider: '',
        color: '#123456',
        shape: 'circle',
      },
      3,
    );
    expect(frames.find((f) => f.method === 'profiles.configure')?.params).toMatchObject({
      name: 'chief',
      ui_meta: { 'bridge-agents': { title: 'Chief', color: '#123456', shape: 'circle' } },
      ui_meta_expected_revisions: { 'bridge-agents': 3 },
    });
  } finally {
    provider.disconnect();
  }
});

test('management normalizes HTTP arrays and wraps routine updates in the real API shape', async () => {
  const { provider } = await fixture();
  const calls: unknown[] = [];
  const transport = async (
    route: string,
    method: string,
    query: Record<string, string>,
    body?: unknown,
  ) => {
    calls.push({ route, method, query, body });
    return (route === '/api/cron/jobs'
      ? [{ id: 'job', name: 'Routine' }]
      : { ok: true }) as unknown as Record<string, unknown>;
  };
  const managed = new HermesProvider(async () => {
    throw Error('No socket required');
  }, transport);
  try {
    expect(await managed.management.read('tasks', 'research')).toEqual({
      jobs: [{ id: 'job', name: 'Routine' }],
    });
    await managed.management.write('tasks.update', 'research', { id: 'job', name: 'Updated' });
    expect(calls[1]).toEqual({
      route: '/api/cron/jobs/job',
      method: 'PUT',
      query: { profile: 'research' },
      body: { updates: { name: 'Updated' } },
    });
    await expect(managed.management.write('arbitrary.command', 'research', {})).rejects.toThrow(
      'Unsupported',
    );
  } finally {
    provider.disconnect();
  }
});

test('new canonical sessions apply reasoning and priority through the real create contract', async () => {
  const { provider, frames } = await fixture();
  try {
    await provider.create('default', 'gpt-model', 'openai-codex', {
      reasoning: 'high',
      serviceTier: 'priority',
    });
    expect(frames.find((f) => f.method === 'session.create')?.params).toMatchObject({
      reasoning: 'high',
      service_tier: 'priority',
      model: 'gpt-model',
      provider: 'openai-codex',
    });
  } finally {
    provider.disconnect();
  }
});

test('MCP credential changes use the scoped credential API, not server replacement', async () => {
  const { provider, frames } = await fixture();
  try {
    await provider.management.write('mcp.credential', 'research', {
      name: 'notes',
      value: 'test-only',
      env_var: 'NOTES_KEY',
    });
    expect(frames.at(-1)).toMatchObject({
      method: 'mcp.servers.set_api_key',
      params: { profile: 'research', name: 'notes', value: 'test-only', env_var: 'NOTES_KEY' },
    });
  } finally {
    provider.disconnect();
  }
});

test('questions, secrets, cancellation and canonical replies use Hermes response contracts', async () => {
  const { provider, frames, ws } = await fixture();
  try {
    ws.onmessage?.(
      JSON.stringify({
        id: 'ask',
        method: 'clarify',
        params: {
          session_id: 's',
          questions: [{ qid: 'q', question: 'Which?', choices: ['A', 'B'] }],
        },
      }),
    );
    expect(provider.interactions()).toHaveLength(1);
    await provider.answerInteraction(provider.interactions()[0], { q: 'B' });
    expect(frames.at(-1)).toMatchObject({
      id: 'ask',
      result: { answers: { q: 'B' }, outcome: 'submitted' },
    });
    ws.onmessage?.(
      JSON.stringify({
        id: 'password',
        method: 'sudo',
        params: { session_id: 's', command: 'sudo install' },
      }),
    );
    await provider.answerInteraction(provider.interactions()[0], 'test-only');
    expect(frames.at(-1)).toMatchObject({ id: 'password', result: { value: 'test-only' } });
    expect(provider.interactions()).toHaveLength(0);
    ws.onmessage?.(
      JSON.stringify({
        method: 'event',
        params: {
          type: 'clarify.request',
          session_id: 's',
          payload: {
            prompt_id: 'pending',
            execution_generation: 7,
            question: 'Proceed?',
            choices: ['yes'],
          },
        },
      }),
    );
    await provider.answerInteraction(provider.interactions()[0], { question: 'yes' }, 'research');
    expect(frames.at(-1)).toMatchObject({
      method: 'clarify.respond',
      params: {
        profile: 'research',
        session_id: 's',
        prompt_id: 'pending',
        execution_generation: 7,
        answer: 'yes',
      },
    });
    ws.onmessage?.(
      JSON.stringify({
        id: 'cancel-me',
        method: 'secret',
        params: { session_id: 's', prompt: 'Token' },
      }),
    );
    ws.onmessage?.(
      JSON.stringify({
        method: 'event',
        params: { type: 'request.cancel', session_id: 's', payload: { id: 'cancel-me' } },
      }),
    );
    expect(provider.interactions()).toHaveLength(0);
  } finally {
    provider.disconnect();
  }
});
