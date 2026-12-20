import type { ConnectionConfig, WireSocket } from '@bridge/core';
import { NativeGateway } from './native';
import { create } from 'zustand';

type Agent = { id: string; name: string };
export type Host = Agent & { current: boolean; agents: Agent[] };
type Event = { type: 'open' | 'data' | 'close'; id: string; agent: string; data: string };
type Request = <T>(body: object) => Promise<T>;
const encoder = new TextEncoder();
const decode = (s: string) => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
function encode(bytes: Uint8Array) {
  let value = '';
  for (let i = 0; i < bytes.length; i += 8192)
    value += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(value);
}

// Each direction has its own ordered transcript. Never retry an ambiguous send.
export async function transcript(secret: string, context: string, host: boolean) {
  const material = await crypto.subtle.importKey('raw', decode(secret), 'HKDF', false, [
    'deriveKey',
  ]);
  const derive = (fromHost: boolean) =>
    crypto.subtle.deriveKey(
      {
        name: 'HKDF',
        hash: 'SHA-256',
        salt: encoder.encode('Bridge relay v2 ' + (fromHost ? 'host' : 'client')),
        info: encoder.encode(context),
      },
      material,
      { name: 'AES-GCM', length: 256 },
      false,
      ['encrypt', 'decrypt'],
    );
  const [outgoing, incoming] = await Promise.all([derive(host), derive(!host)]);
  let sent = 0,
    received = 0;
  const aad = (fromHost: boolean, n: number) => encoder.encode(JSON.stringify([fromHost, n]));
  return {
    async seal(text: string) {
      const iv = crypto.getRandomValues(new Uint8Array(12));
      const data = await crypto.subtle.encrypt(
        { name: 'AES-GCM', iv, additionalData: aad(host, sent++) },
        outgoing,
        encoder.encode(text),
      );
      const out = new Uint8Array(12 + data.byteLength);
      out.set(iv);
      out.set(new Uint8Array(data), 12);
      return encode(out);
    },
    async read(data: string) {
      const bytes = decode(data);
      return new TextDecoder().decode(
        await crypto.subtle.decrypt(
          { name: 'AES-GCM', iv: bytes.slice(0, 12), additionalData: aad(!host, received++) },
          incoming,
          bytes.slice(12),
        ),
      );
    },
  };
}

export const useSharing = create<{ host?: string; error?: string }>(() => ({}));
let session: Relay | undefined;
export function setRelay(next?: Relay) {
  session?.stop();
  session = next;
  useSharing.setState({ host: undefined, error: undefined });
}
export function relay() {
  if (!session) throw new Error('Sign in to use shared agents.');
  return session;
}

