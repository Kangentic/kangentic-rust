/**
 * UI tests for the optimistic deleteTask() in
 * src/renderer/stores/board-store/task-slice.ts.
 *
 * Six scenarios tested (all UI-tier - no real PTY, no real Electron):
 *
 * Gap 1 - Optimistic removal during IPC window
 *   Immediately after calling deleteTask() but before the IPC resolves,
 *   the task must be absent from state.tasks (and state.archivedTasks).
 *
 * Gap 2 - Failure path rollback
 *   When tasks.delete rejects, state.tasks reverts to the pre-call snapshot
 *   (task back in its original swimlane and position) and an error toast
 *   titled "Couldn't delete task", with the reason as its body, is shown.
 *   The promise rejects so callers can skip their own success toasts.
 *
 * Gap 3 - Rapid double-delete is consistent
 *   Two rapid deleteTask() calls for the same task settle without producing
 *   ghost cards, error toasts, or duplicates. The store filter is a no-op
 *   on the second call; backend withTaskLock serializes the IPCs.
 *
 * Gap 4 - TaskCard.handleContextDelete survives re-throw (caller-layer)
 *   Right-click context menu delete, armed with __mockTaskDeleteThrow:
 *   (a) the card reappears in its original slot, (b) the error toast is
 *   visible, (c) the confirm dialog has closed. Proves re-throw does not
 *   crash the async event handler in TaskCard.
 *
 * Gap 5 - useTaskActions.handleDelete skips success toast on failure
 *   Opening the task detail dialog and clicking Delete while
 *   __mockTaskDeleteThrow is armed must produce only the error toast
 *   and NOT a "Task deleted" info toast. Covers the re-throw
 *   path in useTaskActions.ts:346-358.
 *
 * Gap 6 - deleteTask() handles archivedTasks as the primary hit
 *   Seeding the task in archivedTasks (not tasks[]) and calling
 *   deleteTask() removes it from archivedTasks; tasks[] is unaffected.
 *
 * Mock hooks added to mock-electron-api.js:
 *   window.__mockTaskDeleteDeferred = true  -> next delete() hangs until
 *     window.__mockTaskDeleteResolve() is called.
 *   window.__mockTaskDeleteThrow = 'msg'    -> next delete() rejects.
 *   window.__mockTaskDeleteCallCount[id]    -> per-id IPC call counter.
 *
 * Pattern: delete from the card's menu or the Completed dialog and read the page. The second of two
 * rapid deletes has no control to press once the card is gone, so it calls the store.
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite, toastCountRightNow } from './helpers';

// Each describe is isolated per worker (separate process; per-test page launch / goto reset),
// so the file's tests can fan out across the UI workers safely.
test.describe.configure({ mode: 'parallel' });

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-delete-optimistic';
const TASK_ID = 'task-delete-optimistic';

async function launchWithActiveTask(): Promise<{ browser: Browser; page: Page }> {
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
        name: 'Delete Optimistic Test',
        path: '/mock/delete-optimistic-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });

      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        var id = 'lane-do-' + s.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[s.name] = id;
        state.swimlanes.push(Object.assign({}, s, {
          id: id,
          position: i,
          created_at: ts,
        }));
      });

      var planningLane = state.swimlanes.find(function (s) { return s.name === 'Planning'; });
      var executingLane = state.swimlanes.find(function (s) { return s.name === 'Executing'; });
      if (planningLane && executingLane) {
        planningLane.plan_exit_target_id = executingLane.id;
      }

      // One active task in the To Do lane at position 0
      state.tasks.push({
        id: '${TASK_ID}',
        title: 'Active Task For Delete Test',
        description: 'Will be deleted optimistically',
        swimlane_id: laneIds['To Do'],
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
        archived_at: null,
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

const DELETE_FAILURE_TITLE = "Couldn't delete task";

/** The delete failure toast: its title, and the thrown reason as a sentence in its body. */
async function expectDeleteFailureToast(page: Page, body: string): Promise<void> {
  const toast = page.getByTestId('toast').filter({ hasText: DELETE_FAILURE_TITLE });
  await expect(toast).toBeVisible({ timeout: 5000 });
  await expect(toast.getByTestId('toast-title')).toHaveText(DELETE_FAILURE_TITLE);
  await expect(toast.getByTestId('toast-body')).toHaveText(body);
}

