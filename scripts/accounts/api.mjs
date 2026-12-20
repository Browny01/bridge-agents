import { TextDecoder, TextEncoder } from 'node:util';
import { createHash, randomBytes, randomUUID, timingSafeEqual } from 'node:crypto';

const hash = (value) => createHash('sha256').update(value).digest('hex');
const isKey = (value) => typeof value === 'string' && /^[A-Za-z0-9+/]{43}=$/.test(value);
const isBlob = (value, limit) =>
  typeof value === 'string' && value.length <= limit && /^[A-Za-z0-9+/]+=*$/.test(value);
const maxBody = 8192;
const reply = (status, body) => ({
  status,
  body,
});
const error = (status, message) => reply(status, { error: message });

async function json(body) {
  const bytes = new Uint8Array(maxBody);
  let size = 0;
  for await (const chunk of body ?? []) {
    if (size + chunk.length > maxBody) throw new Error('Oversized request');
    bytes.set(chunk, size);
    size += chunk.length;
  }
  return JSON.parse(new TextDecoder().decode(bytes.subarray(0, size)));
}

export const accountRoutes = [
  '/v1/billing',
  '/v1/billing/checkout',
  '/v1/billing/portal',
  '/v1/billing/webhook',
  '/v1/account',
  '/v1/pairing',
  '/v1/pairing/claim',
  '/v1/devices',
  '/v1/devices/enroll',
  '/v1/devices/revoke',
  '/v1/security',
  '/v1/email/verify',
  '/v1/password/reset',
];

const deviceName = (name) =>
  typeof name === 'string' && name.trim() && name.length <= 80 ? name.trim() : undefined;

async function enroll(store, owner, name, now, issuer = null) {
  const token = randomBytes(32).toString('base64');
  const id = randomUUID();
  await store.prune(owner, now);
  const row = await store.enroll(hash(token), owner, id, name, now, now + 90 * 86400000, issuer);
  return row ? { token, id } : undefined;
}

function normalizedEmail(value) {
  const email = typeof value === 'string' ? value.trim().toLowerCase() : '';
  return email.length <= 254 &&
    /^[!-~]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}$/.test(email) &&
    email.split('@').length === 2
    ? email
    : undefined;
}
const emailDigest = (email) => hash('Bridge account email v1:' + email);

