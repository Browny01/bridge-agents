import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHmac, randomBytes } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { once } from 'node:events';
import { accountServer } from './server.mjs';
import { reserve, seconds, usageFor } from './plans.mjs';
import { billingAPI } from './billing.mjs';
import { stripeClient } from './stripe.mjs';

test('test keys only, including restricted keys', () => {
  for (const prefix of ['sk_live_', 'rk_live_', ''])
    assert.throws(() => stripeClient(prefix + 'example'));
});

test('missing configuration disables only billing', async () => {
  const billing = billingAPI(() => ({ account_id: 'a' }), {});
  const response = await billing({ path: '/v1/billing', method: 'GET' });
  assert.equal(response.status, 503);
  assert.equal(response.body.error, 'Billing not configured');
});

test('device billing, signed lifecycle and delayed deliveries', async (t) => {
  const invite = randomBytes(32).toString('hex');
  const secret = randomBytes(32).toString('hex');
  const env = {
    STRIPE_SECRET_KEY: 'sk_test_' + secret,
    STRIPE_WEBHOOK_SECRET: secret,
    STRIPE_PRICE_STARTER: 'p1',
    STRIPE_PRICE_PRO: 'p2',
    STRIPE_PRICE_MAX: 'p3',
    BILLING_SUCCESS_URL: 'https://example.test/ok',
    BILLING_CANCEL_URL: 'https://example.test/cancel',
    BILLING_PORTAL_RETURN_URL: 'https://example.test/back',
  };
  const now = seconds();
  const item = {
    price: { id: 'p1' },
    current_period_start: now - 100,
    current_period_end: now + 100,
  };
  const sub = { id: 'sub_1', customer: 'cus_1', status: 'trialing', items: { data: [item] } };
  const calls = [];
  const stripeFetch = async (url, options) => {
    const path = new URL(url).pathname.slice(4);
    calls.push([path, options.body]);
    return globalThis.Response.json(
      path === 'customers'
        ? { id: sub.customer }
        : path === 'subscriptions'
          ? { data: [] }
          : path === 'subscriptions/sub_1'
            ? sub
            : { url: 'https://checkout.stripe.com/test' },
    );
  };
  const server = accountServer(':memory:', invite, { env, stripeFetch });
  t.after(() => server.close());
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  let token = randomBytes(32).toString('base64');
  const request = (path = 'billing', body, signature) =>
    globalThis.fetch('http://127.0.0.1:' + server.address().port + '/v1/' + path, {
      method: body ? 'POST' : 'GET',
      headers: signature ? { 'Stripe-Signature': signature } : { Authorization: 'Bearer ' + token },
      body: JSON.stringify(body),
    });
  assert.equal((await request()).status, 401);
  await request('account', { email: 'billing@example.test', invite });
  token = (await (await request('devices/enroll', { name: 'test' })).json()).token;
  const summary = async () => (await request()).json();
  assert.equal((await summary()).plan, 'free');
  const checkout = () => request('billing/checkout', { plan: 'starter' });
  assert.equal((await checkout()).status, 200);
  const fields = calls.at(-1)[1];
  assert.equal(fields.get('customer'), sub.customer);
  assert.equal(fields.get('line_items[0][price]'), 'p1');
  assert.ok(fields.get('client_reference_id'));
  assert.equal(fields.has('automatic_tax'), false);
  assert.equal(fields.has('payment_method_types'), false);
  assert.equal((await request('billing/checkout', { plan: 'max' })).status, 409);
  let count = 0;
  const send = (type, id = 'evt_' + ++count, time = now, key = secret) => {
    const object = type.startsWith('customer.')
      ? sub
      : { customer: sub.customer, subscription: sub.id };
    const body = { type, id, data: { object } };
    const sig = createHmac('sha256', key)
      .update(time + '.' + JSON.stringify(body))
      .digest('hex');
    return request('billing/webhook', body, 't=' + time + ',v1=' + sig);
  };
  const completed = 'checkout.session.completed';
  assert.equal((await send(completed, 'bad', now, 'wrong')).status, 400);
  assert.equal((await send(completed, 'old', now - 400)).status, 400);
  assert.equal((await send(completed, 'evt')).status, 200);
  const before = calls.length;
  assert.equal((await send(completed, 'evt')).status, 200);
  assert.equal(calls.length, before);
  assert.equal((await summary()).plan, 'starter');
  assert.equal((await checkout()).status, 409);
  assert.equal((await request('billing/portal', {})).status, 200);
  sub.status = 'active';
  item.price.id = 'p2';
  await send('customer.subscription.updated');
  assert.equal((await summary()).plan, 'pro');
  item.price.id = 'p1';
  await send('customer.subscription.updated');
  assert.equal((await summary()).plan, 'pro');
  sub.status = 'past_due';
  await send('invoice.payment_failed');
  assert.equal((await summary()).plan, 'free');
  sub.status = 'active';
  await send('invoice.paid');
  assert.equal((await summary()).plan, 'pro');
  t.mock.timers.enable({ apis: ['Date'], now: (now + 100) * 1000 });
  assert.equal((await summary()).status, 'expired');
  item.current_period_start = now + 100;
  item.current_period_end = now + 200;
  await send('invoice.paid');
  assert.equal((await summary()).plan, 'starter');
  sub.status = 'unpaid';
  await send('customer.subscription.updated');
  assert.equal((await summary()).plan, 'free');
  sub.status = 'canceled';
  await send('customer.subscription.deleted');
  await send('invoice.paid');
  assert.equal((await summary()).plan, 'free');
});

test('shared reservations enforce each dimension and reset only metered usage', async () => {
  const db = new DatabaseSync(':memory:');
  db.exec(
    "CREATE TABLE accounts(account_id TEXT PRIMARY KEY); INSERT INTO accounts VALUES ('a'),('b')",
  );
  db.exec(
    readFileSync(new URL('./cloudflare/migrations/0006_billing.sql', import.meta.url), 'utf8'),
  );
  db.exec(
    "INSERT INTO subscriptions(account_id,plan,status,period_start,period_end) VALUES('a','pro','active',10,20)",
  );
  const first = (sql, ...args) => db.prepare(sql).get(...args);
  assert.equal(await reserve(first, 'b', { agents: 1 }, 11), false);
  const add = (delta) => reserve(first, 'a', delta, 11);
  assert.equal(
    await add({ agents: 1, awake: 1, storage: 3e9, compute: 540000, egress: 3e9 }),
    true,
  );
  assert.equal(
    await add({ agents: 1, awake: 1, storage: 2e9, compute: 540000, egress: 2e9 }),
    true,
  );
  for (const delta of [
    { agents: 2 },
    { awake: 1, agents: 1 },
    { compute: 1 },
    { egress: 1 },
    { storage: 1 },
    { compute: -1 },
  ])
    assert.equal(await add(delta), false);
  assert.deepEqual(await Promise.all([add({ agents: 1 }), add({ agents: 1 })]), [true, false]);
  assert.equal(await reserve(first, 'a', { agents: 1 }, 20), false);
  db.exec('UPDATE subscriptions SET period_start=20,period_end=30,version=version+1');
  assert.deepEqual(await usageFor(first, 'a', 20), {
    agents: 3,
    awake: 2,
    compute: 0,
    storage: 5e9,
    egress: 0,
  });
  assert.equal(await reserve(first, 'a', { compute: 1 }, 21), true);
  assert.equal(await reserve(first, 'a', { awake: -1, agents: -1 }, 31), true);
  db.close();
});
