import { expect, test, type Page } from '@playwright/test';
import { installPlatformHost } from './platforms-fixture';

type Fixture = {
  modelRequests: { url: string; path: string; keyAccepted: boolean; remember: boolean }[];
  link: {
    linked: boolean;
    lastSeen: number | null;
    convos: {
      messages: {
        from: string;
        text: string;
        at: number;
        delivered_at: number | null;
        id: string;
      }[];
    }[];
    requests: { path: string; method: string; token: string | null }[];
  };
  acp: {
    auth: string;
    spawns: Record<string, unknown>[];
    sent: { method?: string; params?: Record<string, unknown> }[];
  };
};
const fixture = (page: Page) =>
  page.evaluate(() => (window as unknown as { __platformFixture: Fixture }).__platformFixture);

async function openPlatform(page: Page, name: string) {
  await page.goto('/');
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  await page.getByRole('button', { name: `Add ${name}` }).click();
}

test('Grok Bot connects through Agent Link, issues a token and waits honestly for replies', async ({
  page,
}) => {
  await installPlatformHost(page);
  await page.clock.install();
  await openPlatform(page, 'Grok Bot');
  const form = page.locator('form.connection-form');
  await expect(form.getByText(/Connect apps → Add custom connector/)).toBeVisible();
  await expect(form.getByText(/not yet verified against a live Grok Bot/)).toBeVisible();
  await expect(form.getByLabel('Bridge Native address')).toHaveValue('http://127.0.0.1:9150');
  await form.getByLabel('Bridge Native pairing token (bridge token)').fill('wrong');
  await form.getByRole('button', { name: 'Connect Grok Bot' }).click();
  await expect(page.getByRole('alert')).toContainText('refused the pairing token');
  await page.getByRole('button', { name: 'Add Grok Bot' }).click();
  await form.getByLabel('Bridge Native pairing token (bridge token)').fill('pairing-token');
  await form.getByRole('button', { name: 'Connect Grok Bot' }).click();
  await expect(page.getByPlaceholder('Message Grok Bot')).toBeVisible();

  await page.keyboard.press('Control+,');
  await page.getByRole('button', { name: 'Connections', exact: true }).click();
  const setup = page.getByRole('region', { name: 'Grok Bot Agent Link' });
  await expect(setup).toContainText('Not linked');
  await expect(setup).toContainText('public HTTPS through your own tunnel');
  await setup.getByRole('button', { name: 'Create link token' }).click();
  await expect(setup.getByLabel('Link token')).toHaveValue('bl_fixture_token');
  await expect(setup.getByRole('button', { name: 'Replace link token' })).toBeVisible();
  await page.getByRole('button', { name: 'Close settings' }).click();

  await page.getByPlaceholder('Message Grok Bot').fill('What is on my calendar?');
  await page.getByPlaceholder('Message Grok Bot').press('Enter');
  await expect(
    page
      .getByRole('region', { name: 'Conversation' })
      .getByText(/Waiting for Grok Bot to check in/),
  ).toBeVisible();
  const state = await fixture(page);
  expect(state.link.convos[0]!.messages[0]!.text).toContain('What is on my calendar?');
  expect(state.link.requests.every((r) => r.path.startsWith('/link/'))).toBe(true);

  // Grok Bot checks in and replies; Bridge notices on its next poll.
  await page.evaluate(() => {
    const f = (window as unknown as { __platformFixture: Fixture }).__platformFixture;
    const m = f.link.convos[0]!.messages;
    m[0]!.delivered_at = Date.now();
    f.link.lastSeen = Date.now();
    m.push({
      id: 'reply',
      from: 'agent',
      text: 'You have two meetings.',
      at: Date.now() + 1,
      delivered_at: null,
    });
  });
  await page.clock.runFor(16_000);
  await expect(
    page.getByRole('region', { name: 'Conversation' }).getByText('You have two meetings.'),
  ).toBeVisible();
  await expect(
    page
      .getByRole('region', { name: 'Conversation' })
      .getByText(/Waiting for Grok Bot to check in/),
  ).toHaveCount(0);
});

