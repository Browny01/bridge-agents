import { expect, test, type Page } from '@playwright/test';
import { connectNative, session } from './native-fixture';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message your agent' });
const stop = (page: Page) =>
  page.locator('.composer').getByRole('button', { name: 'Stop response' });

async function send(page: Page, text: string) {
  await composer(page).fill(text);
  await page.getByRole('button', { name: 'Send message', exact: true }).click();
}

test('local Native pairs, streams, accepts a steer and stops the current turn', async ({
  page,
}) => {
  const native = await connectNative(page);
  expect(native.ipc).toContainEqual({
    command: 'open_runtime',
    options: { url: 'http://127.0.0.1:9150', local: true, token: '', remember: true },
  });
  await send(page, 'Start a fixture turn');
  await expect.poll(() => native.calls.filter((r) => r.method === 'turn.submit')).toHaveLength(1);
  native.event('assistant.delta', { text: 'First streamed ' }, false);
  await expect(page.locator('.message-content', { hasText: 'First streamed' })).toBeVisible();
  native.event('assistant.delta', { text: 'chunk' }, false);
  await expect(page.locator('.message-content', { hasText: 'First streamed chunk' })).toBeVisible();

  await composer(page).fill('Use the shorter version');
  const steer = page.getByRole('button', { name: 'Send steering message' });
  await expect(steer).toBeVisible();
  await expect(stop(page)).toBeVisible();
  await steer.click();
  await expect
    .poll(() => native.calls.filter((r) => r.method === 'turn.submit'))
    .toEqual([
      { method: 'turn.submit', params: { session, text: 'Start a fixture turn' } },
      { method: 'turn.submit', params: { session, text: 'Use the shorter version' } },
    ]);
  await composer(page).fill('Keep it to one line');
  await composer(page).press('Enter');
  await expect
    .poll(() => native.calls.filter((r) => r.method === 'turn.submit').at(-1)?.params)
    .toEqual({ session, text: 'Keep it to one line' });
  await stop(page).click();
  await expect(stop(page)).toHaveCount(0);
  expect(native.calls).toContainEqual({ method: 'turn.cancel', params: { session } });
});

test('bundled runtime startup failure offers a working retry', async ({ page }) => {
  await connectNative(page, {}, 'retry');
});
test('development builds explain manual setup', async ({ page }) => {
  await connectNative(page, {}, 'manual');
});
test('remote setup keeps the host address and pairing token fields', async ({ page }) => {
  await page.goto('/');
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  await page.getByRole('button', { name: 'Connect to Bridge Native on another device' }).click();
  const form = page.locator('form.connection-form');
  await expect(form.getByText(/On the other device/)).toBeVisible();
  await expect(form.getByLabel('Pairing token')).toBeVisible();
});
