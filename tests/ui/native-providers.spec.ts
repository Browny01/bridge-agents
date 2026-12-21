import { test, expect } from '@playwright/test';
import { connectNative, openSettings } from './native-fixture';

test('local credentials, default model, fallback and experimental CLI setup', async ({ page }) => {
  let defaultModel = 'openrouter/openrouter/auto';
  const saved = new Set<string>(),
    installed = new Set<string>(),
    enabled = new Set<string>(['codex']),
    acknowledged = new Set<string>();
  const probes: string[] = [];
  const saves: Record<string, unknown>[] = [];
  const apis = ['openrouter', 'openai', 'anthropic', 'xai'];
  const clis = ['codex', 'claude-code', 'grok-build', 'opencode'];
  // The runtime's text (CLAUDE_WARNING in native/src/providers/cli/mod.rs).
  const warning =
    "Anthropic's terms don't allow using a Claude Pro or Max subscription login in third-party apps. Using it here could get your Anthropic account limited, and you take that risk. The Anthropic API provider with an API key is the safe option.";
  await connectNative(page, {
    'providers.list': () => ({
      defaultModel,
      providers: [
        ...apis.map((id) => ({
          id,
          name: id,
          managed: true,
          kind: 'openai',
          source: saved.has(id) ? 'saved' : id === 'openrouter' ? 'environment' : 'missing',
          connected: saved.has(id) || id === 'openrouter',
          models: ['vendor/nested'],
        })),
        ...clis.map((id) => ({
          id,
          name: id,
          kind: 'cli',
          models: ['model'],
          connected: enabled.has(id),
          enabled: enabled.has(id),
          acknowledged: acknowledged.has(id),
          status: id === 'grok-build' ? 'disabled' : id === 'codex' ? 'supported' : 'experimental',
          warning: id === 'claude-code' ? warning : null,
          login: id + ' login',
          install: 'npm install ' + id,
        })),
      ],
    }),
    'providers.test': () => ({ models: ['vendor/nested'] }),
    'providers.models': () => ({ models: ['vendor/nested'], live: true }),
    'providers.save': (params) => {
      const id = String(params.id);
      if (typeof params.enabled === 'boolean') {
        saves.push(params);
        if (params.acknowledged === true) acknowledged.add(id);
        if (params.enabled) enabled.add(id);
        else enabled.delete(id);
        return { enabled: params.enabled };
      }
      saved.add(id);
      return {};
    },
    'providers.remove': ({ id }) => {
      saved.delete(String(id));
      return {};
    },
    'providers.setDefault': ({ id, model }) => {
      defaultModel = id + '/' + model;
      return {};
    },
    'providers.probe': ({ id }) => (
      probes.push(String(id)),
      {
        installed: installed.has(String(id)),
        version: '2.0',
        auth: 'Signed in',
        compatible: true,
      }
    ),
    'providers.install': ({ id }) => {
      installed.add(String(id));
      return { installed: true, version: '2.0', auth: 'Sign in required', log: 'installed' };
    },
  });
  await openSettings(page, 'Providers');
  for (const id of apis) {
    const row = page.getByRole('group', { name: id, exact: true });
    const input = row.getByLabel(id + ' API key');
    await expect(input).toHaveAttribute('type', 'password');
    await input.fill('fixture-private-key');
    await row.getByRole('button', { name: 'Test' }).click();
    await expect(row.getByText(/Key accepted/)).toBeVisible();
    await row.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(input).toHaveValue('');
    await expect(row.getByText('Key saved')).toBeVisible();
  }
  await page.getByRole('combobox', { name: 'Provider', exact: true }).click();
  await page.getByRole('menuitem', { name: 'openai', exact: true }).click();
  await page.getByRole('button', { name: 'Set default' }).click();
  await expect(page.getByText('Current model · openai/vendor/nested')).toBeVisible();
  await page.getByRole('group', { name: 'openrouter' }).getByText('Remove').click();
  await expect(page.getByText('Environment key detected')).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(
    'fixture-private-key',
  );
  for (const id of clis.filter((id) => id !== 'grok-build')) {
    const row = page.getByRole('group', { name: id, exact: true });
    await row.getByRole('button', { name: 'Install' }).click();
    await expect(row.getByText(/Sign in required/)).toBeVisible();
    await row.getByText('Refresh status').click();
    await expect(row.getByText(/Signed in/)).toBeVisible();
    if (id === 'codex') {
      await expect(row.getByText('Supported · on')).toBeVisible();
      await row.getByRole('button', { name: 'Disable' }).click();
      await expect(row.getByText('Supported · off')).toBeVisible();
      await row.getByRole('button', { name: 'Enable' }).click();
      await expect(row.getByText('Supported · on')).toBeVisible();
    } else {
      await expect(row.getByText('Experimental · off')).toBeVisible();
    }
  }
  // Disabled CLIs are not started when the page opens; they are probed on request only.
  const grok = page.getByRole('group', { name: 'grok-build', exact: true });
  await expect(grok.getByText('Disabled', { exact: true })).toBeVisible();
  await expect(grok.getByText('Status not checked')).toBeVisible();
  expect(probes).not.toContain('grok-build');
  await expect(grok.getByRole('button', { name: 'Enable' })).toHaveCount(0);
  await grok.getByRole('button', { name: 'Check status' }).click();
  await expect(grok.getByRole('button', { name: 'Install' })).toBeVisible();
  expect(probes.filter((id) => id === 'grok-build')).toHaveLength(1);

  // Claude Code: a clear warning and an explicit confirmation before it can be enabled.
  const claude = page.getByRole('group', { name: 'claude-code', exact: true });
  await expect(claude.getByRole('note')).toContainText(warning);
  await expect(claude.getByRole('note')).toContainText('API key');
  const enable = claude.getByRole('button', { name: 'Enable' });
  await expect(enable).toBeDisabled();
  await claude.getByLabel('I understand and accept this risk').check();
  await enable.click();
  await expect(claude.getByText('Experimental · on')).toBeVisible();
  expect(saves).toContainEqual({ id: 'claude-code', enabled: true, acknowledged: true });
  await claude.getByRole('button', { name: 'Disable' }).click();
  await expect(claude.getByText('Experimental · off')).toBeVisible();
  // The acknowledgement persists: the warning stays visible, the checkbox does not return.
  await expect(claude.getByRole('note')).toContainText(warning);
  await expect(claude.getByLabel('I understand and accept this risk')).toHaveCount(0);
  await expect(claude.getByRole('button', { name: 'Enable' })).toBeEnabled();

  // Experimental CLIs without a warning enable directly and become selectable defaults.
  const opencode = page.getByRole('group', { name: 'opencode', exact: true });
  await opencode.getByRole('button', { name: 'Enable' }).click();
  await expect(opencode.getByText('Experimental · on')).toBeVisible();
  await page.getByRole('combobox', { name: 'Provider', exact: true }).click();
  await expect(page.getByRole('menuitem', { name: 'opencode', exact: true })).not.toHaveAttribute(
    'data-disabled',
  );
});
test('older Native runtimes do not expose credential fields', async ({ page }) => {
  await connectNative(page);
  await openSettings(page, 'Providers');
  await expect(page.getByText(/can’t manage providers yet/)).toBeVisible();
  await expect(page.locator('input[type=password]')).toHaveCount(0);
});

