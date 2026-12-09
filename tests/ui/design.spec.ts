import { expect, test } from '@playwright/test';

async function openSettings(page: import('@playwright/test').Page) {
  await page.goto('/');
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({ settings: true, settingsSection: 'connections' });
  });
  await expect(page.getByRole('region', { name: 'Settings page' })).toBeVisible();
}

test('settings search filters the section list and opens the first match', async ({ page }) => {
  await openSettings(page);
  const nav = page.getByRole('navigation', { name: 'Settings', exact: true });
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  await expect(nav.getByRole('button')).toHaveCount(12);

  // Keywords match as well as labels: "theme" finds Appearance.
  await search.fill('theme');
  await expect(nav.getByRole('button')).toHaveCount(1);
  await expect(nav.getByRole('button', { name: 'Appearance', exact: true })).toBeVisible();
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: 'Appearance & behavior' })).toBeVisible();

  // Escape clears the query and restores every section.
  await search.press('Escape');
  await expect(search).toHaveValue('');
  await expect(nav.getByRole('button')).toHaveCount(12);

  await search.fill('no such setting');
  await expect(nav.getByRole('button')).toHaveCount(0);
  await expect(nav.getByRole('status')).toHaveText('No settings match “no such setting”.');
  await page.getByRole('button', { name: 'Clear search settings' }).click();
  await expect(nav.getByRole('button')).toHaveCount(12);
});

test('design tokens follow the selected theme', async ({ page }) => {
  await openSettings(page);
  const token = (name: string) =>
    page.evaluate(
      (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(),
      name,
    );
  await page.getByRole('button', { name: 'Appearance', exact: true }).click();
  await page.getByRole('button', { name: 'Light', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  expect(await token('--color-bg')).toBe('#ffffff');
  // Older variables are aliases of the tokens, so every screen follows the theme.
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
    'rgb(255, 255, 255)',
  );
  await page.getByRole('button', { name: 'Dark', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  expect(await token('--color-bg')).toBe('#111113');
});
