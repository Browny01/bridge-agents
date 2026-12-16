import { test, expect, type Page } from '@playwright/test';
import { connectNative, openSettings } from './native-fixture';

// Fake fixture data only: no real account, key or usage appears in these tests or screenshots.
// Set BRIDGE_SHOTS to a folder to save the screenshots used in the pull request.
async function shot(page: Page, name: string, tall = false) {
  const dir = process.env.BRIDGE_SHOTS;
  if (!dir || test.info().project.name !== 'desktop') return;
  if (tall) {
    // Settings scroll inside their panel: grow the window so the whole page is in view.
    const height = await page.locator('.settings-content').evaluate((el) => el.scrollHeight + 160);
    await page.setViewportSize({ width: 1440, height: Math.min(4000, Math.max(960, height)) });
  }
  await page.waitForTimeout(200);
  await page.screenshot({ path: `${dir}/${name}.png` });
  if (tall) await page.setViewportSize({ width: 1440, height: 960 });
}

const provider = (
  id: string,
  name: string,
  extra: Record<string, unknown> = {},
): Record<string, unknown> => ({ id, name, kind: 'openai', managed: true, ...extra });

/** A realistic runtime: two API keys and Codex connected, the rest off. */
const catalog = [
  provider('openrouter', 'OpenRouter', {
    connected: true,
    source: 'saved',
    live: true,
    models: ['openrouter/auto', 'anthropic/claude-sonnet-4.5', 'openai/gpt-5', 'x-ai/grok-4.3'],
  }),
  provider('openai', 'OpenAI', {
    kind: 'responses',
    connected: false,
    source: 'missing',
    models: ['gpt-5.4', 'gpt-5-mini'],
  }),
  provider('anthropic', 'Anthropic', {
    kind: 'anthropic',
    connected: true,
    source: 'environment',
    live: true,
    models: ['claude-sonnet-4-6', 'claude-opus-4-6', 'claude-haiku-4-5'],
  }),
  provider('xai', 'xAI', { connected: false, source: 'missing', models: ['grok-4.3'] }),
  {
    id: 'codex',
    name: 'Codex',
    kind: 'cli',
    connected: true,
    enabled: true,
    live: true,
    status: 'supported',
    models: ['gpt-6.2-sol', 'gpt-6-luna', 'gpt-6.3-astra'],
    login: 'codex login',
    install: 'npm install -g @openai/codex',
    note: 'Uses your Codex CLI login. Subscription costs are unknown.',
  },
  {
    id: 'claude-code',
    name: 'Claude Code',
    kind: 'cli',
    connected: false,
    enabled: false,
    status: 'experimental',
    models: ['sonnet', 'opus', 'haiku'],
    login: 'claude auth login',
    note: 'Uses your Claude Code login. The Anthropic API provider is the safe option.',
    warning: 'Fixture warning text.',
  },
  {
    id: 'grok-build',
    name: 'Grok Build',
    kind: 'cli',
    connected: false,
    enabled: false,
    status: 'disabled',
    models: ['grok-4.6'],
    login: 'grok login',
    note: 'Disabled until a signed-in conformance run verifies its reply events.',
  },
  {
    id: 'opencode',
    name: 'OpenCode',
    kind: 'cli',
    connected: false,
    enabled: false,
    status: 'experimental',
    models: ['openrouter/~anthropic/claude-haiku-latest'],
    login: 'opencode auth login',
    note: 'Requires v2. Saved accounts do not guarantee model access.',
  },
];

