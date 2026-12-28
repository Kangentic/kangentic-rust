/**
 * The Command Terminal panel: hiding it, its terminals' headers and names, its size and the keys
 * that open it. Without these a person can lose a running conversation from sight, lose a typed
 * name, or be left with a button pushed out of a narrow header.
 */
import { test, expect, type Page } from '@playwright/test';
import { expectNoFrameHold, fireSessionData, loadApp, TERMINAL_TEXT_LAUNCH_ARGS, writtenToSession } from './helpers';

// WebGL off, so the rows of a terminal are text that can be read.
test.use({ launchOptions: { args: TERMINAL_TEXT_LAUNCH_ARGS } });

interface Seed {
  platform?: 'darwin';
}

/** One project with no session. */
async function seed(page: Page, options: Seed = {}): Promise<void> {
  await page.addInitScript((platform) => {
    if (platform) window.__mockPlatform = platform;
  }, options.platform);
  await page.addInitScript(`
    window.__mockPreConfigure(function (state) {
      var timestamp = new Date().toISOString();
      state.projects.push({ id: 'proj-panel', name: 'Panel', path: '/mock/panel', github_url: null,
        default_agent: 'claude', last_opened: timestamp, created_at: timestamp });
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-panel-' + index, position: index, created_at: timestamp }));
      });
      return { currentProjectId: 'proj-panel' };
    });
  `);
}

const windows = (page: Page) => page.getByTestId('command-terminal-window');
const panel = (page: Page) => page.getByTestId('command-terminal-panel');

async function sessionIds(page: Page): Promise<string[]> {
  return page.evaluate(async () => (await window.electronAPI.sessions.list())
    .filter((session) => session.transient).map((session) => session.id));
}

async function firstOutput(page: Page, sessionId: string): Promise<void> {
  await page.evaluate((id) => (window as unknown as { __mockFireFirstOutput: (session: string) => void })
    .__mockFireFirstOutput(id), sessionId);
}

/** The panel opened from the toolbar, with this many terminals running in it. */
async function openPanel(page: Page, count = 1): Promise<string[]> {
  await page.getByTestId('board-command-terminal').click();
  await page.getByTestId('command-terminal-start-new').click();
  await expect(windows(page)).toHaveCount(1);
  for (let next = 2; next <= count; next += 1) {
    await page.getByTestId('command-terminal-new').click();
    await expect(windows(page)).toHaveCount(next);
  }
  await expect.poll(async () => (await sessionIds(page)).length).toBe(count);
  const ids = await sessionIds(page);
  for (const id of ids) await firstOutput(page, id);
  await expect(windows(page).locator('.xterm-helper-textarea')).toHaveCount(count);
  return ids;
}

test('a drag that leaves the panel and a hide end no terminal, and what printed while hidden is there', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  await page.evaluate(() => {
    const holder = window as unknown as { __history: string; __killed: string[] };
    holder.__history = '';
    holder.__killed = [];
    window.electronAPI.sessions.getScrollback = () => Promise.resolve(holder.__history);
    const kill = window.electronAPI.sessions.killTransient;
    window.electronAPI.sessions.killTransient = (sessionId, killOptions) => {
      holder.__killed.push(sessionId);
      return kill(sessionId, killOptions);
    };
  });
  const [sessionId] = await openPanel(page);
  const textarea = windows(page).locator('.xterm-helper-textarea');

  await test.step('a press inside the panel let go on the dimmed board keeps the panel', async () => {
    const inside = await windows(page).locator('.xterm-screen').boundingBox();
    const outside = await page.getByTestId('command-window-backdrop').boundingBox();
    if (!inside || !outside) throw new Error('No panel');
    await page.mouse.move(inside.x + 40, inside.y + 40);
    await page.mouse.down();
    await page.mouse.move(outside.x + 8, outside.y + 8, { steps: 10 });
    await page.mouse.up();
    await textarea.focus();
    await page.keyboard.type('still');
    await expect.poll(() => writtenToSession(page, sessionId)).toBe('still');
    await expect(panel(page)).toBeVisible();
  });

  await test.step('output printed while hidden is drawn when the panel comes back', async () => {
    await page.getByTestId('command-terminal-panel-hide').click();
    await expect(panel(page)).toHaveCount(0);
    await page.evaluate(() => {
      (window as unknown as { __history: string }).__history = 'printed-out-of-sight\r\n';
    });
    await fireSessionData(page, sessionId, 'printed-out-of-sight\r\n');
    await page.getByTestId('board-command-terminal').click();
    await expect(windows(page).locator('.xterm-rows')).toContainText('printed-out-of-sight');
    expect(await sessionIds(page)).toEqual([sessionId]);
    expect(await page.evaluate(() => (window as unknown as { __killed: string[] }).__killed)).toEqual([]);
  });
});