test('a CLI that needs sign-in explains it and notices the sign-in by itself', async ({
  context,
  page,
}) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  let signedIn = false;
  let probes = 0;
  await connectNative(page, {
    'providers.list': () => ({
      defaultModel: 'openrouter/openrouter/auto',
      providers: [
        {
          id: 'opencode',
          name: 'OpenCode',
          kind: 'cli',
          models: ['model'],
          connected: false,
          enabled: false,
          status: 'experimental',
          warning: null,
          login: 'opencode auth login',
          install: 'npm install -g @opencode/cli',
        },
      ],
    }),
    'providers.probe': () => (
      probes++,
      {
        installed: true,
        version: '2.0',
        auth: signedIn ? 'Saved accounts' : 'Sign in required',
        compatible: true,
      }
    ),
  });
  await page.clock.install();
  await openSettings(page, 'Providers');
  const row = page.getByRole('group', { name: 'OpenCode', exact: true });
  await expect(row.getByText(/installed but not signed in/)).toBeVisible();
  const quiet = probes;
  await page.clock.runFor(30_000);
  expect(probes, 'no polling until the sign-in command is copied').toBe(quiet);
  await row.getByRole('button', { name: 'Copy login command' }).click();
  await expect(row.getByText(/Waiting for you to sign in to OpenCode/)).toBeVisible();
  await page.clock.runFor(6_000);
  await expect(row.getByText(/Sign in required/)).toBeVisible();
  signedIn = true;
  await page.clock.runFor(6_000);
  await expect(row.getByText(/Saved accounts/)).toBeVisible();
  await expect(row.getByText('Signed in to OpenCode')).toBeVisible();
  const done = probes;
  await page.clock.runFor(30_000);
  expect(probes, 'polling stops once signed in').toBe(done);
});
