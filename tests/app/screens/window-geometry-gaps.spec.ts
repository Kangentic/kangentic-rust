/**
 * Task windows and the keys that act on the front one. When this goes, one key press can close or
 * maximize two windows at once, typed text can be thrown away unasked, or a window can be dragged
 * or sized until it cannot be reached again.
 */
import { test, expect } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { letAnyCloseFinish, loadApp, openAlso, openCommandTerminal } from './helpers';

const PROJECT_ID = 'proj-window-gaps';
const FIRST = { task: 'task-window-gaps-1', session: 'sess-window-gaps-1', title: 'First window task' };
const SECOND = { task: 'task-window-gaps-2', session: 'sess-window-gaps-2', title: 'Second window task' };
const THIRD = { task: 'task-window-gaps-3', session: 'sess-window-gaps-3', title: 'Third window task' };
const TODO_TASK = 'task-window-gaps-todo';

/** Three running tasks and one To Do task, whose window opens on its edit form. */
function seed(options: { browser: boolean; hotkeys?: Record<string, string> }): string {
  return `
    window.__mockPreConfigure(function (state) {
      state.config.hotkeyOverrides = ${JSON.stringify(options.hotkeys ?? {})};
      var now = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}', name: 'Window Gaps', path: '/mock/window-gaps', github_url: null,
        default_agent: 'claude', last_opened: now, created_at: now,
      });
      state.projectConfigs['/mock/window-gaps'] = { browser: { enabled: ${options.browser} } };
      var lanes = {};
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        lanes[lane.name] = 'lane-wg-' + index;
        state.swimlanes.push(Object.assign({}, lane, { id: 'lane-wg-' + index, position: index, created_at: now }));
      });
      function task(id, title, lane, position, sessionId) {
        state.tasks.push({
          id: id, title: title, description: 'Seeded task', swimlane_id: lanes[lane], position: position,
          agent: sessionId ? 'claude' : null, session_id: sessionId, worktree_path: null, branch_name: null,
          pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, archived_at: null,
          created_at: now, updated_at: now,
        });
        if (sessionId) {
          state.sessions.push({
            id: sessionId, taskId: id, projectId: '${PROJECT_ID}', pid: 1000 + position, status: 'running',
            shell: 'bash', cwd: '/mock/window-gaps', startedAt: now, exitCode: null, resuming: false,
          });
          state.activityCache[sessionId] = 'idle';
        }
      }
      task('${FIRST.task}', '${FIRST.title}', 'Executing', 0, '${FIRST.session}');
      task('${SECOND.task}', '${SECOND.title}', 'Executing', 1, '${SECOND.session}');
      task('${THIRD.task}', '${THIRD.title}', 'Executing', 2, '${THIRD.session}');
      task('${TODO_TASK}', 'Edit form task', 'To Do', 0, null);
      return { currentProjectId: '${PROJECT_ID}' };
    });
  `;
}

async function load(page: Page, options: { browser: boolean; hotkeys?: Record<string, string> } = { browser: true }): Promise<void> {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(seed(options)) });
  await page.locator('[data-swimlane-name="Executing"]').waitFor({ state: 'visible' });
}

const dialogs = (page: Page): Locator => page.getByTestId('task-detail-dialog');
const dialogOf = (page: Page, title: string): Locator => dialogs(page).filter({ hasText: title });
const frameOf = (page: Page, title: string): Locator =>
  page.locator('[data-testid^="window-frame-"]').filter({ has: dialogOf(page, title) });

async function openByCard(page: Page, taskId: string): Promise<void> {
  await page.locator(`[data-task-id="${taskId}"]`).click();
}

/** Put the windows side by side, as a drag onto the other window's edge does. */
async function dockRight(page: Page, draggedIndex: number, targetIndex: number): Promise<void> {
  await page.evaluate(([dragged, target]) => {
    const windows = (window as unknown as {
      __zustandStores: { window: { getState: () => {
        windows: Record<string, unknown>;
        dockIntoWindow: (draggedId: string, targetId: string, side: string) => void;
      } } };
    }).__zustandStores.window.getState();
    const ids = Object.keys(windows.windows);
    windows.dockIntoWindow(ids[dragged], ids[target], 'right');
  }, [draggedIndex, targetIndex]);
}

interface Box { x: number; y: number; width: number; height: number }

