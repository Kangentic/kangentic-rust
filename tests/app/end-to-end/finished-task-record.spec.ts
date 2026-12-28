/**
 * The record of a finished task in its window, answered by the core. The original's `completed-task-view.spec.ts` shows
 * the same window with made-up answers, and no end to end file of the original opens one.
 *
 * `node scripts/port-box.mjs specs finished-task-record` plays it.
 */
import { expect, test } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  markAgentStarted,
  mockAgentPath,
  moveTaskIpc,
  waitForBoard,
  waitForTaskSession,
} from './helpers';

const SUITE = 'finished-task-record';
const TITLE = 'A task that is over';

test('the window of a finished task shows its status, its route and its run', async () => {
  const profile = getTestDataDir(SUITE);
  cleanupTestDataDir(SUITE);
  mkdirSync(profile, { recursive: true });
  writeFileSync(path.join(profile, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') } },
    git: { worktreesEnabled: false },
  }));
  const board = createTempProject(SUITE);
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;
  try {
    const launched = await launchApp({ dataDir: profile });
    app = launched.app;
    const { page } = launched;
    await createProject(page, path.basename(board), board);
    await createTask(page, TITLE, 'What it was about');
    const taskId = await getTaskIdByTitle(page, TITLE);
    const { planning, done } = await getSwimlaneIds(page);
    await moveTaskIpc(page, taskId, planning);
    await waitForTaskSession(page, taskId);
    const sessionId = await markAgentStarted(page, board, taskId);
    // The window lists only a run that reported what it used, and the mock agent reports nothing.
    writeFileSync(path.join(board, '.kangentic', 'sessions', sessionId, 'status.json'), JSON.stringify({
      session_id: sessionId,
      model: { id: 'claude-sonnet-4-6', display_name: 'Sonnet 4.6' },
      cost: { total_cost_usd: 0.05, total_duration_ms: 8000 },
      context_window: {
        total_input_tokens: 3000,
        total_output_tokens: 800,
        context_window_size: 200000,
        used_percentage: 2,
      },
    }));
    const usage = page.locator(`[data-task-id="${taskId}"] [data-testid="usage-bar"]`);
    await expect(usage).toContainText('Sonnet 4.6', { timeout: 15000 });
    await moveTaskIpc(page, taskId, done);
    await page.reload();
    await waitForBoard(page);

    await page.locator('[data-swimlane-name="Done"]').getByText(TITLE).click();
    const view = page.getByTestId('completed-task-view');
    await expect(view.getByTestId('completed-header-strip')).toBeVisible();
    await expect(view.getByTestId('completed-status')).toBeVisible();
    await expect(view).not.toContainText('Could not read');
    await expect(view.locator('[data-testid="route-column-pill"][data-swimlane-name="Planning"]')).toBeVisible();

    await view.getByRole('tab', { name: 'Usage' }).click();
    await expect(view.getByTestId('completed-run-row')).toHaveCount(1);
    await expect(view.getByTestId('completed-run-row')).toContainText('Sonnet 4.6');
    await view.getByRole('tab', { name: 'Description' }).click();
    await expect(view).toContainText('What it was about');
  } finally {
    await closeApp(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