test('stopping the expanded terminal brings the others back, side by side', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  await openPanel(page, 3);
  const first = windows(page).first();
  await first.getByTestId('command-bar-expand').click();
  await expect(first.getByTestId('command-bar-expand')).toHaveAccessibleName('Restore the grid');

  await first.getByTestId('command-bar-terminate-button').click();
  await expect(windows(page)).toHaveCount(2);
  await expect(windows(page).nth(0)).toBeVisible();
  await expect(windows(page).nth(1)).toBeVisible();
  await expect.poll(async () => {
    const left = await windows(page).nth(0).boundingBox();
    const right = await windows(page).nth(1).boundingBox();
    if (!left || !right) return false;
    const [leftBox, rightBox] = left.x < right.x ? [left, right] : [right, left];
    return leftBox.x + leftBox.width <= rightBox.x + 1;
  }).toBe(true);
});

test('a narrow header keeps Stop, a long name, the pencil and the menu inside, with the folded actions in the menu', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  await openPanel(page, 4);
  const tile = windows(page).first();
  const header = tile.getByTestId('command-bar-header');
  await tile.getByTestId('command-bar-rename').click();
  await tile.getByTestId('command-bar-name-field').fill('A very long terminal name that goes on and on past any header ok');
  await tile.getByTestId('command-bar-name-field').press('Enter');
  await expect(tile.getByTestId('command-bar-label')).toContainText('A very long terminal name');

  const controls = [
    tile.getByTestId('command-bar-terminate-button'),
    tile.getByTestId('command-bar-label'),
    tile.getByTestId('command-bar-rename'),
    tile.getByRole('button', { name: 'Actions' }),
    tile.getByTestId('command-bar-expand'),
  ];
  await expect.poll(async () => {
    const bounds = await header.boundingBox();
    if (!bounds) return ['no header'];
    const outside: number[] = [];
    for (const [index, control] of controls.entries()) {
      const box = await control.boundingBox();
      if (!box || box.width < 8 || box.x < bounds.x - 1 || box.x + box.width > bounds.x + bounds.width + 1) outside.push(index);
    }
    return outside;
  }).toEqual([]);

  await tile.getByRole('button', { name: 'Actions' }).click();
  for (const item of ['open-folder', 'commands', 'toggle-changes', 'stop']) {
    await expect(page.getByTestId(`command-bar-kebab-${item}`)).toBeVisible();
  }
});

test('a pasted name is cut at 64 characters, spaces give the number back, and Japanese is kept', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  await openPanel(page);
  const label = page.getByTestId('command-bar-label');
  const field = page.getByTestId('command-bar-name-field');
  const rename = async (name: string) => {
    await page.getByTestId('command-bar-rename').click();
    await expect(field).toBeFocused();
    // Inserted as a paste is, so the field's own limit is what cuts it.
    await page.keyboard.press('Control+A');
    await page.keyboard.insertText(name);
    await page.keyboard.press('Enter');
    await expect(field).toHaveCount(0);
  };

  await rename('abcdefgh'.repeat(10));
  await expect(label).toHaveText('abcdefgh'.repeat(8));
  await rename('     ');
  await expect(label).toHaveText('Command Terminal 1');
  await rename('テスト用の端末');
  await expect(label).toHaveText('テスト用の端末');
});

