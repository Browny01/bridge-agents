import { Relay, setRelay } from './relay';
import { invoke } from '@tauri-apps/api/core';
import { validateEndpoint } from '@bridge/core';
import { create } from 'zustand';
import { nativeAvailable } from './native';
import { usePreferences } from './preferences';
import { useBridge } from './store';

type Appearance = ReturnType<typeof appearance>;
export type AccountDevice = { id: string; name: string; current: 0 | 1; expires: number };
type Snapshot = { relayAvailable?: boolean; revision: number; snapshot: string | null };
const originKey = 'bridge.account.origin.v2';
const encoder = new TextEncoder();
const encode = (value: ArrayBuffer | Uint8Array) =>
  btoa(String.fromCharCode(...(value instanceof Uint8Array ? value : new Uint8Array(value))));
const decode = (value: string) => Uint8Array.from(atob(value), (c) => c.charCodeAt(0));
type SharedHost = { origin: string; name: string };
export const useAccount = create<{
  relayAvailable?: boolean;
  origin?: string;
  error?: string;
  hosts: SharedHost[];
}>(() => ({
  hosts: [],
}));

function appearance() {
  return {
    ...usePreferences.getState(),
    theme: useBridge.getState().theme,
    hosts: useAccount.getState().hosts,
  };
}

function validated(value: unknown): Partial<Appearance> {
  if (!value || typeof value !== 'object') throw new Error('Invalid encrypted appearance settings');
  const source = value as Record<string, unknown>;
  const theme = ['dark', 'light', 'system'].find((key) => key === source.theme) as
    Appearance['theme'] | undefined;
  const overrides: Record<string, boolean> = {};
  for (const key of [
    'streaming',
    'compactTools',
    'showToolActivity',
    'enterToSend',
    'reduceMotion',
    'notify',
  ])
    if (typeof source[key] === 'boolean') overrides[key] = source[key];
  const hosts: SharedHost[] = [];
  if (Array.isArray(source.hosts)) {
    for (const host of source.hosts.slice(0, 16)) {
      if (!host || typeof host.name !== 'string' || typeof host.origin !== 'string') continue;
      try {
        const origin = validateEndpoint(host.origin).origin;
        if (origin.startsWith('https:') && !hosts.some((entry) => entry.origin === origin))
          hosts.push({ origin, name: host.name.slice(0, 80) });
      } catch {
        // Ignore endpoints that this version of Bridge cannot use.
      }
    }
  }
  return {
    ...overrides,
    hosts,
    ...(theme ? { theme } : {}),
    ...(typeof source.scale === 'number' && source.scale >= 0.75 && source.scale <= 1.5
      ? { scale: source.scale }
      : {}),
    ...(typeof source.textScale === 'number' && source.textScale >= 0.8 && source.textScale <= 1.5
      ? { textScale: source.textScale }
      : {}),
  };
}

const keyFormat = /^[A-Za-z0-9+/]{43}=$/;
function appearanceCipher(secret: string) {
  if (!keyFormat.test(secret)) throw new Error('Invalid account encryption key');
  return crypto.subtle.importKey('raw', decode(secret), 'AES-GCM', false, ['encrypt', 'decrypt']);
}

async function keys(material: string) {
  if (!keyFormat.test(material)) throw new Error('Invalid account key');
  const key = await crypto.subtle.importKey('raw', decode(material), 'HKDF', false, ['deriveBits']);
  const domain = { name: 'HKDF', hash: 'SHA-256', salt: encoder.encode('Bridge Accounts v1') };
  const derive = async (purpose: string) =>
    encode(await crypto.subtle.deriveBits({ ...domain, info: encoder.encode(purpose) }, key, 256));
  const [auth, encryptionKey] = await Promise.all([
    derive('Server credential'),
    derive('Appearance encryption'),
  ]);
  return { auth, encryptionKey, cipher: await appearanceCipher(encryptionKey) };
}

async function encrypted(value: unknown, cipher: CryptoKey) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const data = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv },
    cipher,
    encoder.encode(JSON.stringify(value)),
  );
  return encode(new Uint8Array([...iv, ...new Uint8Array(data)]));
}

async function unseal(snapshot: string, cipher: CryptoKey): Promise<unknown> {
  const data = decode(snapshot);
  const plain = await crypto.subtle.decrypt(
    { name: 'AES-GCM', iv: data.slice(0, 12) },
    cipher,
    data.slice(12),
  );
  return JSON.parse(new TextDecoder().decode(plain));
}

