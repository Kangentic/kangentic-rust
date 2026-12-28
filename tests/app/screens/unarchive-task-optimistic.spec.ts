/**
 * UI tests for the optimistic unarchiveTask() rewrite in
 * src/renderer/stores/board-store/archived-tasks-slice.ts.
 *
 * Restores are made from the Completed dialog and read from the board. What the store does with its
 * lists on a restore and on a refusal is in the recordings of the board store.
 *
 *   - A restored card is on the board before the answer.
 *   - A refused restore takes the card back, and says why.
 *   - A card restored into a column that starts an agent says it is resuming, until the answer.
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

// Each describe is isolated per worker (separate process; per-test page launch / goto reset),
// so the file's tests can fan out across the UI workers safely.
test.describe.configure({ mode: 'parallel' });

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-unarchive-optimistic';
const TASK_ID = 'task-unarchive-optimistic';

// -----------------------------------------------------------------------
// Shared launch helper
// Starts the page with a project that has all default swimlanes plus one
// archived task. The "Planning" lane has auto_spawn=true (default).
// -----------------------------------------------------------------------
async function launchWithArchivedTask(): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(`
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();

      state.projects.push({
        id: '${PROJECT_ID}',
        name: 'Unarchive Optimistic Test',
        path: '/mock/unarchive-optimistic-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });

      // Build swimlanes with stable IDs
      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        var id = 'lane-uo-' + s.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[s.name] = id;
        state.swimlanes.push(Object.assign({}, s, {
          id: id,
          position: i,
          created_at: ts,
        }));
      });

      // Resolve plan_exit_target_id: Planning -> Executing
      var planningLane = state.swimlanes.find(function (s) { return s.name === 'Planning'; });
      var executingLane = state.swimlanes.find(function (s) { return s.name === 'Executing'; });
      if (planningLane && executingLane) {
        planningLane.plan_exit_target_id = executingLane.id;
      }

      // One archived task (lives in Done / archivedTasks)
      state.archivedTasks.push({
        id: '${TASK_ID}',
        title: 'Archived Task For Optimistic Test',
        description: 'Was in Done, now being restored',
        swimlane_id: laneIds['Done'],
        position: 0,
        agent: 'claude',
        session_id: null,
        worktree_path: null,
        branch_name: null,
        pr_number: null,
        pr_url: null,
        base_branch: 'main',
        use_worktree: 0,
        labels: [],
        priority: 0,
        attachment_count: 0,
        archived_at: ts,
        created_at: ts,
        updated_at: ts,
      });

      return { currentProjectId: '${PROJECT_ID}' };
    });
  `);

  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });

  return { browser, page };
}

// -----------------------------------------------------------------------
// Page helpers
// -----------------------------------------------------------------------

function cardIn(page: Page, laneName: string) {
  return page.locator(`[data-swimlane-name="${laneName}"] [data-task-id="${TASK_ID}"]`);
}

function completedRows(page: Page) {
  return page.locator('[data-testid="completed-tasks-dialog"] [data-testid="completed-task-row"]');
}

async function openCompleted(page: Page): Promise<void> {
  await page.locator('[data-testid="expand-completed-btn"]').click();
  await expect(completedRows(page)).toHaveCount(1);
}

/** Restores the finished task as a person does: its row's button, then a column. */
async function restoreTo(page: Page, laneName: string): Promise<void> {
  await completedRows(page).getByTestId('restore-task-btn').click();
  await page.getByRole('button', { name: laneName, exact: true }).last().click();
}

/** Holds the answer of the next restore. With a reason the restore then fails with it. */
function holdRestore(page: Page, reason: string | null): Promise<void> {
  return page.evaluate((thrownReason) => {
    const held = window as unknown as { __releaseRestore: () => void };
    const tasks = window.electronAPI.tasks;
    const originalRestore = tasks.unarchive;
    tasks.unarchive = async (input, projectId) => {
      tasks.unarchive = originalRestore;
      await new Promise<void>((resolve) => { held.__releaseRestore = resolve; });
      if (thrownReason !== null) throw new Error(thrownReason);
      return originalRestore(input, projectId);
    };
  }, reason);
}

