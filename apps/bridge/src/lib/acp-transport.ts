import { Channel, invoke } from '@tauri-apps/api/core';
import type { ConnectionConfig } from '@bridge/core';
import type { AcpTransport, AcpTransportFactory } from '@bridge/agents';
import { nativeAvailable } from './native';

type Event = { kind: 'line'; text: string } | { kind: 'exit'; code: number | null; stderr: string };

/** Why ACP agents cannot run here, or undefined when they can. */
export function acpUnavailable(): string | undefined {
  if (!nativeAvailable)
    return 'Local coding agents need the Bridge desktop app. The web preview cannot start programs.';
  const ua = navigator.userAgent;
  const mobile =
    /iPhone|iPad|iPod|Android/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
  if (mobile) return 'Local coding agents need the desktop app; mobile apps cannot start programs.';
  return undefined;
}

/** Starts the agent through the scoped `acp_spawn` host command (allowlisted binary, fixed args). */
export function acpTransport(config: ConnectionConfig): AcpTransportFactory {
  return async () => {
    const blocked = acpUnavailable();
    if (blocked) throw new Error(blocked);
    const events = new Channel<Event>();
    let id = 0;
    const transport: AcpTransport = {
      onLine: null,
      onExit: null,
      send: (text) => invoke('acp_send', { id, text }),
      close: () => void invoke('acp_close', { id }).catch(() => {}),
    };
    const early: Event[] = [];
    events.onmessage = (event) => {
      if (!id) early.push(event);
      else if (event.kind === 'line') transport.onLine?.(event.text);
      else transport.onExit?.({ code: event.code, stderr: event.stderr });
    };
    id = await invoke<number>('acp_spawn', {
      request: {
        agent: config.platform ?? '',
        command: config.command || null,
        args: [],
        project: config.cwd ?? '',
      },
      events,
    });
    queueMicrotask(() => {
      for (const event of early.splice(0)) events.onmessage(event);
    });
    return transport;
  };
}
