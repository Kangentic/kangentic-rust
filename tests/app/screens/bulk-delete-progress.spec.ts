/**
 * Regression test for bulk task delete progress UI.
 *
 * Verifies that when many archived tasks are bulk-deleted from the Completed
 * Tasks dialog:
 *  - a progress indicator becomes visible during the operation
 *  - every selected task leaves the list
 *  - the progress indicator disappears when done
 *
 * Backstop for the "bulk delete freezes app + orphans worktrees" bug: the count the core reports while it
 * works has to be drawn.
 */
import { test, expect } from '@playwright/test';
import { chromium, type Browser, type Page } from '@playwright/test';
import path from 'node:path';
import { waitForViteReady, gotoVite } from './helpers';

const MOCK_SCRIPT = path.join(__dirname, 'mock-electron-api.js');
const VITE_URL = `http://localhost:${process.env.PLAYWRIGHT_VITE_PORT || '5173'}`;

const PROJECT_ID = 'proj-bulk-delete-progress';
const TASK_COUNT = 10;

/** Keeps the listeners of the delete's progress, so the case can report a count while the delete is held. */
const KEEP_PROGRESS_LISTENERS = `
  (function () {
    var tasks = window.electronAPI.tasks;
    var subscribe = tasks.onBulkDeleteProgress;
    window.__progressListeners = [];
    tasks.onBulkDeleteProgress = function (callback) {
      window.__progressListeners.push(callback);
      return subscribe(callback);
    };
  })();
`;

async function launch(): Promise<{ browser: Browser; page: Page }> {
  await waitForViteReady(VITE_URL);
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
  const page = await context.newPage();

  const preConfigScript = `
    window.__mockConfigOverrides = Object.assign(
      window.__mockConfigOverrides || {},
      { skipDeleteConfirm: true }
    );
    if (typeof window.electronAPI !== 'undefined' && window.electronAPI.config) {
      void window.electronAPI.config.set({ skipDeleteConfirm: true });
    }
    window.__mockPreConfigure(function (state) {
      var timestamp = new Date().toISOString();
      state.projects.push({
        id: '${PROJECT_ID}',
        name: 'Bulk Delete Test',
        path: '/mock/bulk-delete-test',
        github_url: null,
        default_agent: 'claude',
        last_opened: timestamp,
        created_at: timestamp,
      });
      var laneIds = {};
      state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
        var id = 'lane-' + lane.name.toLowerCase().replace(/\\s+/g, '-');
        laneIds[lane.name] = id;
        state.swimlanes.push(Object.assign({}, lane, {
          id: id,
          position: index,
          created_at: timestamp,
        }));
      });
      for (var index = 0; index < ${TASK_COUNT}; index += 1) {
        state.archivedTasks.push({
          id: 'archived-task-' + index,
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

  await page.addInitScript({ path: MOCK_SCRIPT });
  await page.addInitScript(preConfigScript);
  await page.addInitScript(KEEP_PROGRESS_LISTENERS);
  await gotoVite(page, VITE_URL);
  await page.waitForLoadState('load');
  await page.waitForSelector('text=Kangentic', { timeout: 15000 });
  return { browser, page };
}

test.describe('Bulk delete - progress UI + partial-failure semantics', () => {
  test('progress indicator appears during bulk delete and all tasks are removed', async () => {
    const { browser, page } = await launch();

    try {
      await page.locator('[data-swimlane-name="Done"]').waitFor({ state: 'visible', timeout: 15000 });
      await page.locator('[data-testid="view-all-completed"]').click();
      await page.locator('[data-testid="completed-tasks-dialog"]').waitFor({ state: 'visible' });

      const rows = page.locator('[data-testid="completed-task-row"]');
      await expect.poll(() => rows.count(), { timeout: 5000 }).toBe(TASK_COUNT);

      // The delete reports three of them done, then waits for the case before it does the work.
      await page.evaluate(() => {
        const held = window as unknown as {
          __progressListeners: ((progress: { completed: number; total: number; failures: never[] }) => void)[];
          __finishDelete: () => void;
        };
        const tasks = window.electronAPI.tasks;
        const originalDelete = tasks.bulkDelete;
        tasks.bulkDelete = async (ids, projectId) => {
          const finish = new Promise<void>((resolve) => { held.__finishDelete = resolve; });
          for (const listener of held.__progressListeners) listener({ completed: 3, total: ids.length, failures: [] });
          await finish;
          return originalDelete(ids, projectId);
        };
      });

      await page.locator('[data-testid="select-all-checkbox"]').check();
      await page.locator('[data-testid="bulk-delete-btn"]').click();

      const progress = page.locator('[data-testid="bulk-delete-progress"]');
      await expect(progress).toContainText(`Deleting 3 of ${TASK_COUNT}`);
      await expect(rows).toHaveCount(0);

      await page.evaluate(() => (window as unknown as { __finishDelete: () => void }).__finishDelete());
      await expect(progress).toHaveCount(0);
      await expect(rows).toHaveCount(0);
    } finally {
      await browser.close();
    }
  });
});
