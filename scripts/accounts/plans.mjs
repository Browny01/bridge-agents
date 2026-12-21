// Proposed until hosting benchmarks. Meter in seconds and decimal bytes.
function plan(usd, agents, awake, hours, gb) {
  return {
    usd,
    limits: { agents, awake, compute: hours * 3600, storage: gb * 1e9, egress: gb * 1e9 },
  };
}
export const plans = {
  free: plan(0, 0, 0, 0, 0),
  starter: plan(9, 1, 1, 100, 2),
  pro: plan(19, 3, 2, 300, 5),
  max: plan(49, 10, 4, 900, 15),
};
export const paid = ['starter', 'pro', 'max'];
export const seconds = () => Math.floor(Date.now() / 1000);
export function entitlement(row, now = seconds()) {
  return row &&
    ['active', 'trialing'].includes(row.status) &&
    row.period_start <= now &&
    now < row.period_end &&
    paid.includes(row.plan)
    ? row.plan
    : 'free';
}

export async function usageFor(first, id, start) {
  const last = await first(
    'SELECT * FROM billing_usage WHERE account_id=? ORDER BY period_start DESC LIMIT 1',
    id,
  );
  const current = last && last.period_start === start;
  return {
    agents: last?.agents ?? 0,
    awake: last?.awake ?? 0,
    compute: current ? last.compute : 0,
    storage: last?.storage ?? 0,
    egress: current ? last.egress : 0,
  };
}

// Trusted host callers must reserve before provisioning. A concurrent change
// to either the subscription or ledger fails closed, so callers can retry.
export async function reserve(first, id, delta, now = seconds()) {
  const sub = await first('SELECT * FROM subscriptions WHERE account_id=?', id);
  const name = entitlement(sub, now);
  const allocating = Object.values(delta).some((value) => value > 0);
  // Hosts must still be able to release resources after expiry.
  if (sub?.period_start == null || (name === 'free' && allocating)) return false;
  const limits = plans[name].limits;
  const old = await usageFor(first, id, sub.period_start);
  const next = { ...old };
  for (const [key, value] of Object.entries(delta)) {
    if (
      !Object.hasOwn(old, key) ||
      !Number.isSafeInteger(value) ||
      (value < 0 && ['compute', 'egress'].includes(key))
    )
      return false;
    next[key] += value;
  }
  if (
    next.awake > next.agents ||
    Object.keys(next).some((k) => next[k] < 0 || (allocating && next[k] > limits[k]))
  )
    return false;
  return Boolean(
    await first(
      `INSERT INTO billing_usage
 SELECT account_id, period_start, ?,?,?,?,? FROM subscriptions WHERE account_id=? AND version=? AND (?=0 OR period_end>?)
 ON CONFLICT(account_id,period_start) DO UPDATE SET agents=excluded.agents,awake=excluded.awake,
 compute=excluded.compute,storage=excluded.storage,egress=excluded.egress
 WHERE agents=? AND awake=? AND compute=? AND storage=? AND egress=? RETURNING account_id`,
      ...Object.values(next),
      id,
      sub.version,
      Number(allocating),
      now,
      ...Object.values(old),
    ),
  );
}