/**
 * Invoke deleteTask() on the board store directly. Returns the inner
 * promise so the test can observe whether it resolves or rejects (the
 * optimistic implementation re-throws on backend failure).
 */
function startDeleteTask(page: Page, taskId: string): Promise<{ ok: boolean; error: string | null }> {
  return page.evaluate(async (tid) => {
    const stores = (window as unknown as {
      __zustandStores?: {
        board: {
          getState: () => {
            deleteTask: (id: string) => Promise<void>;
          };
        };
      };
    }).__zustandStores;
    if (!stores?.board) throw new Error('board store not exposed on __zustandStores');
    try {
      await stores.board.getState().deleteTask(tid);
      return { ok: true, error: null };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : String(err) };
    }
  }, taskId);
}

function cardOf(page: Page, taskId: string) {
  return page.locator(`[data-task-id="${taskId}"]`);
}

/** Deletes a card as a person does: its menu, then the confirm. */
async function deleteFromCardMenu(page: Page, taskId: string): Promise<void> {
  await cardOf(page, taskId).click({ button: 'right' });
  await page.locator('[data-testid="context-delete-task"]').click();
  await expect(page.getByText('This action cannot be undone.')).toBeVisible();
  await page.getByRole('button', { name: 'Delete', exact: true }).click();
}

function nextFrames(page: Page): Promise<void> {
  return page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
}

// -----------------------------------------------------------------------
// Gap 1: Optimistic removal during IPC window
// -----------------------------------------------------------------------
test.describe('deleteTask - optimistic removal', () => {
  test('task disappears from tasks[] before IPC resolves', async () => {
    const { browser, page } = await launchWithActiveTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      await expect(cardOf(page, TASK_ID)).toBeVisible();

      // Arm the deferred hook so tasks.delete() hangs
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteDeferred?: boolean }).__mockTaskDeleteDeferred = true;
      });
      await deleteFromCardMenu(page, TASK_ID);

      // Gone while the delete is still unanswered.
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);
      expect(await page.evaluate(() => typeof (window as unknown as { __mockTaskDeleteResolve?: () => void }).__mockTaskDeleteResolve))
        .toBe('function');

      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteResolve?: () => void }).__mockTaskDeleteResolve?.();
      });
      await nextFrames(page);
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);
      expect(await toastCountRightNow(page, DELETE_FAILURE_TITLE)).toBe(0);
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 2: Failure path rollback
// -----------------------------------------------------------------------
test.describe('deleteTask - failure path rollback', () => {
  test('IPC rejection restores task to its original swimlane and position', async () => {
    const { browser, page } = await launchWithActiveTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      const cards = page.locator('[data-swimlane-name="To Do"] [data-task-id]');
      await page.evaluate(async () => {
        const lanes = await window.electronAPI.swimlanes.list();
        const todo = lanes.find((lane) => lane.name === 'To Do');
        if (!todo) throw new Error('no To Do column');
        await window.electronAPI.tasks.create({ title: 'Second Task', description: '', swimlane_id: todo.id });
        (window as unknown as { __mockFireTaskUpdatedByAgent: (taskId: string, title: string, projectId: string) => void })
          .__mockFireTaskUpdatedByAgent('second', 'Second Task', 'proj-delete-optimistic');
      });
      await expect(cards).toHaveCount(2);
      await expect(cards.first()).toHaveAttribute('data-task-id', TASK_ID);

      // Held, then refused, so the card is seen to leave before it comes back.
      await page.evaluate(() => {
        const held = window as unknown as { __refuseDelete: () => void };
        const tasks = window.electronAPI.tasks;
        const originalDelete = tasks.delete;
        tasks.delete = async () => {
          tasks.delete = originalDelete;
          await new Promise<void>((resolve) => { held.__refuseDelete = resolve; });
          throw new Error('Worktree cleanup failed');
        };
      });
      await deleteFromCardMenu(page, TASK_ID);
      await expect(cards).toHaveCount(1);

      await page.evaluate(() => (window as unknown as { __refuseDelete: () => void }).__refuseDelete());

      // Back in its own column, above the card that was below it.
      await expect(cards).toHaveCount(2);
      await expect(cards.first()).toHaveAttribute('data-task-id', TASK_ID);

      // Error toast must surface with the thrown message as its body
      await expectDeleteFailureToast(page, 'Worktree cleanup failed.');
    } finally {
      await browser.close();
    }
  });

  test('subsequent successful delete works after a failed one', async () => {
    const { browser, page } = await launchWithActiveTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // First call fails
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteThrow?: string }).__mockTaskDeleteThrow = 'first failure';
      });
      await deleteFromCardMenu(page, TASK_ID);
      await expectDeleteFailureToast(page, 'First failure.');
      await expect(cardOf(page, TASK_ID)).toBeVisible();

      // Second call succeeds (hook cleared itself on first call)
      await deleteFromCardMenu(page, TASK_ID);
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);
      await nextFrames(page);
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Shared constants for new caller-layer tests
// -----------------------------------------------------------------------

