import { relay } from './relay.mjs';
import { Buffer } from 'node:buffer';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { once } from 'node:events';
import { createHash, randomBytes } from 'node:crypto';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { accountServer } from './server.mjs';

test('isolates accounts and rejects stale revisions', async () => {
  const invite = randomBytes(32).toString('hex');
  const owner = randomBytes(32).toString('base64');
  const other = randomBytes(32).toString('base64');
  const email = 'owner@example.test';
  const server = accountServer(':memory:', invite);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const request = (method, auth, body, route = 'account') =>
    globalThis.fetch(`http://127.0.0.1:${server.address().port}/v1/${route}`, {
      headers: { Authorization: `Bearer ${auth}` },
      method,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  try {
    const refused = await request('POST', owner, { invite: 'invalid' });
    assert.equal(refused.status, 403);
    assert.equal(refused.headers.get('x-content-type-options'), 'nosniff');
    assert.equal(refused.headers.get('cache-control'), 'no-store');
    assert.match(refused.headers.get('content-security-policy'), /default-src 'none'/);
    assert.equal((await request('POST', owner, { invite, email })).status, 200);
    assert.equal((await request('GET', other)).status, 401);
    assert.equal(
      (await request('POST', other, { invite, email: ' OWNER@example.test ' })).status,
      422,
    );
    assert.equal(
      (await request('POST', other, { invite, email: 'other@example.test' })).status,
      200,
    );
    const snapshot = randomBytes(128).toString('base64');
    assert.equal((await request('PUT', owner, { revision: 0, snapshot })).status, 200);
    assert.equal((await request('PUT', owner, { revision: 0, snapshot })).status, 409);
    assert.deepEqual(await (await request('GET', owner)).json(), {
      relayAvailable: true,
      revision: 1,
      snapshot,
    });
    assert.deepEqual(await (await request('GET', other)).json(), {
      relayAvailable: true,
      revision: 0,
      snapshot: null,
    });
    const claim = randomBytes(32).toString('base64');
    assert.equal(
      (await request('POST', owner, { claim, sealed: snapshot }, 'pairing')).status,
      200,
    );
    const results = await Promise.all([
      request('POST', claim, undefined, 'pairing/claim'),
      request('POST', claim, undefined, 'pairing/claim'),
    ]);
    assert.deepEqual(results.map((response) => response.status).sort(), [200, 401]);
    assert.deepEqual(await results.find((response) => response.ok).json(), { sealed: snapshot });
  } finally {
    server.close();
    await once(server, 'close');
  }
});

test('paired sessions can be revoked without leaking the password credential', async () => {
  const key = () => randomBytes(32).toString('base64');
  const invite = key();
  const passwordKey = key();
  const server = accountServer(':memory:', invite);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const request = (method, path, auth, body) =>
    globalThis.fetch(`http://127.0.0.1:${server.address().port}/v1/${path}`, {
      headers: { Authorization: 'Bearer ' + auth },
      method,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  try {
    assert.equal(
      (await request('POST', 'account', passwordKey, { invite, email: 'device@example.test' }))
        .status,
      200,
    );
    const obsolete = key();
    const sealed = key();
    assert.equal(
      (await request('POST', 'pairing', passwordKey, { claim: obsolete, sealed })).status,
      200,
    );
    const { token: first, id: firstId } = await (
      await request('POST', 'devices/enroll', passwordKey, { name: 'Mac' })
    ).json();
    assert.equal((await request('GET', 'account', passwordKey)).status, 401);
    assert.equal((await request('POST', 'pairing/claim', obsolete)).status, 401);
    assert.equal(
      (await request('POST', 'pairing', passwordKey, { claim: obsolete, sealed })).status,
      401,
    );
    const claim = key();
    assert.equal((await request('POST', 'pairing', first, { claim, sealed })).status, 200);
    const response = await request('POST', 'pairing/claim', claim);
    const { token: second, id: secondId, sealed: received } = await response.json();
    assert.equal(received, sealed);
    assert.notEqual(first, second);
    assert.equal((await request('POST', 'pairing/claim', claim)).status, 401);
    assert.equal(
      (await request('POST', 'devices/enroll', second, { name: 'Duplicate' })).status,
      401,
    );
    const { devices } = await (await request('GET', 'devices', first)).json();
    assert.deepEqual(new Set(devices.map((device) => device.id)), new Set([firstId, secondId]));
    assert.equal(devices.find((device) => device.id === firstId).current, 1);
    assert.ok(devices.every((device) => !('token' in device)));
    const unclaimed = key();
    assert.equal(
      (await request('POST', 'pairing', second, { claim: unclaimed, sealed })).status,
      200,
    );
    assert.equal((await request('POST', 'devices/revoke', first, { id: secondId })).status, 200);
    assert.equal((await request('POST', 'pairing/claim', unclaimed)).status, 401);
    assert.equal((await request('GET', 'account', second)).status, 401);
    assert.equal(
      (await request('PUT', 'account', second, { revision: 0, snapshot: sealed })).status,
      401,
    );
    assert.equal((await request('GET', 'account', first)).status, 200);
    assert.equal((await request('POST', 'devices/revoke', first, { id: firstId })).status, 200);
    assert.equal((await request('GET', 'account', first)).status, 401);
  } finally {
    server.close();
    await once(server, 'close');
  }
});

test('email verification and password reset consume codes and revoke all old sessions', async () => {
  const key = () => randomBytes(32).toString('base64');
  const invite = key();
  const passwordKey = key();
  const updatedKey = key();
  const email = 'security@example.test';
  const mail = [];
  const server = accountServer(':memory:', invite, { sendMail: (message) => mail.push(message) });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const request = (method, path, auth, body) =>
    globalThis.fetch(`http://127.0.0.1:${server.address().port}/v1/${path}`, {
      headers: { Authorization: 'Bearer ' + auth },
      method,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  try {
    assert.equal((await request('POST', 'account', passwordKey, { invite, email })).status, 200);
    const { token: first } = await (
      await request('POST', 'devices/enroll', passwordKey, { name: 'Mac' })
    ).json();
    assert.equal((await request('POST', 'password/reset', key(), { email })).status, 200);
    const identity = async (token) =>
      (await (await request('POST', 'relay', token, { action: 'list' })).json()).account;
    const id = await identity(first);
    assert.match(id, /^[a-f0-9-]{36}$/);
    assert.equal(
      (await request('POST', 'relay', first, { action: 'register', version: 2, names: ['Hermes'] }))
        .status,
      200,
    );
    assert.equal(mail.length, 0);
    assert.equal((await request('POST', 'email/verify', first, { email })).status, 200);
    assert.equal((await request('POST', 'email/verify', first, { email })).status, 200);
    assert.equal(mail.length, 1);
    assert.equal(
      (await request('POST', 'email/verify', key(), { email, code: mail[0].code })).status,
      401,
    );
    assert.equal(
      (await request('POST', 'email/verify', first, { email, code: mail[0].code })).status,
      200,
    );
    assert.equal(
      (await request('POST', 'email/verify', first, { email, code: mail[0].code })).status,
      400,
    );
    assert.deepEqual(await (await request('GET', 'security', first)).json(), {
      emailAvailable: true,
      verified: true,
    });
    const { token: second } = await (
      await request('POST', 'devices/enroll', passwordKey, { name: 'Phone' })
    ).json();
    assert.equal(
      (await request('PUT', 'account', first, { snapshot: key(), revision: 0 })).status,
      200,
    );
    assert.equal(
      (await request('POST', 'password/reset', key(), { email: 'unknown@example.test' })).status,
      200,
    );
    assert.equal(mail.length, 1);
    assert.equal((await request('POST', 'password/reset', key(), { email })).status, 200);
    assert.equal(mail.length, 2);
    assert.equal(
      (await request('POST', 'password/reset', updatedKey, { email, code: key() })).status,
      400,
    );
    assert.equal(
      (await request('POST', 'password/reset', updatedKey, { email, code: mail[1].code })).status,
      200,
    );
    assert.equal(
      (await request('POST', 'password/reset', key(), { email, code: mail[1].code })).status,
      400,
    );
    assert.equal((await request('GET', 'account', first)).status, 401);
    assert.equal((await request('GET', 'account', second)).status, 401);
    assert.equal(
      (await request('POST', 'devices/enroll', passwordKey, { name: 'Old' })).status,
      401,
    );
    const { token: newSession } = await (
      await request('POST', 'devices/enroll', updatedKey, { name: 'Mac' })
    ).json();
    assert.equal(await identity(newSession), id);
    assert.deepEqual(
      (await (await request('POST', 'relay', newSession, { action: 'list' })).json()).hosts,
      [],
    );
    assert.deepEqual(await (await request('GET', 'account', newSession)).json(), {
      relayAvailable: true,
      revision: 2,
      snapshot: null,
    });
  } finally {
    server.close();
    await once(server, 'close');
  }
});

test('existing accounts receive distinct immutable UUIDs without losing settings', () => {
  const db = new DatabaseSync(':memory:');
  try {
    const migrate = (name) =>
      db.exec(
        readFileSync(new URL('./cloudflare/migrations/' + name + '.sql', import.meta.url), 'utf8'),
      );
    migrate('0001_accounts');
    db.exec(
      "INSERT INTO accounts(credential,revision,snapshot) VALUES ('a',2,'sealed'),('b',0,NULL)",
    );
    migrate('0005_account_id');
    const rows = db.prepare('SELECT * FROM accounts ORDER BY credential').all();
    for (const row of rows)
      assert.match(
        row.account_id,
        /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/,
      );
    assert.notEqual(rows[0].account_id, rows[1].account_id);
    assert.equal(rows[0].snapshot, 'sealed');
    assert.equal(rows[0].revision, 2);
    assert.throws(() => db.exec("UPDATE accounts SET account_id='replace'"), /immutable/);
  } finally {
    db.close();
  }
});

test('relay authenticates before reading bodies and isolates device and account quotas', async () => {
  const tokens = Array.from({ length: 4 }, () => randomBytes(32).toString('base64'));
  const devices = new Map(
    tokens.map((token, i) => [
      createHash('sha256').update(token).digest('hex'),
      { account: i < 3 ? 'one' : 'two', id: 'device' + i },
    ]),
  );
  let time = 0;
  const hub = relay({ prepare: () => ({ get: (token) => devices.get(token) }) }, () => time);
  let reads = 0;
  const send = (token) =>
    hub.handle({
      headers: { authorization: 'Bearer ' + token },
      method: 'POST',
      async *[Symbol.asyncIterator]() {
        reads++;
        yield Buffer.from('{"action":"list"}');
      },
    });
  try {
    for (let i = 0; i < 300; i++)
      assert.equal((await send(randomBytes(32).toString('base64'))).status, 401);
    assert.equal(reads, 0);
    for (const token of tokens.slice(0, 2)) {
      for (let i = 0; i < 256; i++) assert.equal((await send(token)).status, 200);
      assert.equal((await send(token)).status, 429);
    }
    assert.equal((await send(tokens[2])).status, 429);
    assert.equal(reads, 512);
    assert.equal((await send(tokens[3])).status, 200);
    time = 1000;
    assert.equal((await send(tokens[0])).status, 200);
  } finally {
    hub.stop();
  }
});
