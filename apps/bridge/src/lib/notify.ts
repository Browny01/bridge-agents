import { invoke, isTauri } from '@tauri-apps/api/core';
import type { AgentEvent } from '@bridge/core';

export type NotifyPermission = 'granted' | 'denied' | 'prompt' | 'unsupported';
export interface SystemAlert {
  title: string;
  body: string;
}

/**
 * The system notification for an agent event, or null. Only finished replies, approvals and errors
 * notify, and only while Bridge isn't the window you're looking at. The text never includes the
 * reply itself, so nothing private shows on a lock screen.
 */
export function alertFor(
  event: Pick<AgentEvent, 'type' | 'payload'>,
  agent: string,
  state: { enabled: boolean; focused: boolean },
): SystemAlert | null {
  if (!state.enabled || state.focused) return null;
  const name = agent || 'Your agent';
  switch (event.type) {
    case 'approval.request':
      return event.payload.kind === 'send'
        ? { title: `${name} is about to send something`, body: 'Open Bridge to send it or undo.' }
        : { title: `${name} needs your approval`, body: 'Open Bridge to allow or deny it.' };
    case 'message.complete':
      return event.payload.error
        ? { title: `${name} stopped with an error`, body: 'Open Bridge to see what happened.' }
        : { title: `${name} finished`, body: 'The reply is ready in Bridge.' };
    case 'error':
      return { title: `${name} reported an error`, body: 'Open Bridge to see what happened.' };
    default:
      return null;
  }
}

/** Bridge desktop and mobile use the OS through one scoped command; the browser site uses the Web Notifications API. */
export async function notifyPermission(request: boolean): Promise<NotifyPermission> {
  if (isTauri()) {
    try {
      return await invoke<NotifyPermission>('system_notification', { request });
    } catch {
      return 'unsupported';
    }
  }
  const N = globalThis.Notification;
  if (!N) return 'unsupported';
  const now = N.permission === 'default' && request ? await N.requestPermission() : N.permission;
  return now === 'default' ? 'prompt' : now;
}

export function showSystemAlert(alert: SystemAlert) {
  if (isTauri()) {
    void invoke('system_notification', { request: false, ...alert }).catch(() => {});
    return;
  }
  const N = globalThis.Notification;
  if (N?.permission === 'granted') new N(alert.title, { body: alert.body, tag: 'bridge-agent' });
}

/** Whether Bridge is the window you're using now. */
export function windowFocused() {
  const doc = globalThis.document;
  if (!doc) return true;
  return doc.visibilityState === 'visible' && doc.hasFocus();
}
