import { expect, test, type Page } from '@playwright/test';
import { connectNative, openSettings } from './native-fixture';

async function openConnections(page: Page) {
  await connectNative(page);
  await openSettings(page, 'Connections');
  await expect(page.getByRole('region', { name: 'Settings page' })).toBeVisible();
}

test('settings search filters the section list and opens the first match', async ({ page }) => {
  await openConnections(page);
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
  await search.press('Tab');
  const connections = nav.getByRole('button', { name: 'Connections', exact: true });
  await expect(connections).toBeFocused();
  await expect(connections).toHaveCSS('outline-offset', '-3px');

  await search.fill('no such setting');
  await expect(nav.getByRole('button')).toHaveCount(0);
  await expect(nav.getByRole('status')).toHaveText('No settings match “no such setting”.');
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: 'Appearance & behavior' })).toBeVisible();
  await page.getByRole('button', { name: 'Clear search settings' }).click();
  await expect(nav.getByRole('button')).toHaveCount(12);

  await search.fill('general');
  await expect(nav.getByRole('button')).toHaveCount(3);
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: 'Connections', exact: true })).toBeVisible();
});

test('design tokens follow the selected theme', async ({ page }) => {
  await openConnections(page);
  const token = (name: string) =>
    page.evaluate(
      (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(),
      name,
    );
  await page.getByRole('button', { name: 'Appearance', exact: true }).click();
  await page.getByRole('button', { name: 'Light', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  expect(await token('--color-bg')).toBe('#ffffff');
  await expect(page.locator('html')).toHaveCSS('background-color', 'rgb(255, 255, 255)');
  // Older variables are aliases of the tokens, so every screen follows the theme.
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
    'rgb(255, 255, 255)',
  );
  await page.getByRole('button', { name: 'Dark', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  expect(await token('--color-bg')).toBe('#111113');
  await expect(page.locator('html')).toHaveCSS('background-color', 'rgb(17, 17, 19)');
  await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(17, 17, 19)');
});

test('agent panel arrows select and focus tabs, wrapping at both ends', async ({ page }) => {
  await connectNative(page);
  const tabs = page.getByRole('tablist', { name: 'Agent details' });
  if (!(await tabs.isVisible())) {
    await page.getByRole('button', { name: 'Show agent details' }).click();
  }
  const resize = page.getByRole('separator', { name: 'Resize agent details' });
  if (await resize.isVisible()) {
    for (let step = 0; step < 8; step += 1) await resize.press('ArrowRight');
    await expect(resize).toHaveAttribute('aria-valuenow', '290');
  }
  const header = page.locator('.inspector-header');
  const { clientWidth, scrollWidth } = await header.evaluate((element) => ({
    clientWidth: element.clientWidth,
    scrollWidth: element.scrollWidth,
  }));
  expect(scrollWidth).toBeLessThanOrEqual(clientWidth);

  await page.getByRole('button', { name: 'Close agent details' }).focus();
  for (const [key, name] of [
    ['Tab', 'Agent'],
    ['ArrowRight', 'Screen'],
    ['ArrowRight', 'Routines'],
    ['ArrowRight', 'Agent'],
    ['ArrowLeft', 'Routines'],
  ]) {
    await page.keyboard.press(key);
    const selected = tabs.getByRole('tab', { name, exact: true });
    await expect(selected).toBeFocused();
    await expect(selected).toHaveCSS('outline-style', 'solid');
    await expect(selected).toHaveAttribute('aria-selected', 'true');
    await expect(tabs.locator('[tabindex="0"]')).toHaveCount(1);
    await expect(page.getByRole('tabpanel', { name, exact: true })).toBeVisible();
  }
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Agent connection settings' })).toBeFocused();
});

test('keyboard focus highlights the composer and consecutive chat messages render together', async ({
  page,
}) => {
  const native = await connectNative(page);
  native.event('user.message', { text: 'Can you check the release notes?' });
  native.event('user.message', { text: 'Please start with the desktop changes.' });
  native.event('assistant.message', { text: 'I checked the desktop notes.', calls: [] });
  native.finish('The installer changes are documented.');

  const rows = page.locator('.virtual-message');
  await expect(rows).toHaveCount(4);
  await expect(rows.locator('.message-content')).toHaveText([
    'Can you check the release notes?',
    'Please start with the desktop changes.',
    'I checked the desktop notes.',
    'The installer changes are documented.',
  ]);
  for (const index of [0, 2]) {
    await expect(rows.nth(index)).not.toHaveAttribute('data-grouped', 'true');
    const padding = await rows
      .nth(index)
      .locator('.message')
      .evaluate((row) => {
        return getComputedStyle(row).paddingTop;
      });
    const grouped = rows.nth(index + 1);
    await expect(grouped).toHaveAttribute('data-grouped', 'true');
    expect(
      parseFloat(
        await grouped.locator('.message').evaluate((row) => {
          return getComputedStyle(row).paddingTop;
        }),
      ),
    ).toBeLessThan(parseFloat(padding));
  }

  const userBubble = rows.nth(0).locator('.message-content');
  const comfortablePadding = await userBubble.evaluate((bubble) => {
    return parseFloat(getComputedStyle(bubble).paddingTop);
  });
  await openSettings(page, 'Appearance');
  await page.getByRole('button', { name: 'Compact', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-density', 'compact');
  await page.getByRole('button', { name: 'Close settings' }).click();
  expect(
    await userBubble.evaluate((bubble) => parseFloat(getComputedStyle(bubble).paddingTop)),
  ).toBeLessThan(comfortablePadding);

  const composer = page.locator('.composer');
  const input = page.getByRole('textbox', { name: 'Message your agent' });
  await input.fill('Thanks for checking.');
  await page.getByRole('button', { name: 'Send message' }).focus();
  await page.keyboard.press('Shift+Tab');
  await expect(input).toBeFocused();
  const focused = await composer.evaluate((form) => getComputedStyle(form).boxShadow);
  await expect(input).toHaveCSS('box-shadow', 'none');
  await input.blur();
  await expect(composer).not.toHaveCSS('box-shadow', focused);
});

test('chat, agent details and Settings fit the viewport in both themes', async ({ page }) => {
  const native = await connectNative(page);
  native.finish(`Build output:\n\n\`\`\`text\n${'long-build-output-'.repeat(20)}\n\`\`\``);
  await expect(page.locator('.code-block')).toBeVisible();

  const expectNoOverflow = async (selector: string) => {
    const sizes = await page.locator(selector).evaluate((element) => ({
      viewport: document.documentElement.clientWidth,
      documentWidth: document.documentElement.scrollWidth,
      client: element.clientWidth,
      scroll: element.scrollWidth,
    }));
    expect(sizes.documentWidth, 'document width').toBeLessThanOrEqual(sizes.viewport);
    expect(sizes.scroll, `${selector} width`).toBeLessThanOrEqual(sizes.client);
  };

  for (const theme of ['Light', 'Dark']) {
    await openSettings(page, 'Appearance');
    await page.getByRole('button', { name: theme, exact: true }).click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme.toLowerCase());
    await expectNoOverflow('.settings-body');
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Connections', exact: true })).toBeVisible();
    await expectNoOverflow('.settings-body');
    await page.getByRole('button', { name: 'Close settings' }).click();
    await expectNoOverflow('.conversation-scroll');

    const inspector = page.getByRole('complementary', { name: 'Agent details', exact: true });
    if (!(await inspector.isVisible())) {
      await page.getByRole('button', { name: 'Show agent details' }).click();
    }
    await expect(inspector).toBeVisible();
    await expectNoOverflow('.bot-inspector');
    await page.getByRole('button', { name: 'Close agent details' }).click();
  }
});
