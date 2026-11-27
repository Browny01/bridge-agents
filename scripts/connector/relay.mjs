import { spawn, execFileSync } from 'node:child_process';
import { fileURLToPath, URL } from 'node:url';
import process from 'node:process';
import console from 'node:console';
import { connectionDetails } from './details.mjs';

const [destination, publicOrigin, cert, key, localPort = '9146', bind = '0.0.0.0'] =
  process.argv.slice(2);
if (
  !destination ||
  !/^[A-Za-z0-9][A-Za-z0-9_.@-]{0,200}$/.test(destination) ||
  !publicOrigin ||
  !cert ||
  !key ||
  !['0.0.0.0', '127.0.0.1'].includes(bind) ||
  !/^\d{1,5}$/.test(localPort) ||
  Number(localPort) < 1024 ||
  Number(localPort) > 65535
) {
  throw new Error(
    'Usage: node scripts/connector/relay.mjs <ssh-alias> <https-origin:port> <cert.pem> <key.pem> [local-port] [relay-bind-ip]',
  );
}
const endpoint = new URL(publicOrigin);
if (
  endpoint.protocol !== 'https:' ||
  endpoint.href !== endpoint.origin + '/' ||
  Number(endpoint.port) < 1024 ||
  Number(endpoint.port) > 65535
)
  throw new Error('Use an HTTPS origin with an explicit unprivileged relay port.');

const details = connectionDetails(endpoint.origin);
const gateway = fileURLToPath(new URL('./gateway.mjs', import.meta.url));
const env = {
  ...process.env,
  BRIDGE_CONNECTOR_DETAILS: details,
  BRIDGE_CONNECTOR_PORT: localPort,
  BRIDGE_CONNECTOR_TLS_CERT: cert,
  BRIDGE_CONNECTOR_TLS_KEY: key,
};
execFileSync(process.execPath, [gateway, '--check'], { env, stdio: 'inherit' });
const service = spawn(process.execPath, [gateway], { env, stdio: 'inherit' });
const tunnel = spawn(
  'ssh',
  [
    ...(process.env.BRIDGE_RELAY_SSH_CONFIG ? ['-F', process.env.BRIDGE_RELAY_SSH_CONFIG] : []),
    '-NT',
    '-o',
    'BatchMode=yes',
    '-o',
    'StrictHostKeyChecking=yes',
    '-o',
    'ExitOnForwardFailure=yes',
    '-o',
    'ServerAliveInterval=30',
    '-o',
    'ServerAliveCountMax=3',
    '-R',
    `${bind}:${endpoint.port}:127.0.0.1:${localPort}`,
    destination,
  ],
  { stdio: 'inherit' },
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
  `Relay connection details are in ${details}. Keep this process running while connected.`,
);