export function accountAPI(store, invitation, registrationLimit, sendMail, billing) {
  if (
    !invitation ||
    invitation.length < 32 ||
    !Number.isSafeInteger(registrationLimit) ||
    registrationLimit < 1
  )
    throw new Error('Configure a high-entropy invite and positive registration limit.');
  const encoder = new TextEncoder();
  const inviteHash = encoder.encode(hash(invitation));
  return async ({ path, method, authorization, limited, signature, body }) => {
    if (!accountRoutes.includes(path)) return error(404, 'Unknown route');
    if (await limited()) return error(429, 'Too many account requests. Try again in a minute.');
    if (path === '/v1/billing/webhook') return billing({ path, method, signature, body });
    const secret = authorization?.slice(7);
    if (!authorization?.startsWith('Bearer ') || !isKey(secret))
      return error(401, 'Account credential required');
    const credential = hash(secret);
    let payload;
    if (
      method === 'PUT' ||
      (method === 'POST' && !['/v1/pairing/claim', '/v1/billing/portal'].includes(path))
    ) {
      try {
        payload = await json(body);
        if (!payload || typeof payload !== 'object' || Array.isArray(payload)) throw new Error();
      } catch {
        return error(400, 'Invalid account request');
      }
    }
    const now = Date.now();
    try {
      if (path.startsWith('/v1/billing'))
        return await billing({ path, method, credential, payload });
      if (path === '/v1/security' && method === 'GET') {
        const status = await store.security(credential, now);
        return reply(200, {
          emailAvailable: Boolean(sendMail),
          verified: Boolean(status?.email_verified),
        });
      }
      if (path === '/v1/email/verify' || path === '/v1/password/reset') {
        if (method !== 'POST') return error(405, 'Method not allowed');
        if (!sendMail) return error(503, 'Account email delivery is unavailable');
        const purpose = path === '/v1/email/verify' ? 'verify' : 'reset';
        const email = normalizedEmail(payload.email);
        if (!email) return error(400, 'Enter a valid email address');
        const address = emailDigest(email);
        if (purpose === 'verify' && !(await store.security(credential, now)))
          return error(401, 'Device session expired or revoked');
        if (payload.code === undefined) {
          const code = randomBytes(16).toString('hex').toUpperCase();
          const digest = hash(code);
          const entry = await store.emailCode(
            address,
            credential,
            purpose,
            digest,
            now,
            now + 900000,
          );
          if (entry) {
            try {
              await sendMail({ email, purpose, code });
            } catch {
              await store.clearEmailCode(entry.owner, purpose, digest);
            }
          }
          return reply(200, {});
        }
        const code = typeof payload.code === 'string' ? payload.code.trim().toUpperCase() : '';
        if (!/^[0-9A-F]{32}$/.test(code)) return error(400, 'Enter the code from the email');
        const change = purpose === 'verify' ? store.verifyEmail : store.resetPassword;
        return (await change(address, credential, hash(code), now))
          ? reply(200, {})
          : error(400, 'The code expired, was already used, or could not be applied');
      }
      if (path === '/v1/devices/enroll' && method === 'POST') {
        const name = deviceName(payload.name);
        if (!name) return error(400, 'Enter a device name');
        if (!(await store.owner(credential))) return error(401, 'Account credential required');
        const device = await enroll(store, credential, name, now);
        return device
          ? reply(200, device)
          : error(429, 'Too many devices. Revoke an old device first.');
      }
      if (path === '/v1/devices' && method === 'GET') {
        const devices = await store.list(credential, now);
        return devices.length
          ? reply(200, { devices })
          : error(401, 'Device session expired or revoked');
      }
      if (path === '/v1/devices/revoke' && method === 'POST') {
        if (typeof payload.id !== 'string' || !/^[0-9a-f-]{36}$/.test(payload.id))
          return error(400, 'Invalid device');
        const revoked = await store.revoke(credential, now, payload.id);
        return revoked
          ? reply(200, {})
          : error(401, 'Device session expired or device unavailable');
      }
      if (path.startsWith('/v1/devices')) return error(405, 'Method not allowed');
      if (path !== '/v1/account') {
        if (method !== 'POST') return error(405, 'Method not allowed');
        if (path === '/v1/pairing/claim') {
          const paired = await store.redeem(credential, now);
          if (!paired) return error(401, 'Pairing expired or already used');
          if (!paired.issuer) return reply(200, { sealed: paired.sealed });
          const device = await enroll(store, paired.owner, 'Paired device', now, paired.issuer);
          return device
            ? reply(200, { sealed: paired.sealed, ...device })
            : error(429, 'Too many devices. Revoke an old device first.');
        }
        if (!isKey(payload.claim) || !isBlob(payload.sealed, 256))
          return error(400, 'Invalid pairing request');
        const expires = now + 120000;
        const issued = await store.issue(
          credential,
          hash(payload.claim),
          payload.sealed,
          expires,
          now,
        );
        return issued ? reply(200, { expires }) : error(401, 'Account session expired or revoked');
      }
      if (method === 'POST') {
        if (
          typeof payload.invite !== 'string' ||
          !timingSafeEqual(inviteHash, encoder.encode(hash(payload.invite)))
        )
          return error(403, 'Registration invite refused');
        const email = normalizedEmail(payload.email);
        if (!email) return error(400, 'Enter a valid email address');
        const emailHash = emailDigest(email);
        await store.create(credential, emailHash, registrationLimit, randomUUID());
        const owner = await store.emailOwner(emailHash);
        if (owner && owner.credential !== credential)
          return error(422, 'Account already exists. Sign in instead.');
        if (!owner) return error(429, 'Beta registration is full');
        return reply(200, (await store.lookup(credential, now)) ?? {});
      }
      if (method === 'PUT') {
        const { revision, snapshot } = payload;
        if (!Number.isSafeInteger(revision) || revision < 0 || !isBlob(snapshot, 4096))
          return error(400, 'Invalid encrypted settings');
        if (!(await store.lookup(credential, now)))
          return error(401, 'Account session expired or revoked');
        if (!(await store.update(snapshot, credential, revision, now)))
          return error(409, 'Settings changed elsewhere');
      } else if (method !== 'GET') {
        return error(405, 'Method not allowed');
      }
      const row = await store.lookup(credential, now);
      return row ? reply(200, row) : error(401, 'Account session expired or revoked');
    } catch {
      return error(503, 'Account database temporarily unavailable');
    }
  };
}
