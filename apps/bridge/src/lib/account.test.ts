import { afterEach, expect, it, vi } from 'vitest';

const mock = vi.hoisted(() => ({
  request: vi.fn(),
  key: vi.fn(),
}));
vi.mock('./native', () => ({ nativeAvailable: true }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (command: string, args: unknown) =>
    command === 'account_request' ? mock.request(args) : mock.key(args),
}));

afterEach(async () => {
  await (await import('./account')).leaveAccount();
  vi.unstubAllGlobals();
});

it('encrypts appearance and host addresses before syncing and restores them on another sign-in', async () => {
  const entries = new Map<string, string>();
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  });
  vi.stubGlobal('matchMedia', () => ({ matches: true }));
  vi.stubGlobal('document', { addEventListener() {}, removeEventListener() {} });
  let snapshot: string | null = null;
  let revision = 0;
  let savedKey: string | undefined;
  let mailbox: { claim: string; sealed: string } | undefined;
  mock.key.mockImplementation(({ action, value }) => {
    if (action === 'write') savedKey = value;
    if (action === 'forget') savedKey = undefined;
    return Promise.resolve(savedKey);
  });
  const token = btoa('a'.repeat(32));
  const pairedToken = btoa('b'.repeat(32));
  mock.request.mockImplementation(({ method, body, auth, operation }) => {
    if (operation === 'enroll') {
      expect(auth).not.toBe(token);
      return Promise.resolve({ token });
    }
    if (operation === 'devices') return Promise.resolve({ devices: [{ current: 1, id: 'id' }] });
    if (operation === 'revoke') return Promise.resolve({});

    if (operation === 'pair') {
      mailbox = body;
      return Promise.resolve({ expires: Date.now() + 120000 });
    }
    if (operation === 'claim') {
      if (!mailbox || mailbox.claim !== auth) return Promise.reject(new Error('Code expired'));
      const { sealed } = mailbox;
      mailbox = undefined;
      return Promise.resolve({ sealed, token: pairedToken });
    }
    if (method === 'PUT') {
      expect(body.revision).toBe(revision);
      snapshot = body.snapshot;
      revision++;
    }
    return Promise.resolve({ revision, snapshot });
  });
  const account = await import('./account');
  const { usePreferences } = await import('./preferences');
  const server = 'https://account.test';
  usePreferences.setState({ scale: 1.35, showToolActivity: true });
  const password = 'generated test password';
  await account.signInAccount(server, 'OWNER@example.test', password, 'test-invite');
  expect(mock.request).toHaveBeenCalledWith(
    expect.objectContaining({
      method: 'POST',
      body: { invite: 'test-invite', email: 'owner@example.test' },
    }),
  );
  await vi.waitFor(() => expect(revision).toBe(1));
  account.useAccount.setState({ hosts: [{ name: 'Home', origin: 'https://home.test' }] });
  await vi.waitFor(() => expect(revision).toBe(2));
  expect(atob(snapshot!)).not.toContain('https://home.test');
  expect([...entries.values()].join(' ')).not.toContain(token);
  const [, settingsKey, relayKey] = savedKey!.split('.');
  expect(atob(relayKey)).toHaveLength(32);
  expect(relayKey).not.toBe(settingsKey);
  expect(atob(snapshot!)).not.toContain(relayKey);
  const pairing = await account.issuePairing();
  expect(JSON.stringify(mock.request.mock.calls)).not.toContain(relayKey);
  expect(pairing.code).not.toContain(savedKey!);
  expect(atob(mailbox!.sealed)).not.toContain(savedKey!);
  await account.leaveAccount();
  usePreferences.setState({ scale: 1, showToolActivity: false });
  await account.claimPairing(pairing.code);
  expect(savedKey).toMatch(new RegExp('^' + pairedToken + '\\.'));
  expect(savedKey!.split('.')[2]).toBe(relayKey);
  await expect(account.claimPairing(pairing.code)).rejects.toThrow('Code expired');
  expect(usePreferences.getState()).toMatchObject({ scale: 1.35, showToolActivity: true });
  expect(account.useAccount.getState().hosts).toEqual([
    { name: 'Home', origin: 'https://home.test' },
  ]);
  await account.leaveAccount();
  await account.signInAccount(server, 'owner@example.test', password);
  expect(savedKey!.split('.')[1]).toBe(settingsKey);
  expect(savedKey!.split('.')[2]).not.toBe(relayKey);
});
