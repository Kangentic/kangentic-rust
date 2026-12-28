/**
 * UI tests for bulk-delete partial failure and hard-failure scenarios.
 *
 * These tests cover the renderer-side behavior that cannot be observed through
 * the existing bulk-delete-progress.spec.ts (which only tests the happy path):
 *
 *   #2  (HIGH) Partial-failure toast: "Some worktrees remain" over "M of N
 *       worktrees could not be cleaned up." appears when result.failures.length > 0.
 *   #6  (Medium) `(N failed)` red fragment renders inside the progress pill
 *       when bulkDeleteProgress.failures.length > 0.
 *   #7  (Medium) BulkToolbar is hidden while bulkDeleteProgress !== null and
 *       reappears when it clears.
 *   #9  (Medium) Hard IPC throw reverts optimistic removal - archived tasks
 *       are restored in the store and a generic error toast is shown.
 *   #8  (Low) a progress report that arrives after a failed delete draws nothing.
 *
 * The mock-electron-api.js bulkDelete was extended with two test hooks:
 *   - window.__mockBulkDeleteFailureIds: inject partial failures for listed ids
 *   - window.__mockBulkDeleteThrow: make the whole call throw
 *
 * All tests share one Vite/Chromium launch (beforeAll). State is reset between
 * tests with page.goto() in beforeEach so each test starts from a clean
 * in-memory mock (no archived tasks deleted, no mock hooks armed).
 * skipDeleteConfirm is pre-set to avoid confirmation dialogs.
 */

import { test, expect, chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

// Each describe is isolated per worker (separate process; per-test page launch / goto reset),
// so the file's tests can fan out across the UI workers safely.
test.describe.configure({ mode: 'parallel' });

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-bulk-fail-test';
const TASK_COUNT = 5;
const FAILURE_TASK_IDS = ['archived-fail-0', 'archived-fail-1'];

// ---------------------------------------------------------------------------
// Pre-config script - seeds TASK_COUNT archived tasks into mock state.
// Registered once on the context; re-runs on every page.goto() so each
// beforeEach gets a fresh mock with all 5 tasks restored.
// ---------------------------------------------------------------------------

const PRE_CONFIG_SCRIPT = `
  window.__mockConfigOverrides = { skipDeleteConfirm: true };
  window.__mockPreConfigure(function (state) {
    var timestamp = new Date().toISOString();
    state.projects.push({
      id: '${PROJECT_ID}',
      name: 'Bulk Fail Test',
      path: '/mock/bulk-fail-test',
      github_url: null,
      default_agent: 'claude',
      last_opened: timestamp,
      created_at: timestamp,
    });
    var laneIds = {};
    state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
      var id = 'lane-fail-' + lane.name.toLowerCase().replace(/\\s+/g, '-');
      laneIds[lane.name] = id;
      state.swimlanes.push(Object.assign({}, lane, {
        id: id,
        position: index,
        created_at: timestamp,
      }));
    });
    for (var index = 0; index < ${TASK_COUNT}; index += 1) {
      state.archivedTasks.push({
        id: 'archived-fail-' + index,
        title: 'Archived Task ' + index,
        description: 'Was completed',
        swimlane_id: laneIds['Done'],
        position: index,
        agent: 'claude',
        session_id: null,
        worktree_path: null,
        branch_name: null,
        pr_number: null,
        pr_url: null,
        base_branch: 'main',
        use_worktree: 1,
        labels: [],
        priority: 0,
        attachment_count: 0,
        archived_at: timestamp,
        created_at: timestamp,
        updated_at: timestamp,
      });
    }
    return { currentProjectId: '${PROJECT_ID}' };
  });
`;

// ---------------------------------------------------------------------------
// Shared browser/page setup
// ---------------------------------------------------------------------------

let browser: Browser;
let page: Page;

test.beforeAll(async () => {
  await waitForViteReady(VITE_URL);
  browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  page = await context.newPage();

  // __mockConfigOverrides must be set BEFORE mock-electron-api.js runs because
  // the mock reads window.__mockConfigOverrides during its own initialization.
  // PRE_CONFIG_SCRIPT sets it first, then calls __mockPreConfigure.
  await page.addInitScript(`window.__mockConfigOverrides = { skipDeleteConfirm: true };`);
  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(PRE_CONFIG_SCRIPT);
});

test.afterAll(async () => {
  await browser?.close();
});

test.beforeEach(async () => {
  // page.goto() re-runs all addInitScript scripts, restoring the mock to a
  // clean state with all TASK_COUNT archived tasks present and no hooks armed.
  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });
});

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// Open the Completed Tasks dialog
async function openCompletedTasksDialog(): Promise<void> {
  await page.locator('[data-swimlane-name="Done"]').waitFor({ state: 'visible', timeout: 15000 });
  await page.locator('[data-testid="view-all-completed"]').click();
  await page.locator('[data-testid="completed-tasks-dialog"]').waitFor({ state: 'visible' });
  // Wait for rows to render
  await expect.poll(() => page.locator('[data-testid="completed-task-row"]').count(), { timeout: 5000 }).toBe(TASK_COUNT);
}