// Deployment-specific origins come from the build environment (see apps/bridge/.env.example).
export const hostedAccountOrigin: string = import.meta.env.VITE_BRIDGE_ACCOUNTS_ORIGIN ?? '';
const webOrigin: string = import.meta.env.VITE_BRIDGE_WEB_ORIGIN ?? '';
const personalWeb = !!webOrigin && globalThis.location?.origin === webOrigin;
export const accountSupported = personalWeb || nativeAvailable;
let webKey: string | undefined;
function credential(origin: string, action: 'read' | 'write' | 'forget', value?: string) {
  if (!personalWeb) return invoke<string | null>('account_key', { origin, action, value });
  if (action === 'read') return Promise.resolve(webKey ?? null);
  webKey = action === 'write' ? value : undefined;
  return Promise.resolve(null);
}

const operationPaths = {
  billing: '/v1/billing',
  checkout: '/v1/billing/checkout',
  portal: '/v1/billing/portal',
  relay: '/v1/relay',
  security: '/v1/security',
  verify: '/v1/email/verify',
  reset: '/v1/password/reset',
  pair: '/v1/pairing',
  claim: '/v1/pairing/claim',
  devices: '/v1/devices',
  enroll: '/v1/devices/enroll',
  revoke: '/v1/devices/revoke',
};

async function accountRequest<T>(
  origin: string,
  auth: string,
  method: string,
  body?: object,
  operation?: keyof typeof operationPaths,
) {
  if (!personalWeb) return invoke<T>('account_request', { origin, auth, method, body, operation });
  if (origin !== hostedAccountOrigin)
    throw new Error('Use the hosted Bridge account server on the website.');
  const route = operation ? operationPaths[operation] : '/v1/account';
  const response = await fetch(origin + route, {
    method,
    headers: {
      Authorization: 'Bearer ' + auth,
      ...(body ? { 'Content-Type': 'application/json' } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
    redirect: 'error',
    credentials: 'omit',
  });
  if (operation === 'relay' && (response.status === 429 || response.status >= 500))
    throw 'relay_busy';
  if (response.status === 401 && operation !== 'claim' && operation !== 'enroll')
    throw 'account_session_invalid';
  if (response.status === 409) throw 'account_conflict';
  const data = await response.json();
  if (!response.ok) throw new Error(data.error || 'Bridge Account request failed.');
  return data as T;
}

function request(origin: string, auth: string, method: string, body?: object) {
  return accountRequest<Snapshot>(origin, auth, method, body);
}

function validEmail(input: string) {
  const email = input.trim().toLowerCase();
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email) || email.length > 254)
    throw new Error('Enter a valid email address.');
  return email;
}

async function passwordKeys(origin: string, email: string, password: string) {
  if (password.length < 12 || password.length > 128)
    throw new Error('Use a password between 12 and 128 characters.');
  const material = await crypto.subtle.importKey('raw', encoder.encode(password), 'PBKDF2', false, [
    'deriveBits',
  ]);
  const key = await crypto.subtle.deriveBits(
    {
      name: 'PBKDF2',
      salt: encoder.encode(JSON.stringify(['Bridge account password v1', origin, email])),
      iterations: 600000,
      hash: 'SHA-256',
    },
    material,
    256,
  );
  return keys(encode(key));
}

export async function signInAccount(
  server: string,
  emailInput: string,
  password: string,
  invite?: string,
  name = 'Bridge device',
) {
  const email = validEmail(emailInput);
  const origin = validateEndpoint(server).origin;
  const generation = ++accountGeneration;
  const { auth, encryptionKey } = await passwordKeys(origin, email, password);
  if (invite !== undefined) await request(origin, auth, 'POST', { invite, email });
  const { token } = await accountRequest<{ token: string }>(
    origin,
    auth,
    'POST',
    { name },
    'enroll',
  );
  await joinAccount(origin, token, encryptionKey, generation);
}

let stop: (() => void) | undefined;
let accountGeneration = 0;

