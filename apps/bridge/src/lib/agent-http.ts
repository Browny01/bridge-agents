import { Channel, invoke } from '@tauri-apps/api/core';
import type { ConnectionConfig } from '@bridge/core';
import {
  fetchHttp,
  type AgentHttp,
  type AgentHttpRequest,
  type AgentHttpResponse,
} from '@bridge/agents';
import { nativeAvailable } from './native';

type Chunk =
  | { kind: 'head'; status: number; contentType: string }
  | { kind: 'data'; text: string }
  | { kind: 'end' };
let nextRequest = 1;

/** Routes agent HTTP through the Rust host so credentials stay in the system store. */
export function agentHttp(config: ConnectionConfig, token: string, remember: boolean): AgentHttp {
  if (!nativeAvailable) return fetchHttp(config.url, token); // browser preview: needs CORS
  async function run(
    request: AgentHttpRequest,
    onChunk: ((text: string) => void) | undefined,
    signal?: AbortSignal,
  ): Promise<AgentHttpResponse> {
    if (signal?.aborted) throw new DOMException('Aborted', 'AbortError');
    const requestId = nextRequest++;
    const events = new Channel<Chunk>();
    let ended!: () => void;
    const end = new Promise<void>((resolve) => (ended = resolve));
    events.onmessage = (event) => {
      if (event.kind === 'data') onChunk?.(event.text);
      else if (event.kind === 'end') ended();
    };
    const cancel = () => void invoke('agent_cancel', { requestId }).catch(() => {});
    signal?.addEventListener('abort', cancel, { once: true });
    try {
      const response = await invoke<AgentHttpResponse>('agent_fetch', {
        target: { url: config.url, token: token || null, remember, local: !!config.local },
        request: {
          requestId,
          path: request.path,
          method: request.method ?? 'GET',
          headers: request.headers ?? {},
          body: request.body ?? null,
          stream: !!onChunk,
        },
        events,
      });
      // Channel messages can trail the command result by a tick.
      if (onChunk && response.status >= 200 && response.status < 300)
        await Promise.race([end, new Promise((resolve) => setTimeout(resolve, 2000))]);
      return response;
    } catch (e) {
      if (String(e) === 'cancelled' || signal?.aborted)
        throw new DOMException('Aborted', 'AbortError');
      throw new Error(
        typeof e === 'string' ? e : e instanceof Error ? e.message : 'Agent request failed',
      );
    } finally {
      signal?.removeEventListener('abort', cancel);
    }
  }
  return {
    request: (request, signal) => run(request, undefined, signal),
    stream: (request, onChunk, signal) => run(request, onChunk, signal),
  };
}
