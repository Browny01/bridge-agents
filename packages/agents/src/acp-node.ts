import { spawn } from 'node:child_process';
import type { AcpTransport } from './acp';

/**
 * Node child-process transport for tests and the opt-in live test only. The desktop app launches
 * agents through the scoped `acp_spawn` Tauri command instead; this file is not exported.
 */
export function nodeAcpTransport(
  command: string,
  args: string[],
  options: { cwd?: string; env?: Record<string, string> } = {},
) {
  const sent: string[] = [];
  const child = spawn(command, args, {
    cwd: options.cwd,
    env: { ...process.env, ...options.env },
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  let out = '';
  let err = '';
  const transport: AcpTransport = {
    onLine: null,
    onExit: null,
    async send(line) {
      sent.push(line);
      child.stdin.write(line + '\n');
    },
    close() {
      child.kill();
    },
  };
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (data: string) => {
    out += data;
    let i;
    while ((i = out.indexOf('\n')) >= 0) {
      const line = out.slice(0, i);
      out = out.slice(i + 1);
      if (line.trim()) transport.onLine?.(line);
    }
  });
  child.stderr.setEncoding('utf8');
  child.stderr.on('data', (data: string) => (err = (err + data).slice(-4096)));
  child.on('exit', (code) => transport.onExit?.({ code, stderr: err }));
  child.stdin.on('error', () => {});
  return { transport, sent, child };
}