async function boxOf(target: Locator): Promise<Box> {
  const box = await target.boundingBox();
  if (!box) throw new Error('the element has no box');
  return box;
}

async function dragFrom(page: Page, x: number, y: number, toX: number, toY: number): Promise<void> {
  await page.mouse.move(x, y);
  await page.mouse.down();
  // A drag takes hold on a move over what was pressed, and the first long step can already be off it.
  await page.mouse.move(x + 5, y + 5);
  await page.mouse.move(toX, toY, { steps: 12 });
  await page.mouse.up();
}

/** A middle click on the header away from its buttons and from the window's resize edges. */
async function middleClickHeader(page: Page): Promise<void> {
  const header = await boxOf(page.getByTestId('task-detail-titlebar'));
  await page.mouse.click(header.x + header.width * 0.3, header.y + header.height / 2, { button: 'middle' });
}

/** Count the calls that would stop an agent. */
async function watchAgentStops(page: Page): Promise<() => Promise<number>> {
  await page.evaluate(() => {
    const holder = window as unknown as { __agentStops: number };
    holder.__agentStops = 0;
    const sessions = window.electronAPI.sessions;
    const kill = sessions.kill.bind(sessions);
    const suspend = sessions.suspend.bind(sessions);
    sessions.kill = (...args: Parameters<typeof sessions.kill>) => { holder.__agentStops += 1; return kill(...args); };
    sessions.suspend = (...args: Parameters<typeof sessions.suspend>) => { holder.__agentStops += 1; return suspend(...args); };
  });
  return () => page.evaluate(() => (window as unknown as { __agentStops: number }).__agentStops);
}

test('the close button, the close key, Escape and a middle click all ask before an unsaved edit is lost', async ({ page }) => {
  await load(page);
  await openByCard(page, TODO_TASK);
  const title = page.locator('input[placeholder="Task title"]');
  await title.fill('Edit form task, changed');
  const confirm = page.getByTestId('task-detail-unsaved-confirm');
  const gestures: Array<[string, () => Promise<void>]> = [
    ['the close button', () => page.getByTestId('task-detail-close').click()],
    ['the close key', () => page.keyboard.press('ControlOrMeta+Shift+W')],
    ['Escape', () => page.keyboard.press('Escape')],
    ['a middle click on the header', () => middleClickHeader(page)],
  ];
  for (const [name, gesture] of gestures) {
    await test.step(name, async () => {
      await gesture();
      await expect(confirm).toBeVisible();
      await page.getByRole('button', { name: 'Keep editing' }).click();
      await expect(confirm).toHaveCount(0);
      await expect(title).toHaveValue('Edit form task, changed');
    });
  }
});

test('a window closed by button, key, Escape or middle click leaves its agent running', async ({ page }) => {
  await load(page);
  const stops = await watchAgentStops(page);
  const dialog = dialogs(page);
  const gestures: Array<[string, () => Promise<void>]> = [
    ['the close button', () => page.getByTestId('task-detail-close').click()],
    ['the close key', () => page.keyboard.press('ControlOrMeta+Shift+W')],
    ['Escape', async () => {
      await page.mouse.move(3, 3);
      await page.keyboard.press('Escape');
    }],
    ['a middle click on the header', () => middleClickHeader(page)],
  ];
  for (const [name, gesture] of gestures) {
    await test.step(name, async () => {
      await openByCard(page, FIRST.task);
      await expect(dialog.locator('[data-testid="header-toggle-session-btn"][data-session-state="active"]')).toBeVisible();
      await gesture();
      await expect(dialog).toHaveCount(0);
    });
  }
  expect(await stops()).toBe(0);
});

test('a middle click in the body leaves the window open and on a header button closes it', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  const dialog = dialogs(page);
  await expect(dialog.locator('.xterm-screen').first()).toBeVisible();
  const middleClick = async (target: Locator) => {
    const box = await boxOf(target);
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2, { button: 'middle' });
  };
  await middleClick(dialog.locator('.xterm-screen').first());
  await letAnyCloseFinish(page);
  await page.keyboard.press('ControlOrMeta+Shift+M');
  await expect(frameOf(page, FIRST.title)).toHaveClass(/rounded-none/);
  await expect(dialog).toHaveCount(1);
  await middleClick(page.getByTestId('task-detail-maximize'));
  await expect(dialog).toHaveCount(0);
});

