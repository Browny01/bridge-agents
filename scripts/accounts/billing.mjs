import { Buffer } from 'node:buffer';
import { webcrypto } from 'node:crypto';
import { plans, paid, seconds, entitlement, usageFor } from './plans.mjs';
import { stripeClient, testKey } from './stripe.mjs';

const ok = (body) => ({ status: 200, body });
const error = (status, message) => ({ status, body: { error: message } });
const conflict = () => error(409, 'Refresh billing or manage your existing subscription.');
const available = (row) => !row || ['none', 'canceled', 'incomplete_expired'].includes(row.status);
const events = [
  'checkout.session.completed',
  'customer.subscription.created',
  'customer.subscription.updated',
  'customer.subscription.deleted',
  'invoice.paid',
  'invoice.payment_failed',
];

async function verified(body, header, secret) {
  const parts = header?.split(',').map((x) => x.trim()) ?? [];
  const t = parts.find((x) => x.startsWith('t='))?.slice(2);
  if (!/^\d+$/.test(t) || Math.abs(seconds() - Number(t)) > 300) return;
  const chunks = [Buffer.from(t + '.')];
  let size = 0;
  for await (const chunk of body) {
    size += chunk.length;
    if (size > 1048576) return;
    chunks.push(chunk);
  }
  const bytes = Buffer.concat(chunks);
  const key = await webcrypto.subtle.importKey(
    'raw',
    Buffer.from(secret),
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['verify'],
  );
  for (const part of parts) {
    if (
      /^v1=[a-f0-9]{64}$/.test(part) &&
      (await webcrypto.subtle.verify('HMAC', key, Buffer.from(part.slice(3), 'hex'), bytes))
    )
      return JSON.parse(bytes.subarray(t.length + 1).toString());
  }
}

async function sync(first, stripe, prices, event) {
  const obj = event.data.object;
  const subscription = event.type.startsWith('customer.subscription.')
    ? obj.id
    : (obj.subscription ?? obj.parent?.subscription_details?.subscription);
  if (!subscription || !obj.customer) return;
  const row = await first(
    'SELECT * FROM subscriptions WHERE subscription=? OR customer=? ORDER BY subscription=? DESC LIMIT 1',
    subscription,
    obj.customer,
    subscription,
  );
  if (row && row.customer !== obj.customer) return;
  if (row?.subscription && row.subscription !== subscription && !available(row)) return;
  // A late invoice for a terminated subscription must not release a newer
  // checkout lock. Stripe cannot reactivate either terminal status.
  if (row?.subscription === subscription && available(row)) return;
  // Retrieve the current snapshot even for invoice events. An old invoice
  // must never grant access after cancellation or a subsequent plan change.
  const sub = await stripe('subscriptions/' + encodeURIComponent(subscription));
  if (sub.customer !== obj.customer || sub.id !== subscription) throw new Error();
  const id =
    row?.account_id ??
    sub.metadata?.account_id ??
    obj.client_reference_id ??
    obj.metadata?.account_id;
  if (!id) return;
  if (!row) {
    const linked = await first(
      `INSERT OR IGNORE INTO subscriptions(account_id,customer)
 SELECT account_id,? FROM accounts WHERE account_id=? RETURNING account_id`,
      obj.customer,
      id,
    );
    if (!linked) {
      // Another event may have established the link while Stripe responded.
      if (await first('SELECT account_id FROM subscriptions WHERE customer=?', obj.customer))
        throw new Error();
      return;
    }
  }
  if (row?.subscription && row.subscription !== subscription && sub.status === 'canceled') return;
  const item = sub.items.data[0];
  const price = sub.items.data.length === 1 ? item.price.id : null;
  const start = item?.current_period_start ?? sub.current_period_start;
  const end = item?.current_period_end ?? sub.current_period_end;
  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || end <= start) throw new Error();
  let plan = paid.find((name) => prices[name] === price) ?? 'free';
  const same = row?.subscription === subscription && start < row.period_end;
  if (same && plan !== 'free' && plans[plan].usd < plans[row.plan].usd) plan = row.plan;
  const saved = await first(
    `UPDATE subscriptions SET subscription=?,price=?,status=?,plan=?,period_start=?,period_end=?,
 checkout_plan=NULL,checkout_until=0,version=version+1 WHERE account_id=? AND version=? RETURNING account_id`,
    subscription,
    price,
    sub.status,
    plan,
    same ? row.period_start : start,
    end,
    id,
    row?.version ?? 0,
  );
  if (!saved) throw new Error();
}

