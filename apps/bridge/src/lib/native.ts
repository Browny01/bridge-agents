import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import type { ConnectionConfig, WireSocket } from '@bridge/core';
type WireEvent = { kind: 'text'; data: string } | { kind: 'closed' } | ArrayBuffer;
export const nativeAvailable = isTauri();
export class NativeGateway implements WireSocket {
  id = 0;
  private handler: ((text: string) => void) | null = null;
  private queue: string[] = [];
  onclose: (() => void) | null = null;
  get onmessage() {
    return this.handler;
  }
  set onmessage(handler: ((text: string) => void) | null) {
    this.handler = handler;
    if (handler) {
      for (const text of this.queue) handler(text);
      this.queue = [];
    }
  }
  static async open(config: ConnectionConfig, token: string, remember: boolean) {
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
      options: { url: config.url, local: !!config.local, token, remember },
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
