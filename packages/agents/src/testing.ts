import type { AgentEvent } from '@bridge/core';
import type { AgentHttp, AgentHttpRequest, AgentHttpResponse } from './http';

export interface Reply {
  status?: number;
  contentType?: string;
  body?: string;
  /** Streamed in order, split mid-event on purpose by the caller. */
  chunks?: string[];
}
export type Handler = (request: AgentHttpRequest) => Reply;
/** In-memory transport: records requests and replays scripted replies. */
export function mockHttp(handler: Handler) {
  const requests: AgentHttpRequest[] = [];
  const run = (request: AgentHttpRequest): Required<Reply> => {
    requests.push(request);
    const r = handler(request);
    return {
      status: r.status ?? 200,
      contentType: r.contentType ?? 'application/json',
      body: r.body ?? '',
      chunks: r.chunks ?? [],
    };
  };
  const http: AgentHttp = {
    async request(request) {
      const r = run(request);
      return { status: r.status, contentType: r.contentType, body: r.body || r.chunks.join('') };
    },
    async stream(request, onChunk, signal) {
      const r = run(request);
      if (r.status < 200 || r.status >= 300)
        return { status: r.status, contentType: r.contentType, body: r.body };
      for (const chunk of r.chunks) {
        if (signal?.aborted) throw new DOMException('Aborted', 'AbortError');
        await Promise.resolve();
        onChunk(chunk);
      }
      return {
        status: r.status,
        contentType: r.contentType,
        body: r.chunks.length ? '' : r.body,
      } as AgentHttpResponse;
    },
  };
  return { http, requests };
}
export const sse = (...payloads: unknown[]) =>
  payloads.map((p) => `data: ${typeof p === 'string' ? p : JSON.stringify(p)}\n\n`).join('');
/** Resolves with the events emitted until the session completes. */
export function collect(
  provider: { subscribe(l: (e: AgentEvent) => void): () => void },
  sessionId: string,
) {
  const events: AgentEvent[] = [];
  return new Promise<AgentEvent[]>((resolve) => {
    const stop = provider.subscribe((event) => {
      if (event.sessionId !== sessionId) return;
      events.push(event);
      if (event.type === 'message.complete') {
        stop();
        resolve(events);
      }
    });
  });
}
