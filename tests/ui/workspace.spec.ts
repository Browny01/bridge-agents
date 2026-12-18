import { expect, test, type Locator, type Page } from '@playwright/test';
import { settingsSection } from './native-fixture';

async function bots(page: Page) {
  // Test-only data injected into the real UI; no fixture content is bundled with Bridge.
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const profiles = [
      {
        id: 'chief',
        name: 'Chief of Staff',
        preview: 'The release notes are ready.',
        sessionId: 'chief-chat',
        lastActive: 1794396840,
      },
      {
        id: 'research',
        name: 'Research',
        preview: 'I found three useful references.',
        sessionId: 'research-chat',
      },
      {
        id: 'inbox',
        name: 'Inbox Manager',
        preview: 'Your inbox is up to date.',
        sessionId: 'inbox-chat',
      },
    ];
    const conversations = {
      'chief-chat': {
        messages: [
          { id: '1', role: 'user', content: 'What’s the latest on the release?' },
          {
            id: '2',
            role: 'assistant',
            content: 'The desktop build is ready. I’ve also collected the remaining mobile checks.',
          },
          {
            id: '3',
            role: 'assistant',
            content:
              'The release notes include the new agent sidebar, conversation history, and computer controls.',
          },
          { id: '4', role: 'user', content: 'Great. Let’s review the notes before publishing.' },
          {
            id: '5',
            role: 'assistant',
            content: 'Ready when you are. We can work through them together.',
          },
        ],
        running: false,
        approvals: [],
      },
      'research-chat': {
        messages: [{ id: 'r', role: 'assistant', content: 'I found three useful references.' }],
        running: false,
        approvals: [],
      },
    };
    useBridge.setState({
      status: 'connected',
      profile: 'chief',
      profiles,
      activeId: 'chief-chat',
      conversations,
      sessions: [{ id: 'chief-chat', title: 'Release planning', startedAt: 1794396840 }],
      provider: {
        capabilities: { attachments: true },
        models: async () => ({
          providers: [
            {
              id: 'connected',
              name: 'My provider',
              connected: true,
              models: ['model-one', 'model-two'],
            },
          ],
        }),
        readArtifact: async () =>
          'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jv1sAAAAASUVORK5CYII=',
        management: {
          read: async (section: string) =>
            section === 'tasks'
              ? { jobs: [] }
              : section === 'capabilities'
                ? {
                    skills: [{ name: 'research', enabled: true, description: 'Research skill' }],
                    toolsets: [],
                  }
                : {},
          write: async () => ({ ok: true }),
        },
        profiles: async () => profiles,
        describeProfile: async () => ({
          description: 'Test description',
          soul: 'Be concise',
          model: '',
          provider: '',
        }),
        configureProfile: async (id: string, settings: { title: string }) => {
          const p = profiles.find((p) => p.id === id);
          if (p) p.name = settings.title;
        },
        createProfile: async (name: string) => {
          profiles.push({ id: name, name, preview: '', sessionId: '' });
          return { id: name, warnings: [] };
        },
        sessions: async (profile: string) =>
          Object.hasOwn(conversations, `${profile}-chat`)
            ? [{ id: `${profile}-chat`, title: 'Conversation', startedAt: 1794396840 }]
            : [],
        resume: async (id: keyof typeof conversations) => ({ id, ...conversations[id] }),
        subscribe: () => () => {},
        computer: {
          status: async () => ({
            supported: true,
            installed: false,
            running: false,
            missing: [],
            lease: { holder: 'agent', epoch: 0 },
          }),
        },
      },
    });
  });
}

