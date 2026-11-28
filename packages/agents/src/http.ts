/** Minimal HTTP surface agent adapters need. The desktop app implements it natively. */
export interface AgentHttpRequest {
  path: string;
  method?: 'GET' | 'POST' | 'DELETE';
  headers?: Record<string, string>;
  body?: string;
}
export interface AgentHttpResponse {
  status: number;
  contentType: string;
  body: string;
}
export interface AgentHttp {
  request(request: AgentHttpRequest, signal?: AbortSignal): Promise<AgentHttpResponse>;
  /** Delivers a 2xx body as text chunks. Non-2xx statuses resolve with the error body instead. */
  stream(
    request: AgentHttpRequest,
    onChunk: (text: string) => void,
    signal?: AbortSignal,
  ): Promise<AgentHttpResponse>;
}
export class AgentHttpError extends Error {
  constructor(
    message: string,
    readonly status = 0,
  ) {
    super(message);
  }
}
/** `fetch`-based transport for browsers and tests. */
export function fetchHttp(origin: string, token = ''): AgentHttp {
  const send = (request: AgentHttpRequest, signal?: AbortSignal) =>
    fetch(new URL(request.path, origin), {
      method: request.method ?? 'GET',
      headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...request.headers },
      body: request.body,
      redirect: 'manual',
      signal,
    });
  return {
    async request(request, signal) {
      const response = await send(request, signal);
      return {
        status: response.status,
        contentType: response.headers.get('content-type') ?? '',
        body: await response.text(),
      };
    },
    async stream(request, onChunk, signal) {
      const response = await send(request, signal);
      const contentType = response.headers.get('content-type') ?? '';
      if (!response.ok || !response.body)
        return { status: response.status, contentType, body: await response.text() };
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        const text = decoder.decode(value, { stream: true });
        if (text) onChunk(text);
      }
      return { status: response.status, contentType, body: '' };
    },
  };
}
/** Server-Sent Events decoder that tolerates arbitrary chunk boundaries. */
export class SseParser {
  private buffer = '';
  push(text: string): { event?: string; data: string }[] {
    this.buffer += text;
    const events: { event?: string; data: string }[] = [];
    for (;;) {
      const match = /\r\n\r\n|\n\n|\r\r/.exec(this.buffer);
      if (!match) break;
      const block = this.buffer.slice(0, match.index);
      this.buffer = this.buffer.slice(match.index + match[0].length);
      const data: string[] = [];
      let event: string | undefined;
      for (const line of block.split(/\r\n|\n|\r/)) {
        if (!line || line.startsWith(':')) continue;
        const colon = line.indexOf(':');
        const field = colon < 0 ? line : line.slice(0, colon);
        const value = colon < 0 ? '' : line.slice(colon + 1).replace(/^ /, '');
        if (field === 'data') data.push(value);
        else if (field === 'event') event = value;
      }
      if (data.length) events.push({ event, data: data.join('\n') });
    }
    return events;
  }
}
