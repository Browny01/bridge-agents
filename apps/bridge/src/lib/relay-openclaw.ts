import { OpenAIProvider, type AgentHttp, type AgentHttpResponse } from '@bridge/agents';
import type { ConnectionConfig, WireSocket, SocketFactory } from '@bridge/core';
import { agentHttp } from './agent-http';

// Peers select an operation. Only the host chooses the origin, path, and credentials.
export function openClawHost(config: ConnectionConfig): WireSocket {
  const http = agentHttp(config, '', false);
  const base = (config.path ?? '').replace(/\/+$/, '');
  const prefix = base.endsWith('/v1') ? base : base + '/v1';
  const active = new Map<number, AbortController>();
  const socket: WireSocket = {
    onmessage: null,
    onclose: null,
    close() {
      for (const c of active.values()) c.abort();
      active.clear();
    },
    send(text) {
      const { id, op, session, body } = JSON.parse(text);
      if (!Number.isSafeInteger(id)) throw new Error('Invalid request');
      if (op === 'cancel') {
        active.get(id)?.abort();
        active.delete(id);
        return;
      }
      if (active.size >= 16 || active.has(id)) throw new Error('Invalid request');
      const controller = new AbortController();
      const reply = (fields: object) => {
        if (active.get(id) === controller) socket.onmessage?.(JSON.stringify({ id, ...fields }));
      };
      const run = async () => {
        if (op === 'models') {
          const result = await http.request({ path: prefix + '/models' }, controller.signal);
          if (result.status === 404 && config.model)
            return {
              status: 200,
              contentType: 'application/json',
              body: JSON.stringify({ data: [{ id: config.model }] }),
            };
          return result;
        }
        if (
          op !== 'chat' ||
          typeof session !== 'string' ||
          !/^bridge-[a-f0-9-]{36}$/.test(session) ||
          typeof body !== 'string'
        )
          throw new Error('Invalid chat');
        const { model, messages } = JSON.parse(body);
        if (
          typeof model !== 'string' ||
          !Array.isArray(messages) ||
          messages.length !== 1 ||
          messages[0]?.role !== 'user' ||
          typeof messages[0].content !== 'string'
        )
          throw new Error('Invalid turn');
        return http.stream(
          {
            path: prefix + '/chat/completions',
            method: 'POST',
            headers: {
              'content-type': 'application/json',
              accept: 'text/event-stream, application/json',
              'x-openclaw-session-key': session,
            },
            body: JSON.stringify({
              model,
              messages: [{ role: 'user', content: messages[0].content }],
              stream: true,
            }),
          },
          (chunk) => reply({ chunk }),
          controller.signal,
        );
      };
      active.set(id, controller);
      void run()
        .then(
          (result) => reply({ result: result.status >= 400 ? { ...result, body: '' } : result }),
          () => reply({ error: true }),
        )
        .finally(() => {
          if (active.get(id) === controller) active.delete(id);
        });
    },
  };
  return socket;
}

type Pending = {
  chunk?: (text: string) => void;
  finish: (result?: AgentHttpResponse, error?: Error) => void;
};
export class SharedOpenClaw extends OpenAIProvider {
  private socket?: WireSocket;
  private pending = new Map<number, Pending>();
  private next = 0;
  private stopped = false;
  constructor(private factory: SocketFactory) {
    const http: AgentHttp = {
      request: (_, signal) => this.run({ op: 'models' }, signal),
      stream: (req, chunk, signal) =>
        this.run(
          { op: 'chat', session: req.headers?.['x-openclaw-session-key'], body: req.body },
          signal,
          chunk,
        ),
    };
    super(http, { platform: 'openclaw' });
    this.capabilities.attachments = false;
  }
  override async connect() {
    const socket = await this.factory();
    if (this.stopped) {
      socket.close();
      throw new Error('Sharing ended');
    }
    this.socket = socket;
    socket.onmessage = (text) => {
      const { id, chunk, result } = JSON.parse(text);
      const pending = this.pending.get(id);
      if (typeof chunk === 'string') pending?.chunk?.(chunk);
      else pending?.finish(result);
    };
    socket.onclose = () => {
      this.disconnect();
      this.emit({ type: 'connection.closed', payload: {} });
    };
    try {
      await super.connect();
    } catch (error) {
      this.disconnect();
      throw error;
    }
  }
  override disconnect() {
    this.stopped = true;
    if (this.socket) {
      this.socket.onclose = null;
      this.socket.close();
      this.socket = undefined;
    }
    for (const pending of this.pending.values()) pending.finish();
    super.disconnect();
  }
  private run(fields: object, signal?: AbortSignal, chunk?: (text: string) => void) {
    return new Promise<AgentHttpResponse>((resolve, reject) => {
      const socket = this.socket;
      if (!socket) return reject(new Error('Sharing ended'));
      const id = ++this.next;
      const finish = (result?: AgentHttpResponse, error?: Error) => {
        signal?.removeEventListener('abort', abort);
        this.pending.delete(id);
        if (result) resolve(result);
        else reject(error ?? new Error('Shared OpenClaw request failed'));
      };
      const abort = () => {
        finish(undefined, new DOMException('Aborted', 'AbortError'));
        void Promise.resolve(socket.send(JSON.stringify({ id, op: 'cancel' }))).catch(() => {});
      };
      if (signal?.aborted) return abort();
      this.pending.set(id, { chunk, finish });
      signal?.addEventListener('abort', abort, { once: true });
      void Promise.resolve(socket.send(JSON.stringify({ id, ...fields }))).catch(() => finish());
    });
  }
}
