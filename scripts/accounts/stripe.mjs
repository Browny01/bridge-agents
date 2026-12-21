import { URLSearchParams } from 'node:url';
export const testKey = (key) => /^(sk|rk)_test_[a-zA-Z0-9]+$/.test(key);
export function stripeClient(key, request = globalThis.fetch) {
  if (!testKey(key)) throw new Error('Stripe test key required');
  return async (path, fields, idempotency) => {
    const response = await request('https://api.stripe.com/v1/' + path, {
      method: fields ? 'POST' : 'GET',
      redirect: 'error',
      headers: {
        Authorization: 'Bearer ' + key,
        ...(idempotency ? { 'Idempotency-Key': idempotency } : {}),
      },
      body: fields ? new URLSearchParams(fields) : undefined,
      signal: globalThis.AbortSignal.timeout(8000),
    });
    if (!response.ok) throw new Error('Stripe request failed');
    const data = await response.json();
    if (data.livemode) throw new Error('Expected test mode');
    return data;
  };
}