function startSync(
  origin: string,
  auth: string,
  cipher: CryptoKey,
  initial: Snapshot,
  settings: Appearance,
) {
  const generation = accountGeneration;
  let active = true;
  let applying = false;
  let syncing = false;
  let current = initial;
  let previous = appearance();
  let dirty: Partial<Appearance> = {};
  let debounce: ReturnType<typeof setTimeout>;
  const apply = (next: Appearance) => {
    applying = true;
    const { theme, hosts, ...preferences } = next;
    useAccount.setState({ hosts });
    usePreferences.setState(preferences);
    useBridge.getState().setTheme(theme);
    previous = appearance();
    applying = false;
  };
  apply(settings);
  if (!initial.snapshot) dirty = settings;

  const sync = async () => {
    if (!active || syncing || generation !== accountGeneration) return;
    syncing = true;
    try {
      const remote = await request(origin, auth, 'GET');
      if (!active || generation !== accountGeneration) return;
      if (remote.revision !== current.revision && remote.snapshot) {
        const remoteSettings = validated(await unseal(remote.snapshot, cipher));
        if (!active || generation !== accountGeneration) return;
        apply({ ...appearance(), ...remoteSettings, ...dirty });
      }
      current = remote;
      const pending = dirty;
      if (Object.keys(pending).length) {
        const snapshot = await encrypted(appearance(), cipher);
        if (!active || generation !== accountGeneration) return;
        current = await request(origin, auth, 'PUT', { revision: current.revision, snapshot });
        if (dirty === pending) dirty = {};
      }
      if (active) useAccount.setState({ error: undefined });
    } catch (error) {
      if (active && String(error) === 'account_session_invalid') {
        await clearAccount(origin);
        useAccount.setState({
          error: 'This device session expired or was revoked. Sign in again.',
        });
      } else if (active)
        useAccount.setState({
          error:
            String(error) === 'account_conflict'
              ? 'Settings changed on another device. Bridge will retry shortly.'
              : String(error),
        });
    } finally {
      syncing = false;
    }
  };
  const changed = () => {
    if (applying) return;
    const next = appearance();
    const delta = Object.fromEntries(
      Object.entries(next).filter(([key, value]) => previous[key as keyof Appearance] !== value),
    );
    if (!Object.keys(delta).length) return;
    previous = next;
    dirty = { ...dirty, ...delta };
    clearTimeout(debounce);
    debounce = setTimeout(() => void sync(), 450);
  };
  const unsubscribePrefs = usePreferences.subscribe(changed);
  const unsubscribeTheme = useBridge.subscribe((state, before) => {
    if (state.theme !== before.theme) changed();
  });
  const unsubscribeHosts = useAccount.subscribe((next, before) => {
    if (next.hosts !== before.hosts) changed();
  });
  const onVisible = () => {
    if (document.visibilityState === 'visible') void sync();
  };
  document.addEventListener('visibilitychange', onVisible);
  const interval = setInterval(onVisible, 15000);
  stop = () => {
    active = false;
    clearTimeout(debounce);
    clearInterval(interval);
    document.removeEventListener('visibilitychange', onVisible);
    unsubscribePrefs();
    unsubscribeTheme();
    unsubscribeHosts();
  };
  if (!initial.snapshot) void sync();
}

async function joinAccount(
  origin: string,
  token: string,
  encryptionKey: string,
  generation: number,
  relayKey = randomKey(),
) {
  if (!accountSupported || !keyFormat.test(token) || !keyFormat.test(relayKey))
    throw new Error('Invalid device session');
  const [cipher, row] = await Promise.all([
    appearanceCipher(encryptionKey),
    request(origin, token, 'GET'),
  ]);
  const settings = {
    ...appearance(),
    ...(row.snapshot ? validated(await unseal(row.snapshot, cipher)) : {}),
  };
  if (generation !== accountGeneration) return;
  await credential(origin, 'write', [token, encryptionKey, relayKey].join('.'));
  if (generation !== accountGeneration) return;
  stop?.();
  if (!personalWeb) localStorage.setItem(originKey, origin);
  useAccount.setState({ relayAvailable: row.relayAvailable, origin, error: undefined });
  setRelay(
    row.relayAvailable
      ? new Relay((body) => accountRequest(origin, token, 'POST', body, 'relay'), relayKey)
      : undefined,
  );
  startSync(origin, token, cipher, row, settings);
}

const randomKey = () => encode(crypto.getRandomValues(new Uint8Array(32)));

export async function restoreAccount() {
  const generation = accountGeneration;
  const origin = localStorage.getItem(originKey);
  if (personalWeb || !nativeAvailable || !origin || useAccount.getState().origin) return;
  try {
    const session = await credential(origin, 'read');
    if (session && generation === accountGeneration) {
      const [token, encryptionKey, relayKey] = session.split('.');
      await joinAccount(origin, token, encryptionKey, generation, relayKey);
    }
  } catch (error) {
    if (generation !== accountGeneration) return;
    if (String(error) === 'account_session_invalid') {
      await clearAccount(origin);
      useAccount.setState({ error: 'This device session expired or was revoked. Sign in again.' });
    } else useAccount.setState({ error: String(error) });
  }
}

async function clearAccount(origin?: string) {
  ++accountGeneration;
  stop?.();
  stop = undefined;
  const bridge = useBridge.getState();
  if (bridge.connectionId?.startsWith('relay:')) bridge.disconnect(bridge.connectionId);
  for (const c of bridge.connections) if (c.url.startsWith('relay:')) void bridge.remove(c.id);
  setRelay();
  localStorage.removeItem(originKey);
  useAccount.setState({
    relayAvailable: undefined,
    origin: undefined,
    error: undefined,
    hosts: [],
  });
  if (origin) await credential(origin, 'forget');
}