test('Bridge onboarding, settings, theme, and honest browser connection state', async ({
  page,
}, info) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto('/');
  await expect(page).toHaveTitle('Bridge');
  await expect(page.getByRole('heading', { name: 'Welcome to Bridge' })).toBeVisible();
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  await expect(page.getByText('You’re in the browser preview.')).toBeVisible();
  await settingsSection(page, 'Appearance');
  await page.getByRole('button', { name: 'Light', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.getByRole('button', { name: 'Dark', exact: true }).click();
  await settingsSection(page, 'Connections');
  await page.getByRole('button', { name: 'Connect local Hermes' }).click();
  await expect(
    page.getByRole('alert').filter({ hasText: 'Open Bridge with npm run tauri dev' }).first(),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Back to app' }).click();
  await page.getByRole('button', { name: 'Dismiss error' }).click();
  await page.screenshot({ path: `test-results/${info.project.name}-disconnected.png` });
  expect(errors).toEqual([]);
});

test('bot-only sidebar, filtering, session switching, creation, and footer actions', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  const sidebar = page.getByRole('complementary', { name: 'Agents', exact: true });
  await expect(sidebar.getByRole('button', { name: 'Plugins', exact: true })).toBeVisible();
  await expect(sidebar.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
  await sidebar.getByRole('textbox', { name: 'Search agents' }).fill('research');
  await expect(sidebar.locator('.bot-row')).toHaveCount(1);
  await sidebar.locator('.bot-row').click();
  await expect(page.locator('.chat-header')).toContainText('Research');
  await expect(page.locator('.message-content')).toHaveText('I found three useful references.');
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await sidebar.getByRole('textbox', { name: 'Search agents' }).fill('');
  await sidebar.getByRole('button', { name: 'Plugins', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Plugins' })).toBeVisible();
  await page.getByRole('button', { name: 'Close plugins' }).click();
  await sidebar.getByRole('button', { name: 'Add agent or group', exact: true }).click();
  await page.getByRole('menuitem', { name: 'New agent', exact: true }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.getByRole('button', { name: /^Blank/ }).click();
  await page.getByRole('textbox', { name: 'Name', exact: true }).fill('planner');
  await page.getByRole('button', { name: 'Create agent', exact: true }).click();
  await expect(page.getByRole('dialog')).not.toBeVisible();
  await expect(page.locator('.chat-header')).toContainText('planner');
  await expect(page.getByText('Start a conversation.', { exact: true })).toBeVisible();
});

test('reference layout, bubbles, composer, details, themes and history', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await expect(page.locator('.message-content')).toHaveCount(5);
  if (info.project.name === 'desktop') {
    await expect(page.getByRole('complementary', { name: 'Agent details' })).toBeVisible();
    const resize = page.getByRole('separator', { name: 'Resize agent details' });
    await resize.focus();
    await page.keyboard.press('ArrowLeft');
    await expect(resize).toHaveAttribute('aria-valuenow', '460');
  } else {
    await page.getByRole('button', { name: 'Show agent details' }).click();
  }
  await page.getByRole('tab', { name: 'Routines' }).click();
  await expect(page.getByRole('heading', { name: 'Routines' })).toBeVisible();
  await page.getByRole('button', { name: 'Close agent details' }).click();
  await page.getByRole('button', { name: 'Message options' }).click();
  await page.getByRole('menuitem', { name: 'Choose model' }).click();
  await expect(page.getByRole('combobox', { name: 'Connected provider' })).toBeVisible();
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  await page.keyboard.press('Control+k');
  await page.getByPlaceholder('Search conversations and actions').fill('new conversation');
  await page.getByRole('button', { name: 'New conversation', exact: true }).click();
  await expect(page.getByText('Start a conversation.', { exact: true })).toBeVisible();
  await bots(page);
  if (info.project.name === 'desktop')
    await page.getByRole('button', { name: 'Show agent details' }).click();
  for (const theme of ['dark', 'light']) {
    await page.evaluate(async (theme) => {
      const source = '/src/lib/store.ts';
      const { useBridge } = await import(source);
      useBridge.getState().setTheme(theme);
    }, theme);
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await page.screenshot({ path: `test-results/${info.project.name}-${theme}-chat.png` });
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('legacy device preferences survive the Bridge rename', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('orbit.theme', 'light');
    localStorage.setItem(
      'orbit.connections.v1',
      JSON.stringify([
        { id: 'old', name: 'Saved Hermes', provider: 'hermes', url: 'https://hermes.example.com' },
      ]),
    );
  });
  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.locator('.welcome').getByRole('button', { name: 'Connect your first agent' }).click();
  await expect(page.getByText('Saved Hermes', { exact: true })).toBeVisible();
});

test('agent settings live in the side panel: edit, restyle, save and delete', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  const saved: Record<string, unknown>[] = [];
  const deleted: string[] = [];
  await page.exposeFunction('recordSave', (v: Record<string, unknown>) => saved.push(v));
  await page.exposeFunction('recordDelete', (id: string) => deleted.push(id));
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const p = useBridge.getState().provider;
    const w = window as unknown as {
      recordSave: (v: unknown) => void;
      recordDelete: (id: string) => void;
    };
    useBridge.setState({
      provider: {
        ...p,
        configureProfile: async (id: string, settings: Record<string, unknown>) => {
          w.recordSave(settings);
          await p.configureProfile(id, settings);
        },
        deleteProfile: async (id: string) => {
          w.recordDelete(id);
          const profiles = useBridge.getState().profiles.filter((x: { id: string }) => x.id !== id);
          useBridge.setState({
            provider: { ...useBridge.getState().provider, profiles: async () => profiles },
          });
          return { conversations: 1 };
        },
      },
    });
  });
  await page.getByRole('button', { name: 'Conversation options' }).click();
  await page.getByRole('menuitem', { name: 'Agent settings', exact: true }).click();
  const panel = page.getByRole('tabpanel', { name: 'Agent' });
  await expect(panel.getByRole('textbox', { name: 'Description', exact: true })).toHaveValue(
    'Test description',
  );
  await expect(panel.getByRole('button', { name: 'Edit instructions' })).toContainText(
    'Be concise',
  );
  await panel.getByRole('textbox', { name: 'Name', exact: true }).fill('My Chief');
  await panel.getByRole('button', { name: 'Change look' }).click();
  await panel.getByRole('button', { name: 'Hexagon shape' }).click();
  await panel.getByRole('button', { name: 'Letters or emoji' }).click();
  await panel.getByRole('textbox', { name: 'Letters or emoji' }).fill('MC');
  await panel.getByRole('button', { name: 'Gradient' }).click();
  // The long-instructions editor writes back to the same field.
  await panel.getByRole('button', { name: 'Edit', exact: true }).click();
  await page.getByRole('textbox', { name: 'Instructions (full editor)' }).fill('Be brief.');
  await page.getByRole('button', { name: 'Done' }).click();
  await page.getByRole('button', { name: 'Save changes', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Unsaved changes' })).toHaveCount(0);
  await expect(page.locator('.chat-header')).toContainText('My Chief');
  expect(saved.at(-1)).toMatchObject({
    title: 'My Chief',
    shape: 'hexagon',
    glyph: 'MC',
    soul: 'Be brief.',
    description: 'Test description',
  });
  expect(String(saved.at(-1)?.color2)).toMatch(/^#[0-9a-f]{6}$/);
  // Deleting asks first, then moves to another agent.
  await panel.getByRole('button', { name: 'Delete My Chief' }).click();
  await page.getByRole('button', { name: 'Delete agent', exact: true }).click();
  await expect(page.locator('.chat-header')).toContainText('Research');
  expect(deleted).toEqual(['chief']);
});

test('new agents start from a template with a look you can shuffle', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  const created: unknown[] = [];
  await page.exposeFunction('recordCreate', (v: unknown) => created.push(v));
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const p = useBridge.getState().provider;
    const w = window as unknown as { recordCreate: (v: unknown) => void };
    useBridge.setState({
      provider: {
        ...p,
        createProfile: async (name: string, options: unknown) => {
          w.recordCreate({ name, options });
          return p.createProfile(name, options);
        },
      },
    });
  });
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page.getByRole('button', { name: 'Add agent or group' }).click();
  await page.getByRole('menuitem', { name: 'New agent', exact: true }).click();
  await page.getByRole('button', { name: /^Researcher/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('textbox', { name: 'Instructions', exact: true })).toHaveValue(
    /careful researcher/,
  );
  await dialog.getByRole('textbox', { name: 'Name', exact: true }).fill('Deep Dive');
  await expect(dialog.getByRole('complementary', { name: 'Preview' })).toContainText(
    'Hi, I’m Deep Dive.',
  );
  await dialog.getByRole('button', { name: 'Shuffle' }).click();
  await dialog.getByRole('button', { name: 'Create agent', exact: true }).click();
  await expect(dialog).not.toBeVisible();
  await expect(page.locator('.chat-header')).toContainText('Deep Dive');
  expect(created[0]).toMatchObject({ name: 'deep-dive' });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('starting the screen without a stream says why instead of doing nothing', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const p = useBridge.getState().provider;
    const status = {
      supported: true,
      installed: true,
      running: false,
      missing: [],
      lease: { holder: 'agent', epoch: 0 },
    };
    useBridge.setState({
      provider: {
        ...p,
        computer: {
          status: async () => status,
          start: async () => ({ ...status, running: true }),
          observe: async () => ({ ticket: 't', viewer_id: 'v' }),
        },
      },
    });
  });
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agent details' }).click();
  await page.getByRole('tab', { name: 'Screen' }).click();
  await page.getByRole('button', { name: 'Start screen' }).click();
  await expect(page.getByRole('alert')).toContainText('The screen stream needs the Bridge app');
});

test('an unavailable screen shows one empty state and no Start button', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const p = useBridge.getState().provider;
    const status = {
      supported: false,
      installed: true,
      running: false,
      missing: [],
      lease: { holder: 'agent', epoch: 0 },
    };
    useBridge.setState({
      provider: {
        ...p,
        computer: {
          status: async () => status,
          start: async () => ({ ...status, running: true }),
          observe: async () => ({ ticket: 't', viewer_id: 'v' }),
        },
      },
    });
  });
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agent details' }).click();
  await page.getByRole('tab', { name: 'Screen' }).click();
  await expect(page.getByText('Agent Screen isn’t available on this host')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Check again' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Start screen' })).toHaveCount(0);
});

