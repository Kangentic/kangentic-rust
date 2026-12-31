/**
 * A click on the empty board closes the window of a task, and its agent works on. The window that opens again shows the same terminal.
 */
import { test, expect } from '@playwright/test';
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
  mockAgentPath,
  moveTaskIpc,
  waitForTaskScrollback,
  waitForTaskSession,
} from './helpers';
import type { Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'window-light-dismiss-pty-survival';

function writeTestConfig(dataDir: string): void {
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') }, permissionMode: 'default', maxConcurrentSessions: 5 },
    git: { worktreesEnabled: false },
  }));
}

/** The task's sessions that run. */
async function runningOf(page: Page, taskId: string): Promise<string[]> {
  return page.evaluate(
    async (id) => (await window.electronAPI.sessions.list()).filter((session) => session.taskId === id && session.status === 'running').map((session) => session.id),
    taskId,
  );
}

/** A click on a column where nothing is. It goes to the column itself, because the mouse could meet a card or the window. */
async function clickEmptyBoard(page: Page): Promise<void> {
  await page.evaluate(() => {
    const column = document.querySelector('[data-swimlane-name]');
    if (!column) throw new Error('There is no column');
    const how = { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerId: 1, clientX: 300, clientY: 600 };
    column.dispatchEvent(new PointerEvent('pointerdown', how));
    column.dispatchEvent(new PointerEvent('pointerup', { ...how, buttons: 0 }));
  });
}

test.describe('Window light-dismiss - PTY survival after dismiss and reopen', () => {
  test('light-dismiss releases the dialog claim without killing the PTY; reopening reattaches', async () => {
    test.slow();
    const project = createTempProject(TEST_NAME);
    const dataDir = getTestDataDir(TEST_NAME);
    writeTestConfig(dataDir);
    const { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, TEST_NAME, project);
      const title = 'Survives its window';
      await createTask(page, title, 'Verify PTY is not killed by light-dismiss');
      const taskId = await getTaskIdByTitle(page, title);
      await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
      const { sessionId } = await waitForTaskSession(page, taskId);
      const { scrollback } = await waitForTaskScrollback(page, taskId, 'MOCK_CLAUDE_SESSION:');
      const conversation = /MOCK_CLAUDE_SESSION:[a-f0-9-]+/.exec(scrollback)?.[0] ?? 'no conversation';
      await page.evaluate(() => window.electronAPI.config.set({ windowLightDismiss: 'single' }));

      const windows = page.locator('[data-testid="task-detail-dialog"]');
      const card = page.locator(`[data-task-id="${taskId}"]`).locator(`text=${title}`).first();
      await card.click();
      await expect(windows).toHaveCount(1);
      await clickEmptyBoard(page);
      await expect(windows).toHaveCount(0);
      expect(await runningOf(page, taskId)).toEqual([sessionId]);

      await card.click();
      await expect(windows).toHaveCount(1);
      await expect(windows.locator('.xterm-screen').first()).toBeVisible();
      expect(await runningOf(page, taskId)).toEqual([sessionId]);
      expect(await page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), sessionId)).toContain(conversation);
    } finally {
      await closeApp(app);
      cleanupTempProject(TEST_NAME);
      cleanupTestDataDir(TEST_NAME);
    }
  });
});
