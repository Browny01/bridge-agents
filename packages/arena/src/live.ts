/**
 * Real harnesses for a live Arena run, configured from environment variables (see
 * docs/native/benchmarks.md#running-the-arena). Nothing here runs unless BRIDGE_ARENA=live.
 */
import fs from 'node:fs';
import { createConnection } from 'node:net';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import type { SocketFactory, WireSocket } from '@bridge/core';
import { fetchHttp, OpenAIProvider } from '@bridge/agents';
import { HermesProvider } from '@bridge/hermes';
import { BridgeNativeProvider } from '@bridge/native';
import { metered } from './mock';
import type { Harness } from './runner';

type Env = Record<string, string | undefined>;

/** A WebSocket as a WireSocket, holding messages that arrive before the adapter listens. */
export function webSocket(url: string, protocols: string[]): Promise<WireSocket> {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(url, protocols);
    const early: string[] = [];
    const socket: WireSocket = {
      send: (text) => ws.send(text),
      close: () => ws.close(),
      onmessage: null,
      onclose: null,
    };
    ws.onmessage = (e) => {
      if (socket.onmessage) socket.onmessage(String(e.data));
      else early.push(String(e.data));
    };
    ws.onerror = () => reject(new Error(`WebSocket connection to ${url} failed`));
    ws.onclose = () => socket.onclose?.();
    ws.onopen = () => {
      resolve(socket);
      queueMicrotask(() => early.splice(0).forEach((t) => socket.onmessage?.(t)));
    };
  });
}

/** One request on Hermes' same-user control socket (how Bridge desktop bootstraps locally). */
function hermesControl(
  socketPath: string,
  verb: string,
  params?: Record<string, unknown>,
): Promise<Record<string, unknown>> {
  return new Promise((resolve, reject) => {
    const socket = createConnection(socketPath);
    let buffer = '';
    socket.setTimeout(5000, () => socket.destroy(new Error('Hermes control socket timeout')));
    socket.on('error', reject);
    socket.on('connect', () =>
      socket.write(
        JSON.stringify({ protocol: 1, id: 1, verb, ...(params ? { params } : {}) }) + '\n',
      ),
    );
    socket.on('data', (chunk) => {
      buffer += chunk.toString();
      if (!buffer.includes('\n')) return;
      socket.end();
      const r = JSON.parse(buffer.split('\n')[0]);
      if (!r.ok) reject(new Error('Local Hermes refused the bootstrap request'));
      else resolve(r.result);
    });
  });
}

function hermesFactory(home: string): SocketFactory {
  return async () => {
    const control = path.join(home, 'gateway.sock');
    const identity = await hermesControl(control, 'identify');
    const grant = await hermesControl(control, 'session-ticket', {
      profile_id: home,
      instance_id: identity.instance_id,
      purpose: 'interactive',
    });
    const url = new URL('/api/ws', String(identity.api_origin).replace(/^http/, 'ws')).toString();
    return webSocket(url, ['hermes-gateway-v1', `hermes-gateway-ticket.${String(grant.ticket)}`]);
  };
}

const workdir = (env: Env, key: string, fallback: string) => {
  const dir = path.resolve(env[key] || fallback);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
};

export interface LiveConfig {
  harnesses: Harness[];
  model: string;
  /** Harnesses that were asked for but are not configured, with why. */
  skipped: string[];
}

/**
 * Builds the harnesses named in BRIDGE_ARENA_HARNESSES (default all three). The model must be the
 * same for all: Hermes gets it per conversation; the Bridge Native agent and the OpenClaw agent
 * must already be set to it, and Bridge Native's is checked before anything runs.
 */
export async function liveHarnesses(env: Env): Promise<LiveConfig> {
  const model = env.BRIDGE_ARENA_MODEL;
  if (!model) throw new Error('Set BRIDGE_ARENA_MODEL to the model every harness uses');
  const wanted = (env.BRIDGE_ARENA_HARNESSES || 'native,hermes,openclaw').split(',');
  const harnesses: Harness[] = [];
  const skipped: string[] = [];
  const base = path.join(tmpdir(), 'bridge-arena');

  if (wanted.includes('native')) {
    const home = env.BRIDGE_ARENA_NATIVE_HOME || path.join(homedir(), '.bridge-native');
    const url = env.BRIDGE_ARENA_NATIVE_URL || 'ws://127.0.0.1:9150';
    const token = (
      env.BRIDGE_ARENA_NATIVE_TOKEN || fs.readFileSync(path.join(home, 'token'), 'utf8')
    ).trim();
    const provider = new BridgeNativeProvider(() =>
      webSocket(url, ['bridge-native-v1', `bridge-native.token.${token}`]),
    );
    await provider.connect();
    const agent = env.BRIDGE_ARENA_NATIVE_AGENT || 'default';
    const described = await provider.describeProfile(agent);
    const agentModel = [described.provider, described.model].filter(Boolean).join('/');
    if (described.model !== model && agentModel !== model)
      throw new Error(
        `Bridge Native agent ${agent} uses ${agentModel || 'an unknown model'}, not ${model}. Set its model first so the comparison is fair.`,
      );
    harnesses.push({
      name: 'Bridge Native',
      provider,
      profile: agent,
      // Writes are limited to the agent's workspace, so task folders must live there.
      workdir: workdir(env, 'BRIDGE_ARENA_NATIVE_WORKDIR', path.join(base, 'native')),
    });
  }

  if (wanted.includes('hermes')) {
    const home = env.BRIDGE_ARENA_HERMES_HOME || path.join(homedir(), '.hermes');
    if (!fs.existsSync(path.join(home, 'gateway.sock')))
      skipped.push(`Hermes: no gateway socket in ${home}`);
    else {
      const provider = new HermesProvider(hermesFactory(home));
      await provider.connect();
      harnesses.push({
        name: 'Hermes',
        provider,
        profile: env.BRIDGE_ARENA_HERMES_PROFILE || 'default',
        model: env.BRIDGE_ARENA_HERMES_MODEL || model,
        modelProvider: env.BRIDGE_ARENA_HERMES_PROVIDER,
        workdir: workdir(env, 'BRIDGE_ARENA_HERMES_WORKDIR', path.join(base, 'hermes')),
      });
    }
  }

  if (wanted.includes('openclaw')) {
    const origin = env.BRIDGE_ARENA_OPENCLAW_URL;
    if (!origin) skipped.push('OpenClaw: BRIDGE_ARENA_OPENCLAW_URL is not set');
    else {
      const http = metered(fetchHttp(origin, env.BRIDGE_ARENA_OPENCLAW_TOKEN ?? ''));
      const provider = new OpenAIProvider(http, { platform: 'openclaw' });
      await provider.connect();
      harnesses.push({
        name: 'OpenClaw',
        provider,
        profile: `openclaw/${env.BRIDGE_ARENA_OPENCLAW_AGENT || 'main'}`,
        workdir: workdir(env, 'BRIDGE_ARENA_OPENCLAW_WORKDIR', path.join(base, 'openclaw')),
        tokens: http.total,
      });
    }
  }
  return { harnesses, model, skipped };
}