test('OpenAI Dots and Muse show their Agent Link setup and unverified notes', async ({ page }) => {
  await installPlatformHost(page);
  await openPlatform(page, 'OpenAI Dots');
  const form = page.locator('form.connection-form');
  await expect(
    form.getByText(/Unverified: it is not confirmed that Dots can use a custom MCP connector/),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Add Muse (Meta AI app)' }).click();
  await expect(form.getByText(/Build a custom MCP integration/)).toBeVisible();
  await expect(form.getByText(/cannot reach localhost/)).toBeVisible();
});

for (const preset of [
  {
    name: 'Grok (xAI API)',
    host: 'https://api.x.ai',
    model: 'grok-4.7',
    key: 'xai-fixture-key',
    label: /XAI_API_KEY/,
    answer: 'Hello from Grok',
  },
  {
    name: 'Muse Spark (Meta Model API)',
    host: 'https://api.meta.ai',
    model: 'muse-spark-1.3',
    key: 'meta-fixture-key',
    label: /MODEL_API_KEY/,
    answer: 'Hello from Muse Spark',
  },
]) {
  test(`${preset.name} lists models and chats via the credential store transport`, async ({
    page,
  }) => {
    await installPlatformHost(page);
    const logs: string[] = [];
    page.on('console', (message) => logs.push(message.text()));
    await openPlatform(page, preset.name);
    const form = page.locator('form.connection-form');
    await expect(form.getByLabel('Address')).toHaveValue(`${preset.host}/v1`);
    await form.getByLabel(preset.label).fill(preset.key);
    await form.getByRole('button', { name: `Connect ${preset.name}` }).click();
    const input = page.getByPlaceholder(`Message ${preset.model}`);
    await input.fill('Hi');
    await input.press('Enter');
    await expect(
      page.getByRole('region', { name: 'Conversation' }).getByText(preset.answer),
    ).toBeVisible();
    const { modelRequests } = await fixture(page);
    expect(modelRequests.map((request) => request.path)).toEqual(
      expect.arrayContaining(['/v1/models', '/v1/chat/completions']),
    );
    expect(
      modelRequests.every(
        (request) => request.url === preset.host && request.keyAccepted && request.remember,
      ),
    ).toBe(true);
    await expect
      .poll(async () => {
        const deviceData = await page.evaluate(async () => {
          const result = indexedDB.open('bridge-agent-sessions');
          return new Promise<string>((resolve, reject) => {
            result.onerror = () => reject(result.error);
            result.onsuccess = () => {
              const db = result.result;
              const read = db.transaction('sessions').objectStore('sessions').getAll();
              read.onsuccess = () =>
                resolve(JSON.stringify({ localStorage, sessionStorage, sessions: read.result }));
              read.onerror = () => reject(read.error);
              db.close();
            };
          });
        });
        return {
          answerSaved: deviceData.includes(preset.answer),
          keySaved: deviceData.includes(preset.key),
        };
      })
      .toEqual({ answerSaved: true, keySaved: false });
    expect(logs.join('\n')).not.toContain(preset.key);
  });
}

test('Muse Code launches over ACP on desktop and is unavailable on mobile', async ({
  page,
}, info) => {
  await installPlatformHost(page);
  await page.goto('/');
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  if (info.project.name === 'mobile') {
    const card = page.getByRole('button', { name: 'Muse Code (desktop app only)' });
    await expect(card).toBeDisabled();
    await expect(card).toContainText('Desktop');
    return;
  }
  await page.getByRole('button', { name: 'Add Muse Code' }).click();
  const form = page.locator('form.connection-form');
  await expect(form.getByText(/run muse login once in a terminal/)).toBeVisible();
  await form.getByLabel('Project folder').fill('relative/folder');
  await form.getByRole('button', { name: 'Connect Muse Code' }).click();
  await expect(page.getByRole('alert')).toContainText('full path of the project folder');
  await form.getByLabel('Project folder').fill('/home/user/projects/demo');
  await form.getByRole('button', { name: 'Connect Muse Code' }).click();
  await expect(page.getByPlaceholder('Message Muse Code')).toBeVisible();
  let state = await fixture(page);
  expect(state.acp.spawns).toEqual([
    { agent: 'muse-code', command: null, args: [], project: '/home/user/projects/demo' },
  ]);

  // Signed out: the chat says how to sign in instead of pretending.
  await page.evaluate(() => {
    (window as unknown as { __platformFixture: Fixture }).__platformFixture.acp.auth = 'required';
  });
  await page.getByPlaceholder('Message Muse Code').fill('hello');
  await page.getByPlaceholder('Message Muse Code').press('Enter');
  await expect(page.getByText(/Run `muse login` in a terminal/).first()).toBeVisible();

  await page.evaluate(() => {
    (window as unknown as { __platformFixture: Fixture }).__platformFixture.acp.auth = 'ok';
  });
  await page.getByPlaceholder('Message Muse Code').fill('hello again');
  await page.getByPlaceholder('Message Muse Code').press('Enter');
  await expect(
    page.getByRole('region', { name: 'Conversation' }).getByText('echo: hello again'),
  ).toBeVisible();
  state = await fixture(page);
  expect(state.acp.sent.find((m) => m.method === 'session/new')?.params).toEqual({
    cwd: '/home/user/projects/demo',
    mcpServers: [],
  });
});
