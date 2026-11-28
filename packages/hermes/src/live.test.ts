// Opt in: BRIDGE_LIVE_TEST=1 npm test -- packages/hermes/src/live.test.ts
// Creates one real Hermes conversation and submits a tool-free verification prompt.
import { createConnection } from 'node:net';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from 'vitest';
import { HermesProvider } from './index';
import type { AgentEvent, WireSocket } from '@bridge/core';
async function control(
  verb: string,
  params?: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return new Promise((resolve, reject) => {
    const socket = createConnection(join(homedir(), '.hermes/gateway.sock'));
    let buffer = '';
    socket.setTimeout(5000, () => socket.destroy(new Error('Control socket timeout')));
    socket.on('error', reject);
    socket.on('connect', () =>
      socket.write(
        JSON.stringify({ protocol: 1, id: 1, verb, ...(params ? { params } : {}) }) + '\n',
      ),
    );
    socket.on('data', (chunk) => {
      buffer += chunk.toString();
      if (buffer.includes('\n')) {
        socket.end();
        const r = JSON.parse(buffer.split('\n')[0]);
        if (!r.ok) reject(new Error('Local Hermes bootstrap refused'));
        else resolve(r.result);
      }
    });
  });
}
test.skipIf(process.env.BRIDGE_LIVE_TEST !== '1')(
  'real Hermes: profiles, create, stream, persist, resume, display status',
  async () => {
    const identity = await control('identify');
    const grant = await control('session-ticket', {
      profile_id: join(homedir(), '.hermes'),
      instance_id: identity.instance_id,
      purpose: 'interactive',
    });
    const url = new URL(
      '/api/ws',
      String(identity.api_origin).replace('http:', 'ws:').replace('https:', 'wss:'),
    );
    const events: AgentEvent[] = [];
    const provider = new HermesProvider(
      () =>
        new Promise((resolve, reject) => {
          const ws = new WebSocket(url, [
            'hermes-gateway-v1',
            `hermes-gateway-ticket.${String(grant.ticket)}`,
          ]);
          const pending: string[] = [];
          const socket: WireSocket = {
            send: (text) => ws.send(text),
            close: () => ws.close(),
            onmessage: null,
            onclose: null,
          };
          ws.onmessage = (e) => {
            if (socket.onmessage) socket.onmessage(String(e.data));
            else pending.push(String(e.data));
          };
          ws.onerror = () => reject(new Error('WebSocket connection failed'));
          ws.onclose = () => socket.onclose?.();
          ws.onopen = () => {
            resolve(socket);
            queueMicrotask(() => {
              for (const text of pending) socket.onmessage?.(text);
            });
          };
        }),
    );
    provider.subscribe((e) => events.push(e));
    let completionTimer: ReturnType<typeof setTimeout> | undefined;
    let completionStop: (() => void) | undefined;
    try {
      await provider.connect();
      expect(provider.capabilities.chat).toBe(true);
      expect(provider.canonical).toBe(true);
      const profiles = await provider.profiles();
      expect(profiles.length).toBeGreaterThan(0);
      const session = await provider.create('default');
      expect(session.id).toBeTruthy();
      const completed = new Promise<AgentEvent>((resolve, reject) => {
        const timeout = (completionTimer = setTimeout(() => {
          stop();
          reject(new Error('No message.complete after 120 seconds'));
        }, 120000));
        const stop = (completionStop = provider.subscribe((e) => {
          if (e.sessionId === session.id && e.type === 'message.complete') {
            clearTimeout(timeout);
            stop();
            resolve(e);
          }
        }));
      });
      await provider.submit(
        session.id,
        'default',
        'This is an Bridge integration check. Do not use any tools or modify files. Reply with exactly: Bridge connection verified.',
      );
      const result = await completed;
      expect(result.payload.error).toBeFalsy();
      expect(String(result.payload.text)).toContain('Bridge connection verified');
      expect(events.some((e) => e.type === 'message.delta' && e.sessionId === session.id)).toBe(
        true,
      );
      const sessions = await provider.sessions('default');
      console.info('session listing verification', {
        createdId: session.id,
        count: sessions.length,
        containsCreated: sessions.some((s) => s.id === session.id),
      });
      expect(sessions.some((s) => s.id === session.id)).toBe(true);
      const resumed = await provider.resume(session.id, 'default');
      expect(resumed.messages.some((m) => m.content.includes('Bridge connection verified'))).toBe(
        true,
      );
      const display = await provider.computer.status('default');
      console.info('Agent Screen prerequisites', {
        supported: display.supported,
        installed: display.installed,
        running: display.running,
      });
      expect(typeof display.running).toBe('boolean');
      expect(['agent', 'human']).toContain(display.lease.holder);
      console.info(
        'Live Hermes verified: canonical protocol, profiles, streaming, stored history, resume, Agent Screen status.',
      );
    } finally {
      clearTimeout(completionTimer);
      completionStop?.();
      provider.disconnect();
    }
  },
  150000,
);