async function currentSession() {
  const origin = useAccount.getState().origin;
  if (!origin) throw new Error('Sign in to manage account devices');
  const session = await credential(origin, 'read');
  if (!session) throw new Error('The saved device session is unavailable');
  const [token, encryptionKey, relayKey] = session.split('.');
  return { origin, token, encryptionKey, relayKey };
}

export async function accountEmailStatus() {
  const { origin, token } = await currentSession();
  return accountRequest<{ emailAvailable: boolean; verified: boolean }>(
    origin,
    token,
    'GET',
    undefined,
    'security',
  );
}

export async function verifyAccountEmail(input: string, code?: string) {
  const { origin, token } = await currentSession();
  await accountRequest(origin, token, 'POST', { email: validEmail(input), code }, 'verify');
}

export async function resetAccountPassword(
  server: string,
  input: string,
  code?: string,
  password?: string,
) {
  const origin = validateEndpoint(server).origin;
  const email = validEmail(input);
  const auth = code && password ? (await passwordKeys(origin, email, password)).auth : randomKey();
  await accountRequest(origin, auth, 'POST', { email, code }, 'reset');
}

export async function listAccountDevices() {
  const { origin, token } = await currentSession();
  return (
    await accountRequest<{ devices: AccountDevice[] }>(origin, token, 'GET', undefined, 'devices')
  ).devices;
}

export async function revokeAccountDevice(id: string) {
  const { origin, token } = await currentSession();
  await accountRequest(origin, token, 'POST', { id }, 'revoke');
}

export async function leaveAccount() {
  const origin = useAccount.getState().origin ?? localStorage.getItem(originKey) ?? undefined;
  if (useAccount.getState().origin) {
    try {
      const { origin, token } = await currentSession();
      const { devices } = await accountRequest<{ devices: AccountDevice[] }>(
        origin,
        token,
        'GET',
        undefined,
        'devices',
      );
      const current = devices.find((device) => device.current);
      if (current) await accountRequest(origin, token, 'POST', { id: current.id }, 'revoke');
    } catch (error) {
      if (String(error) !== 'account_session_invalid') throw error;
    }
  }
  await clearAccount(origin);
}

const pairingPrefix = 'bridge-account-v2:';
export async function issuePairing() {
  const { origin, token, encryptionKey, relayKey } = await currentSession();
  const pairingKey = randomKey();
  const pairing = await keys(pairingKey);
  const { expires } = await accountRequest<{ expires: number }>(
    origin,
    token,
    'POST',
    { claim: pairing.auth, sealed: await encrypted([encryptionKey, relayKey], pairing.cipher) },
    'pair',
  );
  return {
    expires,
    code: pairingPrefix + encode(encoder.encode(JSON.stringify({ origin, pairingKey }))),
  };
}

export function parsePairing(code: string) {
  if (!code.startsWith(pairingPrefix) || code.length > 1024)
    throw new Error('Use a Bridge account pairing code');
  const { origin, pairingKey } = JSON.parse(
    new TextDecoder().decode(decode(code.slice(pairingPrefix.length))),
  );
  if (typeof origin !== 'string' || typeof pairingKey !== 'string' || !keyFormat.test(pairingKey))
    throw new Error('Invalid Bridge account pairing code');
  return { origin: validateEndpoint(origin).origin, pairingKey };
}

export async function claimPairing(code: string) {
  const { origin, pairingKey } = parsePairing(code);
  const { auth, cipher } = await keys(pairingKey);
  const generation = ++accountGeneration;
  const { sealed, token } = await accountRequest<{ sealed: string; token: string }>(
    origin,
    auth,
    'POST',
    undefined,
    'claim',
  );
  const bundle = await unseal(sealed, cipher);
  const [encryptionKey, relayKey] = Array.isArray(bundle) ? bundle : [bundle, undefined];
  if (Array.isArray(bundle) && (typeof relayKey !== 'string' || !keyFormat.test(relayKey)))
    throw new Error('Invalid pairing response');
  if (typeof encryptionKey !== 'string') throw new Error('Invalid pairing response');
  await joinAccount(origin, token, encryptionKey, generation, relayKey);
}

export async function billingRequest<T>(
  operation: 'billing' | 'checkout' | 'portal',
  plan?: string,
) {
  const { origin, token } = await currentSession();
  return accountRequest<T>(
    origin,
    token,
    operation === 'billing' ? 'GET' : 'POST',
    plan ? { plan } : undefined,
    operation,
  );
}
