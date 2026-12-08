import { expect, test } from '@playwright/test';
import { connectNative } from './native-fixture';

test('Native reconnect resumes from the last event and renders a missed reply once', async ({
  page,
}) => {
  const native = await connectNative(page);
  await page
    .getByRole('textbox', { name: 'Message your agent' })
    .fill('Continue after a disconnect');
  await page.getByRole('button', { name: 'Send message' }).click();
  await expect.poll(() => native.calls.filter((r) => r.method === 'turn.submit')).toHaveLength(1);
  const seen = native.event('assistant.message', { text: 'Visible before reconnect', calls: [] });
  const done = native.event('turn.done');
  await expect(
    page.locator('.message-content', { hasText: 'Visible before reconnect' }),
  ).toBeVisible();

  native.drop();
  native.event('user.message', { text: 'Sent from a second device' });
  const missed = native.finish('Recovered while offline');
  await expect
    .poll(() => native.calls.filter((r) => r.method === 'events.subscribe'))
    .toEqual([
      { method: 'events.subscribe', params: { fromSeq: 0 } },
      { method: 'events.subscribe', params: { fromSeq: done.seq } },
    ]);
  expect(
    native.ipc.filter((r) => r.command === 'open_runtime').map((r) => r.options.remember),
  ).toEqual([true, false]);
  await expect(
    page.locator('.message-content', { hasText: 'Recovered while offline' }),
  ).toBeVisible();
  native.repeat(seen);
  native.repeat(done);
  native.repeat(missed);
  native.finish('Live after reconnect');
  await expect(page.locator('.message-content', { hasText: 'Live after reconnect' })).toBeVisible();
  await expect(
    page.locator('.message-content', { hasText: 'Visible before reconnect' }),
  ).toHaveCount(1);
  await expect(
    page.locator('.message-content', { hasText: 'Recovered while offline' }),
  ).toHaveCount(1);
  expect(native.calls.filter((r) => r.method === 'turn.submit')).toHaveLength(1);
});
