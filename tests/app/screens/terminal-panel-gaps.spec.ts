/**
 * The terminal panel under the board and a task window's terminals. Without these a person can type to
 * another agent than the one they picked, lose the board behind a tall panel, or look at a terminal that
 * stays covered.
 */
import { test, expect, type Page } from '@playwright/test';
import { collectPageErrors, fireSessionData, loadApp, settleFrames, writtenToSession } from './helpers';

interface Seed {
  /** How many tasks have a running agent. */
  agents: number;
  /** The saved panel height. Null saves none, undefined keeps the default. */
  panelHeight?: number | null;
  panelVisible?: boolean;
  folder?: string;
}

async function seed(page: Page, options: Seed): Promise<void> {
  await page.addInitScript((given) => {
    window.__mockPreConfigure((state) => {
      const timestamp = new Date().toISOString();
      state.projects.push({ id: 'proj-panel', name: 'Panel', path: '/mock/panel', github_url: null,
        default_agent: 'claude', last_opened: timestamp, created_at: timestamp });
      state.DEFAULT_SWIMLANES.forEach((lane, index) => {
        state.swimlanes.push(Object.assign({}, lane, { id: `lane-panel-${index}`, position: index, created_at: timestamp }));
      });
      const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
      for (let number = 1; number <= given.agents; number += 1) {
        const folder = given.folder ?? '/mock/panel';
        state.sessions.push({ id: `sess-${number}`, taskId: `task-${number}`, projectId: 'proj-panel', pid: 7000 + number,
          status: 'running', shell: 'bash', cwd: folder, startedAt: timestamp, exitCode: null });
        state.activityCache[`sess-${number}`] = 'idle';
        state.tasks.push({ id: `task-${number}`, display_id: number, title: `Task number ${number}`, description: '',
          swimlane_id: executing?.id, position: number - 1, agent: 'claude', session_id: `sess-${number}`,
          worktree_path: given.folder ?? null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
          archived_at: null, created_at: timestamp, updated_at: timestamp });
      }
      if (given.panelHeight === null) delete state.config.terminal.panelHeight;
      else if (given.panelHeight !== undefined) state.config.terminal.panelHeight = given.panelHeight;
      if (given.panelVisible !== undefined) state.config.terminalPanelVisible = given.panelVisible;
      return { currentProjectId: 'proj-panel' };
    });
    window.__mockFirstOutputSessions = Object.fromEntries(
      Array.from({ length: given.agents }, (_unused, index) => [`sess-${index + 1}`, true]));
  }, options);
}

const panel = (page: Page) => page.getByTestId('terminal-panel-container');
const pane = (page: Page) => page.getByTestId('terminal-session-pane');
const tab = (page: Page, number: number) => page.locator(`[data-testid="terminal-session-tab"][data-session-id="sess-${number}"]`);

/** The heights of the panel and of the board above it. */
async function heights(page: Page): Promise<{ panel: number; board: number }> {
  return {
    panel: (await panel(page).boundingBox())?.height ?? 0,
    board: (await page.locator('[data-swimlane-name="Executing"]').boundingBox())?.height ?? 0,
  };
}

/** The panel's terminal of one agent has the keyboard. */
async function typingGoesTo(page: Page, number: number): Promise<void> {
  await expect(page.locator(`[data-testid="terminal-session-pane"][data-session-id="sess-${number}"] .xterm-helper-textarea`)).toBeFocused();
}

test('with no saved height the first agent still gets a panel with a terminal in it', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1, panelHeight: null }) });
  await expect(pane(page).locator('.xterm-screen')).toBeVisible();
  await expect.poll(async () => (await heights(page)).panel).toBeGreaterThan(100);
  expect((await heights(page)).board).toBeGreaterThan(100);
});

// As 0.74.0 does it: the height is not measured against the window until the window changes.
test('a height saved on a tall screen covers a short board until the window changes, then takes half', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 600 });
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1, panelHeight: 900 }) });
  await expect(pane(page).locator('.xterm-screen')).toBeVisible();
  await expect(page.locator('[data-swimlane-name="Executing"]')).not.toBeInViewport();
  await page.setViewportSize({ width: 1200, height: 601 });
  // The window changed its height, and the panel now takes half of the column: less than half of
  // the window, and far more than its smallest height.
  await expect.poll(async () => {
    const { panel: height } = await heights(page);
    return height > 200 && height < 301 ? 'half' : String(height);
  }).toBe('half');
  expect((await heights(page)).board).toBeGreaterThan(100);
});