test('when the header click is bound to the back button, a middle click no longer closes the window', async ({ page }) => {
  await load(page, { browser: true, hotkeys: { 'panel.closeViaHeaderClick': 'Mouse:Back' } });
  await openByCard(page, FIRST.task);
  await expect(dialogs(page).locator('.xterm-screen').first()).toBeVisible();
  await middleClickHeader(page);
  await letAnyCloseFinish(page);
  await page.keyboard.press('ControlOrMeta+Shift+M');
  await expect(frameOf(page, FIRST.title)).toHaveClass(/rounded-none/);
  await expect(dialogs(page)).toHaveCount(1);
});

test('the maximize key and the close key act on the front task window only', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  await openAlso(page, SECOND.task);
  await expect(dialogs(page)).toHaveCount(2);
  await page.keyboard.press('ControlOrMeta+Shift+M');
  await expect(frameOf(page, SECOND.title)).toHaveClass(/rounded-none/);
  await expect(frameOf(page, FIRST.title)).toHaveClass(/rounded-lg/);
  await page.keyboard.press('ControlOrMeta+Shift+W');
  await expect(dialogOf(page, SECOND.title)).toHaveCount(0);
  await expect(dialogOf(page, FIRST.title)).toHaveCount(1);
});

test('a second press of the close key while a window is closing leaves the window under it open', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  await openAlso(page, SECOND.task);
  await expect(dialogs(page)).toHaveCount(2);
  // Both presses go in one call, so that the close cannot end between them on a fast computer.
  await page.evaluate(async () => {
    const mac = window.electronAPI.platform === 'darwin';
    for (let press = 0; press < 2; press += 1) {
      (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', {
        key: 'W', code: 'KeyW', shiftKey: true, ctrlKey: !mac, metaKey: mac, bubbles: true, cancelable: true,
      }));
      // The page takes the first press in before the second one.
      await Promise.resolve();
    }
  });
  await expect(dialogOf(page, SECOND.title)).toHaveCount(0);
  await letAnyCloseFinish(page);
  await expect(dialogOf(page, FIRST.title)).toHaveCount(1);
});

test('the close key on a New Task dialog with typed text asks before discarding it', async ({ page }) => {
  await load(page);
  await page.locator('[data-swimlane-name="To Do"]').getByText('Add task').click();
  const creating = page.getByTestId('new-task-dialog');
  await creating.locator('input[placeholder="Task title"]').fill('A half written task');
  await page.keyboard.press('ControlOrMeta+Shift+W');
  await expect(page.getByText('Discard unsaved changes?')).toBeVisible();
  await page.getByRole('button', { name: 'Keep editing' }).click();
  await expect(page.getByText('Discard unsaved changes?')).toHaveCount(0);
  await expect(creating.locator('input[placeholder="Task title"]')).toHaveValue('A half written task');
});

test('a create dialog over a task window passes the maximize key and the close key to the window too', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  await expect(frameOf(page, FIRST.title)).toHaveClass(/rounded-lg/);
  await page.locator('[data-swimlane-name="To Do"]').getByText('Add task').click();
  const creating = page.getByTestId('new-task-dialog');
  await expect(creating).toBeVisible();
  await page.keyboard.press('ControlOrMeta+Shift+M');
  await expect(page.getByTestId('dialog-maximize')).toHaveAccessibleName(/^Restore/);
  await expect(frameOf(page, FIRST.title)).toHaveClass(/rounded-none/);
  await page.keyboard.press('ControlOrMeta+Shift+W');
  await expect(creating).toHaveCount(0);
  await expect(dialogs(page)).toHaveCount(0);
});

test('the board and backlog key shows the browser of the front task window and leaves the board where it is', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  await openAlso(page, SECOND.task);
  await expect(dialogs(page)).toHaveCount(2);
  const toggle = (title: string) => dialogOf(page, title).getByTestId('browser-toggle');
  await page.keyboard.press('ControlOrMeta+Shift+B');
  await expect(toggle(SECOND.title)).toHaveAccessibleDescription(/^Hide browser/);
  await expect(toggle(FIRST.title)).toHaveAccessibleDescription(/^Show browser/);
  await expect(page.locator('[data-swimlane-name="Executing"]')).toBeVisible();
});

