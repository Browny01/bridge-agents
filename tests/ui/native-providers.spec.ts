import { test, expect } from '@playwright/test';
import { connectNative, openSettings } from './native-fixture';

test('local credentials, default model, fallback and experimental CLI setup', async ({ page }) => {
  let defaultModel = 'openrouter/openrouter/auto';
  const saved = new Set<string>(),
    installed = new Set<string>();
  const apis = ['openrouter', 'openai', 'anthropic', 'xai'];
  const clis = ['codex', 'claude-code', 'grok-build', 'opencode'];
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
          connected: false,
          login: id + ' login',
          install: 'npm install ' + id,
        })),
      ],
    }),
    'providers.test': () => ({ models: ['vendor/nested'] }),
    'providers.save': ({ id }) => {
      saved.add(String(id));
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
    'providers.probe': ({ id }) => ({
      installed: installed.has(String(id)),
      version: '2.0',
      auth: 'Signed in',
      compatible: true,
    }),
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
  await page.getByRole('combobox', { name: 'Provider', exact: true }).selectOption('openai');
  await page.getByRole('button', { name: 'Set default' }).click();
  await expect(page.getByText('Current model · openai/vendor/nested')).toBeVisible();
  await page.getByRole('group', { name: 'openrouter' }).getByText('Remove').click();
  await expect(page.getByText('Environment key detected')).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(
    'fixture-private-key',
  );
  for (const id of clis) {
    const row = page.getByRole('group', { name: id, exact: true });
    await row.getByRole('button', { name: 'Install' }).click();
    await expect(row.getByText(/Sign in required/)).toBeVisible();
    await row.getByText('Refresh status').click();
    await expect(row.getByText(/Signed in/)).toBeVisible();
    await expect(row.getByText('Experimental · off')).toBeVisible();
  }
});
test('older Native runtimes do not expose credential fields', async ({ page }) => {
  await connectNative(page);
  await openSettings(page, 'Providers');
  await expect(page.getByText(/up-to-date local Bridge Native/)).toBeVisible();
  await expect(page.locator('input[type=password]')).toHaveCount(0);
});