test('settings are a page with saved scaling and streaming preferences', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page
    .getByRole('complementary', { name: 'Agents', exact: true })
    .getByRole('button', { name: 'Settings', exact: true })
    .click();
  await expect(page.getByRole('region', { name: 'Settings page' })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await settingsSection(page, 'Appearance');
  await page.getByRole('checkbox', { name: 'Stream response text', exact: true }).uncheck();
  await page.getByRole('slider', { name: 'Interface size', exact: true }).fill('1.1');
  await page.reload();
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({ settings: true, settingsSection: 'appearance', settingsList: false });
  });
  await expect(
    page.getByRole('checkbox', { name: 'Stream response text', exact: true }),
  ).not.toBeChecked();
  await expect(page.getByRole('slider', { name: 'Interface size', exact: true })).toHaveValue(
    '1.1',
  );
  await page.screenshot({ path: `test-results/${info.project.name}-settings-page.png` });
});
test('appearance settings apply accent, width and flat-message modes live', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({ settings: true, settingsSection: 'appearance', settingsList: false });
  });
  await page.getByRole('button', { name: 'Violet', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-accent', 'violet');
  await page.getByRole('button', { name: 'Wide', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-width', 'wide');
  await page.getByRole('checkbox', { name: 'Message bubbles', exact: true }).check();
  await expect(page.locator('html')).toHaveAttribute('data-bubbles', 'true');
  await page.getByRole('button', { name: 'Reset display & chat preferences' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-accent', 'neutral');
  await expect(
    page.getByRole('checkbox', { name: 'Message bubbles', exact: true }),
  ).not.toBeChecked();
});
test('connected model inventory and generated images are available in chat', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.getByRole('button', { name: 'Message options' }).click();
  await page.getByRole('menuitem', { name: 'Choose model' }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Connected provider' })
    .click();
  await page.getByRole('menuitem', { name: 'My provider' }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Available model' })
    .click();
  await expect(page.getByRole('menuitem', { name: 'model-two' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Done', exact: true }).click();
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({
      conversations: {
        'chief-chat': {
          messages: [
            {
              id: 'image',
              role: 'assistant',
              content: 'Here is your image: /workspace/output.png',
            },
          ],
          running: false,
          approvals: [],
        },
      },
    });
  });

  await expect(page.locator('.artifact img')).toBeVisible();
  await page.getByRole('button', { name: 'Enlarge output.png' }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
});
test('working status uses the selected agent identity', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({
      conversations: { 'chief-chat': { messages: [], running: true, approvals: [] } },
    });
  });
  await expect(page.getByRole('status')).toContainText('Chief of Staff is working');
  await expect(page.locator('.bot-working .bot-avatar')).toBeVisible();
});

// Radix places a menu after it measures it, so the first frames can sit past the screen edge.
async function expectInsideViewport(page: Page, menu: Locator) {
  await expect
    .poll(async () => {
      const box = await menu.boundingBox();
      return box ? box.x + box.width : Infinity;
    })
    .toBeLessThanOrEqual(page.viewportSize()!.width + 1);
}

test('floating menus stay anchored at every interface scale', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  for (const scale of [0.75, 1, 1.5]) {
    await page.evaluate(async (scale) => {
      const path = '/src/lib/preferences.ts';
      const { usePreferences } = await import(path);
      usePreferences.setState({ scale });
    }, scale);
    const trigger = page.getByRole('button', { name: 'Message options', exact: true });
    await trigger.click();
    const menu = page.getByRole('menu');
    await expect(menu).toBeVisible();
    const a = await page.locator('.composer-plus').boundingBox(),
      b = await menu.boundingBox();
    expect(Math.abs(b!.y + b!.height - a!.y)).toBeLessThan(20);
    // The menu opens over its button (shifted inward near the screen edge).
    expect(b!.x).toBeLessThan(a!.x + a!.width);
    expect(b!.x + b!.width).toBeGreaterThan(a!.x);
    await expectInsideViewport(page, menu);
    await page.keyboard.press('Escape');
    const headerTrigger = page.locator('[aria-label="Conversation options"]');
    await headerTrigger.click();
    const headerBox = await headerTrigger.boundingBox(),
      dropBox = await page.getByRole('menu').boundingBox();
    expect(Math.abs(dropBox!.y - headerBox!.y - headerBox!.height)).toBeLessThan(20);
    // On phones a wide menu shifts inward to stay inside the viewport.
    expect(dropBox!.x).toBeLessThan(headerBox!.x + headerBox!.width);
    expect(dropBox!.x + dropBox!.width).toBeGreaterThan(headerBox!.x);
    await expectInsideViewport(page, page.getByRole('menu'));
    await page.keyboard.press('Escape');
  }
  if (info.project.name === 'desktop') {
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await settingsSection(page, 'Appearance');
    const nav = page.getByRole('navigation', { name: 'Settings', exact: true });
    await expect(nav.locator('button > svg')).toHaveCount(await nav.getByRole('button').count());
    await page.screenshot({ path: 'test-results/settings-redesign.png' });
  }
});

test('plugins directory opens configuration and connected servers', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page.getByRole('button', { name: 'Plugins', exact: true }).click();
  await expect(page.locator('.plugin-card')).toHaveCount(8);
  await expect(page.locator('.plugin-card img')).toHaveCount(8);
  await page.screenshot({ path: `test-results/${info.project.name}-plugins-redesign.png` });
  await page.getByRole('tab', { name: 'All servers' }).click();
  await page.getByRole('textbox', { name: 'Search plugins' }).fill('playwright');
  await expect(page.locator('.plugin-card').first()).toBeVisible();
  await page.locator('.plugin-card').first().click();
  await expect(page.getByRole('heading', { name: 'Add MCP server' })).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Name', exact: true })).not.toHaveValue('');
  await page.getByRole('button', { name: 'Close add mcp server' }).click();
  await page.getByRole('tab', { name: 'Connected', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'MCP servers', exact: true })).toBeVisible();
});

test('routine hover actions edit full instructions and pause on Hermes', async ({ page }, info) => {
  test.skip(info.project.name === 'mobile', 'Inspector is desktop only');
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const s = useBridge.getState();
    const job = {
      id: 'morning',
      name: 'Morning briefing',
      schedule: '0 8 * * *',
      prompt: 'Original full instructions',
      enabled: true,
    };
    useBridge.setState({
      provider: {
        ...s.provider,
        management: {
          read: async (section: string) => (section === 'tasks' ? { jobs: [job] } : { job }),
          write: async (action: string, _profile: string, params: Record<string, unknown>) => {
            if (action === 'tasks.pause') job.enabled = false;
            if (action === 'tasks.update') Object.assign(job, params);
            return { ok: true };
          },
        },
      },
    });
  });
  await page.getByRole('tab', { name: 'Routines' }).click();
  const routine = page.locator('.routine-summary');
  await expect(routine).toContainText('Morning briefing');
  await routine.hover();
  await routine.getByRole('button', { name: 'Edit Morning briefing' }).click();
  await expect(page.getByRole('textbox', { name: 'Instructions', exact: true })).toHaveValue(
    'Original full instructions',
  );
  await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Daily briefing');
  await page.getByRole('button', { name: 'Save changes', exact: true }).click();
  await expect(page.getByRole('dialog')).not.toBeVisible();
  await routine.hover();
  await routine.getByRole('button', { name: 'Pause Daily briefing' }).click();
  await expect(routine).toContainText('Paused');
});

