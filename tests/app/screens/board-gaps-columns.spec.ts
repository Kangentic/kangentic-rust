/**
 * Without these a user can lose a column color of their own, the order of the columns, a collapsed
 * column, or the width of the project panel, or see a board that was never stored.
 */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { loadApp, readSidebarStyleWidth, settleDndKitKeyboardSensor, settleFrames, letAnyCloseFinish } from './helpers';

test.use({ viewport: { width: 1600, height: 900 } });

interface SeedOptions {
  extraColumns?: number;
  config?: Record<string, unknown>;
}

async function open(page: Page, options: SeedOptions = {}): Promise<void> {
  const seed = `
    window.__mockPreConfigure(function (state) {
      var options = ${JSON.stringify(options)};
      var timestamp = new Date().toISOString();
      ['alpha', 'beta'].forEach(function (name) {
        state.projects.push({
          id: 'proj-' + name, name: name === 'alpha' ? 'Alpha' : 'Beta', path: '/mock/' + name, github_url: null,
          default_agent: 'claude', last_opened: timestamp, created_at: timestamp,
        });
      });
      var lanes = state.DEFAULT_SWIMLANES.slice();
      for (var extra = 0; extra < (options.extraColumns || 0); extra += 1) {
        lanes.splice(lanes.length - 1, 0, Object.assign({}, lanes[1], { name: 'Extra ' + extra, role: null }));
      }
      lanes.forEach(function (lane, index) {
        state.swimlanes.push(Object.assign({}, lane, {
          id: 'lane-' + lane.name.replace(/ /g, '-'), position: index, created_at: timestamp,
          color: lane.name === 'Testing' ? '#123456' : lane.color,
        }));
      });
      Object.assign(state.config, options.config || {});
      return { currentProjectId: 'proj-alpha' };
    });
  `;
  // The stand-in never says that the personal board file was applied, so the page keeps who listens.
  const listen = `
    window.__localApplied = [];
    window.electronAPI.boardConfig.onLocalApplied = function (callback) {
      window.__localApplied.push(callback);
      return function () {};
    };
  `;
  await loadApp(page, { beforeLoad: async (target) => { await target.addInitScript(seed); await target.addInitScript(listen); } });
  await expect(column(page, 'To Do')).toBeVisible();
  if (options.config) return;
  // The project panel begins wider than the settings have it, and moves the columns when they arrive.
  await page.waitForFunction(() => document.querySelector<HTMLElement>('[data-testid="sidebar-area"]')?.style.width === '224px');
  await settleFrames(page);
  await letAnyCloseFinish(page);
}

const column = (page: Page, name: string): Locator => page.locator(`[data-testid="swimlane"][data-swimlane-name="${name}"]`);
const grip = (page: Page, name: string): Locator => column(page, name).getByTestId('column-drag-handle');

/** The column names as the board draws them, left to right. */
const drawnOrder = (page: Page): Promise<string[]> => page.getByTestId('swimlane')
  .evaluateAll((lanes) => lanes.map((lane) => lane.getAttribute('data-swimlane-name') ?? ''));
/** The column names as they are stored. */
const storedOrder = (page: Page): Promise<string[]> => page.evaluate(async () => (await window.electronAPI.swimlanes.list()).map((lane) => lane.name));

async function dragColumn(page: Page, name: string, onto: string): Promise<void> {
  // The columns glide after a drop.
  await letAnyCloseFinish(page);
  const from = await grip(page, name).boundingBox();
  const to = await column(page, onto).boundingBox();
  if (!from || !to) throw new Error('A column has no box');
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + 20, from.y + from.height / 2, { steps: 4 });
  await page.mouse.move(to.x + to.width / 2, from.y + from.height / 2, { steps: 12 });
  // The board has to know which column lies under the last step of the mouse.
  await settleFrames(page);
  await page.mouse.up();
}

const background = (target: Locator): Promise<string> => target.evaluate((node) => getComputedStyle(node).backgroundColor);
/** Whether anything inside the element is painted or drawn in this color. */
const paints = (target: Locator, color: string): Promise<boolean> => target.evaluate((root, wanted) => [root, ...Array.from(root.querySelectorAll('*'))]
  .some((node) => {
    const style = getComputedStyle(node);
    return style.backgroundColor === wanted || style.color === wanted;
  }), color);

