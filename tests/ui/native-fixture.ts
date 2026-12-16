import { expect, type Page, type WebSocketRoute } from '@playwright/test';

type Params = Record<string, unknown>;
type Request = { id: number; method: string; params?: Params };
type JournalEvent = { seq: number; session: string; kind: string; at: number; data: Params };

export const session = 'fixture-chat';

export async function connectNative(
  page: Page,
  handlers: Record<string, (params: Params) => unknown> = {},
  mode: 'bundled' | 'manual' | 'retry' = 'bundled',
) {
  const calls: { method: string; params: Params }[] = [];
  const ipc: { command: string; options: Params }[] = [];
  const journal: JournalEvent[] = [];
  const sockets: WebSocketRoute[] = [];
  let connected = false;
  let running = false;
  let permission = 'granted';

  const send = (socket: WebSocketRoute, event: JournalEvent) =>
    socket.send(JSON.stringify({ jsonrpc: '2.0', method: 'event', params: event }));
  function event(kind: string, data: Params = {}, durable = true) {
    const entry = { seq: durable ? journal.length + 1 : 0, session, kind, at: Date.now(), data };
    if (durable) journal.push(entry);
    if (connected) send(sockets.at(-1)!, entry);
    return entry;
  }
  function finish(text: string) {
    running = false;
    event('assistant.message', { text, calls: [] });
    return event('turn.done');
  }

  await page.routeWebSocket('**/__native_fixture__', (socket) => {
    sockets.push(socket);
    connected = true;
    socket.onMessage((raw) => {
      const { id, method, params = {} } = JSON.parse(String(raw)) as Request;
      calls.push({ method, params });
      const reply = (result: unknown) =>
        socket.send(JSON.stringify({ jsonrpc: '2.0', id, result }));
      if (method in handlers) return reply(handlers[method](params));
      switch (method) {
        case 'runtime.describe':
          return reply({
            journal: 'fixture-journal',
            providerManagement: 'providers.list' in handlers,
            seq: journal.length,
            providers: [{ id: 'mock', models: ['scripted'] }],
          });
        case 'events.subscribe': {
          const from = Number(params.fromSeq);
          reply({ seq: from, reset: false });
          for (const entry of journal.slice(from)) send(socket, entry);
          return;
        }
        case 'agents.list':
          return reply([
            { id: 'fixture', name: 'Fixture Agent', model: 'mock/scripted', sessionId: session },
          ]);
        case 'sessions.list':
          return reply([{ id: session, title: 'Fixture chat', created: 1794396840000, running }]);
        case 'sessions.get':
          return reply({ events: journal, running });
        case 'turn.submit':
          running = true;
          event('user.message', { text: params.text, attachments: params.attachments });
          event('turn.state', { state: 'thinking' }, false);
          return reply({ ok: true });
        case 'turn.cancel':
          running = false;
          event('turn.cancelled');
          return reply({ cancelled: true });
        case 'approval.answer':
          event('approval.settled', { id: params.id, choice: params.choice });
          return reply({ ok: true });
        case 'agents.relay':
          return reply({ ok: true });
        case 'usage.summary':
        case 'display.status':
          return reply(null);
        default:
          return socket.send(
            JSON.stringify({
              jsonrpc: '2.0',
              id,
              error: { code: -32601, message: `Unexpected fixture RPC: ${method}` },
            }),
          );
      }
    });
  });

  await page.exposeFunction('recordNativeIpc', (command: string, options: Params) => {
    ipc.push({ command, options });
    return permission;
  });
  await page.addInitScript((mode) => {
    let failed = false;
    const sockets = new Map<number, WebSocket>();
    let nextId = 0;
    const host = window as unknown as {
      recordNativeIpc(command: string, options: unknown): Promise<string>;
    };
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        transformCallback: () => 0,
        async invoke(
          command: string,
          args: {
            id: number;
            text: string;
            options: unknown;
            events: { onmessage(event: unknown): void };
          },
        ) {
          if (command === 'prepare_local_runtime') {
            if (mode === 'retry' && !failed) {
              failed = true;
              throw Error('Check runtime.toml and retry.');
            }
            return { bundled: mode !== 'manual', ready: mode !== 'manual' };
          }
          if (command === 'open_runtime') {
            await host.recordNativeIpc(command, args.options);
            const id = ++nextId;
            const socket = new WebSocket(`ws://${location.host}/__native_fixture__`);
            sockets.set(id, socket);
            socket.onmessage = (message) =>
              args.events.onmessage({ kind: 'text', data: message.data });
            socket.onclose = () => args.events.onmessage({ kind: 'closed' });
            await new Promise<void>((resolve) => {
              socket.onopen = () => resolve();
            });
            return id;
          }
          if (command === 'send_frame') {
            sockets.get(args.id)?.send(args.text);
            return;
          }
          if (command === 'close_socket') {
            const socket = sockets.get(args.id);
            if (socket) socket.onclose = null;
            socket?.close();
            sockets.delete(args.id);
            return;
          }
          if (command === 'system_notification') return host.recordNativeIpc(command, args);
          throw Error(`Unexpected fixture IPC: ${command}`);
        },
      },
    });
  }, mode);

  await page.goto('/');
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  // Phones cannot host Bridge Native, so they have no Start button: connect through the same
  // action Start runs.
  const start = page.getByRole('button', { name: 'Start local Bridge Native' });
  const phone = !(await page.evaluate(() => matchMedia('(min-width: 760px)').matches));
  if (mode === 'manual')
    await expect(page.getByText(/Run bridge serve on this computer/)).toBeVisible();
  else if (phone) await expect(start).toBeHidden();
  else await expect(start).toBeVisible();
  if (mode === 'retry') {
    await expect(page.getByText('Check runtime.toml and retry.')).toBeVisible();
    if (!phone) await expect(start).toHaveText('Retry');
  }
  if (phone)
    await page.evaluate(async () => {
      const path = '/src/components/Connections.tsx';
      await (await import(path)).connectLocalNative();
    });
  else await start.click();
  await expect(page.getByPlaceholder('Message Fixture Agent')).toBeVisible();
  await expect.poll(() => calls.some((call) => call.method === 'sessions.get')).toBe(true);
  return {
    calls,
    ipc,
    event,
    finish,
    repeat: (entry: JournalEvent) => send(sockets.at(-1)!, entry),
    drop() {
      connected = false;
      void sockets.at(-1)!.close();
    },
    permission(value: string) {
      permission = value;
    },
  };
}

export async function openSettings(page: Page, section: string) {
  await page.keyboard.press('Control+,');
  await settingsSection(page, section);
}

/** Opens a Settings section. Phones show the section list and a section page as two screens. */
export async function settingsSection(page: Page, section: string) {
  const back = page.getByRole('button', { name: 'All settings', exact: true });
  if (await back.isVisible()) await back.click();
  await page.getByRole('button', { name: section, exact: true }).click();
}
