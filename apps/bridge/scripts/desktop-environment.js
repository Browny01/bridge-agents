import { execFileSync } from 'node:child_process';

// Embedded terminals can outlive, or start outside, the graphical login session.
export function desktopEnvironment(
  env,
  platform,
  readSession = () =>
    JSON.parse(
      execFileSync('systemctl', ['--user', 'show-environment', '--output=json'], {
        encoding: 'utf8',
        timeout: 2000,
        stdio: ['ignore', 'pipe', 'ignore'],
      }),
    ),
) {
  const result = { ...env };
  // Respect explicit displays and SSH sessions, including forwarded X11 displays.
  if (
    platform !== 'linux' ||
    env.DISPLAY ||
    env.WAYLAND_DISPLAY ||
    env.SSH_CONNECTION ||
    env.SSH_TTY
  )
    return result;
  try {
    const session = readSession();
    for (const key of ['DISPLAY', 'WAYLAND_DISPLAY', 'XDG_RUNTIME_DIR', 'XAUTHORITY']) {
      if (!result[key] && typeof session?.[key] === 'string' && session[key])
        result[key] = session[key];
    }
  } catch {
    /* A headless host or a desktop without systemd has no session to recover. */
  }
  return result;
}