test('a color of its own survives a rename and Save, and a preset picked and saved is drawn on the header and the list', async ({ page }) => {
  await open(page);
  const own = 'rgb(18, 52, 86)';
  const dialog = page.getByTestId('board-manager-dialog');
  const tab = (name: string): Locator => page.locator(`[data-testid="board-manager-tab"][data-tab-name="${name}"]`);
  const savedColor = (name: string): Promise<string | undefined> => page.evaluate(async (wanted) => (await window.electronAPI.swimlanes.list())
    .find((lane) => lane.name === wanted)?.color, name);
  const openManager = async (name: string): Promise<void> => {
    await column(page, name).getByText(name, { exact: true }).click();
    await expect(dialog).toBeVisible();
  };

  await test.step('no preset is marked, the custom button carries the color, and Save keeps it', async () => {
    await openManager('Testing');
    await expect(dialog.getByRole('button', { name: /\(selected\)$/ })).toHaveCount(0);
    await expect.poll(() => background(dialog.getByRole('button', { name: 'Custom color' }))).toBe(own);
    await dialog.getByTestId('board-manager-name').fill('Checking');
    await page.getByTestId('board-manager-save').click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => savedColor('Checking')).toBe('#123456');
    await expect.poll(() => paints(column(page, 'Checking').getByTestId('swimlane-header'), own)).toBe(true);
  });

  await test.step('a preset replaces it in the file, the header and the list of columns', async () => {
    await openManager('Checking');
    const preset = dialog.getByRole('button', { name: /^Color #[0-9a-f]{6}$/ }).first();
    const hex = (await preset.getAttribute('aria-label') ?? '').replace('Color ', '');
    const rgb = await background(preset);
    await preset.click();
    await expect(dialog.getByRole('button', { name: `Color ${hex} (selected)` })).toBeVisible();
    await expect.poll(() => paints(tab('Checking'), rgb)).toBe(true);
    await page.getByTestId('board-manager-save').click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => savedColor('Checking')).toBe(hex);
    await expect.poll(() => paints(column(page, 'Checking').getByTestId('swimlane-header'), rgb)).toBe(true);
    await expect.poll(() => paints(column(page, 'Checking').getByTestId('swimlane-header'), own)).toBe(false);
  });

  await test.step('a color typed into the custom picker is saved and drawn', async () => {
    await openManager('Checking');
    await dialog.getByRole('button', { name: 'Custom color' }).click();
    const hexInput = dialog.locator('input[type="text"]').filter({ visible: true });
    const current = await savedColor('Checking') ?? '';
    for (let index = 0; index < await hexInput.count(); index += 1) {
      if (await hexInput.nth(index).inputValue() === current) {
        await hexInput.nth(index).fill('#654321');
        break;
      }
    }
    await page.getByTestId('board-manager-save').click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => savedColor('Checking')).toBe('#654321');
    await expect.poll(() => paints(column(page, 'Checking').getByTestId('swimlane-header'), 'rgb(101, 67, 33)')).toBe(true);
  });
});

test('dragging a header grip saves the new order, and To Do keeps the first place', async ({ page }) => {
  await open(page);
  const before = await storedOrder(page);
  const planning = before.indexOf('Planning');
  const expected = before.slice();
  expected[planning] = before[planning + 1];
  expected[planning + 1] = 'Planning';

  await dragColumn(page, 'Planning', before[planning + 1]);
  await expect.poll(() => storedOrder(page)).toEqual(expected);
  await expect.poll(() => drawnOrder(page)).toEqual(expected);

  await dragColumn(page, 'Planning', 'To Do');
  await expect(page.getByTestId('toast').filter({ hasText: 'To Do must stay the first column.' })).toBeVisible();
  expect(await storedOrder(page)).toEqual(expected);
  expect(await drawnOrder(page)).toEqual(expected);
});