test('the agent sidebar lists every enabled, connected provider with logos and saves the choice', async ({
  page,
}) => {
  const agent = {
    id: 'fixture',
    name: 'Fixture Agent',
    model: 'openrouter/openrouter/auto',
    sessionId: 'fixture-chat',
    meta: { modelSource: 'default' },
  };
  const native = await connectNative(page, {
    'runtime.describe': () => ({
      journal: 'fixture-journal',
      providerManagement: true,
      seq: 0,
      providers: catalog,
    }),
    'agents.list': () => [agent],
    'agents.update': (params) => {
      if (typeof params.model === 'string' && params.model) {
        agent.model = params.model;
        agent.meta = { modelSource: 'explicit' };
      }
      return agent;
    },
  });
  await page.getByRole('button', { name: 'Conversation options' }).click();
  await page.getByRole('menuitem', { name: 'Agent settings', exact: true }).click();
  const panel = page.getByRole('tabpanel', { name: 'Agent' });
  await panel.getByRole('combobox', { name: 'Connected provider' }).click();
  const menu = page.getByRole('menu');
  for (const name of ['OpenRouter', 'Anthropic', 'Codex'])
    await expect(menu.getByRole('menuitem', { name })).toBeVisible();
  // Not connected: no key (OpenAI, xAI) or not enabled (Claude Code, Grok Build, OpenCode).
  for (const name of ['OpenAI', 'xAI', 'Claude Code', 'Grok Build', 'OpenCode'])
    await expect(menu.getByRole('menuitem', { name })).toHaveCount(0);
  for (const id of ['openrouter', 'anthropic', 'codex'])
    await expect(menu.locator(`.provider-logo-tile[data-logo="${id}"]`)).toHaveCount(1);
  await shot(page, 'sidebar-model-picker');
  await menu.getByRole('menuitem', { name: 'Codex' }).click();
  await expect(panel.getByRole('combobox', { name: 'Connected provider' })).toContainText('Codex');
  await panel.getByRole('combobox', { name: 'Available model' }).click();
  await expect(page.getByRole('menuitem', { name: 'gpt-6.3-astra' })).toBeVisible();
  await page.getByRole('menuitem', { name: 'gpt-6-luna', exact: true }).click();
  await page.getByRole('button', { name: 'Save changes', exact: true }).click();
  await expect
    .poll(() => native.calls.find((c) => c.method === 'agents.update')?.params.model)
    .toBe('codex/gpt-6-luna');
  // Reopened, the agent shows its own provider and model.
  await page.reload();
  await expect(page.getByPlaceholder('Message Fixture Agent')).toBeVisible();
  await page.getByRole('button', { name: 'Conversation options' }).click();
  await page.getByRole('menuitem', { name: 'Agent settings', exact: true }).click();
  await expect(panel.getByRole('combobox', { name: 'Connected provider' })).toContainText('Codex');
  await expect(panel.getByRole('combobox', { name: 'Available model' })).toContainText(
    'gpt-6-luna',
  );
});

test('Providers: logos on every row, dropdown model choice, Custom… only on request', async ({
  page,
}) => {
  let defaultModel = 'codex/gpt-6.2-sol';
  const listed: string[] = [];
  await connectNative(page, {
    'providers.list': () => ({ defaultModel, providers: catalog }),
    'providers.probe': () => ({
      installed: true,
      version: '0.177.4',
      auth: 'Signed in',
      compatible: true,
    }),
    'providers.models': ({ id }) => (
      listed.push(String(id)),
      { models: ['gpt-5.4', 'gpt-5-mini', 'o4-mini'], live: true }
    ),
    'providers.setDefault': ({ id, model }) => {
      defaultModel = `${id}/${model}`;
      return {};
    },
  });
  await openSettings(page, 'Providers');
  for (const p of catalog)
    await expect(
      page
        .getByRole('group', { name: String(p.name), exact: true })
        .locator(`.provider-logo-tile[data-logo="${p.id}"]`),
    ).toHaveCount(1);
  // Model ids are chosen from lists; no free-text model field until "Custom…" is picked.
  await expect(page.getByRole('textbox', { name: 'Custom model ID' })).toHaveCount(0);
  await shot(page, 'providers-page', true);
  const providerPicker = page.getByRole('combobox', { name: 'Provider', exact: true });
  await providerPicker.click();
  await expect(page.getByRole('menuitem', { name: /OpenAI/ })).toHaveAttribute('data-disabled', '');
  await page.getByRole('menuitem', { name: 'Anthropic' }).click();
  const modelPicker = page.getByRole('combobox', { name: 'Model', exact: true });
  await expect(modelPicker).toContainText('claude-sonnet-4-6');
  await modelPicker.click();
  await page.getByRole('menuitem', { name: 'Custom…' }).click();
  const custom = page.getByRole('textbox', { name: 'Custom model ID' });
  await custom.fill('claude-preview-x');
  await page.getByRole('button', { name: 'Set default' }).click();
  await expect(page.getByText('Current model · anthropic/claude-preview-x')).toBeVisible();
  // A connected provider's list comes from the provider itself.
  const xai = page.getByRole('group', { name: 'xAI', exact: true });
  await expect(xai.getByRole('button', { name: 'Refresh models' })).toBeDisabled();
  const openrouter = page.getByRole('group', { name: 'OpenRouter', exact: true });
  await openrouter.getByRole('button', { name: 'Refresh models' }).click();
  await expect(openrouter.getByText('3 models listed by OpenRouter')).toBeVisible();
  expect(listed).toContain('openrouter');
});

