import process from 'node:process';
import { desktopEnvironment } from './desktop-environment.js';

if (process.platform === 'linux' && process.argv[2] === 'dev') {
  const env = desktopEnvironment(process.env, process.platform);
  if (!env.DISPLAY && !env.WAYLAND_DISPLAY) {
    process.stderr.write(
      'Bridge needs a graphical desktop session. Run this command in a desktop terminal, or provide DISPLAY / WAYLAND_DISPLAY for your session. For a browser-only preview, use npm run dev.\n',
    );
    process.exit(1);
  }
  if (!process.env.DISPLAY && !process.env.WAYLAND_DISPLAY)
    process.stderr.write('Bridge: using display settings from your graphical user session.\n');
  Object.assign(process.env, env);
}
// Keep Tauri argument parsing, exit codes, and native process cleanup unchanged.
await import('@tauri-apps/cli/tauri.js');
