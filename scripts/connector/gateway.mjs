import { Buffer } from 'node:buffer';
import { URL } from 'node:url';
import process from 'node:process';
import console from 'node:console';
import { timingSafeEqual } from 'node:crypto';
import { readFileSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import { homedir } from 'node:os';
import { join } from 'node:path';

const {
  BRIDGE_TAILNET_LOGIN: login,
  BRIDGE_CONNECTOR_DETAILS: details,
  BRIDGE_CONNECTOR_PORT: port,
  BRIDGE_CONNECTOR_TLS_CERT: cert,
  BRIDGE_CONNECTOR_TLS_KEY: key,
} = process.env;
const token = Buffer.from(readFileSync(details, 'utf8').split('Session token: ')[1].trim());
const home = join(homedir(), '.hermes');
if (Boolean(cert) !== Boolean(key) || (!cert && !login) || token.length !== 64)
  throw new Error('Invalid gateway configuration');
const tls =
  cert && key
    ? { cert: readFileSync(cert), key: readFileSync(key), minVersion: 'TLSv1.2' }
    : undefined;

function matches(value) {
  const candidate = Buffer.from(typeof value === 'string' ? value : '');
  return candidate.length === token.length && timingSafeEqual(candidate, token);
}

function allowedDevice(req) {
  return (
    !req.headers.origin &&
    (tls ? req.socket.encrypted === true : req.headers['tailscale-user-login'] === login)
  );
}

function control(verb, params = {}) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection(join(home, 'gateway.sock'));
    let data = '';
    socket.setEncoding('utf8');
    socket.setTimeout(5000, () => socket.destroy(new Error('Control request timed out')));
    socket.on('error', reject);
    socket.on('end', () => reject(new Error('Incomplete control response')));
    socket.on('connect', () =>
      socket.write(JSON.stringify({ protocol: 1, id: 1, verb, params }) + '\n'),
    );
    socket.on('data', (chunk) => {
      data += chunk;
      if (data.length > 65536) return socket.destroy(new Error('Oversized control response'));
      if (!data.includes('\n')) return;
      socket.destroy();
      try {
        const reply = JSON.parse(data.split('\n')[0]);
        if (!reply.ok) throw new Error('Hermes refused control request');
        resolve(reply.result);
      } catch (error) {
        reject(error);
      }
    });
  });
}

async function upstream(purpose, profile = 'default') {
  const identity = await control('identify');
  const origin = new URL(identity.api_origin);
  if (
    origin.protocol !== 'http:' ||
    origin.hostname !== '127.0.0.1' ||
    origin.username ||
    origin.password
  ) {
    throw new Error('Expected a loopback Hermes listener');
  }
  if (!purpose) return { origin };
  const { ticket } = await control('session-ticket', {
    instance_id: identity.instance_id,
    profile_id: profile === 'default' ? home : join(home, 'profiles', profile),
    purpose,
    scope: purpose === 'interactive' ? 'host' : 'profile',
  });
  if (typeof ticket !== 'string' || !/^[A-Za-z0-9._~-]+$/.test(ticket))
    throw new Error('Invalid Hermes grant');
  return { origin, ticket };
}

function permitted(path, method) {
  if (
    method === 'GET' &&
    ['/api/fs/read-data-url', '/api/fs/read-text', '/api/memory', '/api/logs'].includes(path)
  )
    return true;
  if (path === '/api/memory/provider') return method === 'PUT';
  if (path === '/api/fs/write-text') return method === 'POST';
  if (path === '/api/cron/jobs') return ['GET', 'POST'].includes(method);
  const match = path.match(
    /^\/api\/cron\/jobs\/[A-Za-z0-9_-]{1,128}(?:\/(runs|pause|resume|trigger|cancel))?$/,
  );
  if (!match) return false;
  if (!match[1]) return ['GET', 'PUT', 'DELETE'].includes(method);
  return method === (match[1] === 'runs' ? 'GET' : 'POST');
}

function parseTarget(req) {
  if (!req.url?.startsWith('/') || req.url.startsWith('//') || req.url.includes('\\'))
    throw new Error('Invalid request target');
  return new URL(req.url, 'http://localhost');
}

