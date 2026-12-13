import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';
const mocks = vi.hoisted(() => ({
  open: vi.fn(),
  prepare: vi.fn(),
  instances: [] as Array<{ emit: (event: unknown) => void; resume: ReturnType<typeof vi.fn> }>,
  failure: '',
  latest: 'latest',
}));
vi.mock('./native', () => ({
  nativeAvailable: true,
  prepareLocalRuntime: mocks.prepare,
  NativeGateway: { open: mocks.open },
}));
vi.mock('@bridge/hermes', () => ({
  HermesProvider: class {
    emit = (_event: unknown) => {
      void _event;
    };
    resume = vi.fn(async (id: string) => ({ id, messages: [], running: false, approvals: [] }));
    constructor(private factory: () => Promise<unknown>) {
      mocks.instances.push(this);
    }
    async connect() {
      await this.factory();
      if (mocks.failure) throw Error(mocks.failure);
    }
    disconnect() {}
    subscribe(callback: (event: unknown) => void) {
      this.emit = callback;
      return () => {
        this.emit = () => {};
      };
    }
    async profiles() {
      return [
        { id: 'default', name: 'Hermes' },
        { id: 'chief', name: 'Chief', sessionId: mocks.latest },
      ];
    }
    async sessions() {
      return [{ id: 'saved-chat' }, { id: 'latest' }];
    }
  },
}));
const config = {
  id: 'local',
  name: 'My gateway',
  url: 'http://127.0.0.1',
  local: true,
  provider: 'hermes' as const,
};
beforeEach(() => {
  vi.resetModules();
  vi.useFakeTimers();
  vi.stubGlobal('requestAnimationFrame', (fn: () => void) => setTimeout(fn, 16));
  vi.stubGlobal('cancelAnimationFrame', clearTimeout);
  mocks.prepare.mockReset().mockResolvedValue({ bundled: true, ready: true });
  mocks.open.mockReset().mockResolvedValue({});
  mocks.instances = [];
  mocks.failure = '';
  mocks.latest = 'latest';
  const values = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
    removeItem: (k: string) => values.delete(k),
  });
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
});
afterEach(async () => {
  const { useBridge } = await import('./store');
  useBridge.getState().disconnect();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
describe('device connection recovery', () => {
  it('restores the saved gateway, bot and conversation on launch', async () => {
    localStorage.setItem('bridge.connections.v1', JSON.stringify([config]));
    localStorage.setItem(
      'bridge.workspace.v1',
      JSON.stringify({
        connectionId: 'local',
        profile: 'chief',
        sessionId: 'saved-chat',
        followLatest: false,
      }),
    );
    const { useBridge } = await import('./store');
    await useBridge.getState().restoreConnection();
    expect(mocks.open).toHaveBeenCalledWith(config, '', false);
    expect(useBridge.getState().profile).toBe('chief');
    expect(useBridge.getState().activeId).toBe('saved-chat');
  });
  it('switches between overlapping bot IDs without reopening either gateway', async () => {
    const { useBridge } = await import('./store');
    const remote = { ...config, id: 'remote', local: false, url: 'https://remote.test' };
    await useBridge.getState().connect(config);
    await useBridge.getState().connect(remote, 'token');
    expect(useBridge.getState().backgroundProfiles.local.map((p) => p.id)).toContain('chief');
    const remoteProvider = useBridge.getState().provider;
    await useBridge.getState().connect(config);
    expect(mocks.open).toHaveBeenCalledTimes(2);
    expect(useBridge.getState().connectionId).toBe('local');
    expect(useBridge.getState().backgroundProfiles.remote.map((p) => p.id)).toContain('chief');
    await useBridge.getState().connect(remote);
    expect(useBridge.getState().provider).toBe(remoteProvider);
    expect(mocks.open).toHaveBeenCalledTimes(2);
    useBridge.getState().disconnect('local');
    expect(useBridge.getState().backgroundProfiles.local).toBeUndefined();
    expect(useBridge.getState().provider).toBe(remoteProvider);
  });
  it('follows remote conversation changes until the user opens history', async () => {
    const { useBridge } = await import('./store');
    await useBridge.getState().connect(config);
    await useBridge.getState().setProfile('chief');
    expect(useBridge.getState().activeId).toBe('latest');
    mocks.latest = 'from-phone';
    mocks.instances[0].emit({ type: 'sessions.changed', payload: {} });
    await vi.advanceTimersByTimeAsync(500);
    expect(useBridge.getState().activeId).toBe('from-phone');
    await useBridge.getState().openSession('saved-chat');
    mocks.latest = 'another-on-phone';
    mocks.instances[0].emit({ type: 'sessions.changed', payload: {} });
    await vi.advanceTimersByTimeAsync(500);
    expect(useBridge.getState().activeId).toBe('saved-chat');
    expect(mocks.instances[0].resume).toHaveBeenLastCalledWith('saved-chat', 'chief');
  });
  it('reconnects after closure and reloads the selected session without submitting messages', async () => {
    const { useBridge } = await import('./store');
    await useBridge.getState().connect(config);
    await useBridge.getState().setProfile('chief');
    await useBridge.getState().openSession('saved-chat');
    useBridge.setState({ busy: true });
    mocks.instances[0].emit({ type: 'connection.closed' });
    await vi.advanceTimersByTimeAsync(1000);
    expect(mocks.instances).toHaveLength(2);
    expect(mocks.instances[1].resume).toHaveBeenCalledWith('saved-chat', 'chief');
    expect(useBridge.getState().status).toBe('connected');
    expect(useBridge.getState().busy).toBe(false);
  });
  it('backs off network failures and stops after an explicit disconnect', async () => {
    const { useBridge } = await import('./store');
    mocks.failure = 'Gateway connection failed. Check the network.';
    await useBridge.getState().connect(config);
    await vi.advanceTimersByTimeAsync(1000);
    expect(mocks.instances).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(1000);
    expect(mocks.instances).toHaveLength(2);
    useBridge.getState().disconnect();
    await vi.advanceTimersByTimeAsync(60000);
    expect(mocks.instances).toHaveLength(2);
    expect(JSON.parse(localStorage.getItem('bridge.workspace.v1')!)).toEqual({
      autoConnect: false,
    });
  });
  it('does not loop on refused credentials and never stores tokens in browser storage', async () => {
    const { useBridge } = await import('./store');
    mocks.failure = 'Gateway authentication refused';
    await useBridge.getState().connect({ ...config, local: false }, 'private-token', true);
    await vi.advanceTimersByTimeAsync(60000);
    expect(mocks.instances).toHaveLength(1);
    expect(localStorage.getItem('bridge.connections.v1')).toBeNull();
    expect(localStorage.getItem('bridge.workspace.v1')).toBeNull();
    expect(mocks.open).toHaveBeenCalledWith({ ...config, local: false }, 'private-token', true);
  });
});

it('reconciles sequenced events arriving during resume without duplicating snapshot tokens', async () => {
  const { useBridge } = await import('./store');
  await useBridge.getState().connect(config);
  const instance = mocks.instances[0];
  let finish!: (value: unknown) => void;
  instance.resume.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const opening = useBridge.getState().openSession('saved-chat');
  instance.emit({
    type: 'message.delta',
    sessionId: 'saved-chat',
    epoch: 'epoch',
    seq: 4,
    payload: { text: 'already in snapshot' },
  });
  instance.emit({
    type: 'message.complete',
    sessionId: 'saved-chat',
    epoch: 'epoch',
    seq: 6,
    payload: { text: 'Final answer' },
  });
  finish({
    id: 'saved-chat',
    messages: [],
    running: true,
    approvals: [],
    ...{ lastSeq: 5, epoch: 'epoch' },
  });
  await opening;
  const c = useBridge.getState().conversations['saved-chat'];
  expect(c.running).toBe(false);
  expect(c.messages).toHaveLength(1);
  expect(c.messages[0].content).toBe('Final answer');
});
it('survives repeated transport failures while retaining the selected agent and server session', async () => {
  const { useBridge } = await import('./store');
  await useBridge.getState().connect(config);
  await useBridge.getState().setProfile('chief');
  await useBridge.getState().openSession('saved-chat');
  for (let i = 0; i < 25; i++) {
    mocks.instances.at(-1)!.emit({ type: 'connection.closed' });
    await vi.advanceTimersByTimeAsync(1000);
    expect(useBridge.getState().status).toBe('connected');
    expect(useBridge.getState().activeId).toBe('saved-chat');
    expect(useBridge.getState().profile).toBe('chief');
  }
  expect(mocks.instances).toHaveLength(26);
});

it('keeps system alerts off for existing preferences and sends only generic text after opt-in', async () => {
  localStorage.setItem(
    'bridge.preferences.v1',
    JSON.stringify({ state: { notify: true }, version: 2 }),
  );
  const shown = vi.fn();
  vi.stubGlobal('document', {
    visibilityState: 'hidden',
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  });
  vi.stubGlobal(
    'Notification',
    class {
      static permission = 'granted';
      constructor(title: string, options: NotificationOptions) {
        shown(title, options);
      }
    },
  );
  const { useBridge } = await import('./store');
  const { usePreferences } = await import('./preferences');
  await useBridge.getState().connect(config);
  const { emit } = mocks.instances[0];
  const reply = { type: 'message.complete', payload: { text: 'private reply' } };

  expect(usePreferences.getState().systemNotify).toBe(false);
  emit(reply);
  expect(shown).not.toHaveBeenCalled();

  usePreferences.setState({ systemNotify: true });
  emit(reply);
  emit({ type: 'error', payload: { message: 'private error' } });
  emit({ type: 'approval.request', payload: { kind: 'send', preview: 'private body' } });
  expect(shown.mock.calls).toEqual([
    ['Hermes finished', { body: 'The reply is ready in Bridge.', tag: 'bridge-agent' }],
    [
      'Hermes reported an error',
      { body: 'Open Bridge to see what happened.', tag: 'bridge-agent' },
    ],
    [
      'Hermes is about to send something',
      { body: 'Open Bridge to send it or undo.', tag: 'bridge-agent' },
    ],
  ]);
});

describe('local runtime preparation', () => {
  it('starts on a fresh install without choosing a connection', async () => {
    const { useBridge } = await import('./store');
    await useBridge.getState().restoreConnection();
    expect(mocks.prepare).toHaveBeenCalledWith(true);
    expect(useBridge.getState().runtimeStatus).toBe('ready');
    expect(useBridge.getState().status).toBe('disconnected');
  });
  it.each([
    [true, false, true],
    [true, true, false],
    [false, false, false],
  ])('local=%s paused=%s starts=%s', async (local, paused, start) => {
    localStorage.setItem(
      'bridge.connections.v1',
      JSON.stringify([{ ...config, provider: 'native', local }]),
    );
    if (paused) localStorage.setItem('bridge.connections.paused.v1', '["local"]');
    const { useBridge } = await import('./store');
    const connect = vi.fn();
    useBridge.setState({ connect });
    await useBridge.getState().restoreConnection();
    expect(mocks.prepare).toHaveBeenCalledWith(start);
    expect(connect).toHaveBeenCalledTimes(paused ? 0 : 1);
  });
});
