/**
 * What becomes of an agent when its card moves: a column starts it, a column with the same rights keeps it, Done pauses it, and a card that
 * comes back from Done gets its own conversation again, unless it never had one.
 *
 * The mock says `MOCK_CLAUDE_SESSION:<id>` for a new conversation and `MOCK_CLAUDE_RESUMED:<id>` for one that goes on.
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
  waitForTaskSession,
  waitForTaskSessionNotRunning,
} from './helpers';
import type { Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';
import type { ElectronApplication } from '@playwright/test';

const TEST_NAME = 'session-move-lifecycle';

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

async function isArchived(page: Page, taskId: string): Promise<boolean> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.listArchived()).some((task) => task.id === id), taskId);
}

async function unarchive(page: Page, taskId: string, targetSwimlaneId: string): Promise<void> {
  await page.evaluate((move) => window.electronAPI.tasks.unarchive(move), { id: taskId, targetSwimlaneId });
}

test.describe('Claude Agent -- Session Move Lifecycle', () => {
  let app: ElectronApplication;
  let page: Page;

  test.beforeAll(async () => {
    const project = createTempProject(TEST_NAME);
    const dataDir = getTestDataDir(TEST_NAME);
    writeTestConfig(dataDir, { maxConcurrentSessions: 10 });
    // The mock writes a transcript, as Claude does. Else a session that was paused early starts afresh.
    ({ app, page } = await launchApp({ dataDir, extraEnv: { MOCK_CLAUDE_TRANSCRIPT_FOLDER: TEST_NAME } }));
    await createProject(page, TEST_NAME, project);
  });

  test.afterAll(async () => {
    await closeApp(app);
    cleanupTempProject(TEST_NAME);
    cleanupTestDataDir(TEST_NAME);
  });

  /** Makes a task and moves it to this column. */
  async function taskIn(title: string, column: string): Promise<string> {
    await createTask(page, title, 'Test the moves of a session');
    const taskId = await getTaskIdByTitle(page, title);
    await moveTaskIpc(page, taskId, column);
    return taskId;
  }

  /** Waits for this word of the mock in the task's running session, and gives back the conversation behind it. */
  async function conversation(taskId: string, marker: string): Promise<string | null> {
    await waitForTaskSession(page, taskId);
    let text = '';
    await expect.poll(async () => (text = await taskText(page, taskId)), { timeout: 15_000 }).toContain(marker);
    return idAfter(text, marker);
  }

  test('To Do → Code Review spawns a fresh session (non-agent column)', async () => {
    const taskId = await taskIn('Straight to Code Review', await laneId(page, 'Code Review'));
    expect(await conversation(taskId, 'MOCK_CLAUDE_SESSION:')).not.toBeNull();
    expect(await taskText(page, taskId)).not.toContain('MOCK_CLAUDE_RESUMED:');
  });

  test('active session survives move between same-permission columns (Executing → Code Review → Testing)', async () => {
    const taskId = await taskIn('Keeps its agent', await laneId(page, 'Executing'));
    const { sessionId } = await waitForTaskSession(page, taskId);
    await conversation(taskId, 'MOCK_CLAUDE_SESSION:');
    for (const name of ['Code Review', 'Testing']) {
      const lane = await laneId(page, name);
      await moveTaskIpc(page, taskId, lane);
      await expect
        .poll(() => page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.swimlane_id, taskId), { timeout: 3_000 })
        .toBe(lane);
      const running = await page.evaluate(
        async (id) => (await window.electronAPI.sessions.list()).filter((session) => session.taskId === id && session.status === 'running').map((session) => session.id),
        taskId,
      );
      expect(running).toEqual([sessionId]);
    }
  });

  test('Done suspends + archives, unarchive to Code Review resumes session', async () => {
    const { planning, done } = await getSwimlaneIds(page);
    const taskId = await taskIn('Done and back', planning);
    const original = await conversation(taskId, 'MOCK_CLAUDE_SESSION:');
    expect(original).not.toBeNull();
    await moveTaskIpc(page, taskId, done);
    await waitForTaskSessionNotRunning(page, taskId);
    await expect.poll(() => isArchived(page, taskId), { timeout: 5_000 }).toBe(true);
    await unarchive(page, taskId, await laneId(page, 'Code Review'));
    expect(await conversation(taskId, 'MOCK_CLAUDE_RESUMED:')).toBe(original);
  });

  test('To Do → Done → Unarchive to Code Review spawns fresh agent (no prior session)', async () => {
    const taskId = await taskIn('Never had an agent', (await getSwimlaneIds(page)).done);
    await expect.poll(() => isArchived(page, taskId), { timeout: 5_000 }).toBe(true);
    await unarchive(page, taskId, await laneId(page, 'Code Review'));
    expect(await conversation(taskId, 'MOCK_CLAUDE_SESSION:')).not.toBeNull();
  });

  test('Exited session preserved for resume through Done → Unarchive cycle', async () => {
    const { planning, done } = await getSwimlaneIds(page);
    const taskId = await taskIn('Ended by itself', planning);
    const original = await conversation(taskId, 'MOCK_CLAUDE_SESSION:');
    expect(original).not.toBeNull();
    // As the sweep ends a session whose agent has gone. Nobody paused it, so it is over and not suspended.
    const { sessionId } = await waitForTaskSession(page, taskId);
    await page.evaluate((id) => window.electronAPI.sessions.kill(id), sessionId);
    await waitForTaskSessionNotRunning(page, taskId);
    const states = await page.evaluate(
      async (id) => (await window.electronAPI.sessions.list()).filter((session) => session.taskId === id).map((session) => session.status),
      taskId,
    );
    // Its row can be gone already. That the conversation comes back shows that its record is not.
    expect(states.filter((state) => state !== 'exited')).toEqual([]);
    await moveTaskIpc(page, taskId, done);
    await expect.poll(() => isArchived(page, taskId), { timeout: 5_000 }).toBe(true);
    await unarchive(page, taskId, await laneId(page, 'Code Review'));
    expect(await conversation(taskId, 'MOCK_CLAUDE_RESUMED:')).toBe(original);
  });

  test('To Do → Planning → To Do → Done: no false resume from exited session', async () => {
    const { planning, done } = await getSwimlaneIds(page);
    const taskId = await taskIn('Thrown away', planning);
    await conversation(taskId, 'MOCK_CLAUDE_SESSION:');
    await moveTaskIpc(page, taskId, await laneId(page, 'To Do'));
    await waitForTaskSessionNotRunning(page, taskId);
    await moveTaskIpc(page, taskId, done);
    await expect.poll(() => isArchived(page, taskId), { timeout: 5_000 }).toBe(true);
    // Nothing shows that nothing starts, so this gives it a second.
    await page.waitForTimeout(1000);
    const runs = await page.evaluate(
      async (id) => (await window.electronAPI.sessions.list()).some((session) => session.taskId === id && session.status === 'running'),
      taskId,
    );
    expect(runs).toBe(false);
  });
});