test('the board and backlog key switches the view when the front window cannot show a browser', async ({ page }) => {
  await test.step('the project has the browser off', async () => {
    await load(page, { browser: false });
    await openByCard(page, FIRST.task);
    await expect(dialogs(page).locator('.xterm').first()).toBeVisible();
    await page.keyboard.press('ControlOrMeta+Shift+B');
    await expect(page.locator('[data-swimlane-name="Executing"]')).toBeHidden();
  });
  await test.step('the window is on its edit form', async () => {
    await page.keyboard.press('ControlOrMeta+Shift+B');
    await expect(page.locator('[data-swimlane-name="Executing"]')).toBeVisible();
    await page.keyboard.press('ControlOrMeta+Shift+W');
    await openByCard(page, TODO_TASK);
    await expect(page.locator('input[placeholder="Task title"]')).toBeVisible();
    await page.keyboard.press('ControlOrMeta+Shift+B');
    await expect(page.locator('[data-swimlane-name="Executing"]')).toBeHidden();
  });
});

/** Note every shell the page asks for. */
async function watchShellStarts(page: Page): Promise<() => Promise<string[]>> {
  await page.evaluate(() => {
    const holder = window as unknown as { __shellOwners: string[] };
    holder.__shellOwners = [];
    const sessions = window.electronAPI.sessions;
    const start = sessions.startShell.bind(sessions);
    sessions.startShell = (...args: Parameters<typeof sessions.startShell>) => {
      holder.__shellOwners.push(args[1].kind);
      return start(...args);
    };
  });
  return () => page.evaluate(() => (window as unknown as { __shellOwners: string[] }).__shellOwners);
}

test('with the Command Terminal over a task window the shell key starts one shell, the terminals own', async ({ page }) => {
  await load(page);
  const owners = await watchShellStarts(page);
  await openByCard(page, FIRST.task);
  await expect(dialogs(page).locator('.xterm').first()).toBeVisible();
  await openCommandTerminal(page);
  await expect(page.getByTestId('command-terminal-window')).toBeVisible();
  await page.keyboard.press('ControlOrMeta+Shift+T');
  await expect(page.getByTestId('command-bar-shell-slot').getByTestId('shell-pane')).toBeVisible();
  expect(await owners()).toEqual(['command-terminal']);
  await expect(dialogs(page).getByTestId('shell-pane')).toHaveCount(0);
});

test('a header drag released far outside the board leaves the whole window inside it', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  const frame = frameOf(page, FIRST.title);
  await expect(frame).toHaveClass(/rounded-lg/);
  await expect(frame.locator('.xterm').first()).toBeVisible();
  await letAnyCloseFinish(page);
  const overlay = await boxOf(page.getByTestId('window-overlay'));
  // Released past an edge the window docks there, so its edges on that side reach the board's.
  for (const [farX, farY] of [[-600, -600], [2600, 1700], [-600, 1700], [2600, -600]]) {
    await test.step(`released towards ${farX}, ${farY}`, async () => {
      const before = await boxOf(frame);
      const title = await boxOf(frame.getByTestId('task-title-text'));
      await dragFrom(page, title.x + title.width / 2, title.y + title.height / 2, farX, farY);
      await expect.poll(async () => {
        const box = await boxOf(frame);
        const moved = Math.abs(box.x - before.x) > 20 || Math.abs(box.y - before.y) > 20
          || Math.abs(box.width - before.width) > 20 || Math.abs(box.height - before.height) > 20;
        const inside = box.x >= overlay.x - 1 && box.y >= overlay.y - 1
          && box.x + box.width <= overlay.x + overlay.width + 1
          && box.y + box.height <= overlay.y + overlay.height + 1;
        const offSide = farX < 0 ? box.x - overlay.x : overlay.x + overlay.width - box.x - box.width;
        const offEnd = farY < 0 ? box.y - overlay.y : overlay.y + overlay.height - box.y - box.height;
        return moved && inside && Math.abs(offSide) <= 2 && Math.abs(offEnd) <= 2
          ? 'docked' : JSON.stringify({ before, box, overlay });
      }).toBe('docked');
    });
  }
});