test('tool activity is compact until execution details are expanded', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const { usePreferences } = await import('/src/lib/' + 'preferences.ts');
    usePreferences.setState({ showToolActivity: true });
    const c = useBridge.getState().conversations['chief-chat'];
    useBridge.setState({
      conversations: {
        'chief-chat': {
          ...c,
          messages: [
            {
              id: 'tool1',
              role: 'tool',
              content: 'Sensitive long execution output remains inside the expanded details',
              tool: { name: 'web_search', status: 'complete' },
            },
            {
              id: 'tool2',
              role: 'tool',
              content: '',
              tool: { name: 'read_file', status: 'running' },
            },
          ],
        },
      },
    });
  });
  const tool = page.locator('.tool-result').first();
  await expect(tool.locator('pre')).not.toBeVisible();
  await expect(tool.locator('summary')).not.toContainText('Sensitive long');
  await tool.locator('summary').click();
  await expect(tool.locator('pre')).toBeVisible();
  await page.screenshot({ path: `test-results/${info.project.name}-tools-redesign.png` });
});

test('tool activity defaults hidden and explicit changes persist', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const c = useBridge.getState().conversations['chief-chat'];
    useBridge.setState({
      conversations: {
        'chief-chat': {
          ...c,
          messages: [
            {
              id: 'tool',
              role: 'tool',
              content: 'Tool result',
              tool: { name: 'search', status: 'complete' },
            },
            { id: 'reply', role: 'assistant', content: 'Your answer stays visible.' },
          ],
        },
      },
    });
  });
  await expect(page.locator('.tool-result')).toHaveCount(0);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await settingsSection(page, 'Appearance');
  await page.getByLabel('Show tool activity in chats').check();
  await page.getByRole('button', { name: 'Back to app' }).click();
  await expect(page.locator('.tool-result')).toHaveCount(1);
  await expect(page.getByText('Your answer stays visible.')).toBeVisible();
  await page.reload();
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/preferences.ts';
    const { usePreferences } = await import(path);
    if (usePreferences.getState().showToolActivity !== true)
      throw Error('Tool visibility was not saved');
  });
});

test('pins bots and filters slash commands only at the start of a message', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const provider = useBridge.getState().provider;
    useBridge.setState({
      provider: {
        ...provider,
        management: {
          ...provider.management,
          read: async (section: string) =>
            section === 'commands'
              ? {
                  pairs: [
                    ['help', 'Get help'],
                    ['history', 'Read history'],
                    ['model', 'Change model'],
                    ['memory', 'Manage memory'],
                    ['new', 'New conversation'],
                  ],
                }
              : {},
        },
      },
    });
  });
  const composer = page.getByRole('textbox', { name: 'Message your agent' });
  await composer.fill('/');
  await expect(page.getByRole('option')).toHaveCount(4);
  await composer.fill('/mo');
  await expect(page.getByRole('option')).toHaveCount(1);
  await expect(page.getByRole('option')).toContainText('Change model');
  await composer.fill('can you do this better/nicer');
  await expect(page.getByRole('listbox', { name: 'Slash commands' })).not.toBeVisible();
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page.getByRole('button', { name: 'Pin Research', exact: true }).click();
  await expect(page.locator('.pinned-tile').first()).toContainText('Research');
  await expect(page.getByRole('button', { name: 'Unpin Research' })).toBeAttached();
});

test('creates a persistent Hermes group with selected agent members', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const provider = useBridge.getState().provider;
    useBridge.setState({
      provider: {
        ...provider,
        management: {
          read: async (section: string) =>
            section === 'groupCapabilities'
              ? { driver: true, seatable_profiles: ['chief', 'research'] }
              : section === 'groups'
                ? { rooms: [] }
                : section === 'groupLog'
                  ? { events: [], cursor: 0 }
                  : section === 'groupState'
                    ? { driver_status: { working: false } }
                    : {},
          write: async (action: string, _p: string, params: Record<string, unknown>) => {
            if (action === 'group.create') {
              if ((params.members as unknown[]).length !== 2) throw Error('Wrong group members');
              return { room: { room_id: 'test-group', name: params.name } };
            }
            return {};
          },
        },
      },
    });
  });
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await page.getByRole('button', { name: 'Add agent or group' }).click();
  await page.getByRole('menuitem', { name: 'Group chats' }).click();
  await page.getByLabel('Group name').fill('Team');
  await page.getByLabel('Chief of Staff', { exact: true }).check();
  await page.getByLabel('Research', { exact: true }).check();
  await page.getByRole('button', { name: 'Create group', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Team' })).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Message group' })).toBeVisible();
});

test('pages older transcript rows without duplicating existing message IDs', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const provider = useBridge.getState().provider;
    let n = 0;
    useBridge.setState({
      provider: {
        ...provider,
        // A Hermes-style provider whose transcript pages older messages.
        historyPaging: true,
        management: {
          ...provider.management,
          read: async (section: string) =>
            section === 'transcript'
              ? {
                  rows:
                    n++ === 0
                      ? [{ row_id: 'older', role: 'assistant', text: 'An older answer.' }]
                      : [{ row_id: 'oldest', role: 'user', text: 'The oldest question.' }],
                  next_cursor: n === 1 ? 'cursor' : null,
                }
              : {},
        },
      },
    });
  });
  await page.getByRole('button', { name: 'Load older messages' }).click();
  await expect(page.getByText('An older answer.', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Load older messages' }).click();
  await expect(page.getByRole('button', { name: 'Load older messages' })).not.toBeVisible();
  await expect(page.locator('.message-content')).toHaveCount(7);
});

