/**
 * A restart brings each agent back to its conversation, and nobody loses one when the setting says that agents stay paused.
 *
 * The mock says `MOCK_CLAUDE_SESSION:<id>` for a new conversation and `MOCK_CLAUDE_RESUMED:<id>` for one that goes on. Moving to Done and
 * back within one run of the program is in `session-move-lifecycle.spec.ts`.
 */
import { test, expect } from '@playwright/test';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  mockAgentPath,
  moveTaskIpc,
  waitForBoard,
  waitForTaskScrollback,
  waitForTaskSession,
} from './helpers';
import type { Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'session-resume';

function writeTestConfig(dataDir: string, more: Record<string, unknown> = {}): void {
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') }, permissionMode: 'default', maxConcurrentSessions: 5, ...more },
    git: { worktreesEnabled: false },
  }));
}

/** The conversation behind a marker of the mock. */
function idAfter(text: string, marker: string): string | null {
  return new RegExp(`${marker}([a-f0-9-]+)`).exec(text)?.[1] ?? null;
}

/** What all terminals of a task show. A session that came back can stand behind the one that ended. */
async function taskText(page: Page, taskId: string): Promise<string> {
  return page.evaluate(async (id) => {
    const texts: string[] = [];
    for (const session of await window.electronAPI.sessions.list()) {
      if (session.taskId === id) texts.push(await window.electronAPI.sessions.getScrollback(session.id));
    }
    return texts.join('\n');
  }, taskId);
}

async function cardSession(page: Page, taskId: string): Promise<string | null> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.session_id ?? null, taskId);
}

async function isArchived(page: Page, taskId: string): Promise<boolean> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.listArchived()).some((task) => task.id === id), taskId);
}

async function unarchive(page: Page, taskId: string, targetSwimlaneId: string): Promise<void> {
  await page.evaluate((move) => window.electronAPI.tasks.unarchive(move), { id: taskId, targetSwimlaneId });
}

/** Opens the project in a program that has been started anew, and waits until its Planning column has these cards. */
async function openAgain(page: Page, project: string, titles: string[]): Promise<void> {
  await page.evaluate((folder) => window.electronAPI.projects.openByPath(folder), project);
  await page.reload();
  await waitForBoard(page);
  await page.waitForFunction((wanted) => {
    const text = document.querySelector('[data-swimlane-name="Planning"]')?.textContent ?? '';
    return wanted.every((title) => text.includes(title));
  }, titles, { timeout: 20_000 });
}

/** Makes a task whose agent runs, and gives back its id and its conversation. */
async function working(page: Page, title: string): Promise<{ taskId: string; conversation: string }> {
  await createTask(page, title, 'Test resume across app restart');
  const taskId = await getTaskIdByTitle(page, title);
  await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
  await waitForTaskSession(page, taskId, 30_000);
  const conversation = idAfter((await waitForTaskScrollback(page, taskId, 'MOCK_CLAUDE_SESSION:', 20_000)).scrollback, 'MOCK_CLAUDE_SESSION:');
  expect(conversation).not.toBeNull();
  return { taskId, conversation: conversation! };
}

test.describe('Claude Agent -- Session Resume across App Restart', () => {
  test('closing and relaunching the app resumes sessions with --resume', async () => {
    test.setTimeout(180_000);
    const suite = `${TEST_NAME}-restart`;
    const project = createTempProject(suite);
    const dataDir = getTestDataDir(suite);
    writeTestConfig(dataDir);
    let { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, suite, project);
      const { taskId, conversation } = await working(page, 'Comes back');
      await page.reload();
      await waitForBoard(page);
      await expect(page.locator('[data-swimlane-name="Planning"]').locator('text=Comes back').first()).toBeVisible({ timeout: 15_000 });
      await expect(page.locator('text=/[1-9]\\d* agents?/')).toBeVisible({ timeout: 15_000 });
      // The panel below the board has a tab for the session.
      await expect(page.locator('.resize-handle ~ div button').first()).toBeVisible({ timeout: 5_000 });

      await closeAppAndWaitForExit(app);
      writeTestConfig(dataDir);
      ({ app, page } = await launchApp({ dataDir }));
      await openAgain(page, project, ['Comes back']);
      await waitForTaskSession(page, taskId, 30_000);
      await expect.poll(() => taskText(page, taskId), { timeout: 30_000 }).toContain(`MOCK_CLAUDE_RESUMED:${conversation}`);
      expect(await cardSession(page, taskId)).not.toBeNull();
    } finally {
      await closeApp(app);
      cleanupTempProject(suite);
      cleanupTestDataDir(suite);
    }
  });
});

test.describe('Claude Agent -- Session Recovery with autoResumeSessionsOnRestart=false', () => {
  test('a restart leaves the sessions paused, and Resume or Done and back brings each to its conversation', async () => {
    test.setTimeout(240_000);
    const suite = `${TEST_NAME}-no-auto-resume`;
    const project = createTempProject(suite);
    const dataDir = getTestDataDir(suite);
    const stayPaused = { permissionMode: 'acceptEdits', autoResumeSessionsOnRestart: false };
    writeTestConfig(dataDir, stayPaused);
    let { app, page } = await launchApp({ dataDir });
    try {
      await createProject(page, suite, project);
      const resumed = await working(page, 'Resumed by its button');
      const moved = await working(page, 'Moved to Done and back');
      await closeAppAndWaitForExit(app);
      writeTestConfig(dataDir, stayPaused);
      ({ app, page } = await launchApp({ dataDir }));
      await openAgain(page, project, ['Resumed by its button', 'Moved to Done and back']);
      const states = () => page.evaluate(async (ids) => {
        const sessions = await window.electronAPI.sessions.list();
        return ids.map((id) => sessions.filter((session) => session.taskId === id).map((session) => session.status));
      }, [resumed.taskId, moved.taskId]);
      await expect.poll(states, { timeout: 15_000 }).toEqual([['suspended'], ['suspended']]);

      // The button asks for this. The card once still named the terminal of the run before, and then it was refused.
      await page.evaluate((id) => window.electronAPI.sessions.resume(id), resumed.taskId);
      await waitForTaskSession(page, resumed.taskId, 20_000);
      await expect.poll(() => taskText(page, resumed.taskId), { timeout: 30_000 }).toContain(`MOCK_CLAUDE_RESUMED:${resumed.conversation}`);
      await expect.poll(() => cardSession(page, resumed.taskId), { timeout: 5_000 }).not.toBeNull();

      // Nobody paused this one, so a move starts it. A quit once counted as a pause by the user.
      const { planning, done } = await getSwimlaneIds(page);
      await moveTaskIpc(page, moved.taskId, done);
      await expect.poll(() => isArchived(page, moved.taskId), { timeout: 10_000 }).toBe(true);
      await unarchive(page, moved.taskId, planning);
      await waitForTaskSession(page, moved.taskId, 20_000);
      await expect.poll(() => taskText(page, moved.taskId), { timeout: 30_000 }).toContain(`MOCK_CLAUDE_RESUMED:${moved.conversation}`);
    } finally {
      await closeApp(app);
      cleanupTempProject(suite);
      cleanupTestDataDir(suite);
    }
  });
});
