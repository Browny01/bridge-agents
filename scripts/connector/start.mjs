import process from 'node:process';
import console from 'node:console';
import { randomBytes } from 'node:crypto';
import { spawn, execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, URL } from 'node:url';

const [publicPort = '10443', localPort = '9143'] = process.argv.slice(2);
for (const port of [publicPort, localPort]) {
  if (!/^\d{1,5}$/.test(port) || Number(port) < 1024 || Number(port) > 65535)
    throw new Error('Use port numbers between 1024 and 65535.');
}
if (Number(publicPort) === Number(localPort))
  throw new Error('Choose different HTTPS and local ports.');
const tls = process.env.BRIDGE_TAILSCALE_BIN || 'tailscale';
const cli = (args) => execFileSync(tls, args, { encoding: 'utf8' });
const status = JSON.parse(cli(['status', '--json']));
const host = status.Self?.DNSName?.replace(/\.$/, '');
const login = status.User?.[String(status.Self?.UserID)]?.LoginName;
if (status.BackendState !== 'Running' || !host || !login)
  throw new Error('Connect Tailscale and enable MagicDNS before starting Bridge Connector.');
const serve = JSON.parse(cli(['serve', 'status', '--json']));
if (
  serve?.TCP?.[Number(publicPort)] ||
  Object.values(serve?.Foreground ?? {}).some((config) => config.TCP?.[Number(publicPort)])
)
  throw new Error(
    'This HTTPS port is already configured in Tailscale Serve. Pick a different port.',
  );

const directory = join(homedir(), '.local', 'share', 'bridge-connector');
mkdirSync(directory, { recursive: true, mode: 0o700 });
const details = join(directory, `connection-${Number(publicPort)}.txt`);
const origin = `https://${host}:${Number(publicPort)}`;
try {
  writeFileSync(
    details,
    `Gateway origin: ${origin}\nSession token: ${randomBytes(32).toString('hex')}\n`,
    {
      flag: 'wx',
      mode: 0o600,
    },
  );
} catch (error) {
  if (error.code !== 'EEXIST') throw error;
  if (!readFileSync(details, 'utf8').startsWith(`Gateway origin: ${origin}\n`))
    throw new Error(
      `This device's hostname changed. Move the old connection file aside and rerun. ${details}`,
    );
}
const gateway = fileURLToPath(new URL('./gateway.mjs', import.meta.url));
const env = {
  ...process.env,
  BRIDGE_TAILNET_LOGIN: login,
  BRIDGE_CONNECTOR_DETAILS: details,
  BRIDGE_CONNECTOR_PORT: localPort,
};
execFileSync(process.execPath, [gateway, '--check'], { env, stdio: 'inherit' });
const service = spawn(process.execPath, [gateway], { env, stdio: 'inherit' });
const tunnel = spawn(
  tls,
  ['serve', `--https=${Number(publicPort)}`, `http://127.0.0.1:${Number(localPort)}`],
  {
    stdio: 'inherit',
  },
);
let stopping = false;
function stop(code) {
  if (stopping) return;
  stopping = true;
  service.kill();
  tunnel.kill();
  process.exitCode = code;
}
for (const child of [service, tunnel]) {
  child.on('exit', (code) => stop(code ?? 1));
  child.on('error', (error) => {
    console.error(error.message);
    stop(1);
  });
}
process.on('SIGINT', () => stop(0));
process.on('SIGTERM', () => stop(0));
console.log(
  `Connection details are stored in ${details}. Keep this process running while using Bridge remotely.`,
);