test('reasoning and speed controls follow backend model capabilities', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const p = useBridge.getState().provider;
    useBridge.setState({
      provider: {
        ...p,
        models: async () => ({
          providers: [
            {
              id: 'openai-codex',
              name: 'Codex',
              connected: true,
              models: ['gpt-reasoning', 'basic'],
              capabilities: {
                'gpt-reasoning': { reasoning: true, fast: true },
                basic: { reasoning: false, fast: false },
              },
            },
          ],
        }),
      },
    });
  });
  await page.getByRole('button', { name: 'Message options' }).click();
  await page.getByRole('menuitem', { name: 'Choose model', exact: true }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Connected provider' })
    .click();
  await page.getByRole('menuitem', { name: 'Codex', exact: false }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Available model' })
    .click();
  await page.getByRole('menuitem', { name: 'gpt-reasoning', exact: true }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Reasoning effort' })
    .click();
  await page.getByRole('menuitem', { name: 'High', exact: true }).click();
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Response speed' })
    .click();
  await page.getByRole('menuitem', { name: 'Fast (priority)', exact: false }).click();
  await expect(
    page
      .getByRole('region', { name: 'Conversation' })
      .getByRole('combobox', { name: 'Reasoning effort' }),
  ).toContainText('High');
  await page
    .getByRole('region', { name: 'Conversation' })
    .getByRole('combobox', { name: 'Available model' })
    .click();
  await page.getByRole('menuitem', { name: 'basic', exact: true }).click();
  await expect(
    page
      .getByRole('region', { name: 'Conversation' })
      .getByRole('combobox', { name: 'Reasoning effort' }),
  ).not.toBeVisible();
  await expect(
    page
      .getByRole('region', { name: 'Conversation' })
      .getByRole('combobox', { name: 'Response speed' }),
  ).not.toBeVisible();
});

test('sidebar formatting and focused routine/MCP editors', async ({ page }, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const s = useBridge.getState();
    const jobs: Record<string, unknown>[] = [];
    const servers = [
      { name: 'notes', url: 'https://example.com/mcp', enabled: true, source: 'config' },
    ];
    useBridge.setState({
      profiles: s.profiles.map((p: { id: string }) =>
        p.id === 'chief' ? { ...p, preview: '**Ready** with *notes*' } : p,
      ),
      provider: {
        ...s.provider,
        management: {
          read: async (section: string) => (section === 'tasks' ? { jobs } : { servers }),
          write: async (action: string, _profile: string, params: Record<string, unknown>) => {
            if (action === 'tasks.create') jobs.push({ ...params, id: 'new-routine' });
            if (
              action === 'mcp.credential' &&
              (params.name !== 'notes' || params.value !== 'test-key')
            )
              throw Error('Wrong credential payload');
            return { ok: true };
          },
        },
      },
    });
  });
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await expect(page.locator('.bot-preview strong').first()).toHaveText('Ready');
  await expect(page.locator('.bot-preview em').first()).toHaveText('notes');
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await settingsSection(page, 'Routines & tasks');
  await page.getByRole('button', { name: 'Create routine', exact: true }).click();
  const routine = page.getByRole('dialog', { name: 'Create routine' });
  await routine.getByLabel('Name', { exact: true }).fill('Daily notes');
  await routine.getByRole('textbox', { name: /^Schedule/ }).fill('0 8 * * *');
  await routine.getByLabel('Instructions', { exact: true }).fill('Summarize the notes');
  await page.screenshot({ path: `test-results/${info.project.name}-routine-editor.png` });
  await routine.getByRole('button', { name: 'Create routine', exact: true }).click();
  await expect(routine).not.toBeVisible();
  await expect(page.locator('.task-row')).toContainText('Daily notes');
  await settingsSection(page, 'MCP servers');
  await page.getByRole('button', { name: 'More actions for notes' }).click();
  await page.getByRole('menuitem', { name: 'Edit', exact: true }).click();
  const editor = page.getByRole('dialog', { name: 'Edit notes' });
  await editor.getByLabel('New API key or bearer token').fill('test-key');
  await editor.getByRole('button', { name: 'Save credential' }).click();
  await expect(editor).not.toBeVisible();
  await page.getByRole('button', { name: 'Add MCP server', exact: true }).click();
  const add = page.getByRole('dialog', { name: 'Add MCP server' });
  await expect(add.getByLabel('HTTP URL')).toBeVisible();
  await expect(add.getByLabel('Local command (stdio)')).not.toBeVisible();
  await add.getByRole('button', { name: 'Local command', exact: true }).click();
  await expect(add.getByLabel('Local command (stdio)')).toBeVisible();
  await expect(add.getByLabel('HTTP URL')).not.toBeVisible();
  await page.screenshot({ path: `test-results/${info.project.name}-mcp-editor.png` });
});

test('upward scrolling stays put with hidden tools and question cards accept answers', async ({
  page,
}) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts',
      prefsSource = '/src/lib/preferences.ts';
    const { useBridge } = await import(source);
    const { usePreferences } = await import(prefsSource);
    usePreferences.setState({ showToolActivity: false });
    const s = useBridge.getState();
    const requests = [
      {
        id: 'q',
        sessionId: 'chief-chat',
        method: 'clarify',
        params: {
          questions: [
            {
              qid: 'one',
              question: 'Save as drafts?',
              choices: ['Yes, save as drafts', 'No thanks'],
            },
          ],
        },
      },
    ];
    const listeners = new Set<(e: unknown) => void>();
    useBridge.setState({
      conversations: {
        ...s.conversations,
        'chief-chat': {
          running: false,
          approvals: [],
          messages: Array.from({ length: 120 }, (_, i) => ({
            id: String(i),
            role: i % 3 === 0 ? 'tool' : 'assistant',
            content: 'Message ' + i + ' with a useful update. '.repeat(12),
          })),
        },
      },
      provider: {
        ...s.provider,
        subscribe: (fn: (e: unknown) => void) => {
          listeners.add(fn);
          return () => listeners.delete(fn);
        },
        interactions: () => requests,
        answerInteraction: async (_r: unknown, answer: Record<string, string>) => {
          if (answer.one !== 'Yes, save as drafts') throw Error('Wrong answer');
          requests.splice(0);
          listeners.forEach((fn) => fn({ type: 'interaction.changed' }));
        },
      },
    });
  });
  await page.getByRole('button', { name: 'A Yes, save as drafts' }).click();
  await page.getByRole('button', { name: 'Submit answer' }).click();
  await expect(page.locator('.question-card')).toHaveCount(0);
  const scroll = page.locator('.conversation-scroll');
  await scroll.hover();
  await page.mouse.wheel(0, -300);
  await page.waitForTimeout(500);
  const top = await scroll.evaluate((el) => el.scrollTop);
  await page.waitForTimeout(500);
  expect(Math.abs((await scroll.evaluate((el) => el.scrollTop)) - top)).toBeLessThan(5);
  await expect(page.locator('.tool-result')).toHaveCount(0);
});

