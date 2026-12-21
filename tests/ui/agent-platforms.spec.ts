import { expect, test, type Page } from '@playwright/test';
import { installPlatformHost } from './platforms-fixture';

type Fixture = {
  modelRequests: { url: string; path: string; keyAccepted: boolean; remember: boolean }[];
  link: {
    enabled: boolean;
    cloudflared: boolean;
    reachable: boolean;
    tunnel: { status: string; url: string | null };
    customUrl: string | null;
    platforms: Record<string, { linked: boolean; lastSeen: number | null }>;
    convos: {
      messages: {
        from: string;
        text: string;
        at: number;
        delivered_at: number | null;
        id: string;
      }[];
    }[];
    requests: {
      path: string;
      method: string;
      token: string | null;
      local: boolean;
      body: Record<string, unknown>;
    }[];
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

/** Walks the guided setup up to the "Waiting for first check-in" state. */
async function setUpLink(page: Page, name: string, region: string) {
  await openPlatform(page, name);
  const setup = page.getByRole('region', { name: `${region} Agent Link` });
  await setup.getByRole('button', { name: 'Turn on Agent Link' }).click();
  await expect(setup.getByText(/^On\. It listens on this computer only/)).toBeVisible();
  await setup.getByRole('button', { name: 'Start free tunnel' }).click();
  await expect(setup.getByText(/Starting the free tunnel/)).toBeVisible();
  await page.clock.runFor(4000);
  await expect(setup.getByRole('textbox', { name: 'Public address' })).toHaveValue(
    'https://fixture-bridge-demo.trycloudflare.com/mcp',
  );
  await expect(setup.getByText('Reachable from the internet.')).toBeVisible();
  await setup.getByRole('button', { name: 'Create link token' }).click();
  return setup;
}

test('Grok Bot connects entirely in the app: switch on, tunnel, token, first check-in, chat', async ({
  page,
}) => {
  await installPlatformHost(page);
  await page.clock.install();
  await openPlatform(page, 'Grok Bot');
  const setup = page.getByRole('region', { name: 'Grok Bot Agent Link' });
  // No address or pairing token to type, and nothing says to edit a file.
  await expect(page.locator('form.connection-form')).toHaveCount(0);
  await expect(setup.getByText(/Grok Bot runs in the cloud/)).toBeVisible();
  await expect(setup.getByText(/not yet verified against a live Grok Bot/)).toBeVisible();
  await expect(setup).toContainText('Off. Nothing can reach Bridge');
  await expect(setup).not.toContainText(/runtime\.toml|agent_link\]|enabled = true/);
  await expect(setup.getByText('Not linked', { exact: true })).toBeVisible();
  // Nothing past step 1 is offered while Agent Link is off.
  await expect(setup.getByRole('button', { name: 'Create link token' })).toHaveCount(0);

  await setup.getByRole('button', { name: 'Turn on Agent Link' }).click();
  await expect(setup).toContainText('On. It listens on this computer only (127.0.0.1:9151)');
  await setup.getByRole('button', { name: 'Start free tunnel' }).click();
  await page.clock.runFor(4000);
  await expect(setup.getByRole('textbox', { name: 'Public address' })).toHaveValue(
    'https://fixture-bridge-demo.trycloudflare.com/mcp',
  );
  await expect(setup).toContainText('This address changes each time the free tunnel starts');
  await expect(setup.getByText('Reachable from the internet.')).toBeVisible();

  await setup.getByRole('button', { name: 'Create link token' }).click();
  await expect(setup.getByRole('textbox', { name: 'Link token' })).toHaveValue(
    'bl_fixture_token_grok-bot',
  );
  await expect(setup.getByRole('textbox', { name: 'Authorization header' })).toHaveValue(
    'Authorization: Bearer bl_fixture_token_grok-bot',
  );
  await expect(setup.getByRole('button', { name: 'Replace link token' })).toBeVisible();
  await expect(setup.getByText(/Connect apps and choose Add custom connector/)).toBeVisible();
  await expect(setup.getByRole('textbox', { name: 'Message for Grok Bot' })).toHaveValue(
    /bridge_inbox/,
  );
  await expect(setup).toContainText('Waiting for first check-in');

  // Grok Bot checks in: the status flips by itself.
  await page.evaluate(() => {
    const f = (window as unknown as { __platformFixture: Fixture }).__platformFixture;
    f.link.platforms['grok-bot']!.lastSeen = Date.now();
  });
  await page.clock.runFor(4000);
  await expect(setup).toContainText('Grok Bot checked in just now');
  await expect(setup.getByText('Linked', { exact: true })).toBeVisible();

  // Every call went through the local-runtime route: the page never held a token or address.
  const state = await fixture(page);
  expect(state.link.requests.every((r) => r.path.startsWith('/link/') && r.local && !r.token)).toBe(
    true,
  );
  expect(state.link.requests.some((r) => r.path === '/link/admin/enabled')).toBe(true);
  expect(state.link.requests.find((r) => r.path === '/link/admin/enabled')!.body).toEqual({
    enabled: true,
  });
  expect(state.link.enabled).toBe(true);

  await page.getByRole('button', { name: 'Back to app' }).click();
  await page.getByPlaceholder('Message Grok Bot').fill('What is on my calendar?');
  await page.getByPlaceholder('Message Grok Bot').press('Enter');
  const after = await fixture(page);
  expect(after.link.convos[0]!.messages[0]!.text).toContain('What is on my calendar?');

  // Grok Bot fetches the message and replies; Bridge notices on its next poll.
  await page.evaluate(() => {
    const f = (window as unknown as { __platformFixture: Fixture }).__platformFixture;
    const m = f.link.convos[0]!.messages;
    m[0]!.delivered_at = Date.now();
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
});

test('Muse gets the exact messages to send, filled in with the address', async ({ page }) => {
  await installPlatformHost(page);
  await page.clock.install();
  const setup = await setUpLink(page, 'Muse (Meta AI app)', 'Muse');
  await expect(setup.getByText(/Muse runs in a cloud VM/)).toBeVisible();
  await expect(setup.getByRole('textbox', { name: 'First message for Muse' })).toHaveValue(
    /Build a custom MCP integration for https:\/\/fixture-bridge-demo\.trycloudflare\.com\/mcp \(Streamable HTTP\)/,
  );
  await expect(setup.getByRole('textbox', { name: 'Second message for Muse' })).toHaveValue(
    /bridge_inbox/,
  );
  // Muse takes the token in its own secure prompt, so there is no header to copy.
  await expect(setup.getByRole('textbox', { name: 'Authorization header' })).toHaveCount(0);
  await expect(setup).toContainText('secure credential prompt');
  await expect(setup).not.toContainText(/runtime\.toml|agent_link\]|enabled = true/);
});

test('without cloudflared, Bridge offers a tunnel you already run and says what is missing', async ({
  page,
}) => {
  await installPlatformHost(page);
  await page.addInitScript(() => {
    (window as unknown as { __platformFixture: Fixture }).__platformFixture.link.cloudflared =
      false;
  });
  await page.clock.install();
  await openPlatform(page, 'Grok Bot');
  const setup = page.getByRole('region', { name: 'Grok Bot Agent Link' });
  await setup.getByRole('button', { name: 'Turn on Agent Link' }).click();
  await expect(setup.getByRole('link', { name: /Get cloudflared/ })).toBeVisible();
  await expect(setup.getByRole('button', { name: 'Start free tunnel' })).toHaveCount(0);
  await setup
    .getByLabel(/paste the address of a tunnel you already run/i)
    .fill('https://me.example.com');
  await setup.getByRole('button', { name: 'Use this address' }).click();
  await page.clock.runFor(1000);
  await expect(setup.getByRole('textbox', { name: 'Public address' })).toHaveValue(
    'https://me.example.com/mcp',
  );
  await expect(setup).toContainText('The address of the tunnel you already run');
  // An address that does not answer yet is explained, not hidden.
  await page.evaluate(() => {
    (window as unknown as { __platformFixture: Fixture }).__platformFixture.link.reachable = false;
  });
  await setup.getByRole('button', { name: 'Check again' }).click();
  await expect(setup.getByText('Cannot reach that address yet.')).toBeVisible();
  await setup.getByRole('button', { name: 'Turn off Agent Link' }).click();
  await expect(setup).toContainText('Off. Nothing can reach Bridge');
});

test('OpenAI Dots shows its unverified note and the guided steps', async ({ page }) => {
  await installPlatformHost(page);
  await page.clock.install();
  await openPlatform(page, 'OpenAI Dots');
  const setup = page.getByRole('region', { name: 'OpenAI Dots Agent Link' });
  await expect(
    setup.getByText(/Unverified: it is not confirmed that Dots can use a custom MCP connector/),
  ).toBeVisible();
  await expect(setup.getByText(/ChatGPT runs in the cloud/)).toBeVisible();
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