export function billingAPI(first, env, request) {
  const prices = Object.fromEntries(
    paid.map((name) => [name, env['STRIPE_PRICE_' + name.toUpperCase()]]),
  );
  const {
    STRIPE_SECRET_KEY: key,
    STRIPE_WEBHOOK_SECRET: secret,
    BILLING_SUCCESS_URL: success,
    BILLING_CANCEL_URL: cancel,
    BILLING_PORTAL_RETURN_URL: back,
  } = env;
  return async ({ path, method, credential, payload, signature, body }) => {
    try {
      const hook = path === '/v1/billing/webhook';
      const account = hook
        ? null
        : await first(
            `SELECT account_id FROM accounts WHERE (credential=? AND device_required=0)
 OR credential=(SELECT owner FROM account_devices WHERE token=? AND expires>?)`,
            credential,
            credential,
            Date.now(),
          );
      if (!hook && !account) return error(401, 'Account credential required');
      if (
        !testKey(key) ||
        !secret ||
        !success ||
        !cancel ||
        !back ||
        paid.some((name) => !prices[name]) ||
        new Set(Object.values(prices)).size !== 3
      )
        return error(503, 'Billing not configured');
      const stripe = stripeClient(key, request);
      if (method !== (path === '/v1/billing' ? 'GET' : 'POST'))
        return error(405, 'Method not allowed');
      if (hook) {
        const event = await verified(body, signature, secret);
        if (!event?.id || event.livemode) return error(400, 'Invalid Stripe signature or event');
        if (
          events.includes(event.type) &&
          !(await first('SELECT id FROM billing_events WHERE id=?', event.id))
        ) {
          await sync(first, stripe, prices, event);
          await first(
            'INSERT OR IGNORE INTO billing_events VALUES (?,?) RETURNING id',
            event.id,
            seconds(),
          );
        }
        return ok({ received: true });
      }
      const id = account.account_id;
      const row = await first('SELECT * FROM subscriptions WHERE account_id=?', id);
      const now = seconds();
      if (method === 'GET') {
        const plan = entitlement(row, now);
        return ok({
          plan,
          status:
            row?.period_end <= now && ['active', 'trialing'].includes(row?.status)
              ? 'expired'
              : (row?.status ?? 'none'),
          start: row?.period_start ?? null,
          end: row?.period_end ?? null,
          limits: plans[plan].limits,
          usage: await usageFor(first, id, row?.period_start),
          plans,
          canSubscribe: available(row),
          canManage: Boolean(row?.customer),
          pending: row?.checkout_until > now ? row.checkout_plan : null,
        });
      }
      if (path === '/v1/billing/portal') {
        if (!row?.customer) return conflict();
        return ok({
          url: (
            await stripe('billing_portal/sessions', { customer: row.customer, return_url: back })
          ).url,
        });
      }
      const name = payload.plan;
      if (!paid.includes(name)) return error(400, 'Unknown plan');
      if (!available(row)) return conflict();
      let customer = row?.customer;
      if (!customer) {
        customer = (await stripe('customers', { 'metadata[account_id]': id }, 'customer-' + id)).id;
        await first(
          'INSERT OR IGNORE INTO subscriptions(account_id,customer) VALUES(?,?) RETURNING account_id',
          id,
          customer,
        );
      }
      // Check Stripe as well in case delivery of a completed checkout is delayed.
      const subscriptions = await stripe(
        'subscriptions?customer=' + encodeURIComponent(customer) + '&status=all&limit=100',
      );
      if (subscriptions.has_more || subscriptions.data.some((s) => !available(s)))
        return conflict();
      // One open session per account. Retries reconstruct the exact Stripe
      // idempotency key and expiry, including after a lost network response.
      const lock = await first(
        `UPDATE subscriptions SET checkout_plan=?,checkout_until=?
 WHERE account_id=? AND customer=? AND status IN ('none','canceled','incomplete_expired')
 AND checkout_until<=? RETURNING checkout_until`,
        name,
        now + 1920,
        id,
        customer,
        now,
      );
      const until =
        lock?.checkout_until ?? (row?.checkout_plan === name ? row.checkout_until : null);
      if (!until) return conflict();
      const session = await stripe(
        'checkout/sessions',
        {
          mode: 'subscription',
          customer,
          client_reference_id: id,
          'subscription_data[metadata][account_id]': id,
          'line_items[0][price]': prices[name],
          'line_items[0][quantity]': 1,
          success_url: success,
          cancel_url: cancel,
          expires_at: until,
        },
        'checkout-' + id + '-' + until,
      );
      return ok({ url: session.url });
    } catch {
      return error(502, 'Billing temporarily unavailable');
    }
  };
}