// Select all tasks via the header checkbox
async function selectAllTasks(): Promise<void> {
  await page.locator('[data-testid="select-all-checkbox"]').check();
}

// Read store state relevant to bulk delete
async function readBulkDeleteStore() {
  return page.evaluate(() => {
    const stores = (window as unknown as {
      __zustandStores?: {
        board: {
          getState: () => {
            archivedTasks: Array<{ id: string }>;
            bulkDeleteProgress: {
              completed: number;
              total: number;
              failures: Array<{ id: string; error: string }>;
            } | null;
          };
        };
      };
    }).__zustandStores;
    if (!stores) throw new Error('window.__zustandStores not exposed');
    const state = stores.board.getState();
    return {
      archivedCount: state.archivedTasks.length,
      bulkDeleteProgress: state.bulkDeleteProgress,
    };
  });
}

type HeldDelete = {
  __releaseBulkDelete: () => void;
  __bulkDelete: (ids: string[]) => Promise<unknown>;
};

/**
 * Holds the answer of the next bulk delete, so the page can be read while it runs. With a reason the delete
 * then fails with it. Without one the mock does its work, reports its progress and only answers late.
 */
async function holdBulkDelete(reason: string | null): Promise<void> {
  await page.evaluate((thrownReason) => {
    const held = window as unknown as HeldDelete;
    const tasks = window.electronAPI.tasks;
    const originalDelete = tasks.bulkDelete;
    held.__bulkDelete = (ids) => originalDelete(ids);
    tasks.bulkDelete = async (ids, projectId) => {
      const answered = new Promise<void>((resolve) => { held.__releaseBulkDelete = resolve; });
      if (thrownReason !== null) {
        await answered;
        throw new Error(thrownReason);
      }
      const result = await originalDelete(ids, projectId);
      await answered;
      return result;
    };
  }, reason);
}

function releaseBulkDelete(): Promise<void> {
  return page.evaluate(() => (window as unknown as HeldDelete).__releaseBulkDelete());
}

const rows = () => page.locator('[data-testid="completed-task-row"]');
const progressPill = () => page.locator('[data-testid="bulk-delete-progress"]');

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