const CALLER_TASK_ID = 'task-caller-delete';
const ARCHIVED_TASK_ID = 'task-archived-delete';

/**
 * Launch with an active task seeded in the To Do lane (same as
 * launchWithActiveTask but uses CALLER_TASK_ID so the caller-layer tests
 * can run in parallel with the store-layer tests without ID collisions).
 */
async function launchWithCallerTask(): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(`
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();

      state.projects.push({
        id: 'proj-caller-delete',
        name: 'Caller Delete Test',
        path: '/mock/caller-delete-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });

      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        var id = 'lane-cd-' + s.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[s.name] = id;
        state.swimlanes.push(Object.assign({}, s, {
          id: id,
          position: i,
          created_at: ts,
        }));
      });

      var planningLane = state.swimlanes.find(function (s) { return s.name === 'Planning'; });
      var executingLane = state.swimlanes.find(function (s) { return s.name === 'Executing'; });
      if (planningLane && executingLane) {
        planningLane.plan_exit_target_id = executingLane.id;
      }

      // One active task in the To Do lane
      state.tasks.push({
        id: '${CALLER_TASK_ID}',
        title: 'Caller Delete Test Task',
        description: 'For caller-layer delete tests',
        swimlane_id: laneIds['To Do'],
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
        archived_at: null,
        created_at: ts,
        updated_at: ts,
      });

      return { currentProjectId: 'proj-caller-delete' };
    });
  `);

  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });

  return { browser, page };
}