test('a panel switched off in the settings is not there at start, and the board takes its place', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1, panelVisible: false }) });
  await expect(page.locator('[data-task-id="task-1"]')).toBeVisible();
  await expect(panel(page)).toHaveCount(0);
  await expect(page.getByTestId('terminal-session-tab')).toHaveCount(0);
  // With the panel open below it, the column would end far above the foot of the window.
  await expect.poll(async () => {
    const box = await page.locator('[data-swimlane-name="Executing"]').boundingBox();
    return box ? box.y + box.height : 0;
  }).toBeGreaterThan(700);
});

test('a drag of the panel edge tells the program its new size once, and folding it sends no size of zero', async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1, panelHeight: 200 }) });
  await expect(pane(page).locator('.xterm-screen')).toBeVisible();
  const sizes = () => page.evaluate(() => window.electronAPI.sessions.__resizeCalls.map((call) => `${call.cols}x${call.rows}`));
  const count = async () => (await sizes()).length;
  // The sizes have stopped coming once two looks, a while apart, see the same.
  const settledCount = async () => {
    let last = -1;
    await expect.poll(async () => {
      const now = await count();
      const settled = now > 0 && now === last;
      last = now;
      return settled;
    }, { intervals: [600] }).toBe(true);
    return last;
  };
  const before = await settledCount();

  const handle = await page.getByTestId('terminal-resize-handle').boundingBox();
  if (!handle) throw new Error('No resize handle');
  await page.mouse.move(handle.x + 300, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x + 300, handle.y - 200, { steps: 25 });
  // Let go in the same moment, the last piece of the drag would slide, and the terminal tell each size on the way.
  await expect.poll(async () => (await heights(page)).panel).toBeGreaterThan(398);
  await page.mouse.up();
  await expect.poll(count).toBeGreaterThan(before);
  const afterDrag = await settledCount();
  expect(afterDrag).toBe(before + 1);

  await page.getByRole('button', { name: 'Collapse terminal panel' }).click();
  await expect(panel(page)).toHaveAttribute('data-collapsed', 'true');
  await expect(pane(page)).toHaveCount(0);
  // Opened again, it sends a size once more, and by then every size of the fold has gone out.
  await page.getByRole('button', { name: 'Expand terminal panel' }).click();
  await expect.poll(count).toBeGreaterThan(afterDrag);
  const all = await sizes();
  expect(all.filter((size) => /(^|x)0(x|$)/.test(size))).toEqual([]);
});

test('a tab takes the keyboard to its terminal, and a double click opens its task', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 2 }) });
  await tab(page, 2).click();
  await typingGoesTo(page, 2);
  await page.keyboard.type('two');
  await expect.poll(() => writtenToSession(page, 'sess-2')).toBe('two');
  expect(await writtenToSession(page, 'sess-1')).toBe('');

  await tab(page, 1).dblclick();
  const dialog = page.getByTestId('task-detail-dialog');
  await expect(dialog).toContainText('Task number 1');
  await expect(dialog).toHaveCount(1);
});

test('a session that ends between the two clicks of a double click opens no empty window', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 2 }) });
  // The last tab is the one that goes, so that no other tab moves under the pointer.
  const box = await tab(page, 2).boundingBox();
  if (!box) throw new Error('No tab');
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.evaluate(() => {
    const row = { id: 'sess-2', taskId: 'task-2', projectId: 'proj-panel', pid: 7002, status: 'running', shell: 'bash',
      cwd: '/mock/panel', startedAt: new Date().toISOString(), exitCode: null };
    (window as unknown as { __mockFireRemoved: (id: string, session: object, projectId: string) => void })
      .__mockFireRemoved(row.id, row, row.projectId);
  });
  await expect(tab(page, 2)).toHaveCount(0);
  // The second click of the double click, on the place the pointer never left.
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  // Looked at before anything else is clicked, since a click outside a window closes it.
  const frames = page.locator('[data-testid^="window-frame-"]');
  await settleFrames(page, 4);
  await expect(frames).toHaveCount(0);
  // The later sign that a window does open here: the card of another task opens its own.
  await page.locator('[data-task-id="task-1"]').click();
  await expect(frames).toContainText(['Task number 1']);
  await expect(frames).toHaveCount(1);
});

