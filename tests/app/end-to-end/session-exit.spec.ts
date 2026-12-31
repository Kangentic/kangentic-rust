/**
 * A task that goes back to To Do has no agent any more, and starts afresh when it comes back.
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
  waitForTaskScrollback,
  waitForTaskSession,
} from './helpers';
import type { Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'session-exit';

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

/** The conversation behind a marker of the mock. */
function idAfter(text: string, marker: string): string | null {
  return new RegExp(`${marker}([a-f0-9-]+)`).exec(text)?.[1] ?? null;
}

async function cardSession(page: Page, taskId: string): Promise<string | null> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.session_id ?? null, taskId);
}

async function runningCount(page: Page): Promise<number> {
  return page.evaluate(async () => (await window.electronAPI.sessions.list()).filter((session) => session.status === 'running').length);
}

test.describe('Claude Agent -- Session Exit Handling', () => {
  test('moving a task to To Do ends its session, and moving it back starts a new one', async () => {
    test.slow();
    const project = createTempProject(TEST_NAME);
    const dataDir = getTestDataDir(TEST_NAME);
    writeTestConfig(dataDir);
    const { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, TEST_NAME, project);
      await createTask(page, 'Ends and starts', 'Test session exit handling');
      const taskId = await getTaskIdByTitle(page, 'Ends and starts');
      const planning = await laneId(page, 'Planning');
      await moveTaskIpc(page, taskId, planning);
      await waitForTaskSession(page, taskId);
      expect(await runningCount(page)).toBe(1);
      const first = idAfter((await waitForTaskScrollback(page, taskId, 'MOCK_CLAUDE_SESSION:')).scrollback, 'MOCK_CLAUDE_SESSION:');
      expect(first).not.toBeNull();

      await moveTaskIpc(page, taskId, await laneId(page, 'To Do'));
      await expect.poll(() => runningCount(page), { timeout: 13_000 }).toBe(0);
      await expect.poll(() => cardSession(page, taskId), { timeout: 5_000 }).toBeNull();

      await moveTaskIpc(page, taskId, planning);
      const { sessionId } = await waitForTaskSession(page, taskId);
      const shown = () => page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), sessionId);
      // The new terminal can begin with the words of the old one.
      await expect.poll(async () => {
        const all = [...(await shown()).matchAll(/MOCK_CLAUDE_SESSION:([a-f0-9-]+)/g)].map((match) => match[1]);
        return all.some((id) => id !== first);
      }, { timeout: 15_000 }).toBe(true);
      expect(await shown()).not.toContain('MOCK_CLAUDE_RESUMED:');
    } finally {
      await closeApp(app);
      cleanupTempProject(TEST_NAME);
      cleanupTestDataDir(TEST_NAME);
    }
  });
});