async function serve(req, res) {
  try {
    if (!allowedDevice(req) || !matches(req.headers['x-hermes-session-token'])) {
      res.writeHead(403).end();
      return;
    }
    const url = parseTarget(req);
    if (!permitted(url.pathname, req.method)) {
      res.writeHead(404).end();
      return;
    }
    const profiles = url.searchParams.getAll('profile');
    const profile = profiles[0] ?? 'default';
    if (profiles.length > 1 || !/^[A-Za-z0-9_-]{1,128}$/.test(profile)) {
      res.writeHead(400).end();
      return;
    }
    let body;
    if (req.method === 'POST' || req.method === 'PUT') {
      const chunks = [];
      let size = 0;
      for await (const chunk of req) {
        size += chunk.length;
        if (size > 1024 * 1024) {
          res.writeHead(413).end();
          return;
        }
        chunks.push(chunk);
      }
      body = Buffer.concat(chunks).toString();
      if (url.pathname === '/api/fs/write-text') {
        const target = JSON.parse(body)?.path;
        if (
          typeof target !== 'string' ||
          target.includes('..') ||
          !/\/memories\/(MEMORY|USER)\.md$/.test(target)
        ) {
          res.writeHead(403).end();
          return;
        }
      }
    }
    const { origin, ticket } = await upstream('native-http', profile);
    origin.pathname = url.pathname;
    origin.search = url.search;
    const response = await globalThis.fetch(origin, {
      method: req.method,
      body,
      redirect: 'error',
      signal: globalThis.AbortSignal.timeout(60000),
      headers: { 'X-Hermes-Gateway-Ticket': ticket, 'Content-Type': 'application/json' },
    });
    const chunks = [];
    let size = 0;
    for await (const chunk of response.body ?? []) {
      size += chunk.length;
      if (size > 24 * 1024 * 1024) throw new Error('Oversized Hermes response');
      chunks.push(chunk);
    }
    res.writeHead(response.status, {
      'Content-Type': 'application/json',
      'Cache-Control': 'no-store',
    });
    res.end(Buffer.concat(chunks));
  } catch {
    if (!res.headersSent) res.writeHead(502);
    res.end();
  }
}
const server = tls ? https.createServer(tls, serve) : http.createServer(serve);
server.requestTimeout = 15000;

server.on('upgrade', async (req, client, head) => {
  client.on('error', () => client.destroy());
  const refuse = (status = '403 Forbidden') =>
    client.end('HTTP/1.1 ' + status + '\r\nConnection: close\r\nContent-Length: 0\r\n\r\n');
  try {
    if (
      !allowedDevice(req) ||
      req.method !== 'GET' ||
      req.headers.upgrade?.toLowerCase() !== 'websocket'
    )
      return refuse();
    if (
      !/^[A-Za-z0-9+/]{22}==$/.test(req.headers['sec-websocket-key'] ?? '') ||
      req.headers['sec-websocket-version'] !== '13'
    )
      return refuse();
    const url = parseTarget(req);
    const interactive = url.pathname === '/api/ws';
    const displayTicket = url.searchParams.get('display_ticket');
    if (
      interactive
        ? !matches(url.searchParams.get('token'))
        : url.pathname !== '/api/display/ws' || !displayTicket || displayTicket.length > 4096
    )
      return refuse();
    const { origin, ticket } = await upstream(interactive ? 'interactive' : null);
    origin.pathname = url.pathname;
    if (!interactive) origin.searchParams.set('display_ticket', displayTicket);
    const request = http.request(origin, {
      headers: {
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Key': req.headers['sec-websocket-key'],
        'Sec-WebSocket-Version': '13',
        ...(interactive
          ? { 'Sec-WebSocket-Protocol': 'hermes-gateway-v1, hermes-gateway-ticket.' + ticket }
          : {}),
      },
    });
    request.setTimeout(10000, () => request.destroy());
    request.on('error', () => refuse('502 Bad Gateway'));
    request.on('response', (response) => {
      response.resume();
      refuse(response.statusCode === 403 ? '403 Forbidden' : '502 Bad Gateway');
    });
    client.once('close', () => request.destroy());
    request.on('upgrade', (response, socket, upstreamHead) => {
      if (
        client.destroyed ||
        (interactive && response.headers['sec-websocket-protocol'] !== 'hermes-gateway-v1')
      ) {
        socket.destroy();
        return refuse('502 Bad Gateway');
      }
      socket.on('error', () => client.destroy());
      socket.once('close', () => client.destroy());
      client.once('close', () => socket.destroy());
      client.write(
        'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ' +
          response.headers['sec-websocket-accept'] +
          '\r\n\r\n',
      );
      if (upstreamHead.length) client.write(upstreamHead);
      if (head.length) socket.write(head);
      client.pipe(socket).pipe(client);
    });
    request.end();
  } catch {
    refuse('502 Bad Gateway');
  }
});

if (process.argv.includes('--check')) {
  await upstream();
  console.log('Hermes native gateway is reachable.');
} else {
  await upstream();
  server.listen(Number(port), '127.0.0.1');
}
