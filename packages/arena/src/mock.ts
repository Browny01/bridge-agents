/**
 * Dry-run harnesses. Each one speaks the real wire protocol of its platform (Bridge Native's
 * JSON-RPC, Hermes' gateway RPC, OpenClaw's OpenAI-compatible SSE) to the real Bridge adapter, and
 * answers from the tasks' reference solutions instead of a model. A dry run therefore exercises
 * the adapters, the runner, the checks and the report end to end without any model or account.
 * Its numbers say nothing about the harnesses themselves.
 */
import fs from 'node:fs';
import path from 'node:path';
import type { SocketFactory, WireSocket } from '@bridge/core';
import { SseParser, type AgentHttp, type AgentHttpRequest } from '@bridge/agents';
import { folderIn, messagesOf } from './runner';
import { tasks } from './tasks';

/** Decides which answers a mock gets wrong (task id, attempt): for testing the scoring. */
export type FailWhen = (task: string, attempt: number) => boolean;

export interface Solved {
  reply: string;
  /** Files the "agent" changed. */
  changed: string[];
  /** Rough model tokens a real agent would have spent (prompt and reply, 4 chars a token). */
  tokens: number;
}

/**
 * Answers a message with its task's reference solution. `earlier` holds the conversation's earlier
 * user messages, so a later turn that doesn't name the folder still finds its task. Middle turns
 * get `replies[i]`; the file changes are applied on the last turn.
 */
export function solve(
  prompt: string,
  fail: FailWhen = () => false,
  earlier: string[] = [],
): Solved {
  const dir = folderIn(prompt) ?? [...earlier].reverse().map(folderIn).find(Boolean);
  const m = dir ? /([a-z0-9-]+)-(\d+)$/.exec(path.basename(dir)) : null;
  const t = m && tasks.find((x) => x.id === m[1]);
  const tokens = Math.ceil(prompt.length / 4) + 1_240;
  if (!dir || !m || !t) return { reply: 'I could not find the task.', changed: [], tokens };
  const messages = messagesOf(t, dir);
  const start = messages.findIndex(
    (msg, i) =>
      msg.fresh &&
      messages[i + earlier.length]?.text === prompt &&
      (earlier.length === 0 || !messages[i + earlier.length]?.fresh) &&
      earlier.every(
        (text, j) => messages[i + j]?.text === text && (j === 0 || !messages[i + j]?.fresh),
      ),
  );
  const turn = start < 0 ? -1 : start + earlier.length;
  if (turn < 0) return { reply: 'I could not find the task.', changed: [], tokens };
  if (fail(t.id, Number(m[2]))) return { reply: 'I am not sure.', changed: [], tokens };
  const ref = t.reference(t.fixtures);
  if (turn < messages.length - 1) {
    const reply = ref.replies?.[turn] ?? 'OK.';
    return { reply, changed: [], tokens: tokens + Math.ceil(reply.length / 4) };
  }
  const changed: string[] = [];
  for (const [name, content] of Object.entries(ref.files ?? {})) {
    const file = path.join(dir, name);
    if (content === null) fs.rmSync(file, { force: true });
    else fs.writeFileSync(file, content);
    changed.push(name);
  }
  return { reply: ref.reply, changed, tokens: tokens + Math.ceil(ref.reply.length / 4) };
}

function rpcSocket(
  answer: (
    method: string,
    params: Record<string, unknown>,
    push: (frame: object) => void,
  ) => {
    result?: unknown;
    error?: { code: number; message: string };
  },
): { socket: WireSocket; push: (frame: object) => void } {
  const push = (frame: object) =>
    setTimeout(() => socket.onmessage?.(JSON.stringify({ jsonrpc: '2.0', ...frame })), 0);
  const socket: WireSocket = {
    send(text) {
      const req = JSON.parse(text) as {
        id?: number;
        method: string;
        params?: Record<string, unknown>;
      };
      if (req.id === undefined) return;
      const reply = answer(req.method, req.params ?? {}, push);
      push({ id: req.id, ...reply });
    },
    close() {},
    onmessage: null,
    onclose: null,
  };
  return { socket, push };
}

/** A fake Bridge Native runtime (JSON-RPC over a WebSocket). */
export function mockNative(fail?: FailWhen): SocketFactory {
  let seq = 0;
  const spent = new Map<string, { tokens: number; calls: number }>();
  const said = new Map<string, string[]>();
  return async () =>
    rpcSocket((method, p, push) => {
      const event = (session: string, kind: string, data: object, durable = true) =>
        push({
          method: 'event',
          params: { seq: durable ? ++seq : 0, session, kind, data, at: Date.now() },
        });
      switch (method) {
        case 'runtime.describe':
          return { result: { name: 'Bridge Native (mock)', seq, journal: 'mock' } };
        case 'events.subscribe':
          return { result: { seq: p.fromSeq ?? seq, latest: seq, journal: 'mock', reset: false } };
        case 'sessions.create': {
          const id = `n-${crypto.randomUUID()}`;
          return { result: { id, title: '', created: Date.now(), updated: Date.now() } };
        }
        case 'turn.submit': {
          const session = String(p.session);
          const text = String(p.text ?? '');
          setTimeout(() => {
            const earlier = said.get(session) ?? [];
            const s = solve(text, fail, earlier);
            said.set(session, [...earlier, text]);
            const u = spent.get(session) ?? { tokens: 0, calls: 0 };
            spent.set(session, {
              tokens: u.tokens + s.tokens,
              calls: u.calls + (s.changed.length ? 2 : 1),
            });
            const command = /^\/compact(?:\s|$)/.test(text) ? { command: 'compact' } : {};
            event(session, 'user.message', { text, ...command });
            event(session, 'turn.state', { state: 'thinking' }, false);
            if (s.changed.length) {
              const call = { id: 'c1', name: 'run', args: JSON.stringify({ code: 'fs.write(…)' }) };
              event(session, 'assistant.message', { text: '', calls: [call] });
              event(session, 'cell.start', { call: 'c1', code: 'fs.write(…)' }, false);
              event(session, 'cell.result', {
                call: 'c1',
                receipt: `changed ${s.changed.join(', ')}`,
                content: '',
              });
            }
            if (command.command && s.reply.startsWith('Compacted '))
              event(session, 'context.omitted', { manual: true });
            event(session, 'assistant.message', { text: s.reply, calls: [], ...command });
            event(session, 'turn.done', {});
          }, 0);
          return { result: { ok: true } };
        }
        case 'usage.summary': {
          const u = spent.get(String(p.session)) ?? { tokens: 0, calls: 0 };
          return {
            result: {
              today: { cost: 0, tokens: u.tokens },
              conversation: { cost: 0, tokens: u.tokens, calls: u.calls },
            },
          };
        }
        default:
          return { result: { ok: true } };
      }
    }).socket;
}