test('a double click on the header maximizes and restores the panel, and on its button does no third turn', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  const [sessionId] = await openPanel(page);
  const header = page.getByTestId('command-terminal-panel-header');
  const button = page.getByTestId('command-terminal-panel-maximize');
  const textarea = windows(page).locator('.xterm-helper-textarea');
  await textarea.focus();

  await header.dblclick({ position: { x: 80, y: 8 } });
  await expect(button).toHaveAccessibleName('Restore panel');
  await expect(textarea).toBeFocused();
  await header.dblclick({ position: { x: 80, y: 8 } });
  await expect(button).toHaveAccessibleName('Maximize panel');
  await expect(textarea).toBeFocused();

  // The button moves as the panel grows, so the double click is handed to it where it is. Its own
  // click is not part of this, and a header that heard it would turn the size.
  await button.dispatchEvent('dblclick');
  await page.keyboard.type('x');
  await expect.poll(() => writtenToSession(page, sessionId)).toBe('x');
  await expect(button).toHaveAccessibleName('Maximize panel');
});

test('on macOS Cmd+Shift+P and Cmd+Shift+M work the panel, and Ctrl leaves it alone', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { platform: 'darwin' }) });
  await page.keyboard.press('Meta+Shift+P');
  await expect(panel(page)).toBeVisible();
  await page.getByTestId('command-terminal-start-new').click();
  const textarea = windows(page).locator('.xterm-helper-textarea');
  await expect(textarea).toBeAttached();
  await textarea.focus();
  const button = page.getByTestId('command-terminal-panel-maximize');

  await page.keyboard.press('Meta+Shift+M');
  await expect(button).toHaveAccessibleName('Restore panel');
  const [sessionId] = await sessionIds(page);
  await firstOutput(page, sessionId);
  await page.keyboard.press('Control+Shift+P');
  // Ctrl is the program's here, and a terminal has no byte for Ctrl+Shift+P, so only the letter goes.
  await page.keyboard.type('a');
  await expect.poll(() => writtenToSession(page, sessionId)).toBe('a');
  await page.keyboard.press('Meta+Shift+M');
  await expect(button).toHaveAccessibleName('Maximize panel');
  await expect(panel(page)).toBeVisible();
  await page.keyboard.press('Meta+Shift+P');
  await expect(panel(page)).toHaveCount(0);
});

test('the shortcut pressed twice at once never leaves two panels', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  await page.evaluate(() => {
    for (let press = 0; press < 2; press += 1) {
      const keys = { key: 'P', code: 'KeyP', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true };
      document.body.dispatchEvent(new KeyboardEvent('keydown', keys));
    }
  });
  await expect(panel(page)).toHaveCount(1);
  await expect(page.getByTestId('command-window-backdrop')).toHaveCount(1);
  await page.keyboard.press('Control+Shift+P');
  await expect(panel(page)).toHaveCount(0);
});

test('an agent that never draws again is not left behind its old picture', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await loadApp(page, { beforeLoad: (target) => seed(target) });
  const ids = await openPanel(page, 2);
  const tile = windows(page).first();
  await fireSessionData(page, ids[0], 'a picture from before\r\n');
  await page.evaluate(() => {
    const holder = window as unknown as { __held: number };
    holder.__held = 0;
    new MutationObserver(() => {
      if (document.querySelector('[data-terminal-frame-hold]')) holder.__held += 1;
    }).observe(document.body, { subtree: true, childList: true, attributes: true });
  });

  await tile.getByTestId('command-bar-expand').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __held: number }).__held)).toBeGreaterThan(0);
  await expectNoFrameHold(page, 5000);
});
