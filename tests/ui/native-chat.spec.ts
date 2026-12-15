import { Buffer } from 'node:buffer';
import { readFile } from 'node:fs/promises';
import { expect, test } from '@playwright/test';
import { connectNative, openSettings, session } from './native-fixture';

test('Native approval choices and countdown send and undo actions settle their cards', async ({
  page,
}) => {
  const native = await connectNative(page);
  const card = page.locator('.approval');
  const choices = [
    ['once', 'Allow once'],
    ['session', 'Allow for this conversation'],
    ['always', 'Always allow'],
    ['deny', 'Deny'],
  ];
  for (const [id, label] of choices) {
    native.event('approval.request', {
      id,
      title: 'Write a fixture note',
      choices: choices.map(([choice]) => choice),
    });
    await expect(card.getByText('Permission needed')).toBeVisible();
    await card.getByRole('button', { name: label, exact: true }).click();
    await expect(card).toHaveCount(0);
  }

  await page.clock.install();
  for (const [id, label] of [
    ['undo', 'Undo'],
    ['send', 'Send now'],
  ]) {
    native.event('approval.request', {
      id,
      kind: 'send',
      title: 'Send a fixture request',
      expires: Date.now() + 60_000,
      choices: ['send', 'undo'],
    });
    const countdown = card.getByText(/^Sending in \d+s$/);
    const before = await countdown.textContent();
    await page.clock.runFor(2000);
    await expect(countdown).not.toHaveText(before!);
    await card.getByRole('button', { name: label, exact: true }).click();
    await expect(card).toHaveCount(0);
  }
  expect(
    native.calls.filter((r) => r.method === 'approval.answer').map(({ params }) => params),
  ).toEqual([...choices, ['undo'], ['send']].map(([choice]) => ({ id: choice, choice })));
});

test('Bridge restores a Native file checkpoint from the tool result', async ({ page }) => {
  const native = await connectNative(page, { 'checkpoints.restore': () => ({ ok: true }) });
  await openSettings(page, 'Appearance');
  await page.getByLabel('Show tool activity in chats').check();
  await page.getByRole('button', { name: 'Close settings' }).click();

  native.event('assistant.message', {
    text: 'Making a fixture edit.',
    calls: [{ id: 'edit-note', name: 'run', args: '{"code":"write note"}' }],
  });
  native.event('cell.start', { call: 'edit-note', code: 'write note' });
  native.event('cell.result', {
    call: 'edit-note',
    content: 'Saved note',
    receipt: 'Updated note',
    checkpoint: 'saved',
    changedCount: 1,
  });
  native.finish('The note was updated.');
  await page.locator('.tool-result').locator('summary').click();
  await page.getByRole('button', { name: 'Undo file changes (1 file)' }).click();
  await expect(page.getByRole('button', { name: 'Files restored' })).toBeDisabled();
  expect(native.calls).toContainEqual({
    method: 'checkpoints.restore',
    params: { session, call: 'edit-note' },
  });
});

test('Native uploads a selected file and downloads an agent-shared file', async ({ page }) => {
  const report = Buffer.from('name,total\nFixture,7\n');
  const native = await connectNative(page, {
    'blobs.write': () => ({ handle: 'h:notes', size: 11 }),
    'blobs.read': () => ({ data: report.toString('base64'), size: report.length }),
  });
  await page.getByRole('button', { name: 'Message options' }).click();
  const picker = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Attach files or images' }).click();
  await (
    await picker
  ).setFiles({
    name: 'notes.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('hello notes'),
  });
  await page.getByRole('textbox', { name: 'Message your agent' }).fill('Use the attached notes');
  await page.getByRole('button', { name: 'Send message' }).click();
  await expect
    .poll(() => native.calls.find((r) => r.method === 'turn.submit')?.params)
    .toEqual({
      session,
      text: 'Use the attached notes',
      attachments: [{ handle: 'h:notes', name: 'notes.txt', mime: 'text/plain' }],
    });
  expect(native.calls).toContainEqual({
    method: 'blobs.write',
    params: { name: 'notes.txt', more: false, data: Buffer.from('hello notes').toString('base64') },
  });
  native.event('cell.result', {
    call: 'share',
    files: [{ name: 'report.csv', handle: 'h:report', mime: 'text/csv', size: report.length }],
  });
  native.finish('Here is the fixture report.');
  await expect(page.getByRole('button', { name: 'Download notes.txt' })).toBeVisible();
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Download report.csv' }).click();
  const result = await download;
  expect(result.suggestedFilename()).toBe('report.csv');
  expect(await readFile(await result.path())).toEqual(report);
  expect(native.calls.find((r) => r.method === 'blobs.read')?.params).toMatchObject({
    handle: 'h:report',
  });
});

test('Native chat has no token bar and never offers to load older messages', async ({ page }) => {
  const native = await connectNative(page, {
    'usage.summary': () => ({
      today: { cost: 0, tokens: 1200, calls: 3 },
      conversation: { cost: 0, tokens: 500, calls: 2 },
      next: { cost: 0, tokens: 100, priced: false },
    }),
  });
  // A brand-new, empty conversation: no history button, no token counters.
  await expect(page.getByPlaceholder('Message Fixture Agent')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Load older messages' })).toHaveCount(0);
  await expect(page.getByText(/tokens today|this conversation|next step/i)).toHaveCount(0);
  native.event('user.message', { text: 'Hello' });
  native.finish('Hi there.');
  await expect(
    page.getByRole('region', { name: 'Conversation' }).getByText('Hi there.'),
  ).toBeVisible();
  await expect(page.getByRole('button', { name: 'Load older messages' })).toHaveCount(0);
  await expect(page.getByText(/tokens today|next step/i)).toHaveCount(0);
  await expect(page.getByText(/manages this from runtime files/)).toHaveCount(0);
  expect(native.calls.map((c) => c.method)).not.toContain('usage.summary');
});

test('system notifications default off, respect denial, and send only generic text after opt-in', async ({
  page,
}) => {
  const native = await connectNative(page);
  await page.evaluate(() => Object.defineProperty(document, 'hasFocus', { value: () => false }));
  await openSettings(page, 'Appearance');
  const toggle = page.getByLabel('System notifications', { exact: true });
  await expect(toggle).not.toBeChecked();
  native.finish('Private fixture reply before opting in.');
  native.permission('denied');
  await toggle.click();
  await expect(
    page.getByText('Notifications are blocked for Bridge.', { exact: false }),
  ).toBeVisible();
  await expect(toggle).not.toBeChecked();
  expect(
    native.ipc.filter((r) => r.command === 'system_notification').map((r) => r.options),
  ).toEqual([{ request: true }]);

  native.permission('granted');
  await toggle.click();
  await expect(toggle).toBeChecked();
  await page.reload();
  await expect(page.getByPlaceholder('Message Fixture Agent')).toBeVisible();
  await page.evaluate(() => Object.defineProperty(document, 'hasFocus', { value: () => false }));
  await openSettings(page, 'Appearance');
  await expect(toggle).toBeChecked();
  await page.getByRole('button', { name: 'Close settings' }).click();
  native.finish('Private fixture reply after opting in.');
  await expect
    .poll(() => native.ipc.filter((r) => r.command === 'system_notification').at(-1)?.options)
    .toEqual({
      request: false,
      title: 'Fixture Agent finished',
      body: 'The reply is ready in Bridge.',
    });
});