test('a drag that starts on a header button does not move the window', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  const frame = frameOf(page, FIRST.title);
  await expect(frame).toHaveClass(/rounded-lg/);
  await expect(frame.locator('.xterm').first()).toBeVisible();
  const before = await boxOf(frame);
  const button = await boxOf(page.getByTestId('task-detail-maximize'));
  const startX = button.x + button.width / 2;
  const startY = button.y + button.height / 2;
  await dragFrom(page, startX, startY, startX - 300, startY + 250);
  // A drag of the title afterwards does move it, so the first one had its chance.
  const afterButton = await boxOf(frame);
  expect(Math.abs(afterButton.x - before.x)).toBeLessThan(2);
  expect(Math.abs(afterButton.y - before.y)).toBeLessThan(2);
  const title = await boxOf(frame.getByTestId('task-title-text'));
  await dragFrom(page, title.x + title.width / 2, title.y + title.height / 2, title.x + title.width / 2 + 90, title.y + 80);
  await expect.poll(async () => (await boxOf(frame)).y).toBeGreaterThan(before.y + 30);
});

test('a window sized from a corner never goes under its smallest size or outside the board', async ({ page }) => {
  await load(page);
  await openByCard(page, FIRST.task);
  const frame = frameOf(page, FIRST.title);
  await expect(frame.locator('.xterm').first()).toBeVisible();
  const windowId = ((await frame.getAttribute('data-testid')) ?? '').replace('window-frame-', '');
  const corner = page.getByTestId(`window-resize-${windowId}-se`);
  const overlay = await boxOf(page.getByTestId('window-overlay'));
  const pull = async (toX: number, toY: number) => {
    // A hover waits for the window to stop moving and for the corner to be what the pointer hits.
    await corner.hover();
    const handle = await boxOf(corner);
    const x = handle.x + handle.width / 2;
    const y = handle.y + handle.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    // A real pointer moves a pixel first, still on the corner, and the drag takes hold there.
    await page.mouse.move(x + 1, y + 1);
    await page.mouse.move(toX, toY, { steps: 12 });
    await page.mouse.up();
  };
  await test.step('pulled far outward it stays inside the board', async () => {
    await pull(1915, 1075);
    await expect.poll(async () => {
      const box = await boxOf(frame);
      return Math.abs(box.x + box.width - overlay.x - overlay.width) <= 2 && Math.abs(box.y + box.height - overlay.y - overlay.height) <= 2
        && box.x >= overlay.x - 1 && box.y >= overlay.y - 1
        ? 'inside' : JSON.stringify({ box, overlay });
    }).toBe('inside');
  });
  await test.step('pushed far inward it stops at 650 by 500', async () => {
    await pull(5, 5);
    await expect.poll(async () => Math.round((await boxOf(frame)).width)).toBe(650);
    await expect.poll(async () => Math.round((await boxOf(frame)).height)).toBe(500);
  });
});

test('the line between two of three tiles resizes those two only and keeps both usable', async ({ page }) => {
  await load(page);
  await page.setViewportSize({ width: 2560, height: 1200 });
  await openByCard(page, FIRST.task);
  await openAlso(page, SECOND.task);
  await openAlso(page, THIRD.task);
  await expect(dialogs(page)).toHaveCount(3);
  await dockRight(page, 1, 0);
  await dockRight(page, 2, 1);
  // The group takes the whole board, so each pair has room above two smallest windows.
  await page.evaluate(() => {
    (window as unknown as {
      __zustandStores: { window: { getState: () => { setTileTreeRect: (rect: { x: number; y: number; w: number; h: number }) => void } } };
    }).__zustandStores.window.getState().setTileTreeRect({ x: 0, y: 0, w: 1, h: 1 });
  });
  const titles = [FIRST.title, SECOND.title, THIRD.title];
  const splitters = page.locator('[data-testid^="tile-splitter-"]');
  await expect(splitters).toHaveCount(2);
  for (const title of titles) await expect(frameOf(page, title).locator('.xterm').first()).toBeVisible();
  const widths = async () => Promise.all(titles.map(async (title) => Math.round((await boxOf(frameOf(page, title))).width)));
  const before = await widths();
  const firstSeam = (await boxOf(splitters.first())).x < (await boxOf(splitters.last())).x ? splitters.first() : splitters.last();
  const seam = await boxOf(firstSeam);
  await dragFrom(page, seam.x + seam.width / 2, seam.y + seam.height / 2, 5, seam.y + seam.height / 2);
  await expect.poll(async () => (await widths())[0]).toBeLessThan(before[0] - 50);
  const after = await widths();
  expect(after[0]).toBeGreaterThanOrEqual(649);
  expect(after[1]).toBeGreaterThan(before[1] + 50);
  expect(Math.abs(after[2] - before[2])).toBeLessThanOrEqual(2);
});
