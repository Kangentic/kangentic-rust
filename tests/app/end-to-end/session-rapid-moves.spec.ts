/**
 * A card that is moved to and fro faster than its agent can start and end leaves no agent behind, and the program stays up.
 */
import { test, expect } from '@playwright/test';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  moveTaskIpc,
  waitForTaskSession,
} from './helpers';
import type { Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'session-rapid-moves';

function writeTestConfig(dataDir: string, more: Record<string, unknown> = {}): void {
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') }, permissionMode: 'default', maxConcurrentSessions: 5, ...more },
    git: { worktreesEnabled: false },
  }));
}

async function laneId(page: Page, name: string): Promise<string> {
  const id = await page.evaluate(async (wanted) => (await window.electronAPI.swimlanes.list()).find((lane) => lane.name === wanted)?.id, name);
  if (!id) throw new Error(`No column ${name}`);
  return id;
}

async function cardSession(page: Page, taskId: string): Promise<string | null> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.session_id ?? null, taskId);
}

async function runningCount(page: Page): Promise<number> {
  return page.evaluate(async () => (await window.electronAPI.sessions.list()).filter((session) => session.status === 'running').length);
}

test.describe('Claude Agent -- Rapid Task Moves', () => {
  test('six fast moves leave the task in To Do without a session, and the next move starts one', async () => {
    test.slow();
    const project = createTempProject(TEST_NAME);
    const dataDir = getTestDataDir(TEST_NAME);
    writeTestConfig(dataDir);
    const { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, TEST_NAME, project);
      await createTask(page, 'Moves fast', 'Test rapid column moves do not corrupt session state');
      const taskId = await getTaskIdByTitle(page, 'Moves fast');
      const planning = await laneId(page, 'Planning');
      const toDo = await laneId(page, 'To Do');
      await page.evaluate(async ({ taskId: id, lanes }) => {
        for (const lane of lanes) await window.electronAPI.tasks.move({ taskId: id, targetSwimlaneId: lane, targetPosition: 0 });
      }, { taskId, lanes: [planning, toDo, planning, toDo, planning, toDo] });

      const column = await page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.swimlane_id, taskId);
      expect(column).toBe(toDo);
      await expect.poll(() => runningCount(page), { timeout: 13_000 }).toBe(0);
      expect(await cardSession(page, taskId)).toBeNull();
      // Else the card would say for ever that its agent starts.
      const card = page.locator('[data-swimlane-name="To Do"]').locator(`[data-task-id="${taskId}"]`);
      await expect(card).toBeVisible();
      await expect(card.locator('.animate-spin')).toHaveCount(0);

      await moveTaskIpc(page, taskId, planning);
      const { sessionId } = await waitForTaskSession(page, taskId);
      await expect
        .poll(() => page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), sessionId), { timeout: 15_000 })
        .toContain('MOCK_CLAUDE_');
      expect(await cardSession(page, taskId)).toBe(sessionId);
    } finally {
      await closeApp(app);
      cleanupTempProject(TEST_NAME);
      cleanupTestDataDir(TEST_NAME);
    }
  });
});
