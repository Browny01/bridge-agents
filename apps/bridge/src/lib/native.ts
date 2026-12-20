import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import type { ConnectionConfig, WireSocket } from '@bridge/core';
type WireEvent = { kind: 'text'; data: string } | { kind: 'closed' } | ArrayBuffer;
export const nativeAvailable = isTauri();
export function prepareLocalRuntime(start: boolean) {
  return invoke<{ bundled: boolean; ready: boolean }>('prepare_local_runtime', { start });
}

export class NativeGateway implements WireSocket {
  id = 0;
  private handler: ((text: string) => void) | null = null;
  private queue: string[] = [];
  onclose: (() => void) | null = null;
  get onmessage() {
    return this.handler;
  }
  queued(text: string) {
    this.queue.push(text);
  }
  set onmessage(handler: ((text: string) => void) | null) {
    this.handler = handler;
    if (handler) {
      for (const text of this.queue) handler(text);
      this.queue = [];
    }
  }
  static async open(config: ConnectionConfig, token: string, remember: boolean, relay = false) {
    if (!nativeAvailable)
      throw new Error(
        'Open Bridge with npm run tauri dev to connect securely. The browser preview cannot access credentials or agent backends.',
      );
    const socket = new NativeGateway();
    const events = new Channel<WireEvent>();
    events.onmessage = (event) => {
      if (event instanceof ArrayBuffer) return;
      if (event.kind === 'text') {
        if (socket.handler) socket.handler(event.data);
        else socket.queue.push(event.data);
      } else if (event.kind === 'closed') {
        void socket.close();
        socket.onclose?.();
      }
    };
    socket.id = await invoke<number>('open_gateway', {
      options: {
        url: config.url,
        local: !!config.local,
        token,
        remember,
        ...(relay ? { relay: true } : {}),
      },
      events,
    });
    return socket;
  }
  http(route: string, method: string, query: Record<string, string>, body?: unknown) {
    return invoke<Record<string, unknown>>('gateway_http', {
      id: this.id,
      route,
      method,
      query,
      body,
    });
  }
  send(text: string) {
    return invoke<void>('send_frame', { id: this.id, text });
  }
  close() {
    if (this.id) {
      void invoke('close_socket', { id: this.id }).catch(() => {});
      this.id = 0;
    }
  }
}
// noVNC supports a WebSocket-compatible raw channel. Native transport preserves Hermes' RFB gate.
export class NativeDisplay {
  private aborted = false;
  private pending: ArrayBuffer[] = [];
  id = 0;
  binaryType = 'arraybuffer';
  protocol = '';
  readyState = 0;
  onopen: (() => void) | null = null;
  onclose: ((event: { code: number; reason: string; wasClean: boolean }) => void) | null = null;
  onerror: (() => void) | null = null;
  onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
  async open(gatewayId: number, ticket: string) {
    const events = new Channel<WireEvent>();
    events.onmessage = (event) => {
      if (event instanceof ArrayBuffer) {
        if (this.readyState === 1) this.onmessage?.({ data: event });
        else this.pending.push(event);
      } else if (event.kind === 'closed') {
        this.readyState = 3;
        this.onclose?.({ code: 1006, reason: 'Display disconnected', wasClean: false });
        this.close();
      }
    };
    this.id = await invoke<number>('open_display', { gatewayId, ticket, events });
    if (this.aborted) {
      this.close();
      return;
    }
    this.readyState = 1;
    this.onopen?.();
    for (const data of this.pending) this.onmessage?.({ data });
    this.pending = [];
  }
  send(data: Uint8Array | ArrayBuffer) {
    const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
    void invoke('send_display', { id: this.id, data: Array.from(bytes) }).catch(() => {
      this.onerror?.();
      this.close();
    });
  }
  close() {
    this.aborted = true;
    this.pending = [];
    this.readyState = 3;
    if (this.id) {
      void invoke('close_socket', { id: this.id }).catch(() => {});
      this.id = 0;
    }
  }
}

/**
 * Socket to a Bridge Native runtime. In the app, the Rust host connects and (for the local
 * runtime) reads the pairing token itself. In a plain browser, the token travels in the URL.
 */
export async function openRuntimeSocket(
  config: ConnectionConfig,
  token: string,
  remember: boolean,
  relay = false,
): Promise<WireSocket> {
  if (nativeAvailable) {
    const socket = new NativeGateway();
    const events = new Channel<WireEvent>();
    events.onmessage = (event) => {
      if (event instanceof ArrayBuffer) return;
      if (event.kind === 'text') {
        if (socket.onmessage) socket.onmessage(event.data);
        else socket.queued(event.data);
      } else if (event.kind === 'closed') {
        void socket.close();
        socket.onclose?.();
      }
    };
    socket.id = await invoke<number>('open_runtime', {
      options: {
        url: config.url,
        local: !!config.local,
        token,
        remember,
        ...(relay ? { relay: true } : {}),
      },
      events,
    });
    return socket;
  }
  if (!token) throw new Error('Paste the pairing token from `bridge token`.');
  const url = new URL(config.url);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  url.searchParams.set('token', token);
  const ws = new WebSocket(url, ['bridge-native-v1']);
  const socket: WireSocket = {
    send: (text) => ws.send(text),
    close: () => ws.close(),
    onmessage: null,
    onclose: null,
  };
  ws.onmessage = (event) => socket.onmessage?.(String(event.data));
  ws.onclose = () => socket.onclose?.();
  await new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () =>
      reject(
        new Error('Cannot reach Bridge Native. Check that it is running and the token is right.'),
      );
  });
  return socket;
}