/**
 * Launch with a task seeded directly in archivedTasks (not tasks[]).
 * Used to exercise the archivedTasks filter branch of deleteTask().
 */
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
        id: 'proj-archived-delete',
        name: 'Archived Delete Test',
        path: '/mock/archived-delete-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: ts,
        created_at: ts,
      });

      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (s, i) {
        var id = 'lane-ad-' + s.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[s.name] = id;
        state.swimlanes.push(Object.assign({}, s, {
          id: id,
          position: i,
          created_at: ts,
        }));
      });

      var planningLane = state.swimlanes.find(function (s) { return s.name === 'Planning'; });
      var executingLane = state.swimlanes.find(function (s) { return s.name === 'Executing'; });
      if (planningLane && executingLane) {
        planningLane.plan_exit_target_id = executingLane.id;
      }

      // One unrelated active task so the board renders (avoids empty-board edge cases)
      state.tasks.push({
        id: 'task-ad-active-unrelated',
        title: 'Unrelated Active Task',
        description: '',
        swimlane_id: laneIds['To Do'],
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
        archived_at: null,
        created_at: ts,
        updated_at: ts,
      });

      // Primary test subject lives only in archivedTasks
      state.archivedTasks.push({
        id: '${ARCHIVED_TASK_ID}',
        title: 'Archived Task For Delete Test',
        description: 'Was previously in Done lane',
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

      return { currentProjectId: 'proj-archived-delete' };
    });
  `);

  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });

  return { browser, page };
}

// -----------------------------------------------------------------------
// Gap 3: Rapid double-delete settles cleanly
// -----------------------------------------------------------------------
test.describe('deleteTask - rapid double delete', () => {
  test('two rapid deletes for the same task settle without ghosts or error toasts', async () => {
    const { browser, page } = await launchWithActiveTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // The first delete hangs on the deferred hook, which clears itself, so the second answers at once.
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteDeferred?: boolean }).__mockTaskDeleteDeferred = true;
      });
      await deleteFromCardMenu(page, TASK_ID);
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);

      const secondResult = await startDeleteTask(page, TASK_ID);
      expect(secondResult.ok).toBe(true);

      // Release the first deferred IPC
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteResolve?: () => void }).__mockTaskDeleteResolve?.();
      });
      await nextFrames(page);

      // No card came back and no error toast was raised
      await expect(cardOf(page, TASK_ID)).toHaveCount(0);
      expect(await toastCountRightNow(page, DELETE_FAILURE_TITLE)).toBe(0);
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 4: TaskCard.handleContextDelete survives re-throw (caller-layer)
// -----------------------------------------------------------------------
test.describe('deleteTask - TaskCard context menu caller survives re-throw', () => {
  test('error toast shown, card reappears, confirm dialog closed after context-menu delete failure', async () => {
    const { browser, page } = await launchWithCallerTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // Locate the task card. The To Do swimlane renders it.
      const card = page.locator(`[data-task-id="${CALLER_TASK_ID}"]`).first();
      await card.waitFor({ state: 'visible', timeout: 5000 });

      // Arm the error hook BEFORE triggering the delete so the IPC throws.
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteThrow?: string }).__mockTaskDeleteThrow =
          'forced delete failure';
      });

      // Right-click the card to open the context menu.
      await card.click({ button: 'right' });
      const contextDeleteButton = page.locator('[data-testid="context-delete-task"]');
      await contextDeleteButton.waitFor({ state: 'visible', timeout: 3000 });
      await contextDeleteButton.click();

      // skipDeleteConfirm is false by default, so a ConfirmDialog appears.
      // The dialog title is "Delete task" and the confirm button is "Delete".
      // We cannot use .fixed.inset-0 (anti-pattern 8). Use the confirm button
      // text scoped inside a dialog that contains "This will permanently delete".
      const confirmButton = page.locator('button', { hasText: 'Delete' }).filter({
        // The danger variant button; scoped by being inside a dialog with the
        // "This action cannot be undone." warning text.
        has: page.locator(':scope'),
      }).last();
      // Wait for the ConfirmDialog footer confirm button to appear.
      // The confirm button appears in the BaseDialog footer.
      await expect(
        page.locator('button', { hasText: 'Delete' }).last(),
      ).toBeVisible({ timeout: 3000 });

      // Click the red "Delete" confirm button (last "Delete" button on screen).
      await page.locator('button', { hasText: 'Delete' }).last().click();

      // (a) Error toast must appear - the re-throw propagates through handleContextDelete
      // which is an async event handler. The toast is fired inside deleteTask's catch block.
      await expectDeleteFailureToast(page, 'Forced delete failure.');

      // (b) Card must reappear in its column (rollback restored previousTasks).
      await expect(page.locator(`[data-swimlane-name="To Do"] [data-task-id="${CALLER_TASK_ID}"]`)).toBeVisible();

      // (c) The ConfirmDialog must be gone. Since handleContextDelete calls
      // setConfirmDelete(false) after the awaited deleteTask() call, the dialog
      // is closed regardless of whether deleteTask threw. We rely on the toast
      // already being visible as a proxy that the async path completed; then we
      // assert the confirm button is no longer present.
      //
      // Note: we cannot use strict `.toBeHidden()` on a .fixed.inset-0 locator
      // (anti-pattern 8). Instead check that no element with the exact text
      // "This action cannot be undone." remains visible - that text is unique to
      // the delete ConfirmDialog.
      await expect(
        page.locator('text=This action cannot be undone.'),
      ).toBeHidden({ timeout: 3000 });
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 5: useTaskActions.handleDelete skips success toast on failure
// -----------------------------------------------------------------------
test.describe('deleteTask - TaskDetailDialog handleDelete skips success toast on failure', () => {
  test('error toast appears but no Task deleted info toast when IPC rejects', async () => {
    const { browser, page } = await launchWithCallerTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      // Click the task card to open the TaskDetailDialog. To Do tasks with no
      // session open in edit mode (initialEdit=true), so the Delete button is
      // visible in the footer immediately.
      const card = page.locator(`[data-task-id="${CALLER_TASK_ID}"]`).first();
      await card.waitFor({ state: 'visible', timeout: 5000 });
      await card.click();

      // Wait for the dialog to mount. Use data-testid="task-detail-dialog"
      // (set via testId prop on BaseDialog).
      const dialog = page.locator('[data-testid="task-detail-dialog"]');
      await dialog.waitFor({ state: 'visible', timeout: 5000 });

      // The dialog opens in edit mode for a To Do task with no session.
      // The footer Delete button is only present in edit mode when isInTodo is true.
      const footerDeleteButton = dialog.locator('button', { hasText: 'Delete' }).first();
      await footerDeleteButton.waitFor({ state: 'visible', timeout: 3000 });

      // Arm the error hook.
      await page.evaluate(() => {
        (window as unknown as { __mockTaskDeleteThrow?: string }).__mockTaskDeleteThrow =
          'forced delete failure';
      });

      // Click Delete in the dialog footer. Because skipDeleteConfirm=false, a
      // ConfirmDialog replaces the task detail dialog. We then confirm.
      await footerDeleteButton.click();

      // ConfirmDialog is now rendered. Wait for the danger "Delete" confirm button.
      // The ConfirmDialog renders above the TaskDetailDialog (z-[60]). The confirm
      // button text matches "Delete" and is the last such button in the DOM when
      // both dialogs overlap during the transition.
      await expect(
        page.locator('text=This action cannot be undone.'),
      ).toBeVisible({ timeout: 3000 });
      // Click the confirm button inside the ConfirmDialog footer.
      await page.locator('button', { hasText: 'Delete' }).last().click();

      // (a) Error toast must appear.
      await expectDeleteFailureToast(page, 'Forced delete failure.');

      // (b) NO "Task deleted" info toast must appear. The line
      // `addToast({ title: 'Task deleted', ... })` in handleDelete comes AFTER
      // the awaited deleteTask() call. With re-throw, that line is never
      // reached. A regression would add the success toast in the same microtask
      // chain as the error toast (task-slice's catch adds the error toast, then the
      // rethrow resumes handleDelete), so both are in the store before the error
      // toast above rendered. No wait is needed.
      expect(await toastCountRightNow(page, 'Task deleted')).toBe(0);
    } finally {
      await browser.close();
    }
  });
});

// -----------------------------------------------------------------------
// Gap 6: deleteTask() hits archivedTasks as the primary filter target
// -----------------------------------------------------------------------
test.describe('deleteTask - archivedTasks primary hit', () => {
  test('task seeded in archivedTasks is removed; tasks[] is unaffected', async () => {
    const { browser, page } = await launchWithArchivedTask();

    try {
      await page.locator('[data-swimlane-name="To Do"]').waitFor({ state: 'visible', timeout: 15000 });

      const unrelated = cardOf(page, 'task-ad-active-unrelated');
      await expect(unrelated).toBeVisible();

      await page.locator('[data-testid="expand-completed-btn"]').click();
      const completed = page.locator('[data-testid="completed-tasks-dialog"]');
      const rows = completed.locator('[data-testid="completed-task-row"]');
      await expect(rows).toHaveCount(1);
      await rows.getByTestId('delete-task-btn').click();
      await expect(page.getByText('Delete completed task', { exact: true }).last()).toBeVisible();
      await page.getByRole('button', { name: 'Delete', exact: true }).click();

      await expect(rows).toHaveCount(0);
      await nextFrames(page);
      await expect(rows).toHaveCount(0);
      // The card on the board is not touched.
      await expect(unrelated).toHaveCount(1);
      expect(await toastCountRightNow(page, DELETE_FAILURE_TITLE)).toBe(0);
    } finally {
      await browser.close();
    }
  });
});
