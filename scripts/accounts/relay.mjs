import { createHash, randomUUID, randomBytes } from 'node:crypto';
import { Buffer } from 'node:buffer';
import { setTimeout, clearTimeout, setInterval, clearInterval } from 'node:timers';

const limit = 2 ** 20;
const ok = (body = {}) => ({ status: 200, body });
const fail = (status) => ({ status, body: { error: 'Relay unavailable' } });

// A registration is a live lease. Losing this process drops every lease and ticket.
export function relay(db, now = () => Date.now()) {
  const lookup = db.prepare(`SELECT account_id AS account, id, name FROM account_devices
    JOIN accounts ON credential = owner WHERE token = ? AND expires > ?`);
  const hosts = new Map();
  const tickets = new Map();
  const channels = new Map();
  function mailbox(device) {
    return { device, queue: [], bytes: 0, expires: now() + 20000 };
  }
  function poll(box) {
    if (box.wake) return fail(409);
    box.expires = now() + 20000;
    return new Promise((resolve) => {
      const timer = setTimeout(() => box.wake(), 5000);
      box.wake = (closed = false) => {
        clearTimeout(timer);
        box.wake = undefined;
        const event = box.queue.shift();
        box.bytes -= event?.data?.length ?? 0;
        resolve(closed ? fail(410) : ok({ event }));
      };
      if (box.queue.length) box.wake();
    });
  }
  function push(box, event) {
    const size = event.data?.length ?? 0;
    if (box.queue.length >= 128 || box.bytes + size > 4 * limit) return false;
    box.queue.push(event);
    box.bytes += size;
    box.wake?.();
    return true;
  }
  function close(id) {
    const channel = channels.get(id);
    if (!channel) return;
    channels.delete(id);
    channel.client.wake?.(true);
    const host = channel.host;
    host.queue = host.queue.filter((event) => event.id !== id);
    host.bytes = host.queue.reduce((n, event) => n + (event.data?.length ?? 0), 0);
    if (hosts.has(host.id) && !push(host, { type: 'close', id })) revoke(host);
  }
  function revoke(host) {
    hosts.delete(host.id);
    host.wake?.(true);
    for (const [id, c] of channels) if (c.host === host) close(id);
    for (const [key, t] of tickets) if (t.host === host) tickets.delete(key);
  }
  function sweep(stop = false) {
    const valid = (box) => !stop && box.expires > now() && lookup.get(box.device.token, now());
    for (const host of hosts.values()) if (!valid(host)) revoke(host);
    for (const [id, c] of channels) if (!valid(c.client)) close(id);
    for (const [key, t] of tickets) if (!valid(t)) tickets.delete(key);
  }
  const timer = setInterval(sweep, 5000);
  timer.unref();
  const counts = new Map();
  let window = -1;
  function limited(row) {
    const second = Math.floor(now() / 1000);
    if (second !== window) {
      counts.clear();
      window = second;
    }
    const account = counts.get(row.account) ?? 0;
    const device = counts.get(row.id) ?? 0;
    if (account >= 512 || device >= 256) return true;
    counts.set(row.account, account + 1);
    counts.set(row.id, device + 1);
    return false;
  }
  async function handle(req) {
    const secret = req.headers.authorization?.match(/^Bearer ([A-Za-z0-9+/]{43}=)$/)?.[1];
    if (!secret || req.method !== 'POST') return fail(401);
    const token = createHash('sha256').update(secret).digest('hex');
    const principal = lookup.get(token, now());
    if (!principal) return fail(401);
    if (limited(principal)) return fail(429);
    if (Number(req.headers['content-length']) > limit) return fail(413);
    let p;
    try {
      const chunks = [];
      let size = 0;
      for await (const chunk of req) {
        if ((size += chunk.length) > limit) return fail(413);
        chunks.push(chunk);
      }
      p = JSON.parse(Buffer.concat(chunks).toString());
    } catch {
      return fail(400);
    }
    if (!p || typeof p !== 'object') return fail(400);
    // Recheck after a potentially slow upload in case the device was revoked.
    const row = lookup.get(token, now());
    if (!row) return fail(401);
    const device = { ...row, token };
    const owned = [...hosts.values()].filter((h) => h.device.account === row.account);
    const host = owned.find((h) => h.id === p.host);
    if (p.action === 'list')
      return ok({
        account: row.account,
        hosts: owned.map((h) => ({
          id: h.id,
          name: h.device.name,
          current: h.device.id === row.id,
          agents: h.agents,
        })),
      });
    if (p.action === 'register') {
      if (p.version !== 2) return fail(400);
      if (
        !Array.isArray(p.names) ||
        !p.names.length ||
        p.names.length > 16 ||
        p.names.some((n) => typeof n !== 'string' || !n.trim() || n.length > 80)
      )
        return fail(400);
      const kinds = p.kinds === undefined ? p.names.map(() => 'hermes') : p.kinds;
      if (
        !Array.isArray(kinds) ||
        kinds.length !== p.names.length ||
        kinds.some((k) => !['hermes', 'native', 'openclaw'].includes(k))
      )
        return fail(400);
      for (const h of owned) if (h.device.id === row.id) revoke(h);
      const id = randomUUID();
      const agents = p.names.map((name, i) => ({ id: randomUUID(), name, kind: kinds[i] }));
      hosts.set(id, { ...mailbox(device), id, agents });
      return ok({ id, agents });
    }
    if (p.action === 'revoke' && host) {
      revoke(host);
      return ok();
    }
    if (p.action === 'listen' && host?.device.id === row.id) return poll(host);
    if (
      p.action === 'ticket' &&
      host &&
      host.device.id !== row.id &&
      host.agents.some((a) => a.id === p.agent)
    ) {
      if ([...tickets.values()].filter((t) => t.device.id === row.id).length >= 16)
        return fail(429);
      const ticket = randomBytes(32).toString('base64url');
      tickets.set(ticket, { host, agent: p.agent, device, expires: now() + 30000 });
      return ok({ ticket });
    }
    if (p.action === 'open') {
      const t = tickets.get(p.ticket);
      if (
        !t ||
        t.device.id !== row.id ||
        t.expires <= now() ||
        t.host !== host ||
        t.agent !== p.agent
      )
        return fail(403);
      tickets.delete(p.ticket);
      if ([...channels.values()].filter((c) => c.host === host).length >= 16) return fail(429);
      const id = randomUUID();
      if (!push(host, { type: 'open', id, agent: t.agent })) return fail(429);
      channels.set(id, { host, client: mailbox(device) });
      return ok({ id });
    }
    const c = channels.get(p.id);
    if (!c) return fail(410);
    const client = c.client.device.id === row.id;
    if (!client && c.host.device.id !== row.id) return fail(403);
    if (p.action === 'poll' && client) return poll(c.client);
    if (p.action === 'close') {
      close(p.id);
      return ok();
    }
    if (p.action === 'send' && typeof p.data === 'string' && /^[A-Za-z0-9+/]+=*$/.test(p.data)) {
      if (push(client ? c.host : c.client, { type: 'data', id: p.id, data: p.data })) return ok();
      close(p.id);
      return fail(429);
    }
    return fail(410);
  }
  return {
    handle,
    sweep,
    stop() {
      clearInterval(timer);
      sweep(true);
    },
  };
}