test.describe('Bulk delete - partial failure + hard failure UI behavior', () => {
  // -------------------------------------------------------------------------
  // Gap #2 (HIGH): Partial-failure toast message
  // -------------------------------------------------------------------------

  test('shows partial-failure error toast when some worktrees could not be removed', async () => {
    await openCompletedTasksDialog();
    await selectAllTasks();

    // Inject partial failures for 2 of the 5 tasks
    await page.evaluate((failureIds: string[]) => {
      (window as unknown as { __mockBulkDeleteFailureIds: string[] }).__mockBulkDeleteFailureIds = failureIds;
    }, FAILURE_TASK_IDS);

    await page.locator('[data-testid="bulk-delete-btn"]').click();

    // Wait for bulkDeleteProgress to clear (operation complete)
    await expect.poll(() => readBulkDeleteStore().then((state) => state.bulkDeleteProgress), {
      timeout: 8000,
    }).toBeNull();

    // Error toast must carry the partial-failure message: the failures counted
    // against the whole batch, since every attempted task's row is gone.
    const partialFailure = page.locator('[data-testid="toast"]').filter({ hasText: 'Some worktrees remain' });
    await expect(partialFailure).toBeVisible({ timeout: 5000 });
    await expect(partialFailure.getByTestId('toast-body'))
      .toHaveText(`${FAILURE_TASK_IDS.length} of ${TASK_COUNT} worktrees could not be cleaned up.`);
  });

  // -------------------------------------------------------------------------
  // Gap #6 (Medium): (N failed) red fragment in progress pill
  // -------------------------------------------------------------------------

  test('shows (N failed) red fragment inside progress pill when failures are emitted mid-flight', async () => {
    await openCompletedTasksDialog();
    await selectAllTasks();

    // Inject failures for 2 tasks - they will be reflected in progress events
    await page.evaluate((failureIds: string[]) => {
      (window as unknown as { __mockBulkDeleteFailureIds: string[] }).__mockBulkDeleteFailureIds = failureIds;
    }, FAILURE_TASK_IDS);

    await holdBulkDelete(null);
    await page.locator('[data-testid="bulk-delete-btn"]').click();

    const fragment = progressPill().getByText(`(${FAILURE_TASK_IDS.length} failed)`);
    await expect(fragment).toBeVisible();
    await expect(fragment).toHaveClass(/text-red-400/);

    await releaseBulkDelete();
    await expect(progressPill()).toHaveCount(0);
  });

  // -------------------------------------------------------------------------
  // Gap #7 (Medium): BulkToolbar hidden while bulkDeleteProgress !== null
  // -------------------------------------------------------------------------

  test('BulkToolbar is hidden during bulk delete and reappears when complete', async () => {
    await openCompletedTasksDialog();
    await rows().nth(0).getByRole('checkbox').check();
    await rows().nth(1).getByRole('checkbox').check();

    const deleteButton = page.locator('[data-testid="bulk-delete-btn"]');
    await expect(deleteButton).toBeVisible();

    await holdBulkDelete(null);
    await deleteButton.click();

    await expect(progressPill()).toBeVisible();
    await expect(deleteButton).toHaveCount(0);

    // A row picked while the delete runs brings no toolbar until the progress is gone.
    await expect(rows()).toHaveCount(TASK_COUNT - 2);
    const remaining = rows().first().getByRole('checkbox');
    await remaining.check();
    await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
    await expect(deleteButton).toHaveCount(0);

    await releaseBulkDelete();
    await expect(progressPill()).toHaveCount(0);
    await expect(deleteButton).toBeVisible();

    // That row was all that was selected: the deleted ones were let go of.
    await remaining.uncheck();
    await expect(deleteButton).toHaveCount(0);
  });

  // -------------------------------------------------------------------------
  // Gap #9 (Medium): Hard IPC throw reverts optimistic removal
  // -------------------------------------------------------------------------

  test('reverts optimistic task removal and shows error toast when IPC throws', async () => {
    await openCompletedTasksDialog();
    await selectAllTasks();

    await holdBulkDelete('No project is currently open');
    await page.locator('[data-testid="bulk-delete-btn"]').click();

    // The rows leave at once, and come back when the delete is refused.
    await expect(rows()).toHaveCount(0);
    await releaseBulkDelete();
    await expect(rows()).toHaveCount(TASK_COUNT);

    // Error toast should be visible, with the thrown reason as its body
    const hardFailure = page.locator('[data-testid="toast"]').filter({ hasText: "Couldn't delete tasks" });
    await expect(hardFailure).toBeVisible({ timeout: 5000 });
    await expect(hardFailure.getByTestId('toast-body')).toHaveText('No project is currently open.');
  });

  // -------------------------------------------------------------------------
  // Gap #8 (Low): the progress listener is gone after a failed delete
  // -------------------------------------------------------------------------

  test('unsubscribes progress listener in finally even when IPC throws', async () => {
    await openCompletedTasksDialog();
    await selectAllTasks();

    await holdBulkDelete('No project is currently open');
    await page.locator('[data-testid="bulk-delete-btn"]').click();
    await expect(rows()).toHaveCount(0);
    await releaseBulkDelete();
    await expect(page.locator('[data-testid="toast"]').filter({ hasText: "Couldn't delete tasks" })).toBeVisible();
    await expect(progressPill()).toHaveCount(0);

    // A late report, from a delete of no real task. A listener left behind would draw it.
    await page.evaluate(async () => {
      await (window as unknown as HeldDelete).__bulkDelete(['no-such-task']);
      await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
    });
    await expect(progressPill()).toHaveCount(0);
  });
});
