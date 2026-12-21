import { billingAPI } from '../billing.mjs';
import { URL } from 'node:url';
import { accountAPI, accountRoutes } from '../api.mjs';
import { resendMailer } from '../mail.mjs';
import { queries } from '../sql.mjs';

function apiFor(env) {
  const stmt = (name, args) => env.DB.prepare(queries[name]).bind(...args);
  return accountAPI(
    {
      create: (...args) => stmt('create', args).run(),
      emailOwner: (...args) => stmt('emailOwner', args).first(),
      owner: (...args) => stmt('owner', args).first(),
      enroll: (...args) => stmt('enroll', args).first(),
      list: async (...args) => (await stmt('list', args).all()).results,
      revoke: (...args) => stmt('revoke', args).first(),
      security: (...args) => stmt('security', args).first(),
      emailCode: (...args) => stmt('emailCode', args).first(),
      clearEmailCode: (...args) => stmt('clearEmailCode', args).run(),
      verifyEmail: (...args) => stmt('verifyEmail', args).first(),
      resetPassword: (...args) => stmt('resetPassword', args).first(),
      prune: (...args) => stmt('prune', args).run(),
      lookup: (...args) => stmt('lookup', args).first(),
      update: async (...args) => (await stmt('update', args).run()).meta.changes === 1,
      issue: async (owner, claim, sealed, expires, now) => {
        const [, issued] = await env.DB.batch([
          stmt('expire', [now]),
          stmt('issue', [owner, claim, sealed, expires, now]),
        ]);
        return issued.results[0];
      },
      redeem: (...args) => stmt('redeem', args).first(),
    },
    env.BRIDGE_ACCOUNTS_INVITE,
    Number(env.BRIDGE_ACCOUNTS_MAX ?? 25),
    resendMailer(env.RESEND_API_KEY, env.BRIDGE_ACCOUNTS_FROM),
    billingAPI(
      (sql, ...args) =>
        env.DB.prepare(sql)
          .bind(...args)
          .first(),
      env,
    ),
  );
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const allowedOrigin = env.BRIDGE_WEB_ORIGIN === request.headers.get('Origin');
    const headers = {
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
      'Referrer-Policy': 'no-referrer',
      'Content-Security-Policy': "default-src 'none'; frame-ancestors 'none'",
      Vary: 'Origin',
      ...(allowedOrigin ? { 'Access-Control-Allow-Origin': env.BRIDGE_WEB_ORIGIN } : {}),
    };
    if (request.method === 'OPTIONS') {
      if (!allowedOrigin || !accountRoutes.includes(url.pathname))
        return new globalThis.Response(null, { status: 403, headers });
      return new globalThis.Response(null, {
        status: 204,
        headers: {
          ...headers,
          'Access-Control-Allow-Methods': 'GET, POST, PUT',
          'Access-Control-Allow-Headers': 'Authorization, Content-Type, Stripe-Signature',
          'Access-Control-Max-Age': '600',
        },
      });
    }
    const result = await apiFor(env)({
      path: url.search ? '' : url.pathname,
      method: request.method,
      signature: request.headers.get('Stripe-Signature'),
      authorization: request.headers.get('Authorization'),
      limited: async () => {
        const rate = request.method === 'POST' ? env.CREATE_LIMIT : env.SYNC_LIMIT;
        return !(await rate.limit({ key: request.headers.get('CF-Connecting-IP') ?? 'unknown' }))
          .success;
      },
      body: request.body,
    });
    return globalThis.Response.json(result.body, {
      status: result.status,
      headers,
    });
  },
};