/** A fake Hermes gateway (canonical session authority, no Agent Screen). */
export function mockHermes(fail?: FailWhen): SocketFactory {
  const said = new Map<string, string[]>();
  return async () => {
    const { socket, push } = rpcSocket((method, p, push) => {
      const event = (session: string, type: string, payload: object) =>
        push({ method: 'event', params: { type, session_id: session, payload } });
      switch (method) {
        case 'display.status':
          return { error: { code: -32601, message: 'Method not found' } };
        case 'session.create':
          return {
            result: {
              session_id: `h-${crypto.randomUUID()}`,
              messages: [],
              running: false,
              info: { model: p.model ?? 'mock' },
            },
          };
        case 'prompt.submit': {
          const session = String(p.session_id);
          setTimeout(() => {
            const text = String(p.text ?? '');
            const earlier = said.get(session) ?? [];
            const s = solve(text, fail, earlier);
            said.set(session, [...earlier, text]);
            event(session, 'message.start', {});
            if (s.changed.length) {
              event(session, 'tool.start', { tool_id: 't1', name: 'write_file' });
              event(session, 'tool.complete', { tool_id: 't1', summary: s.changed.join(', ') });
            }
            event(session, 'message.delta', { text: s.reply });
            event(session, 'message.complete', { text: s.reply });
          }, 0);
          return { result: { accepted: true } };
        }
        default:
          return { result: {} };
      }
    });
    push({
      method: 'event',
      params: { type: 'gateway.ready', payload: { session_authority: true } },
    });
    return socket;
  };
}

/** A fake OpenClaw gateway: the OpenAI-compatible HTTP surface with streamed replies and usage. */
export function mockOpenClaw(fail?: FailWhen): AgentHttp {
  // OpenClaw keeps each conversation itself, keyed by a header; requests carry only the new message.
  const said = new Map<string, string[]>();
  const reply = (request: AgentHttpRequest) => {
    if (request.path.endsWith('/models'))
      return { status: 200, body: JSON.stringify({ data: [{ id: 'openclaw/arena' }] }) };
    const body = JSON.parse(request.body ?? '{}') as {
      messages?: { role: string; content: unknown }[];
    };
    const sent = (body.messages ?? [])
      .filter((m) => m.role === 'user')
      .map((m) => (typeof m.content === 'string' ? m.content : JSON.stringify(m.content ?? '')));
    const key = request.headers?.['x-openclaw-session-key'] ?? '';
    const earlier = [...(said.get(key) ?? []), ...sent.slice(0, -1)];
    const text = sent.at(-1) ?? '';
    said.set(key, [...earlier, text]);
    const s = solve(text, fail, earlier);
    const prompt = Math.ceil(text.length / 4);
    const sse = [
      { choices: [{ delta: { content: s.reply } }] },
      { choices: [], usage: { prompt_tokens: prompt, completion_tokens: s.tokens - prompt } },
    ]
      .map((d) => `data: ${JSON.stringify(d)}\n\n`)
      .concat('data: [DONE]\n\n');
    return { status: 200, chunks: sse };
  };
  return {
    async request(request) {
      const r = reply(request);
      return { status: r.status, contentType: 'application/json', body: r.body ?? '' };
    },
    async stream(request, onChunk) {
      const r = reply(request);
      for (const chunk of r.chunks ?? []) onChunk(chunk);
      return { status: r.status, contentType: 'text/event-stream', body: '' };
    },
  };
}

/**
 * Counts tokens from `usage` objects in OpenAI-compatible streams and replies, for adapters that
 * don't report usage themselves. `total()` is the running sum.
 */
export function metered(http: AgentHttp): AgentHttp & { total(): number } {
  let total = 0;
  const count = (data: string) => {
    try {
      const u = (JSON.parse(data) as { usage?: Record<string, unknown> }).usage;
      if (u)
        total +=
          Number(u.total_tokens ?? 0) ||
          Number(u.prompt_tokens ?? 0) + Number(u.completion_tokens ?? 0);
    } catch {
      // not JSON
    }
  };
  return {
    total: () => total,
    async request(request, signal) {
      const r = await http.request(request, signal);
      count(r.body);
      return r;
    },
    async stream(request, onChunk, signal) {
      const parser = new SseParser();
      return http.stream(
        request,
        (chunk) => {
          for (const e of parser.push(chunk)) if (e.data !== '[DONE]') count(e.data);
          onChunk(chunk);
        },
        signal,
      );
    },
  };
}
