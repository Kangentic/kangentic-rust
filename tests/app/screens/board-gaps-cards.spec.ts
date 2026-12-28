/**
 * Without these a user can copy the wrong task id, create a task in the wrong place, lose a half typed
 * form, keep a stale board after a drag, or click a notice and get an empty window.
 */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { loadApp } from './helpers';

test.use({ viewport: { width: 1600, height: 900 } });

const PROJECT_ID = 'proj-gaps-cards';

const SEED = `
  window.__copied = [];
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText: function (text) { window.__copied.push(text); return Promise.resolve(); }, readText: function () { return Promise.resolve(''); } },
  });
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    state.projects.push({
      id: '${PROJECT_ID}', name: 'Card Gaps', path: '/mock/card-gaps', github_url: null,
      default_agent: 'claude', last_opened: timestamp, created_at: timestamp,
    });
    // Planning is put before To Do, so the first column on screen is not the To Do column.
    var order = ['Planning', 'To Do'];
    var rank = function (lane) { var found = order.indexOf(lane.name); return found === -1 ? order.length : found; };
    state.DEFAULT_SWIMLANES.slice().sort(function (left, right) { return rank(left) - rank(right); }).forEach(function (lane, index) {
      state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + lane.name.replace(/ /g, '-'), position: index, created_at: timestamp }));
    });
    var task = function (id, number, title, lane, position) {
      state.tasks.push({
        id: id, display_id: number, title: title, description: '', swimlane_id: 'lane-' + lane, position: position,
        agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null,
        created_at: timestamp, updated_at: timestamp,
      });
    };
    task('task-first', 41, 'First card', 'To-Do', 0);
    task('task-second', 42, 'Second card', 'To-Do', 1);
    task('task-mover', 43, 'Moved elsewhere', 'Planning', 0);
    return { currentProjectId: '${PROJECT_ID}' };
  });
`;

interface MockWindow {
  __copied: string[];
  __resetIpcCallCounts: () => void;
  __getIpcCallCounts: () => Record<string, number>;
  __mockFireTaskAutoMoved: (taskId: string, laneId: string, title: string, projectId: string) => void;
  __mockFireSpawnProgress: (taskId: string, label: string) => void;
  __mockFireStatus: (sessionId: string, session: Record<string, unknown>) => void;
  __mockFireAutomationRunFailed: (failure: Record<string, unknown>) => void;
}

const lane = (page: Page, name: string): Locator => page.locator(`[data-testid="swimlane"][data-swimlane-name="${name}"]`);
const card = (page: Page, taskId: string): Locator => page.locator(`[data-testid="swimlane"] [data-task-id="${taskId}"]`);
const titleInput = (page: Page): Locator => page.locator('input[placeholder="Task title"]');

async function open(page: Page): Promise<void> {
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(SEED) });
  await expect(card(page, 'task-first')).toBeVisible();
}

test('the card menu copies Task and its number, says so, and Edit opens the form of that task', async ({ page }) => {
  await open(page);

  await test.step('the copied text is the number a person reads, not the internal id', async () => {
    await card(page, 'task-second').click({ button: 'right' });
    await page.getByTestId('context-copy-task-id').click();
    await expect.poll(() => page.evaluate(() => (window as unknown as MockWindow).__copied)).toEqual(['Task #42']);
    const toast = page.getByTestId('toast');
    await expect(toast.getByTestId('toast-title')).toHaveText('Task ID copied');
    await expect(toast.getByTestId('toast-body')).toHaveText('#42');
    await expect(page.getByTestId('task-context-menu')).toHaveCount(0);
  });

  await test.step('Edit opens the form with that task in it', async () => {
    await card(page, 'task-second').click({ button: 'right' });
    await page.getByTestId('context-edit-task').click();
    await expect(page.getByTestId('task-detail-edit-scroll')).toBeVisible();
    await expect(titleInput(page)).toHaveValue('Second card');
  });
});

test('a card menu too tall for the room under the press stays inside the window and a press outside closes it', async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 420 });
  await open(page);
  const box = await card(page, 'task-first').boundingBox();
  if (!box) throw new Error('The card has no box');
  const pressY = box.y + box.height / 2;
  await card(page, 'task-first').click({ button: 'right' });
  const menu = page.getByTestId('task-context-menu');
  await expect(menu).toBeVisible();
  // The window is so low that the menu cannot fit under the press, so it has to move up.
  await expect.poll(() => menu.evaluate((node, y) => y + node.scrollHeight > window.innerHeight, pressY)).toBe(true);
  await expect.poll(() => menu.evaluate((node) => {
    const rect = node.getBoundingClientRect();
    return rect.left >= 0 && rect.top >= 0 && rect.right <= window.innerWidth && rect.bottom <= window.innerHeight;
  })).toBe(true);
  await page.mouse.click(5, 300);
  await expect(menu).toHaveCount(0);
});