test('with one agent Ctrl+Tab leaves the keyboard where it is and sends it no Tab', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1 }) });
  await pane(page).locator('.xterm-screen').click();
  await typingGoesTo(page, 1);
  await page.keyboard.press('Control+Tab');
  await page.keyboard.press('Control+Shift+Tab');
  await page.keyboard.type('still here');
  await expect.poll(() => writtenToSession(page, 'sess-1')).toBe('still here');
  await typingGoesTo(page, 1);
});

test('keys typed before the next terminal has drawn never reach the agent that was left', async ({ page }) => {
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 2 }) });
  await pane(page).locator('.xterm-screen').click();
  await typingGoesTo(page, 1);
  await page.evaluate(() => {
    const holder = window as unknown as { __mockScrollbackGate: Record<string, Promise<void>>; __release: () => void };
    holder.__mockScrollbackGate = { 'sess-2': new Promise<void>((resolve) => { holder.__release = resolve; }) };
  });
  await page.keyboard.press('Control+Tab');
  await expect(page.locator('[data-testid="terminal-session-pane"][data-session-id="sess-2"]')).toBeVisible();
  await page.keyboard.type('early');
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  await typingGoesTo(page, 2);
  await page.keyboard.type('late');
  await expect.poll(() => writtenToSession(page, 'sess-2')).toMatch(/late$/);
  expect(await writtenToSession(page, 'sess-1')).toBe('');
});

test('the veil over a terminal lifts when reading its history fails, and the terminal has the keyboard', async ({ page }) => {
  await loadApp(page, {
    beforeLoad: async (target) => {
      await seed(target, { agents: 1 });
      await target.addInitScript(() => {
        const holder = window as unknown as { __reads: number; __failed: boolean; __fail: () => void };
        const waiting: Array<() => void> = [];
        holder.__reads = 0;
        holder.__fail = () => {
          holder.__failed = true;
          waiting.splice(0).forEach((fail) => fail());
        };
        // Every read fails, those asked before the failure and those after it.
        window.electronAPI.sessions.getScrollback = () => new Promise<string>((_resolve, reject) => {
          holder.__reads += 1;
          const fail = () => reject(new Error('The history could not be read'));
          if (holder.__failed) fail();
          else waiting.push(fail);
        });
      });
    },
  });
  const veil = page.getByTestId('terminal-replay-veil');
  await expect(veil).toBeVisible();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __reads: number }).__reads)).toBeGreaterThan(0);
  await page.evaluate(() => (window as unknown as { __fail: () => void }).__fail());
  await expect(veil).toHaveCount(0);
  // Nothing was clicked: the terminal takes the keyboard by itself.
  await typingGoesTo(page, 1);
});