test('Escape during a keyboard drag of a column saves nothing', async ({ page }) => {
  await open(page);
  const before = await storedOrder(page);
  await page.evaluate(() => {
    const state = window as unknown as { __reorders: number };
    state.__reorders = 0;
    const original = window.electronAPI.swimlanes.reorder;
    window.electronAPI.swimlanes.reorder = (ids, projectId) => {
      state.__reorders += 1;
      return original(ids, projectId);
    };
  });
  const reorders = (): Promise<number> => page.evaluate(() => (window as unknown as { __reorders: number }).__reorders);
  // Where every column stands before the lift, to know when they are all back.
  const places = (): Promise<number[]> => page.getByTestId('swimlane').evaluateAll((lanes) => lanes.map((lane) => Math.round(lane.getBoundingClientRect().x)));
  const resting = await places();
  // Tab places the focus, which is what lets a grip lift its column.
  await grip(page, 'Planning').focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(grip(page, 'Planning')).toBeFocused();
  await page.keyboard.press('Space');
  await expect(grip(page, 'Planning')).toHaveAttribute('aria-pressed', 'true');
  await settleDndKitKeyboardSensor(page);
  await page.keyboard.press('ArrowRight');
  // What a screen reader is told shows that the column is one place on, so a drop here would move it.
  await expect(page.getByRole('status').filter({ hasText: `position ${before.indexOf('Planning') + 2} of` })).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(grip(page, 'Planning')).not.toHaveAttribute('aria-pressed', 'true');
  expect(await reorders()).toBe(0);
  expect(await drawnOrder(page)).toEqual(before);
  await expect(page.locator('.drag-overlay')).toHaveCount(0);
  // The arrow must not scroll the board as well. Such a scroll begins a few frames after the key.
  await settleFrames(page, 6);
  await expect.poll(places).toEqual(resting);
  // A drag by pointer afterwards is surely later, and is the only save.
  await dragColumn(page, 'Planning', before[before.indexOf('Planning') + 1]);
  await expect.poll(reorders).toBe(1);
});

test('a refused order is put back on the board and said in a notice', async ({ page }) => {
  await open(page);
  const before = await storedOrder(page);
  await page.evaluate(() => {
    window.electronAPI.swimlanes.reorder = () => Promise.reject(new Error('The board file is read only'));
  });
  await dragColumn(page, 'Planning', before[before.indexOf('Planning') + 1]);
  await expect(page.getByTestId('toast').getByTestId('toast-title')).toHaveText("Couldn't reorder columns");
  await expect.poll(() => drawnOrder(page)).toEqual(before);
});

test('a column collapsed in one project stays open in another and collapsed on the way back', async ({ page }) => {
  await open(page);
  const strip = page.locator('[data-testid="swimlane"][data-swimlane-name="Planning"][data-collapsed]');
  await column(page, 'Planning').getByTestId('column-menu-btn').click();
  await page.getByTestId('column-menu-collapse').click();
  await expect(strip).toHaveCount(1);
  await page.getByTestId('project-row-proj-beta').click();
  await expect(page.getByTestId('project-row-proj-beta')).toHaveAttribute('data-active', 'true');
  await expect(column(page, 'Planning')).toBeVisible();
  await expect(strip).toHaveCount(0);
  await page.getByTestId('project-row-proj-alpha').click();
  await expect(page.getByTestId('project-row-proj-alpha')).toHaveAttribute('data-active', 'true');
  await expect(strip).toHaveCount(1);
});

/** Renames a column in the stand-in and says the personal board file of a project was applied. */
const applyFile = (page: Page, name: string, projectId: string): Promise<void> => page.evaluate(async ({ columnName, forProject }) => {
  const mock = window as unknown as { __localApplied: Array<(id: string) => void>; __resetIpcCallCounts: () => void };
  await window.electronAPI.swimlanes.update({ id: 'lane-Testing', name: columnName });
  mock.__resetIpcCallCounts();
  for (const listener of mock.__localApplied) listener(forProject);
}, { columnName: name, forProject: projectId });

test('an applied personal board file is read again, and only for the open project', async ({ page }) => {
  await open(page);
  const reads = (): Promise<number> => page.evaluate(() => (window as unknown as { __getIpcCallCounts: () => Record<string, number> })
    .__getIpcCallCounts()['swimlanes.list'] ?? 0);
  await applyFile(page, 'From the file', 'proj-beta');
  // Two frames are surely later than the queued reload.
  await settleFrames(page);
  expect(await reads()).toBe(0);
  await expect(column(page, 'Testing')).toBeVisible();
  await applyFile(page, 'From my file', 'proj-alpha');
  await expect(column(page, 'From my file')).toBeVisible();
  await expect.poll(reads).toBeGreaterThan(0);
});

