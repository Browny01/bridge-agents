import { expect, test, type Page } from '@playwright/test';
import { connectNative, openSettings, settingsSection } from './native-fixture';

async function openConnections(page: Page) {
  await connectNative(page);
  await openSettings(page, 'Connections');
  await expect(page.getByRole('region', { name: 'Settings page' })).toBeVisible();
}

test('settings search filters the section list and opens the first match', async ({ page }) => {
  await openConnections(page);
  const nav = page.getByRole('navigation', { name: 'Settings', exact: true });
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  // Phones show the result as its own page; step back to the list to keep searching.
  const toList = async () => {
    const back = page.getByRole('button', { name: 'All settings', exact: true });
    if (await back.isVisible()) await back.click();
  };
  await toList();
  await expect(nav.getByRole('button')).toHaveCount(13);

  // Keywords match as well as labels: "theme" finds Appearance.
  await search.fill('theme');
  await expect(nav.getByRole('button')).toHaveCount(1);
  await expect(nav.getByRole('button', { name: 'Appearance', exact: true })).toBeVisible();
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: 'Appearance', exact: true })).toBeVisible();
  await toList();

  // Escape clears the query, restores every section and keeps focus in the field.
  await search.press('Escape');
  await expect(search).toHaveValue('');
  await expect(search).toBeFocused();
  await expect(nav.getByRole('button')).toHaveCount(13);
  await expect(page.getByRole('region', { name: 'Settings page' })).toBeVisible();
  await search.press('Tab');
  const account = nav.getByRole('button', { name: 'Bridge Account', exact: true });
  await expect(account).toBeFocused();
  await expect(account).toHaveCSS('outline-offset', '-3px');

  await search.fill('no such setting');
  await expect(nav.getByRole('button')).toHaveCount(0);
  await expect(nav.getByRole('status')).toHaveText('No settings match “no such setting”.');
  // Enter with no match stays put.
  await search.press('Enter');
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('no such setting');
  // The clear button unmounts once the field is empty: focus goes back to the field, not <body>.
  await page.getByRole('button', { name: 'Clear search settings' }).click();
  await expect(search).toBeFocused();
  await expect(nav.getByRole('button')).toHaveCount(13);

  // Group labels match too.
  await search.fill('workspace');
  await expect(nav.getByRole('button')).toHaveCount(4);
  await search.press('Enter');
  await expect(page.getByRole('heading', { name: 'Usage', exact: true })).toBeVisible();
});

