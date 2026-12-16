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
  await page.getByRole('button', { name: 'Add connection' }).click();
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
  await page.getByRole('button', { name: 'Add connection' }).click();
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

test('saved connections show a platform logo and name only when the platform is certain', async ({
  page,
}) => {
  // Paused, so Bridge lists them without trying to connect.
  const saved = [
    { id: 'c-ollama', name: 'Saved Ollama', provider: 'openai', platform: 'ollama' },
    { id: 'c-unknown-openai', name: 'Unknown server', provider: 'openai', platform: 'gone' },
    { id: 'c-legacy-openai', name: 'Legacy server', provider: 'openai' },
    { id: 'c-unknown-link', name: 'Unknown link', provider: 'link', platform: 'new-bot' },
    { id: 'c-dots', name: 'Saved Dots', provider: 'link', platform: 'openai-dots' },
    { id: 'c-unknown-acp', name: 'Unknown coder', provider: 'acp', platform: 'other-cli' },
    { id: 'c-hermes', name: 'Remote Hermes', provider: 'hermes' },
    { id: 'c-a2a', name: 'Legacy A2A', provider: 'a2a' },
    { id: 'c-mismatch', name: 'Mismatched', provider: 'openai', platform: 'muse-code' },
  ].map((c) => ({ url: 'http://127.0.0.1:9', ...c }));
  await page.addInitScript((configs) => {
    if (sessionStorage.getItem('seeded')) return;
    sessionStorage.setItem('seeded', '1');
    localStorage.setItem('bridge.connections.v1', JSON.stringify(configs));
    localStorage.setItem('bridge.connections.paused.v1', JSON.stringify(configs.map((c) => c.id)));
  }, saved);
  await connectNative(page);
  await openSettings(page, 'Connections');
  const rows = page.locator('.connection-row');
  // Connection name → [logo, platform name in the subtitle].
  const expected: Record<string, [string, string]> = {
    'Saved Ollama': ['ollama', 'Ollama'],
    'Unknown server': ['fallback', 'OpenAI-compatible API'],
    'Legacy server': ['fallback', 'OpenAI-compatible API'],
    'Unknown link': ['fallback', 'Agent Link'],
    'Saved Dots': ['openai-dots', 'OpenAI Dots'],
    'Unknown coder': ['fallback', 'ACP agent'],
    'Remote Hermes': ['hermes', 'Hermes Agent'],
    'Legacy A2A': ['a2a', 'A2A agent'],
    Mismatched: ['fallback', 'OpenAI-compatible API'],
  };
  for (const [name, [logo, label]] of Object.entries(expected)) {
    const row = rows.filter({ has: page.getByText(name, { exact: true }) });
    await expectMark(row.locator('.s-row-icon'), logo);
    await expect(row.locator('.s-row-copy small')).toHaveText(new RegExp(`^${label}( · |$)`));
  }
  // The local Bridge Native connection keeps its name too.
  await expect(rows.filter({ hasText: 'This computer' }).locator('.s-row-copy small')).toHaveText(
    'Bridge Native · This computer',
  );
});
