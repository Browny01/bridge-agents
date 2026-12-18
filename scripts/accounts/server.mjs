import { relay } from './relay.mjs';
import { createServer } from 'node:http';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { accountAPI } from './api.mjs';
import { queries } from './sql.mjs';

export function accountServer(
  path,
  invitation,
  { registrationLimit = 25, behindCloudflare = false, sendMail } = {},
) {
  const db = new DatabaseSync(path);
  db.exec('PRAGMA foreign_keys = ON');
  db.exec(
    readFileSync(new URL('./cloudflare/migrations/0001_accounts.sql', import.meta.url), 'utf8'),
  );
  if (
    !db
      .prepare('PRAGMA table_info(accounts)')
      .all()
      .some((column) => column.name === 'email_hash')
  )
    db.exec(
      readFileSync(
        new URL('./cloudflare/migrations/0002_account_email.sql', import.meta.url),
        'utf8',
      ),
    );
  if (
    !db
      .prepare('PRAGMA table_info(accounts)')
      .all()
      .some((column) => column.name === 'device_required')
  )
    db.exec(
      readFileSync(
        new URL('./cloudflare/migrations/0003_account_devices.sql', import.meta.url),
        'utf8',
      ),
    );
  if (
    !db
      .prepare('PRAGMA table_info(accounts)')
      .all()
      .some((column) => column.name === 'email_verified')
  )
    db.exec(
      readFileSync(
        new URL('./cloudflare/migrations/0004_account_email_security.sql', import.meta.url),
        'utf8',
      ),
    );
  if (
    !db
      .prepare('PRAGMA table_info(accounts)')
      .all()
      .some((c) => c.name === 'account_id')
  )
    db.exec(
      'BEGIN;' +
        readFileSync(
          new URL('./cloudflare/migrations/0005_account_id.sql', import.meta.url),
          'utf8',
        ) +
        'COMMIT;',
    );
  const hub = relay(db);
  const statements = Object.fromEntries(
    Object.entries(queries).map(([name, sql]) => [name, db.prepare(sql)]),
  );
  const api = accountAPI(
    {
      create: (...args) => statements.create.run(...args),
      emailOwner: (...args) => statements.emailOwner.get(...args),
      owner: (...args) => statements.owner.get(...args),
      enroll: (...args) => statements.enroll.get(...args),
      list: (...args) => statements.list.all(...args),
      revoke: (...args) => statements.revoke.get(...args),
      security: (...args) => statements.security.get(...args),
      emailCode: (...args) => statements.emailCode.get(...args),
      clearEmailCode: (...args) => statements.clearEmailCode.run(...args),
      verifyEmail: (...args) => statements.verifyEmail.get(...args),
      resetPassword: (...args) => statements.resetPassword.get(...args),
      prune: (...args) => statements.prune.run(...args),
      lookup: (...args) => {
        const row = statements.lookup.get(...args);
        return row && { ...row, relayAvailable: true };
      },
      update: (...args) => statements.update.run(...args).changes === 1,
      issue: (owner, claim, sealed, expires, now) => {
        statements.expire.run(now);
        return statements.issue.get(owner, claim, sealed, expires, now);
      },
      redeem: (...args) => statements.redeem.get(...args),
    },
    invitation,
    registrationLimit,
    sendMail,
  );
  const attempts = new Map();
  let windowStart = 0;
  let total = 0;
  function limited(req) {
    const minute = Math.floor(Date.now() / 60000);
    if (minute !== windowStart) {
      attempts.clear();
      total = 0;
      windowStart = minute;
    }
    if (++total > 1200) return true;
    const ip = behindCloudflare ? req.headers['cf-connecting-ip'] : req.socket.remoteAddress;
    const bucket = `${req.method === 'POST' ? 'create' : 'sync'}:${ip ?? 'unknown'}`;
    const count = (attempts.get(bucket) ?? 0) + 1;
    attempts.set(bucket, count);
    return count > (req.method === 'POST' ? 30 : 180);
  }
  let relayWindow = 0;
  let relayCount = 0;
  function limitedRelay() {
    const second = Math.floor(Date.now() / 1000);
    if (second !== relayWindow) {
      relayWindow = second;
      relayCount = 0;
    }
    return ++relayCount > 256;
  }
  const server = createServer(async (req, res) => {
    const result =
      req.url === '/v1/relay'
        ? limitedRelay()
          ? { status: 429, body: { error: 'Relay busy' } }
          : await hub
              .handle(req)
              .catch(() => ({ status: 503, body: { error: 'Relay unavailable' } }))
        : await api({
            path: req.url,
            method: req.method,
            authorization: req.headers.authorization,
            limited: () => limited(req),
            body: req,
          });
    if (result.status === 200 && ['/v1/devices/revoke', '/v1/password/reset'].includes(req.url))
      hub.sweep();
    res.writeHead(result.status, {
      'Content-Type': 'application/json',
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
      'Referrer-Policy': 'no-referrer',
      'Content-Security-Policy': "default-src 'none'; frame-ancestors 'none'",
    });
    res.end(JSON.stringify(result.body));
  });
  server.requestTimeout = 15000;
  server.on('close', () => {
    hub.stop();
    db.close();
  });
  return server;
}