test('image expansion preserves transcript position and secure input stays out of history', async ({
  page,
}) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({
      conversations: {
        'chief-chat': {
          running: false,
          approvals: [],
          messages: [
            ...Array.from({ length: 60 }, (_, i) => ({
              id: String(i),
              role: 'assistant',
              content: 'Update ' + i + ' with detail. '.repeat(20),
            })),
            { id: 'image', role: 'assistant', content: 'MEDIA:/workspace/output.png' },
          ],
        },
      },
    });
  });
  const scroll = page.locator('.conversation-scroll');
  await page.getByRole('button', { name: 'Enlarge output.png' }).click();
  const top = await scroll.evaluate((el) => el.scrollTop);
  await page.waitForTimeout(350);
  expect(Math.abs((await scroll.evaluate((el) => el.scrollTop)) - top)).toBeLessThan(5);
  await page.getByRole('button', { name: 'Close output.png' }).click();
  await scroll.hover();
  await page.mouse.wheel(0, -250);
  await page.waitForTimeout(350);
  const up = await scroll.evaluate((el) => el.scrollTop);
  await page.waitForTimeout(350);
  expect(Math.abs((await scroll.evaluate((el) => el.scrollTop)) - up)).toBeLessThan(5);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    const s = useBridge.getState();
    const requests = [
      {
        id: 'secure',
        sessionId: 'chief-chat',
        method: 'secret',
        params: { prompt: 'Provide the test API key', env_var: 'TEST_KEY' },
      },
    ];
    const listeners = new Set<(e: unknown) => void>();
    useBridge.setState({
      provider: {
        ...s.provider,
        interactions: () => requests,
        subscribe: (fn: (e: unknown) => void) => {
          listeners.add(fn);
          return () => listeners.delete(fn);
        },
        answerInteraction: async (_r: unknown, value: string) => {
          if (value !== 'synthetic-test-only') throw Error('Wrong value');
          requests.splice(0);
          listeners.forEach((fn) => fn({ type: 'interaction.changed' }));
        },
      },
    });
  });
  const input = page.getByLabel('Secure value');
  await expect(input).toHaveAttribute('type', 'password');
  await input.fill('synthetic-test-only');
  await page.getByRole('button', { name: 'Send securely' }).click();
  await expect(input).not.toBeVisible();
  await expect(
    page.locator('.message-content').filter({ hasText: 'synthetic-test-only' }),
  ).toHaveCount(0);
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(
    'synthetic-test-only',
  );
});

test('folders group agents, persist, collapse, and pinned bots stay centred', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  // pinned tiles stay centred as more are pinned
  await page.getByRole('button', { name: 'Pin Research', exact: true }).click();
  const tile = page.locator('.pinned-tile').first();
  const sidebar = page.locator('.bot-list');
  const [t, s] = await Promise.all([tile.boundingBox(), sidebar.boundingBox()]);
  expect(Math.abs(t!.x + t!.width / 2 - (s!.x + s!.width / 2))).toBeLessThan(s!.width * 0.2);
  // create a folder from the + menu, name it, and file an agent into it
  await page.getByRole('button', { name: 'Add agent or group' }).click();
  await page.getByRole('menuitem', { name: 'New folder', exact: true }).click();
  await page.getByRole('textbox', { name: 'Folder name' }).fill('Work');
  await page.keyboard.press('Enter');
  await page.getByRole('button', { name: 'Move Inbox Manager to folder' }).click({ force: true });
  await page.getByRole('menuitem', { name: 'Work' }).click();
  const folder = page.getByRole('region', { name: 'Folder Work' });
  await expect(folder).toContainText('Inbox Manager');
  await folder.getByRole('button', { name: /^Work/ }).click();
  await expect(folder).toHaveAttribute('data-open', 'false');
  await page.reload();
  await bots(page);
  if (info.project.name === 'mobile')
    await page.getByRole('button', { name: 'Show agents' }).click();
  await expect(page.getByRole('region', { name: 'Folder Work' })).toBeAttached();
  // A forced click can land while the mobile sidebar is still sliding in; dispatch it instead.
  await page.getByRole('button', { name: 'Delete folder Work' }).dispatchEvent('click');
  await expect(page.getByRole('region', { name: 'Folder Work' })).toHaveCount(0);
  await expect(page.locator('.bot-row', { hasText: 'Inbox Manager' })).toBeAttached();
});

test('connections offer agent platforms with setup guidance', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge } = await import(path);
    useBridge.setState({ settings: true, settingsSection: 'connections', settingsList: false });
  });
  await expect(page.getByRole('button', { name: 'Add OpenClaw' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add A2A agent' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Add Ollama' })).toBeVisible();
  await expect(page.getByRole('button', { name: /OpenCode \(coming soon\)/ })).toBeDisabled();
  await page.getByRole('button', { name: 'Add OpenClaw' }).click();
  await expect(page.getByText('chatCompletions.enabled')).toBeVisible();
  await expect(page.getByLabel('Address')).toHaveValue('http://127.0.0.1:18789');
  await expect(page.getByLabel('Gateway token or password')).toBeVisible();
  await page.getByRole('button', { name: 'Add Ollama' }).click();
  await expect(page.getByLabel('Address')).toHaveValue('http://127.0.0.1:11434');
  await expect(page.getByLabel('Gateway token or password')).toHaveCount(0);
  await page.getByRole('button', { name: 'Add Hermes Agent' }).click();
  await expect(page.getByLabel('Gateway origin')).toBeVisible();
  await expect(page.getByLabel('Session token')).toBeVisible();
});