async function releaseRestore(page: Page): Promise<void> {
  await page.evaluate(async () => {
    (window as unknown as { __releaseRestore: () => void }).__releaseRestore();
    await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  });
}

async function expectToast(page: Page, title: string, body: string): Promise<void> {
  const toast = page.locator('[data-testid="toast"]').filter({ hasText: title });
  await expect(toast).toBeVisible();
  await expect(toast.getByTestId('toast-title')).toHaveText(title);
  await expect(toast.getByTestId('toast-body')).toHaveText(body);
}

const RESUMING = 'Resuming agent...';

// -----------------------------------------------------------------------
// Gap 1: Optimistic card presence during IPC window
// -----------------------------------------------------------------------
test.describe('unarchiveTask - optimistic card presence', () => {
  test('task appears in tasks[] with archived_at:null before IPC resolves', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await openCompleted(page);
      await expect(cardIn(page, 'Planning')).toHaveCount(0);

      await holdRestore(page, null);
      await restoreTo(page, 'Planning');

      // On the board and off the finished list while the restore is unanswered.
      await expect(cardIn(page, 'Planning')).toBeVisible();
      await expect(completedRows(page)).toHaveCount(0);

      await releaseRestore(page);
      await expect(cardIn(page, 'Planning')).toBeVisible();
      await expect(completedRows(page)).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 2: Failure path rollback
// -----------------------------------------------------------------------
test.describe('unarchiveTask - failure path rollback', () => {
  test('IPC rejection reverts tasks and archivedTasks, shows error toast', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await openCompleted(page);
      await holdRestore(page, 'Worktree locked by another process');
      await restoreTo(page, 'Planning');
      await expect(cardIn(page, 'Planning')).toBeVisible();

      await releaseRestore(page);

      await expect(cardIn(page, 'Planning')).toHaveCount(0);
      await expect(completedRows(page)).toHaveCount(1);
      await expectToast(page, "Couldn't restore task", 'Worktree locked by another process.');
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 3: spawnProgress lifecycle
// -----------------------------------------------------------------------
test.describe('unarchiveTask - spawnProgress lifecycle', () => {
  test('spawnProgress is set to "Resuming agent..." during IPC window for auto_spawn lane', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await openCompleted(page);
      // Planning lane has auto_spawn=true in DEFAULT_SWIMLANES
      await holdRestore(page, null);
      await restoreTo(page, 'Planning');
      await expect(cardIn(page, 'Planning')).toContainText(RESUMING);

      await releaseRestore(page);
      await expect(cardIn(page, 'Planning')).toBeVisible();
      await expect(cardIn(page, 'Planning')).not.toContainText(RESUMING);
    } finally {
      await browser.close();
    }
  });

  test('spawnProgress is NOT set when target lane has auto_spawn=false', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await openCompleted(page);
      // To Do lane has auto_spawn=false in DEFAULT_SWIMLANES
      await holdRestore(page, null);
      await restoreTo(page, 'To Do');

      // The card is drawn with the answer still held, and says nothing about an agent.
      await expect(cardIn(page, 'To Do')).toBeVisible();
      await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
      await expect(cardIn(page, 'To Do')).not.toContainText(RESUMING);

      await releaseRestore(page);
      await expect(cardIn(page, 'To Do')).not.toContainText(RESUMING);
    } finally {
      await browser.close();
    }
  });

  test('spawnProgress is cleared after failure path (finally block covers rejection)', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await openCompleted(page);
      await holdRestore(page, 'Spawn rejected for test');
      await restoreTo(page, 'Planning');
      await expect(cardIn(page, 'Planning')).toContainText(RESUMING);

      await releaseRestore(page);
      await expect(completedRows(page)).toHaveCount(1);
      await expectToast(page, "Couldn't restore task", 'Spawn rejected for test.');

      // Restored again into a column with no agent, a label left over would be on the card. Held, since
      // the answer of this restore would take the label off.
      await holdRestore(page, null);
      await restoreTo(page, 'To Do');
      await expect(cardIn(page, 'To Do')).toBeVisible();
      await expect(cardIn(page, 'To Do')).not.toContainText(RESUMING);
      await releaseRestore(page);
    } finally {
      await browser.close();
    }
  });
});