test('terminals go on drawing when the graphics card takes their contexts away', async ({ page }) => {
  const errors = collectPageErrors(page);
  await loadApp(page, {
    beforeLoad: async (target) => {
      await seed(target, { agents: 1 });
      // Keep the contexts the app asks for itself. To ask a canvas from here could make one.
      await target.addInitScript(() => {
        const made: WebGL2RenderingContext[] = [];
        (window as unknown as { __madeContexts: WebGL2RenderingContext[] }).__madeContexts = made;
        const original = HTMLCanvasElement.prototype.getContext;
        HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, ...given: unknown[]) {
          const context: unknown = Reflect.apply(original, this, given);
          if (context instanceof WebGL2RenderingContext && !made.includes(context)) made.push(context);
          return context;
        } as typeof original;
      });
    },
  });
  const screen = pane(page).locator('.xterm-screen');
  await expect(screen).toBeVisible();

  /** How many pixels of the terminal are bright, as its text is on the dark ground. */
  const brightPixels = async () => {
    const picture = (await screen.screenshot()).toString('base64');
    return page.evaluate(async (data) => {
      // Decoded here and not fetched, so that no content policy of a page stands in the way.
      const bytes = Uint8Array.from(atob(data), (letter) => letter.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
      const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d');
      if (!context) throw new Error('No 2d context');
      context.drawImage(bitmap, 0, 0);
      const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
      let bright = 0;
      for (let index = 0; index < pixels.length; index += 4) {
        if (pixels[index] > 128 && pixels[index + 1] > 128 && pixels[index + 2] > 128) bright += 1;
      }
      return bright;
    }, picture);
  };
  const text = 'MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMM\r\n'.repeat(5);
  // Output that lands during the mount's replay is dropped, so it is fired until it shows.
  await expect.poll(async () => {
    await fireSessionData(page, 'sess-1', text);
    return brightPixels();
  }).toBeGreaterThan(500);
  // A clear screen with no cursor on it.
  await fireSessionData(page, 'sess-1', '\x1b[2J\x1b[3J\x1b[H\x1b[?25l');
  await expect.poll(brightPixels).toBeLessThan(50);

  const lost = await screen.evaluate((element) => {
    const live = (window as unknown as { __madeContexts: WebGL2RenderingContext[] }).__madeContexts
      .filter((context) => context.canvas instanceof HTMLCanvasElement && element.contains(context.canvas) && !context.isContextLost());
    for (const context of live) context.getExtension('WEBGL_lose_context')?.loseContext();
    return live.length;
  });
  expect(lost).toBeGreaterThan(0);
  await fireSessionData(page, 'sess-1', text);
  // Either a new context draws it, or the rows of the page do. Text lights a part of the terminal,
  // and a dead canvas that paints white would light far more.
  const whole = await screen.evaluate((element) => element.clientWidth * element.clientHeight);
  await expect.poll(async () => {
    const bright = await brightPixels();
    return bright > 500 && bright < whole / 4 ? 'text' : String(bright);
  }, { timeout: 10_000 }).toBe('text');
  expect(errors()).toEqual([]);
});

test('the shell pane gives its new shell the keyboard, and a long folder leaves its buttons inside', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  const folder = `/mock/panel/${'a-folder-with-a-very-long-name/'.repeat(12)}end`;
  await loadApp(page, { beforeLoad: (target) => seed(target, { agents: 1, folder }) });
  await page.locator('[data-task-id="task-1"]').click();
  const shellPane = page.getByTestId('shell-pane');
  await page.getByTestId('shell-toggle').click();
  await expect(shellPane.locator('.xterm-screen')).toBeVisible();
  const firstShell = await shellPane.getAttribute('data-session-id') ?? '';

  await test.step('the folder is cut short and both buttons stay inside the pane', async () => {
    await expect(shellPane.getByTestId('shell-cwd')).toContainText('a-folder-with-a-very-long-name');
    const outer = await shellPane.boundingBox();
    if (!outer) throw new Error('No shell pane');
    for (const name of ['Expand shell', 'Open in new window']) {
      const button = shellPane.getByRole('button', { name });
      await expect(button).toBeVisible();
      const box = await button.boundingBox();
      if (!box) throw new Error(`No ${name}`);
      expect(box.x + box.width).toBeLessThanOrEqual(outer.x + outer.width + 1);
    }
  });

  await test.step('the shell after an exit takes the keys, and the old one none', async () => {
    await expect(shellPane.locator('.xterm-helper-textarea')).toBeFocused();
    await page.keyboard.type('exit');
    await expect.poll(() => writtenToSession(page, firstShell)).toBe('exit');
    await page.evaluate((shell) => (window as unknown as { __mockShellExit: (id: string) => void }).__mockShellExit(shell), firstShell);
    await expect(shellPane).toHaveCount(0);
    await page.getByTestId('shell-toggle').click();
    await expect(shellPane).not.toHaveAttribute('data-session-id', firstShell);
    const secondShell = await shellPane.getAttribute('data-session-id') ?? '';
    await expect(shellPane.locator('.xterm-helper-textarea')).toBeFocused();
    await page.keyboard.type('pwd');
    await expect.poll(() => writtenToSession(page, secondShell)).toBe('pwd');
    expect(await writtenToSession(page, firstShell)).toBe('exit');
  });
});