test('an agent asks another agent from a normal chat and uses the answer', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const path = '/src/lib/store.ts';
    const { useBridge, turnListeners } = await import(path);
    await import('/src/lib/peers.ts');
    const provider = useBridge.getState().provider;
    const listeners = new Set<(e: unknown) => void>();
    let n = 0;
    (window as unknown as { sent: string[] }).sent = [];
    useBridge.setState({
      connectionId: 'test',
      connections: [{ id: 'test', name: 'Test', provider: 'hermes', url: 'http://127.0.0.1' }],
      provider: {
        ...provider,
        subscribe: (l: (e: unknown) => void) => (listeners.add(l), () => listeners.delete(l)),
        create: async () => ({ id: `peer-${++n}`, messages: [], running: false, approvals: [] }),
        cancel: async () => {},
        refresh: async () => {},
        submit: async (id: string, profile: string, text: string) => {
          (window as unknown as { sent: string[] }).sent.push(`${profile}:${text}`);
          const reply = text.includes('needs your help')
            ? 'The facts are A and B'
            : text.includes('<bridge-peer-reply>')
              ? 'FINAL: the facts are A and B'
              : 'Checking with a teammate.\n```bridge-ask\n{"to":"Research","task":"Find two facts"}\n```';
          setTimeout(() => {
            if (id.startsWith('peer-')) {
              for (const l of listeners)
                l({ type: 'message.complete', sessionId: id, payload: { text: reply } });
              return;
            }
            // The open conversation: the store would receive these as provider events.
            useBridge.setState((s: { conversations: Record<string, { messages: unknown[] }> }) => ({
              conversations: {
                ...s.conversations,
                [id]: {
                  ...s.conversations[id],
                  running: false,
                  messages: [
                    ...s.conversations[id]!.messages,
                    { id: crypto.randomUUID(), role: 'assistant', content: reply },
                  ],
                },
              },
            }));
            turnListeners.forEach((fn: (id: string) => void) => fn(id));
          }, 20);
        },
      },
    });
  });
  await page.getByPlaceholder('Message Chief of Staff').fill('Find two facts');
  await page.getByRole('button', { name: 'Send message' }).click();
  await expect(page.getByText('FINAL: the facts are A and B')).toBeVisible();
  await expect(page.getByText('Research answered')).toBeVisible();
  await expect(page.getByText('bridge-ask')).toHaveCount(0);
  await expect(page.getByText('<bridge-peers>')).toHaveCount(0);
  const sent = await page.evaluate(() => (window as unknown as { sent: string[] }).sent);
  expect(sent[0]).toContain('Research');
  expect(sent[0]).toContain('Find two facts');
});

test('stored attachments show in both directions and download', async ({ page }) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const png =
      'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jv1sAAAAASUVORK5CYII=';
    const state = useBridge.getState();
    const asked: string[] = [];
    (window as unknown as { asked: string[] }).asked = asked;
    const chat = state.conversations['chief-chat'];
    useBridge.setState({
      provider: {
        ...state.provider,
        file: async (handle: string, mime: string) => {
          asked.push(`${handle} ${mime}`);
          return mime.startsWith('image/') ? png : 'data:text/csv;base64,YSxiCjEsMgo=';
        },
      },
      conversations: {
        ...state.conversations,
        'chief-chat': {
          ...chat,
          messages: [
            ...chat.messages,
            {
              id: 'u-9',
              role: 'user',
              content: 'Make a report from this',
              attachments: [
                { name: 'photo.png', handle: 'h:p', thumb: 'h:v', mime: 'image/png', size: 2048 },
                { name: 'notes.txt', handle: 'h:n', mime: 'text/plain', size: 10 },
              ],
            },
            {
              id: 'a-10',
              role: 'assistant',
              content: 'Here is the report.',
              attachments: [{ name: 'report.csv', handle: 'h:r', mime: 'text/csv', size: 8 }],
            },
          ],
        },
      },
    });
  });
  await expect(page.getByRole('button', { name: 'Enlarge photo.png' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Download notes.txt' })).toBeVisible();
  const card = page.locator('.file-card', { hasText: 'report.csv' });
  await expect(card).toContainText('8 B');
  const download = page.waitForEvent('download');
  await card.getByRole('button', { name: 'Download report.csv' }).click();
  expect((await download).suggestedFilename()).toBe('report.csv');
  // The thumbnail is the small JPEG copy; the download is the original file.
  const asked = await page.evaluate(() => (window as unknown as { asked: string[] }).asked);
  expect(asked).toEqual(expect.arrayContaining(['h:v image/jpeg', 'h:r text/csv']));
});

test('generative UI: a 10,000-row chart, table, form and diagram fit the screen', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const state = useBridge.getState();
    // 10,000 rows live on the "runtime"; Bridge only ever receives what it asks for.
    const rows = Array.from({ length: 10_000 }, (_, i) => [
      new Date(Date.UTC(2000, 0, 1) + i * 86_400_000).toISOString().slice(0, 10),
      1000 + (i % 30) * 10 + (i === 7777 ? 50_000 : 0),
      500 + (i % 11),
    ]);
    const calls: Record<string, unknown>[] = [];
    const submitted: unknown[] = [];
    Object.assign(window, { uiCalls: calls, uiSubmitted: submitted });
    const chat = state.conversations['chief-chat'];
    useBridge.setState({
      provider: {
        ...state.provider,
        uiData: async (_handle: string, q: Record<string, unknown>) => {
          calls.push(q);
          const columns = ['date', 'revenue', 'cost'];
          if (q.chart) {
            const step = Math.ceil(rows.length / Number(q.points));
            const picked = rows.filter((_, i) => i % step === 0 || i === 7777);
            return {
              columns: ['date', 'revenue'],
              xKind: 'date',
              total: rows.length,
              rows: picked.map((r) => [r[0], r[1]]),
              note: `${picked.length} of 10000 points, chosen to keep the shape`,
            };
          }
          let selected = q.filter
            ? rows.filter((r) => r.some((value) => String(value).includes(String(q.filter))))
            : rows;
          if (q.sort === 'revenue')
            selected = selected.toSorted(
              (a, b) => (Number(a[1]) - Number(b[1])) * (q.desc ? -1 : 1),
            );
          const offset = Number(q.offset ?? 0);
          return {
            columns,
            kinds: ['date', 'number', 'number'],
            total: selected.length,
            offset,
            rows: selected.slice(offset, offset + Number(q.limit ?? 20)),
          };
        },
        uiSubmit: async (...args: unknown[]) => {
          submitted.push(args);
        },
      },
      conversations: {
        ...state.conversations,
        'chief-chat': {
          ...chat,
          messages: [
            ...chat.messages,
            {
              id: 'a-ui',
              role: 'assistant',
              content: 'Here is the dashboard.',
              ui: [
                {
                  id: 'u1',
                  spec: {
                    kind: 'column',
                    children: [
                      {
                        kind: 'row',
                        children: [
                          { kind: 'metric', label: 'Revenue', value: 1234567, delta: '+4.2%' },
                          { kind: 'metric', label: 'Cost', value: 543210, delta: '-1.1%' },
                        ],
                      },
                      {
                        kind: 'chart',
                        type: 'line',
                        title: 'Revenue',
                        data: 'h:sales',
                        x: 'date',
                        y: ['revenue'],
                        rows: 10_000,
                      },
                      {
                        kind: 'tabs',
                        children: [
                          {
                            label: 'Trip',
                            kind: 'form',
                            id: 'form9',
                            title: 'Trip',
                            fields: [
                              { name: 'city', required: true },
                              { name: 'nights', type: 'number' },
                              { name: 'class', type: 'select', options: ['economy', 'business'] },
                            ],
                          },
                          {
                            label: 'Flow',
                            kind: 'diagram',
                            mermaid: 'flowchart LR; Ask-->Plan; Plan-->Book',
                          },
                        ],
                      },
                    ],
                  },
                },
              ],
            },
          ],
        },
      },
    });
  });
  const chart = page.getByRole('img', { name: 'line chart of revenue by date' });
  await expect(chart).toBeVisible();
  await expect(page.getByText('+4.2%')).toBeVisible();
  // It asked for screen-sized points, never the 10,000 rows, and nothing overflows.
  const calls = await page.evaluate(
    () => (window as unknown as { uiCalls: { points?: number }[] }).uiCalls,
  );
  expect(calls[0].points).toBeLessThanOrEqual(600);
  const fits = await page.evaluate(() => {
    const svg = document.querySelector('.genui-plot svg')!.getBoundingClientRect();
    const card = document
      .querySelector('.genui .genui-card:has(.genui-plot)')!
      .getBoundingClientRect();
    return {
      svg: svg.right,
      card: card.right,
      vw: innerWidth,
      page: document.documentElement.scrollWidth,
    };
  });
  expect(fits.svg).toBeLessThanOrEqual(fits.card);
  expect(fits.card).toBeLessThanOrEqual(fits.vw);
  expect(fits.page).toBeLessThanOrEqual(fits.vw);
  // Hover or tap shows the values under the pointer.
  const box = (await chart.boundingBox())!;
  await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.5);
  await expect(page.locator('.genui-tooltip')).toContainText('revenue');
  await page.screenshot({ path: info.outputPath('genui.png'), fullPage: false });
  // The same data as a paged table.
  await page.getByRole('button', { name: 'Table', exact: true }).click();
  await expect(page.getByText('1–20 of 10,000')).toBeVisible();
  await page.getByRole('button', { name: 'Next rows' }).click();
  await expect(page.getByText('21–40 of 10,000')).toBeVisible();
  const revenue = page.getByRole('columnheader', { name: 'revenue' });
  await revenue.getByRole('button').click();
  await expect(revenue).toHaveAttribute('aria-sort', 'ascending');
  await revenue.getByRole('button').click();
  await expect(revenue).toHaveAttribute('aria-sort', 'descending');
  await expect(page.locator('.genui-table-wrap tbody tr').first()).toContainText('51,070');
  await page.getByRole('searchbox', { name: 'Filter rows' }).fill('2000-01-02');
  await expect(page.locator('.genui-table-wrap tbody tr')).toHaveCount(1);
  await expect(page.getByRole('cell', { name: '2000-01-02', exact: true })).toBeVisible();
  // Forms check required fields in the browser and send typed values.
  await page.getByLabel('city').fill('Paris');
  await page.getByLabel('nights').fill('3');
  await page.getByLabel('class').selectOption('business');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(page.getByText('Sent to the agent')).toBeVisible();
  const sent = await page.evaluate(
    () => (window as unknown as { uiSubmitted: unknown[] }).uiSubmitted,
  );
  expect(sent[0]).toEqual([
    'chief-chat',
    'u1',
    'form9',
    { city: 'Paris', nights: '3', class: 'business' },
  ]);
  // Diagrams render with Mermaid on demand.
  await page.getByRole('tab', { name: 'Flow' }).click();
  await expect(page.locator('.genui-diagram svg')).toBeVisible({ timeout: 15000 });
});

