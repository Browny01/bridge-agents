import { Buffer } from 'node:buffer';
import { expect, test } from '@playwright/test';
import { connectNative, openSettings, settingsSection } from './native-fixture';

test('Native routines preview plain English, pause, resume, run and show history', async ({
  page,
}) => {
  const when = 'every weekday at 9am';
  let routine = {
    id: 'daily',
    name: '',
    description: 'Weekdays at 09:00',
    enabled: true,
    running: false,
  };
  const native = await connectNative(page, {
    'routines.list': () => (routine.name ? [routine] : []),
    'routines.preview': () => ({
      description: 'Weekdays at 09:00',
      next: ['Mon 09:00', 'Tue 09:00'],
    }),
    'routines.save': (params) => {
      routine = { ...routine, ...params };
      return routine;
    },
    'routines.trigger': () => {
      routine.running = true;
      return { ok: true };
    },
    'routines.runs': () => [
      {
        run: 1,
        started: 1794396840000,
        status: 'done',
        mode: 'script',
        tokens: 12,
        summary: 'Fixture output',
      },
    ],
  });
  await openSettings(page, 'Routines & tasks');
  await page.getByRole('button', { name: 'Create routine' }).click();
  const editor = page.getByRole('dialog', { name: 'Create routine' });
  await editor.getByLabel('Name', { exact: true }).fill('Daily briefing');
  await editor.getByPlaceholder('every weekday at 9am').fill(when);
  await expect(editor.getByText('Weekdays at 09:00 · next: Mon 09:00, Tue 09:00')).toBeVisible();
  await editor.getByLabel('Instructions', { exact: true }).fill('Read the fixture notes');
  await editor.getByRole('button', { name: 'Create routine', exact: true }).click();
  const row = page.locator('.task-row', { hasText: 'Daily briefing' });
  await expect(row).toContainText('Scheduled');
  await row.getByRole('button', { name: 'Pause routine' }).click();
  await expect(row).toContainText('Paused');
  await row.getByRole('button', { name: 'Resume routine' }).click();
  await expect(row).toContainText('Scheduled');
  page.once('dialog', (dialog) => void dialog.accept());
  await row.getByRole('button', { name: 'Run now' }).click();
  await expect(row).toContainText('Running');
  await row.getByRole('button', { name: 'History' }).click();
  await expect(page.getByRole('heading', { name: 'Execution history' })).toBeVisible();
  await expect(page.getByText('script · 12 tokens · Fixture output')).toBeVisible();
  expect(native.calls).toEqual(
    expect.arrayContaining([
      { method: 'routines.preview', params: { when } },
      {
        method: 'routines.save',
        params: expect.objectContaining({
          agent: 'fixture',
          when,
          name: 'Daily briefing',
          prompt: 'Read the fixture notes',
        }),
      },
      { method: 'routines.save', params: { id: 'daily', enabled: false } },
      { method: 'routines.save', params: { id: 'daily', enabled: true } },
      { method: 'routines.trigger', params: { id: 'daily' } },
      { method: 'routines.runs', params: { id: 'daily' } },
    ]),
  );
});