export class Relay {
  private host?: string;
  private peers = new Map<string, WireSocket>();
  private clients = new Set<WireSocket>();
  private stopped = false;
  constructor(
    private request: Request,
    private secret: string,
  ) {}
  list() {
    return this.request<{ account: string; hosts: Host[] }>({ action: 'list' });
  }
  async revoke(host: string) {
    await this.request({ action: 'revoke', host });
    if (this.host === host) this.endHost();
  }
  private endHost() {
    this.host = undefined;
    for (const peer of this.peers.values()) peer.close();
    this.peers.clear();
    useSharing.setState({ host: undefined });
  }
  stop() {
    this.stopped = true;
    this.endHost();
    for (const client of this.clients) client.close();
  }
  async share(configs: ConnectionConfig[]) {
    if (configs.some((c) => c.provider !== 'hermes' || c.url.startsWith('relay:')))
      throw new Error('Choose a direct Hermes connection.');
    const { id, agents } = await this.request<{ id: string; agents: Agent[] }>({
      version: 2,
      action: 'register',
      names: configs.map((c) => c.name),
    });
    if (this.stopped) return;
    this.endHost();
    this.host = id;
    useSharing.setState({ host: id, error: undefined });
    void this.listen(id, new Map(agents.map((a, i) => [a.id, configs[i]]))).catch(() => {
      if (this.host !== id) return;
      this.endHost();
      useSharing.setState({ error: 'Sharing ended. Share again to reconnect.' });
    });
  }
  private async listen(host: string, configs: Map<string, ConnectionConfig>) {
    let delay = 250;
    while (this.host === host) {
      let response: { event?: Event };
      try {
        response = await this.request<{ event?: Event }>({ action: 'listen', host });
        delay = 250;
      } catch (error) {
        if (error !== 'relay_busy') throw error;
        await new Promise((resolve) => setTimeout(resolve, delay));
        delay = Math.min(delay * 2, 4000);
        continue;
      }
      const e = response.event;
      if (this.host !== host || !e) continue;
      const peer = this.peers.get(e.id);
      if (e.type === 'close') peer?.close();
      if (e.type === 'data') await peer?.send(e.data);
      if (e.type !== 'open' || peer) continue;
      const config = configs.get(e.agent);
      if (!config) continue;
      const channel = await transcript(this.secret, JSON.stringify([host, e.agent, e.id]), true);
      if (this.host !== host) return;
      let gateway: NativeGateway | undefined;
      let sending = Promise.resolve();
      const challenge = crypto.randomUUID();
      const close = () => {
        if (!this.peers.delete(e.id)) return;
        gateway?.close();
        void this.request({ action: 'close', id: e.id }).catch(() => {});
      };
      const forward = (text: string) => {
        sending = sending
          .then(async () => {
            if (!this.peers.has(e.id)) return;
            await this.request({ action: 'send', id: e.id, data: await channel.seal(text) });
          })
          .catch(close);
      };
      this.peers.set(e.id, {
        onmessage: null,
        onclose: null,
        close,
        send: async (data) => {
          try {
            const text = await channel.read(data);
            if (this.host !== host || !this.peers.has(e.id)) return;
            if (gateway) {
              try {
                await gateway.send(text);
              } catch (error) {
                if (String(error) !== 'RPC method or frame is not allowed') throw error;
                const { id } = JSON.parse(text);
                if (typeof id !== 'number') throw error;
                forward(
                  JSON.stringify({
                    jsonrpc: '2.0',
                    id,
                    error: { code: -32601, message: 'Unavailable over sharing' },
                  }),
                );
              }
              return;
            }
            if (text !== challenge) return close();
            gateway = await NativeGateway.open(config, '', false, true);
            if (this.host !== host || !this.peers.has(e.id)) return gateway.close();
            gateway.onclose = close;
            gateway.onmessage = forward;
          } catch {
            close();
          }
        },
      });
      forward(challenge);
    }
  }
  async connect(url: string): Promise<WireSocket> {
    const [, host, agent] = url.split(':');
    const { ticket } = await this.request<{ ticket: string }>({ action: 'ticket', host, agent });
    if (this.stopped) throw new Error('Signed out');
    const { id } = await this.request<{ id: string }>({ action: 'open', host, agent, ticket });
    const channel = await transcript(this.secret, JSON.stringify([host, agent, id]), false);
    let sending = Promise.resolve();
    const close = () => {
      if (!this.clients.delete(socket)) return;
      void this.request({ action: 'close', id }).catch(() => {});
      socket.onclose?.();
    };
    const socket: WireSocket = {
      onmessage: null,
      onclose: null,
      close,
      send: (text) => {
        sending = sending.then(async () => {
          if (!this.clients.has(socket)) throw new Error('Relay closed');
          await this.request({ action: 'send', id, data: await channel.seal(text) });
        });
        void sending.catch(close);
        return sending;
      },
    };
    if (this.stopped) throw new Error('Signed out');
    this.clients.add(socket);
    const receive = async () => {
      while (this.clients.has(socket)) {
        const { event } = await this.request<{ event?: Event }>({ action: 'poll', id });
        if (event) return channel.read(event.data);
      }
      throw new Error('Relay closed');
    };
    try {
      await socket.send(await receive());
    } catch (error) {
      close();
      throw error;
    }
    const read = async () => {
      while (this.clients.has(socket)) {
        const text = await receive();
        if (this.clients.has(socket)) socket.onmessage?.(text);
      }
    };
    void read().catch(close);
    return socket;
  }
}
