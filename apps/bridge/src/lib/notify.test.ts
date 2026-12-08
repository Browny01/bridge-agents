import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => false, invoke: vi.fn() }));

import { alertFor, notifyPermission, showSystemAlert } from './notify';

const background = { enabled: true, focused: false };

describe('system notifications', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('notifies for approvals, finished replies and errors only while in the background', () => {
    expect(alertFor({ type: 'approval.request', payload: {} }, 'Ada', background)).toEqual({
      title: 'Ada needs your approval',
      body: 'Open Bridge to allow or deny it.',
    });
    expect(
      alertFor({ type: 'approval.request', payload: { kind: 'send' } }, 'Ada', background)?.title,
    ).toBe('Ada is about to send something');
    expect(alertFor({ type: 'message.complete', payload: {} }, 'Ada', background)?.title).toBe(
      'Ada finished',
    );
    expect(
      alertFor({ type: 'message.complete', payload: { error: 'x' } }, 'Ada', background)?.title,
    ).toBe('Ada stopped with an error');
    expect(alertFor({ type: 'message.delta', payload: {} }, 'Ada', background)).toBeNull();
    expect(
      alertFor({ type: 'message.complete', payload: {} }, 'Ada', { ...background, focused: true }),
    ).toBeNull();
    expect(
      alertFor({ type: 'message.complete', payload: {} }, 'Ada', { ...background, enabled: false }),
    ).toBeNull();
  });

  it('never puts the reply text in the notification', () => {
    const alert = alertFor(
      { type: 'message.complete', payload: { text: 'your bank PIN is 1234' } },
      'Ada',
      background,
    );
    expect(JSON.stringify(alert)).not.toContain('1234');
  });

  it('asks the browser for permission only when asked to', async () => {
    const requestPermission = vi.fn(async () => 'granted' as const);
    const shown: unknown[] = [];
    class FakeNotification {
      static permission: NotificationPermission = 'default';
      static requestPermission = requestPermission;
      constructor(title: string, options: NotificationOptions) {
        shown.push({ title, ...options });
      }
    }
    vi.stubGlobal('Notification', FakeNotification);
    expect(await notifyPermission(false)).toBe('prompt');
    expect(requestPermission).not.toHaveBeenCalled();
    expect(await notifyPermission(true)).toBe('granted');
    showSystemAlert({ title: 't', body: 'b' });
    expect(shown).toEqual([]); // still "default" until the browser records the answer
    FakeNotification.permission = 'granted';
    showSystemAlert({ title: 't', body: 'b' });
    expect(shown).toEqual([{ title: 't', body: 'b', tag: 'bridge-agent' }]);
    FakeNotification.permission = 'denied';
    expect(await notifyPermission(true)).toBe('denied');
  });

  it('reports unsupported where there is no notification API', async () => {
    vi.stubGlobal('Notification', undefined);
    expect(await notifyPermission(true)).toBe('unsupported');
  });
});