test('Native memory edits, forgets, shows a diff and undoes the change', async ({ page }) => {
  let belief = { scope: 'shared', subject: 'Units', text: 'Use imperial units' };
  const fields = { profile: '', persona: '' };
  let forgotten = false;
  const native = await connectNative(page, {
    'memory.list': () => ({ ...fields, beliefs: forgotten ? [] : [belief] }),
    'memory.history': () =>
      forgotten
        ? [{ commit: 'removed', at: Date.now(), message: 'Forget Units', files: ['units.md'] }]
        : [],
    'memory.write': ({ kind, text }) => {
      if (kind === 'profile' || kind === 'persona') fields[kind] = String(text);
      else belief = { ...belief, text: String(text) };
      return { ok: true };
    },
    'memory.forget': () => {
      forgotten = true;
      return { ok: true };
    },
    'memory.show': () => ({ diff: '-Use metric units' }),
    'memory.revert': () => {
      forgotten = false;
      return { ok: true };
    },
  });
  await openSettings(page, 'Memory');
  const settings = [
    ['About you (user.md)', 'profile', 'Keep replies short'],
    ['Persona', 'persona', 'Use a plain voice'],
  ];
  for (const [index, [label, kind, text]] of settings.entries()) {
    const editor = page.getByRole('textbox', { name: label, exact: true });
    const save = page
      .locator('.memory-editor + .memory-actions')
      .nth(index)
      .getByRole('button', { name: 'Save' });
    // An unsaved draft in the other editor must survive the reload this save triggers.
    const other = page.getByRole('textbox', { name: settings[1 - index][0], exact: true });
    const draft = `Draft ${index}`;
    await other.fill(draft);
    const reloads = () => native.calls.filter((call) => call.method === 'memory.list').length;
    const before = reloads();
    await editor.fill(text);
    await save.click();
    // The save reloads memory; only after that reload are the shown values meaningful.
    await expect.poll(reloads).toBeGreaterThan(before);
    await expect(save).toBeDisabled();
    await expect(editor).toHaveValue(text);
    await expect(other).toHaveValue(draft);
    expect(native.calls).toContainEqual({
      method: 'memory.write',
      params: { agent: 'fixture', kind, text },
    });
  }
  const memory = page.locator('.memory-item', { hasText: 'Units' });
  await expect(memory).toContainText('Use imperial units');
  await memory.getByRole('button', { name: 'Edit' }).click();
  await memory.getByRole('textbox', { name: 'Edit Units' }).fill('Use metric units');
  await memory.getByRole('button', { name: 'Save' }).click();
  await expect(memory).toContainText('Use metric units');
  await memory.getByRole('button', { name: 'Forget' }).click();
  await expect(page.getByText('Nothing saved yet.')).toBeVisible();
  await page.getByText('Forget Units', { exact: true }).click();
  await expect(page.getByText('-Use metric units', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Undo this change' }).click();
  await expect(memory).toContainText('Use metric units');
  expect(native.calls).toEqual(
    expect.arrayContaining([
      {
        method: 'memory.write',
        params: {
          agent: 'fixture',
          kind: 'belief',
          subject: 'Units',
          text: 'Use metric units',
          shared: true,
        },
      },
      { method: 'memory.forget', params: { agent: 'fixture', subject: 'Units', shared: true } },
      { method: 'memory.show', params: { commit: 'removed' } },
      { method: 'memory.revert', params: { agent: 'fixture', commit: 'removed' } },
    ]),
  );
});

test('Native skills and MCP settings persist fixture changes', async ({ page }) => {
  let skillEnabled = true;
  let server: { name: string; url: string; enabled: boolean; source: string } | undefined;
  const native = await connectNative(page, {
    'skills.list': () => [
      { name: 'research', description: 'Search the notes', enabled: skillEnabled },
    ],
    'skills.configure': ({ disabled }) => {
      skillEnabled = !(disabled as string[]).includes('research');
      return { ok: true };
    },
    'mcp.list': () => (server ? [server] : []),
    'mcp.configure': (params) => {
      if (params.action === 'add')
        server = {
          name: String(params.name),
          url: String((params.config as { url: string }).url),
          enabled: true,
          source: 'config',
        };
      if (params.action === 'enabled' && server)
        server.enabled = (params.names as string[]).includes(server.name);
      if (params.action === 'remove') server = undefined;
      return params.action === 'test' ? { tools: ['fixture_search'] } : { ok: true };
    },
  });
  await openSettings(page, 'Skills & tools');
  const skill = page.getByRole('checkbox', { name: /research/ });
  await expect(skill).toBeChecked();
  await skill.uncheck();
  await page.getByRole('button', { name: 'Save enabled capabilities' }).click();
  await expect(page.getByText('Saved.', { exact: true })).toBeVisible();
  await settingsSection(page, 'MCP servers');
  await page.getByRole('button', { name: 'Add MCP server' }).click();
  const add = page.getByRole('dialog', { name: 'Add MCP server' });
  await add.getByLabel('Name', { exact: true }).fill('notes');
  await add.getByLabel('HTTP URL').fill('https://fixture.invalid/mcp');
  await add.getByRole('button', { name: 'Add server' }).click();
  const row = page.locator('.mcp-connected-row', { hasText: 'notes' });
  await expect(row).toContainText('Enabled');
  await row.getByRole('checkbox', { name: 'Disable notes' }).click();
  await expect(row).toContainText('Disabled');
  await row.getByRole('checkbox', { name: 'Enable notes' }).click();
  await row.getByRole('button', { name: 'More actions for notes' }).click();
  await page.getByRole('menuitem', { name: 'Test connection' }).click();
  await expect(page.getByText('1 tools available.')).toBeVisible();
  await row.getByRole('button', { name: 'More actions for notes' }).click();
  await page.getByRole('menuitem', { name: 'Edit', exact: true }).click();
  const edit = page.getByRole('dialog', { name: 'Edit notes' });
  await edit.getByLabel('New API key or bearer token').fill('fixture-token');
  await edit.getByRole('button', { name: 'Save credential' }).click();
  await expect(edit).toHaveCount(0);
  page.once('dialog', (dialog) => void dialog.accept());
  await row.getByRole('button', { name: 'More actions for notes' }).click();
  await page.getByRole('menuitem', { name: 'Remove' }).click();
  await expect(row).toHaveCount(0);
  await settingsSection(page, 'Skills & tools');
  await expect(skill).not.toBeChecked();

  expect(native.calls).toEqual(
    expect.arrayContaining([
      { method: 'skills.configure', params: { disabled: ['research'] } },
      {
        method: 'mcp.configure',
        params: expect.objectContaining({
          action: 'add',
          name: 'notes',
          config: { url: 'https://fixture.invalid/mcp' },
        }),
      },
      { method: 'mcp.configure', params: { action: 'enabled', names: [] } },
      { method: 'mcp.configure', params: { action: 'enabled', names: ['notes'] } },
      { method: 'mcp.configure', params: { action: 'test', name: 'notes' } },
      {
        method: 'mcp.configure',
        params: { action: 'credential', name: 'notes', value: 'fixture-token' },
      },
      { method: 'mcp.configure', params: { action: 'remove', name: 'notes' } },
    ]),
  );
});

test('a Native agent template saves the studio photo from the live preview', async ({ page }) => {
  const agents = [
    { id: 'fixture', name: 'Fixture Agent', model: 'mock/scripted', sessionId: 'fixture-chat' },
  ];
  const native = await connectNative(page, {
    'agents.list': () => agents,
    'agents.create': (params) => {
      const agent = {
        id: 'researcher',
        name: String(params.name),
        model: 'mock/scripted',
        sessionId: '',
      };
      agents.push(agent);
      return agent;
    },
    'agents.update': ({ id, name }) => {
      const agent = agents.find((entry) => entry.id === id)!;
      agent.name = String(name);
      return agent;
    },
    'sessions.list': (params) =>
      params.agent === 'fixture'
        ? [{ id: 'fixture-chat', title: 'Fixture chat', created: 1794396840000 }]
        : [],
  });
  const sidebar = page.getByRole('button', { name: 'Show agents' });
  if (await sidebar.isVisible()) await sidebar.click();
  await page.getByRole('button', { name: 'Add agent or group' }).click();
  await page.getByRole('menuitem', { name: 'New agent', exact: true }).click();
  const editor = page.getByRole('dialog');
  await editor.getByRole('button', { name: /^Researcher/ }).click();
  await editor.getByRole('textbox', { name: 'Name', exact: true }).fill('Fixture Research');
  await expect(editor.getByRole('complementary', { name: 'Preview' })).toContainText(
    'Hi, I’m Fixture Research.',
  );
  const picker = page.waitForEvent('filechooser');
  await editor.getByRole('button', { name: 'Use a photo' }).click();
  await (
    await picker
  ).setFiles({
    name: 'avatar.png',
    mimeType: 'image/png',
    buffer: Buffer.from(
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNQaDgAAAIkAWHdFJqQAAAAAElFTkSuQmCC',
      'base64',
    ),
  });
  await expect(editor.getByRole('button', { name: 'Change photo' })).toBeVisible();
  await editor.getByRole('button', { name: 'Create agent', exact: true }).click();
  await expect(editor).toHaveCount(0);
  await expect(page.locator('.chat-header')).toContainText('Fixture Research');
  expect(native.calls.find((r) => r.method === 'agents.create')?.params).toMatchObject({
    name: 'fixture-research',
    persona: expect.stringContaining('careful researcher'),
    meta: { image: expect.stringMatching(/^data:image\//) },
  });
});

test('file memory remains editable when Git history is unavailable', async ({ page }) => {
  const native = await connectNative(page, {
    'memory.list': () => ({ profile: 'File-backed', memoryHistory: false, beliefs: [] }),
  });
  await openSettings(page, 'Memory');
  await expect(page.getByText(/Install Git and restart Bridge Native/)).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'About you (user.md)' })).toBeEditable();
  expect(native.calls.some((call) => call.method === 'memory.history')).toBe(false);
});