test('Mod+N opens the form for the To Do column, and a second press keeps what was typed', async ({ page }) => {
  await open(page);
  await page.keyboard.press('Control+N');
  await titleInput(page).fill('Typed before the second press');
  await page.keyboard.press('Control+N');
  // Typing after the second press is surely later than anything the press did.
  await titleInput(page).press('End');
  await titleInput(page).pressSequentially(' and after');
  await expect(titleInput(page)).toHaveCount(1);
  await expect(titleInput(page)).toHaveValue('Typed before the second press and after');
  await page.locator('button[type="submit"]:has-text("Create")').click();
  await expect(titleInput(page)).toHaveCount(0);
  await expect(lane(page, 'To Do').getByText('Typed before the second press and after')).toBeVisible();
  await expect(lane(page, 'Planning').getByText('Typed before the second press and after')).toHaveCount(0);
});

test('New Task in the backlog opens the backlog form and the task stays off the board', async ({ page }) => {
  await open(page);
  await page.keyboard.press('Control+Shift+B');
  await expect(page.getByTestId('backlog-view')).toBeVisible();
  await page.getByRole('button', { name: 'New Task', exact: true }).first().click();
  const dialog = page.getByTestId('new-backlog-task-dialog');
  await expect(dialog).toBeVisible();
  await dialog.getByTestId('backlog-task-title').fill('Only for later');
  await dialog.getByTestId('backlog-task-title').press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId('backlog-view').getByText('Only for later')).toBeVisible();
  await page.keyboard.press('Control+Shift+B');
  await expect(card(page, 'task-first')).toBeVisible();
  await expect(page.getByTestId('swimlane').getByText('Only for later')).toHaveCount(0);
});

test('Mod+N with no project open shows no form', async ({ page }) => {
  await loadApp(page);
  const welcome = page.getByTestId('welcome-open-project');
  await expect(welcome).toBeVisible();
  await page.keyboard.press('Control+N');
  // Opening a project afterwards is surely later than anything the press did.
  await welcome.click();
  await expect(page.locator('[data-swimlane-name="To Do"]')).toBeVisible();
  await expect(titleInput(page)).toHaveCount(0);
});

const boardReads = (page: Page): Promise<number> => page.evaluate(() => (window as unknown as MockWindow).__getIpcCallCounts()['tasks.list'] ?? 0);

/** Lifts the first card, then has an automation move another card while the pointer holds it. */
async function liftAndMoveAnother(page: Page): Promise<void> {
  const box = await card(page, 'task-first').boundingBox();
  if (!box) throw new Error('The card has no box');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 14, box.y + box.height / 2, { steps: 4 });
  await expect(page.locator('.drag-overlay')).toBeVisible();
  await page.evaluate(async (projectId) => {
    (window as unknown as MockWindow).__resetIpcCallCounts();
    await window.electronAPI.tasks.move({ taskId: 'task-mover', targetSwimlaneId: 'lane-Testing', targetPosition: 0 });
    const mock = window as unknown as MockWindow;
    mock.__mockFireTaskAutoMoved('task-mover', 'lane-Testing', 'Moved elsewhere', projectId);
    // A later push that is not held back. Its label on a card shows the push above has been handled.
    mock.__mockFireSpawnProgress('task-second', 'Preparing the second card');
  }, PROJECT_ID);
  await expect(card(page, 'task-second').getByText('Preparing the second card')).toBeVisible();
}

test('a move made while a card is in the air waits for the drop and then shows', async ({ page }) => {
  await open(page);
  await liftAndMoveAnother(page);
  await expect(lane(page, 'Planning').locator('[data-task-id="task-mover"]')).toBeVisible();
  await expect(page.locator('.drag-overlay')).toBeVisible();
  // The stand-in counts its reads since the card was lifted. None has been made.
  expect(await boardReads(page)).toBe(0);
  await page.mouse.up();
  await expect.poll(() => boardReads(page)).toBeGreaterThan(0);
  await expect(lane(page, 'Testing').locator('[data-task-id="task-mover"]')).toBeVisible();
  await expect(lane(page, 'Planning').locator('[data-task-id="task-mover"]')).toHaveCount(0);
});

test('a board left in the middle of a drag comes back with the held move and no gap', async ({ page }) => {
  await open(page);
  await liftAndMoveAnother(page);
  await page.keyboard.press('Control+Shift+B');
  await expect(page.getByTestId('backlog-view')).toBeVisible();
  await page.mouse.up();
  await page.keyboard.press('Control+Shift+B');
  await expect(lane(page, 'Testing').locator('[data-task-id="task-mover"]')).toBeVisible();
  await expect(page.locator('.drag-overlay')).toHaveCount(0);
  await expect(lane(page, 'To Do').locator('[data-task-id]')).toHaveCount(2);
});

test('text typed in a To Do form is saved when an agent session arrives', async ({ page }) => {
  await open(page);
  await card(page, 'task-first').click();
  const form = page.getByTestId('task-detail-edit-scroll');
  await expect(form).toBeVisible();
  await form.getByTestId('task-description').fill('Written while nobody was running it');
  await page.evaluate((projectId) => {
    (window as unknown as MockWindow).__mockFireStatus('session-arrived', {
      id: 'session-arrived', taskId: 'task-first', projectId, pid: 4343, status: 'running', shell: 'bash',
      cwd: '/mock/card-gaps', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
      agentSessionId: 'agent-session-arrived',
    });
  }, PROJECT_ID);
  await expect(form).toHaveCount(0);
  await expect(page.getByTestId('task-detail-dialog')).toBeVisible();
  await expect.poll(() => page.evaluate(async () => {
    const tasks = await window.electronAPI.tasks.list();
    return tasks.find((task) => task.id === 'task-first')?.description;
  })).toBe('Written while nobody was running it');
});