test('settings is its own surface: agent list hidden, back to app, Esc closes', async ({
  page,
}, info) => {
  await connectNative(page);
  const agents = page.getByRole('complementary', { name: 'Agents', exact: true });
  if (info.project.name === 'desktop') await expect(agents).toBeVisible();
  await page.keyboard.press('Control+,');
  const settings = page.getByRole('region', { name: 'Settings page' });
  await expect(settings).toBeVisible();
  await expect(agents).toBeHidden();
  const nav = settings.getByRole('navigation', { name: 'Settings', exact: true });
  await expect(nav.locator('.settings-nav-label')).toHaveText(['Personal', 'Agents', 'Workspace']);

  // Phones open on the section list and push a page with a back button; desktop shows both.
  const back = settings.getByRole('button', { name: 'All settings', exact: true });
  await settingsSection(page, 'Shortcuts');
  await expect(settings.getByRole('heading', { name: 'Shortcuts', exact: true })).toBeVisible();
  if (info.project.name === 'mobile') {
    await expect(nav).toBeHidden();
    await expect(back).toBeFocused();
    await back.click();
    await expect(nav).toBeVisible();
    await expect(nav.getByRole('button', { name: 'Shortcuts', exact: true })).toBeFocused();
  } else {
    await expect(nav).toBeVisible();
    await expect(back).toBeHidden();
  }

  await settings.getByRole('button', { name: 'Back to app' }).click();
  await expect(settings).toBeHidden();
  if (info.project.name === 'desktop') await expect(agents).toBeVisible();

  // Esc works straight after opening: entry already moved focus inside Settings.
  await page.keyboard.press('Control+,');
  await expect(settings).toBeVisible();
  await expect(page.locator(':focus')).toHaveCount(1);
  expect(await settings.evaluate((el) => el.contains(document.activeElement))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
});

test('Esc closes Settings even while a hidden button tooltip is still closing', async ({
  page,
}, info) => {
  await connectNative(page);
  // An icon button with a tooltip has focus when Settings opens (its tooltip shows on focus).
  const button =
    info.project.name === 'mobile'
      ? page.getByRole('button', { name: 'Show agents' })
      : page.getByRole('button', { name: 'Collapse sidebar' });
  await button.focus();
  await expect(page.getByRole('tooltip')).toBeVisible();
  await page.keyboard.press('Control+,');
  const settings = page.getByRole('region', { name: 'Settings page' });
  await expect(settings).toBeVisible();
  // Straight away, while the tooltip may still be animating out.
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
  await expect(button).toBeFocused();
});

test('entering Settings focuses its heading and leaving returns focus to the opener', async ({
  page,
}, info) => {
  const mobile = info.project.name === 'mobile';
  await connectNative(page);
  const settings = page.getByRole('region', { name: 'Settings page' });
  const focusedInside = () => settings.evaluate((el) => el.contains(document.activeElement));

  // 1. The app sidebar's Settings button. Phones open on the list (its title takes focus);
  //    desktop shows the page, whose title takes focus.
  if (mobile) await page.getByRole('button', { name: 'Show agents' }).click();
  const trigger = page
    .getByRole('complementary', { name: 'Agents', exact: true })
    .getByRole('button', { name: 'Settings', exact: true });
  await trigger.click();
  await expect(
    mobile
      ? settings.getByRole('heading', { name: 'Settings', level: 1 })
      : settings.getByRole('heading', { name: 'Connections', exact: true }),
  ).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
  if (mobile) {
    // The sidebar closed when Settings opened, so focus falls back to the chat header.
    await expect(page.getByRole('button', { name: 'Show agents' })).toBeFocused();
  } else {
    await expect(trigger).toBeFocused();
  }

  // 2. Ctrl+, from the composer, closed with Back to app (list or page per screen size).
  const input = page.getByRole('textbox', { name: 'Message your agent' });
  await input.focus();
  await page.keyboard.press('Control+,');
  expect(await focusedInside()).toBe(true);
  await settings.getByRole('button', { name: 'Back to app' }).click();
  await expect(settings).toBeHidden();
  await expect(input).toBeFocused();

  // 3. A deep link straight to a section page focuses that page's title on every screen size.
  await input.focus();
  await page.evaluate(async () => {
    const { useBridge } = await import(String('/src/lib/store.ts'));
    useBridge.setState({ settings: true, settingsSection: 'appearance', settingsList: false });
  });
  await expect(settings.getByRole('heading', { name: 'Appearance', exact: true })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
  await expect(input).toBeFocused();
});

test('the conversation menu opens Settings with focus inside, and Esc returns to the menu button', async ({
  page,
}) => {
  await connectNative(page);
  const settings = page.getByRole('region', { name: 'Settings page' });
  const menu = page.getByRole('button', { name: 'Conversation options' });
  for (let round = 0; round < 2; round += 1) {
    await menu.click();
    await page.getByRole('menuitem', { name: 'Connection settings' }).click();
    await expect(settings).toBeVisible();
    // The menu closing must not pull focus back out to <body> after Settings took it.
    await page.waitForTimeout(400);
    expect(await settings.evaluate((el) => el.contains(document.activeElement))).toBe(true);
    await page.keyboard.press('Escape');
    await expect(settings).toBeHidden();
    await expect(menu).toBeFocused();
  }
});

test('phones keep focus when the list replaces a page', async ({ page }, info) => {
  test.skip(info.project.name !== 'mobile', 'The list and pages are separate screens on phones');
  await connectNative(page);
  const settings = page.getByRole('region', { name: 'Settings page' });
  const nav = settings.getByRole('navigation', { name: 'Settings', exact: true });
  await openSettings(page, 'Shortcuts');
  await expect(settings.getByRole('button', { name: 'All settings' })).toBeFocused();

  // Ctrl+, from an open page shows the list: the active row takes focus.
  await page.keyboard.press('Control+,');
  await expect(nav.getByRole('button', { name: 'Shortcuts', exact: true })).toBeFocused();

  // With the active row filtered out by the search, the list title takes focus instead.
  const search = settings.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('memory');
  await expect(nav.getByRole('button', { name: 'Shortcuts', exact: true })).toHaveCount(0);
  // A deep link (a "Connect" button elsewhere) pushes a page the search does not match.
  await page.evaluate(async () => {
    const { useBridge } = await import(String('/src/lib/store.ts'));
    useBridge.setState({ settingsSection: 'shortcuts', settingsList: false });
  });
  const back = settings.getByRole('button', { name: 'All settings' });
  await expect(back).toBeFocused();
  await back.click();
  await expect(settings.getByRole('heading', { name: 'Settings', level: 1 })).toBeFocused();

  // Ctrl+, on that page does the same.
  await page.evaluate(async () => {
    const { useBridge } = await import(String('/src/lib/store.ts'));
    useBridge.setState({ settingsSection: 'shortcuts', settingsList: false });
  });
  await expect(back).toBeFocused();
  await page.keyboard.press('Control+,');
  await expect(settings.getByRole('heading', { name: 'Settings', level: 1 })).toBeFocused();
  await page.keyboard.press('Escape'); // clears the search
  await page.keyboard.press('Escape');
  await expect(settings).toBeHidden();
});

test('a new settings section starts at the top; the phone list keeps its place', async ({
  page,
}, info) => {
  await connectNative(page);
  await openSettings(page, 'Appearance');
  const body = page.locator('.settings-body');
  await body.evaluate((el) => (el.scrollTop = el.scrollHeight));
  expect(await body.evaluate((el) => el.scrollTop)).toBeGreaterThan(100);
  await settingsSection(page, 'Shortcuts');
  await expect(page.getByRole('heading', { name: 'Shortcuts', exact: true })).toBeVisible();
  expect(await body.evaluate((el) => el.scrollTop)).toBe(0);

  if (info.project.name !== 'mobile') return;
  await page.getByRole('button', { name: 'All settings', exact: true }).click();
  const list = page.locator('.settings-sidebar');
  await list.evaluate((el) => (el.scrollTop = el.scrollHeight));
  const kept = await list.evaluate((el) => el.scrollTop);
  expect(kept).toBeGreaterThan(50);
  await page.getByRole('button', { name: 'About Bridge', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'About Bridge', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'All settings', exact: true }).click();
  await expect(page.getByRole('button', { name: 'About Bridge', exact: true })).toBeFocused();
  expect(await list.evaluate((el) => el.scrollTop)).toBe(kept);
});

test('design tokens follow the selected theme', async ({ page }) => {
  await openConnections(page);
  const token = (name: string) =>
    page.evaluate(
      (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(),
      name,
    );
  await settingsSection(page, 'Appearance');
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
  await page.getByRole('button', { name: 'Back to app' }).click();
  expect(
    await userBubble.evaluate((bubble) => parseFloat(getComputedStyle(bubble).paddingTop)),
  ).toBeLessThan(comfortablePadding);

  const composer = page.locator('.composer');
  const input = page.getByRole('textbox', { name: 'Message your agent' });
  await input.fill('Thanks for checking.');
  // Tab order follows the composer's reading order: message, attach/tools, send.
  const order = [
    input,
    page.getByRole('button', { name: 'Message options' }),
    page.getByRole('button', { name: 'Send message' }),
  ];
  await input.focus();
  for (const next of order.slice(1)) {
    await page.keyboard.press('Tab');
    // The optional model chip sits between the message options and Send.
    if (await page.locator('.composer-model:focus').count()) await page.keyboard.press('Tab');
    await expect(next).toBeFocused();
  }
  expect(
    await composer.evaluate((form) =>
      [...form.querySelectorAll('[tabindex]')].some((el) => (el as HTMLElement).tabIndex > 0),
    ),
  ).toBe(false);
  const backSteps = 2 + (await page.locator('.composer-model').count());
  for (let i = 0; i < backSteps; i++) await page.keyboard.press('Shift+Tab');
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
    await settingsSection(page, 'Connections');
    await expect(page.getByRole('heading', { name: 'Connections', exact: true })).toBeVisible();
    await expectNoOverflow('.settings-body');
    await page.getByRole('button', { name: 'Back to app' }).click();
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

test('chat links keep at least 4.5:1 contrast for every accent, bubble and theme', async ({
  page,
}) => {
  const native = await connectNative(page);
  native.event('user.message', { text: 'Read https://example.com/user first.' });
  native.finish('See [the release notes](https://example.com/notes) for details.');
  const sent = page.locator('.message-user .message-content a');
  const reply = page.locator('.message-assistant .message-content a');
  await expect(sent).toHaveCount(1);
  await expect(reply).toHaveCount(1);

  const contrast = (link: typeof sent) =>
    link.evaluate((a) => {
      // rgb()/rgba(), or color(srgb r g b / a) with 0..1 channels (what color-mix() computes to).
      const rgb = (value: string) => {
        const n = value.match(/[\d.]+/g)!.map(Number);
        return value.startsWith('color(')
          ? [...n.slice(0, 3).map((v) => v * 255), n[3] ?? 1]
          : n.slice(0, 4);
      };
      // The first opaque background behind the link: bubble, transcript or page.
      let node: Element | null = a;
      let bg = [255, 255, 255];
      while (node) {
        const [r, g, b, alpha = 1] = rgb(getComputedStyle(node).backgroundColor);
        if (alpha > 0.5) {
          bg = [r, g, b];
          break;
        }
        node = node.parentElement;
      }
      const luminance = ([r, g, b]: number[]) =>
        [r, g, b]
          .map((v) => v / 255)
          .map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
          .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
      const [fg, back] = [luminance(rgb(getComputedStyle(a).color)), luminance(bg)];
      return (Math.max(fg, back) + 0.05) / (Math.min(fg, back) + 0.05);
    });

  for (const theme of ['light', 'dark'] as const) {
    for (const accent of ['neutral', 'blue', 'violet', 'green', 'amber', 'rose']) {
      // Assistant replies are checked as soft-card bubbles and as flat text on the page.
      for (const bubbles of [true, false]) {
        await page.evaluate(
          async ([theme, accent, bubbles]) => {
            const { useBridge } = await import(String('/src/lib/store.ts'));
            const { usePreferences } = await import(String('/src/lib/preferences.ts'));
            useBridge.getState().setTheme(theme);
            usePreferences.setState({ accent, bubbles });
          },
          [theme, accent, bubbles] as const,
        );
        await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
        await expect(page.locator('html')).toHaveAttribute('data-accent', accent);
        await expect(page.locator('html')).toHaveAttribute('data-bubbles', String(bubbles));
        for (const [kind, link] of [
          ['sent', sent],
          ['assistant', reply],
        ] as const) {
          const ratio = await contrast(link);
          expect(ratio, `${theme} ${accent} ${kind} (bubbles ${bubbles})`).toBeGreaterThanOrEqual(
            4.5,
          );
        }
      }
    }
  }
});
