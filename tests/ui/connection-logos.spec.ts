import { expect, test, type Locator } from '@playwright/test';
import { platforms } from '@bridge/agents';
import { connectNative, openSettings } from './native-fixture';

/** Every row's leading tile shows a loaded official mark, or the neutral fallback icon. */
async function expectMark(tile: Locator, logo: string) {
  await expect(tile).toBeVisible();
  await expect(tile).toHaveAttribute('data-logo', logo);
  if (logo === 'fallback') {
    await expect(tile.locator('svg')).toBeVisible();
    return;
  }
  const marks = tile.locator('img, .platform-mark');
  expect(await marks.count()).toBeGreaterThan(0);
  for (const mark of await marks.all()) {
    await expect(mark).toBeVisible();
    const loaded = await mark.evaluate(async (el) => {
      if (el instanceof HTMLImageElement) return el.complete && el.naturalWidth > 0;
      // A mono mark is a CSS mask: fetch its file the same way the browser does.
      const url = /url\("?(.*?)"?\)/.exec(getComputedStyle(el).maskImage)?.[1];
      if (!url) return false;
      const res = await fetch(url);
      return res.ok && (res.headers.get('content-type') ?? '').includes('svg');
    });
    expect(loaded, `${logo} mark loads`).toBe(true);
  }
}

test('every agent platform row shows its official logo or a neutral fallback', async ({ page }) => {
  await connectNative(page);
  await openSettings(page, 'Connections');
  const group = page.getByRole('region', { name: 'Settings page' });
  const rows = group.locator('.platform-row');
  await expect(rows).toHaveCount(platforms.length);
  for (const [i, p] of platforms.entries()) {
    const row = rows.nth(i);
    await expect(row).toContainText(p.name);
    await expectMark(row.locator('.s-row-icon'), p.id === 'openai-compatible' ? 'fallback' : p.id);
  }
  // The combined ACP row shows Claude Code, Codex, Gemini CLI and goose together.
  await expect(rows.last().locator('.platform-mark')).toHaveCount(4);

  // Saved connections and the local Hermes row reuse the same tiles.
  const saved = group.locator('.connection-row').first();
  await expectMark(saved.locator('.s-row-icon'), 'bridge-native');
  const hermes = group.locator('.s-row', { hasText: 'Local Hermes' });
  await expectMark(hermes.locator('.s-row-icon'), 'hermes');
});

test('one-colour marks follow the text colour, so they stay visible in dark mode', async ({
  page,
}) => {
  await connectNative(page);
  await openSettings(page, 'Connections');
  const ollama = page.locator('.platform-row [data-logo="ollama"] .platform-mark');
  for (const theme of ['light', 'dark'] as const) {
    await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
    const [fill, text] = await ollama.evaluate((el) => [
      getComputedStyle(el).backgroundColor,
      getComputedStyle(el.parentElement!).color,
    ]);
    expect(fill).toBe(text);
  }
});