test('a To Do card with a running session opens its terminal, not the form', async ({ page }) => {
  await open(page);
  await expect.poll(() => page.evaluate(() => typeof (window as unknown as MockWindow).__mockFireStatus)).toBe('function');
  await page.evaluate((projectId) => {
    (window as unknown as MockWindow).__mockFireStatus('session-early', {
      id: 'session-early', taskId: 'task-first', projectId, pid: 4343, status: 'running', shell: 'bash',
      cwd: '/mock/card-gaps', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
      agentSessionId: 'agent-session-early',
    });
  }, PROJECT_ID);
  await card(page, 'task-first').click();
  const dialog = page.getByTestId('task-detail-dialog');
  await expect(dialog.getByTestId('terminal-tab-container')).toBeVisible();
  await expect(dialog.getByTestId('task-detail-edit-scroll')).toHaveCount(0);
});

test('a double click or a second click on an open card makes no second window, and a new one opens in front', async ({ page }) => {
  await open(page);
  const windowOf = (taskId: string): Locator => page.locator(`[data-testid="task-detail-dialog"][data-detail-task-id="${taskId}"]`);
  const inFront = async (): Promise<string | null> => {
    const box = await windowOf('task-second').boundingBox();
    const other = await windowOf('task-first').boundingBox();
    if (!box || !other) return null;
    const x = (Math.max(box.x, other.x) + Math.min(box.x + box.width, other.x + other.width)) / 2;
    const y = (Math.max(box.y, other.y) + Math.min(box.y + box.height, other.y + other.height)) / 2;
    return page.evaluate((point) => document.elementFromPoint(point.x, point.y)
      ?.closest('[data-detail-task-id]')?.getAttribute('data-detail-task-id') ?? null, { x, y });
  };

  await card(page, 'task-first').dblclick();
  await expect(windowOf('task-first')).toHaveCount(1);
  // The second card is in a column the first window may cover, so it is pressed through the DOM.
  await card(page, 'task-second').dispatchEvent('click');
  await expect(windowOf('task-second')).toHaveCount(1);
  await expect.poll(inFront).toBe('task-second');
  await card(page, 'task-first').dispatchEvent('click');
  await card(page, 'task-first').dispatchEvent('click');
  // A third window opened afterwards is surely later than anything the second click did.
  await card(page, 'task-mover').dispatchEvent('click');
  await expect(windowOf('task-mover')).toHaveCount(1);
  await expect(windowOf('task-first')).toHaveCount(1);
  await expect(windowOf('task-second')).toHaveCount(1);
});

async function failAutomation(page: Page, taskId: string): Promise<Locator> {
  await expect.poll(() => page.evaluate(() => typeof (window as unknown as MockWindow).__mockFireAutomationRunFailed)).toBe('function');
  await page.evaluate(({ failedTaskId, projectId }) => {
    (window as unknown as MockWindow).__mockFireAutomationRunFailed({
      runId: 'run-1', automationId: 'automation-1', automationName: 'Notify', columnName: 'Planning',
      taskId: failedTaskId, taskTitle: 'Failed card', projectId, status: 'failed', detail: 'Webhook returned 500',
    });
  }, { failedTaskId: taskId, projectId: PROJECT_ID });
  const toast = page.getByTestId('toast').filter({ hasText: 'Failed card' });
  await expect(toast).toBeVisible();
  return toast;
}

test('the button of a notice runs without opening the task, and the card of the notice opens it', async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const automations = window.electronAPI.automations as unknown as { runAgain: () => Promise<unknown> };
    automations.runAgain = () => Promise.resolve({ ok: true, status: 'succeeded', detail: '' });
  });
  const toast = await failAutomation(page, 'task-second');
  await toast.getByTestId('toast-action').click();
  await expect(page.getByTestId('toast').filter({ hasText: 'Ran again' })).toBeVisible();
  await expect(page.getByTestId('task-detail-dialog')).toHaveCount(0);

  const again = await failAutomation(page, 'task-first');
  await again.getByTestId('toast-body').click();
  await expect(page.locator('[data-testid="task-detail-dialog"][data-detail-task-id="task-first"]')).toBeVisible();
});

test('a notice about a task that was deleted opens no window', async ({ page }) => {
  await open(page);
  const toast = await failAutomation(page, 'task-gone');
  await toast.getByTestId('toast-body').click();
  // A real card opened afterwards is surely later than anything the notice did.
  await card(page, 'task-second').click();
  await expect(page.locator('[data-detail-task-id="task-second"]')).toBeVisible();
  await expect(page.getByTestId('task-detail-dialog')).toHaveCount(1);
  // An empty window would have no dialog in it, so the windows are counted too.
  await expect(page.locator('[data-testid^="window-frame-"]')).toHaveCount(1);
});
