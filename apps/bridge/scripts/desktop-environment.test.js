import { expect, test, vi } from 'vitest';
import { desktopEnvironment } from './desktop-environment.js';

test('recovers only display settings and preserves existing environment', () => {
  const original = { XDG_RUNTIME_DIR: '/run/user/1000', KEEP: 'existing' };
  const result = desktopEnvironment(original, 'linux', () => ({
    WAYLAND_DISPLAY: 'wayland-1',
    DISPLAY: ':0',
    XDG_RUNTIME_DIR: '/other',
    XAUTHORITY: '/session/authority',
    GDK_BACKEND: 'bad-backend',
    SECRET: 'not-imported',
  }));
  expect(result).toEqual({
    ...original,
    WAYLAND_DISPLAY: 'wayland-1',
    DISPLAY: ':0',
    XAUTHORITY: '/session/authority',
  });
  expect(original).toEqual({ XDG_RUNTIME_DIR: '/run/user/1000', KEEP: 'existing' });
});

test.each([
  ['linux', { DISPLAY: ':99' }],
  ['linux', { WAYLAND_DISPLAY: 'custom' }],
  ['linux', { SSH_CONNECTION: 'remote' }],
  ['linux', { SSH_TTY: '/dev/pts/1' }],
  ['darwin', {}],
  ['win32', {}],
])('leaves explicitly selected or nonlocal sessions alone: %s %j', (platform, env) => {
  const readSession = vi.fn(() => ({ DISPLAY: ':0' }));
  expect(desktopEnvironment(env, platform, readSession)).toEqual(env);
  expect(readSession).not.toHaveBeenCalled();
});

test('handles unavailable and malformed session environments', () => {
  expect(
    desktopEnvironment({}, 'linux', () => {
      throw new Error('no systemd');
    }),
  ).toEqual({});
  expect(desktopEnvironment({}, 'linux', () => null)).toEqual({});
  expect(desktopEnvironment({}, 'linux', () => ({ DISPLAY: 42, WAYLAND_DISPLAY: '' }))).toEqual({});
});