test('a read of the board that answers after a project switch does not paint the other board', async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const mock = window as unknown as { __release: () => void; __held: boolean };
    const original = window.electronAPI.swimlanes.list;
    let holding = true;
    window.electronAPI.swimlanes.list = (projectId) => {
      const answer = original(projectId);
      if (!holding) return answer;
      holding = false;
      return answer.then((lanes) => {
        const snapshot = lanes.map((lane) => ({ ...lane }));
        mock.__held = true;
        return new Promise((resolve) => { mock.__release = () => resolve(snapshot); });
      });
    };
  });
  await applyFile(page, 'From my file', 'proj-alpha');
  await expect.poll(() => page.evaluate(() => (window as unknown as { __held?: boolean }).__held === true)).toBe(true);
  await page.evaluate(async () => { await window.electronAPI.swimlanes.update({ id: 'lane-Testing', name: 'Testing' }); });
  await page.getByTestId('project-row-proj-beta').click();
  await expect(page.getByTestId('project-row-proj-beta')).toHaveAttribute('data-active', 'true');
  await expect(column(page, 'Testing')).toBeVisible();
  // The read of the board just opened has landed, so it cannot cover what the old answer paints.
  await settleFrames(page);
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  await settleFrames(page);
  await expect(column(page, 'From my file')).toHaveCount(0);
  await expect(column(page, 'Testing')).toBeVisible();
  // A later read for the project now open shows that the old answer has been handled.
  await applyFile(page, 'Read after', 'proj-beta');
  await expect(column(page, 'Read after')).toBeVisible();
  await expect(column(page, 'From my file')).toHaveCount(0);
});

test('many columns scroll sideways and keep a readable width', async ({ page }) => {
  await open(page, { extraColumns: 6 });
  await expect(column(page, 'Extra 5')).toHaveCount(1);
  const measured = await column(page, 'To Do').evaluate((lane) => {
    let scroller: HTMLElement | null = lane.parentElement;
    while (scroller && !['auto', 'scroll'].includes(getComputedStyle(scroller).overflowX)) scroller = scroller.parentElement;
    const widths = Array.from(document.querySelectorAll<HTMLElement>('[data-testid="swimlane"]')).map((node) => node.offsetWidth);
    return { scrolls: scroller !== null && scroller.scrollWidth > scroller.clientWidth, narrowest: Math.min(...widths), count: widths.length };
  });
  expect(measured.count).toBeGreaterThanOrEqual(12);
  expect(measured.scrolls).toBe(true);
  expect(measured.narrowest).toBeGreaterThan(180);
});

const sidebarWidth = async (page: Page): Promise<number> => (await page.getByTestId('sidebar-area').boundingBox())?.width ?? -1;

test('the app starts with the project panel at the saved width', async ({ page }) => {
  await open(page, { config: { sidebarVisible: true, sidebar: { width: 300 } } });
  // The resize handle beside the panel may add a few points to the area.
  await expect.poll(async () => Math.abs(await sidebarWidth(page) - 300)).toBeLessThan(10);
});

/**
 * The width the panel is set to once the saved settings are in. The hidden status bar, which each
 * caller saves too, shows that they are. 400 is also the width before that.
 */
async function widthAfterConfig(page: Page): Promise<number> {
  await expect(page.getByTestId('app-status-bar')).toHaveCount(0);
  await settleFrames(page);
  return readSidebarStyleWidth(page);
}

// 0.74.0 reads whether the panel is shown from its first config, before the saved one has arrived.
test('with no width ever saved the project panel still has one', async ({ page }) => {
  await open(page, { config: { sidebarVisible: true, sidebar: {}, statusBarVisible: false } });
  expect(Math.abs(await widthAfterConfig(page) - 400)).toBeLessThan(10);
});

// 0.74.0 reads whether the panel is shown from its first config, before the saved one has arrived.
test('a panel saved as hidden is shown again at start, at the saved width', async ({ page }) => {
  await open(page, { config: { sidebarVisible: false, sidebar: { width: 300 } } });
  await expect.poll(async () => Math.abs(await sidebarWidth(page) - 300)).toBeLessThan(10);
  await expect(page.getByTestId('sidebar-area')).toHaveAttribute('data-open', 'true');
});

test('a saved panel wider than the window leaves the board in view', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 700 });
  await open(page, { config: { sidebarVisible: true, sidebar: { width: 3000 }, statusBarVisible: false } });
  // A saved width out of range is not taken, so the panel keeps its widest.
  expect(Math.abs(await widthAfterConfig(page) - 400)).toBeLessThan(10);
  await expect(column(page, 'To Do')).toBeInViewport();
});