test('Usage: reported limits, "Not reported by provider", a chart and a table', async ({
  page,
}) => {
  const DAY = 86_400_000;
  const now = Date.now();
  const since = (Math.floor(now / DAY) - 29) * DAY;
  const rows = Array.from({ length: 30 }, (_, d) =>
    [
      { provider: 'codex', model: 'gpt-6.2-sol', input: 40_000 + d * 900, output: 6_000 },
      ...(d % 3 === 0
        ? [
            {
              provider: 'openrouter',
              model: 'anthropic/claude-sonnet-4.5',
              input: 22_000,
              output: 3_000,
            },
          ]
        : []),
      ...(d > 20
        ? [{ provider: 'anthropic', model: 'claude-haiku-4-5', input: 9_000, output: 900 }]
        : []),
    ].map((r) => ({ day: since + d * DAY, calls: 4, cached: 12_000, cost: 0, ...r })),
  ).flat();
  await connectNative(page, {
    'providers.list': () => ({ defaultModel: 'codex/gpt-6.2-sol', providers: catalog }),
    'providers.usage': () => ({
      now,
      days: 30,
      since,
      rows,
      providers: [
        {
          id: 'codex',
          name: 'Codex',
          kind: 'cli',
          connected: true,
          note: null,
          limits: {
            source: 'Codex account',
            asOf: now,
            plan: 'plus',
            windows: [
              {
                label: '5-hour',
                windowMinutes: 300,
                usedPercent: 42,
                resetsAt: now + 3 * 3600_000,
              },
              { label: 'Weekly', windowMinutes: 10080, usedPercent: 81, resetsAt: now + 4 * DAY },
            ],
            credits: null,
          },
        },
        {
          id: 'openrouter',
          name: 'OpenRouter',
          kind: 'openai',
          connected: true,
          note: null,
          limits: {
            source: 'OpenRouter key',
            asOf: now,
            windows: [],
            credits: { unit: 'USD', used: 7.5, limit: 20, remaining: 12.5, resets: 'monthly' },
            spend: { day: 0.4, week: 2.1, month: 7.5 },
          },
        },
        {
          id: 'anthropic',
          name: 'Anthropic',
          kind: 'anthropic',
          connected: true,
          limits: null,
          note: 'Not reported by provider',
        },
        {
          id: 'claude-code',
          name: 'Claude Code',
          kind: 'cli',
          connected: false,
          limits: null,
          note: 'Claude Code reports its limits during a reply. None yet',
        },
        {
          id: 'xai',
          name: 'xAI',
          kind: 'openai',
          connected: false,
          limits: null,
          note: 'Not reported by provider',
        },
      ],
    }),
  });
  await openSettings(page, 'Usage');
  const codex = page.getByRole('group', { name: 'Codex limits' });
  await expect(codex).toContainText('42% used · 58% left');
  await expect(codex).toContainText('81% used · 19% left');
  await expect(codex).toContainText(/Resets .* \(in 3 h\)/);
  await expect(codex.getByRole('progressbar', { name: 'Weekly limit used' })).toBeVisible();
  await expect(page.getByRole('group', { name: 'OpenRouter limits' })).toContainText(
    '$7.50 of $20.00 used · $12.50 left',
  );
  await expect(page.getByRole('group', { name: 'Anthropic limits' })).toContainText(
    'Not reported by provider',
  );
  await expect(page.getByText('Not connected: Claude Code, xAI')).toBeVisible();
  await expect(
    page.getByRole('img', { name: /Tokens per day for the last 30 days/ }),
  ).toBeVisible();
  const table = page.getByRole('table');
  await expect(table.getByRole('rowheader', { name: /gpt-6.2-sol/ })).toBeVisible();
  await expect(table.getByRole('rowheader', { name: /claude-haiku-4-5/ })).toBeVisible();
  await shot(page, 'usage-page', true);
});

test('a new Native agent opens to an empty chat without history or token controls', async ({
  page,
}) => {
  const native = await connectNative(page);
  await expect(page.getByRole('button', { name: 'Load older messages' })).toHaveCount(0);
  await expect(page.locator('.budget-chip')).toHaveCount(0);
  await shot(page, 'empty-new-agent-chat');
  expect(native.calls.map((c) => c.method)).not.toContain('usage.summary');
});