test('what an agent learned: approve a tested skill and undo a memory tidy-up', async ({
  page,
}, info) => {
  await page.goto('/');
  await bots(page);
  const writes: { action: string; params: Record<string, unknown> }[] = [];
  await page.exposeFunction('recordLearner', (action: string, params: Record<string, unknown>) =>
    writes.push({ action, params }),
  );
  await page.evaluate(async () => {
    const source = '/src/lib/store.ts';
    const { useBridge } = await import(source);
    const state = useBridge.getState();
    const w = window as unknown as { recordLearner: (a: string, p: unknown) => void };
    const evolution = {
      skills: [
        {
          name: 'city-weather',
          description: 'Get the current weather for a city.',
          status: 'proposed',
          uses: 3,
          first: '2026-12-01',
          last: '2026-12-03',
          test: { ok: true, output: 'Perth: ☀️ +31°C' },
          args: { city: 'Perth' },
          script:
            'const r = await web.fetch(`https://wttr.in/${args.city}?format=3`);\nprint(r.text);',
        },
      ],
      memory: [
        {
          commit: 'abc123',
          at: Date.now() - 3_600_000,
          message: 'Learner: consolidate shared memory (4 → 2 notes)',
        },
      ],
      lastRun: Date.now() - 3_600_000,
      running: false,
      nightly: true,
      hour: 3,
    };
    useBridge.setState({
      connectionId: 'test',
      connections: [{ id: 'test', name: 'Test', provider: 'native', url: 'http://127.0.0.1' }],
      provider: {
        ...state.provider,
        management: {
          read: async (section: string, profile: string, params?: Record<string, unknown>) =>
            section === 'evolution'
              ? structuredClone(evolution)
              : state.provider.management.read(section, profile, params),
          write: async (action: string, _profile: string, params: Record<string, unknown>) => {
            w.recordLearner(action, params);
            if (action === 'evolution.approve') evolution.skills[0].status = 'approved';
            if (action === 'memory.revert') evolution.memory = [];
            return { ok: true };
          },
        },
      },
    });
  });
  await page.getByRole('button', { name: 'Conversation options' }).click();
  await page.getByRole('menuitem', { name: 'Agent settings', exact: true }).click();
  const learned = page.getByRole('region', { name: /What it learned/ });
  await expect(learned.getByRole('heading')).toHaveText('What it learned · 1 new');
  await expect(learned).toContainText('Runs nightly at 3 am');
  const skill = learned.getByRole('list', { name: 'Learned skills' });
  await expect(skill).toContainText('city-weather');
  await expect(skill).toContainText('Used 3 times · last 2026-12-03');
  await expect(skill).toContainText('Test passed');
  await skill.getByRole('button', { name: 'Show script and test' }).click();
  await expect(skill.locator('pre').first()).toContainText('args.city');
  await expect(skill).toContainText('Tested with {"city":"Perth"}');
  await learned.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath('evolution.png') });
  await skill.getByRole('button', { name: 'Approve' }).click();
  await expect(skill).toContainText('On');
  await expect(skill.getByRole('button', { name: 'Approve' })).toHaveCount(0);
  await expect(learned.getByRole('heading')).toHaveText('What it learned');
  const tidy = learned.getByRole('list', { name: 'Memory tidy-ups' });
  await expect(tidy).toContainText('Tidied shared memory: 4 → 2 notes');
  await tidy.getByRole('button', { name: 'Undo' }).click();
  await expect(tidy).toHaveCount(0);
  expect(writes).toEqual([
    { action: 'evolution.approve', params: { name: 'city-weather' } },
    { action: 'memory.revert', params: { commit: 'abc123' } },
  ]);
});
