import type { SocketFactory, WireSocket } from '@bridge/core';
export interface RpcFrame {
  jsonrpc?: string;
  id?: string | number;
  method?: string;
  params?: Record<string, unknown>;
  result?: unknown;
  error?: { code?: number; message: string };
}
export class RpcError extends Error {
  constructor(
    message: string,
    public code?: number,
  ) {
    super(message);
  }
}
export class RpcClient {
  private socket?: WireSocket;
  private nextId = 0;
  private pending = new Map<
    number,
    {
      resolve: (v: unknown) => void;
      reject: (e: Error) => void;
      timer: ReturnType<typeof setTimeout>;
    }
  >();
  onEvent: (frame: RpcFrame) => void = () => {};
  onDisconnect: () => void = () => {};
  async connect(factory: SocketFactory) {
    this.socket = await factory();
    this.socket.onmessage = (text) => this.receive(text);
    this.socket.onclose = () => {
      this.rejectPending();
      this.onDisconnect();
    };
  }
  private rejectPending() {
    for (const p of this.pending.values()) {
      clearTimeout(p.timer);
      p.reject(
        new Error(
          'Connection lost. Reconnect to recover server history; a submitted prompt is never automatically resent.',
        ),
      );
    }
    this.pending.clear();
  }
  receive(text: string) {
    let frame: RpcFrame;
    try {
      frame = JSON.parse(text);
    } catch {
      return;
    }
    if (!frame || typeof frame !== 'object') return;
    if (frame.method) {
      this.onEvent(frame);
      return;
    }
    if (typeof frame.id !== 'number') return;
    const p = this.pending.get(frame.id);
    if (!p) return;
    clearTimeout(p.timer);
    this.pending.delete(frame.id);
    if (frame.error) p.reject(new RpcError(frame.error.message, frame.error.code));
    else p.resolve(frame.result);
  }
  call<T>(method: string, params: Record<string, unknown> = {}, timeout = 30_000): Promise<T> {
    if (!this.socket) return Promise.reject(new Error('Connect to an agent first.'));
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(
          new Error(`${method} timed out. Its outcome may be unknown; refresh before retrying.`),
        );
      }, timeout);
      this.pending.set(id, { resolve: (v) => resolve(v as T), reject, timer });
      Promise.resolve(
        this.socket!.send(JSON.stringify({ jsonrpc: '2.0', id, method, params })),
      ).catch((e) => {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(e);
      });
    });
  }
  respond(id: string | number, result?: unknown, error?: { code: number; message: string }) {
    return this.socket?.send(
      JSON.stringify({ jsonrpc: '2.0', id, ...(error ? { error } : { result }) }),
    );
  }
  close() {
    const socket = this.socket;
    this.socket = undefined;
    if (socket) {
      socket.onclose = null;
      socket.close();
    }
    this.rejectPending();
  }
}
