/**
 * A person loses the record of how long their agents worked when it is only written at a quit, and is left with a card
 * that says nothing when an agent did not start.
 *
 * `node scripts/port-box.mjs specs activity-in-the-program` plays it.
 */
import { expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import Database from 'better-sqlite3';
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
} from './helpers';

interface Run {
  dataDir: string;
  app: ElectronApplication;
  page: Page;
  project: string;
}

async function start(suite: string, extraEnv: Record<string, string>): Promise<Run> {
  cleanupTestDataDir(suite);
  const dataDir = getTestDataDir(suite);
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: mockAgentPath('claude') } },
    git: { worktreesEnabled: false },
  }));
  const projectPath = createTempProject(suite);
  const { app, page } = await launchApp({ dataDir, extraEnv });
  await createProject(page, path.basename(projectPath), projectPath);
  const project = await page.evaluate(async () => (await window.electronAPI.projects.getCurrent())!.id);
  return { dataDir, app, page, project };
}

async function taskInPlanning(page: Page, title: string): Promise<string> {
  await createTask(page, title, 'Works for a while');
  const taskId = await getTaskIdByTitle(page, title);
  const { planning } = await getSwimlaneIds(page);
  await moveTaskIpc(page, taskId, planning);
  await waitForTaskSession(page, taskId, 30_000);
  return taskId;
}

interface Interval {
  state: string;
  ended_ms: number | null;
}

function intervals(run: Run, taskId: string): Interval[] {
  const database = new Database(path.join(run.dataDir, 'projects', `${run.project}.db`), { readonly: true });
  try {
    return database
      .prepare('SELECT state, ended_ms FROM session_activity_intervals WHERE task_id = ? ORDER BY id')
      .all(taskId) as Interval[];
  } finally {
    database.close();
  }
}

test('the intervals of a turn are on disk while the agent runs, and none stays open once it is paused', async () => {
  test.setTimeout(120_000);
  const suite = 'activity-intervals';
  let run: Run | undefined;
  try {
    run = await start(suite, { MOCK_CLAUDE_TURN_END: '1' });
    const { page } = run;
    const taskId = await taskInPlanning(page, 'Records its time');
    // The turn has ended and the agent waits: the worked part is closed, the wait is open. Nothing has quit.
    await expect
      .poll(() => intervals(run!, taskId).map((row) => ({ state: row.state, open: row.ended_ms === null })), { timeout: 30_000 })
      .toEqual(expect.arrayContaining([{ state: 'thinking', open: false }, { state: 'idle', open: true }]));
    expect(intervals(run, taskId).filter((row) => row.ended_ms === null)).toHaveLength(1);

    await page.evaluate((id) => window.electronAPI.sessions.suspend(id), taskId);
    await expect.poll(() => intervals(run!, taskId).filter((row) => row.ended_ms === null).length, { timeout: 30_000 }).toBe(0);
  } finally {
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('a resume whose conversation the agent cannot find raises a notice with the reason of the agent', async () => {
  test.setTimeout(120_000);
  const suite = 'activity-didnt-start';
  let run: Run | undefined;
  try {
    // Only a resume misses: the first start of the task is a fresh one.
    run = await start(suite, { MOCK_CLAUDE_RESUME_MISS: '1' });
    const { page } = run;
    const taskId = await taskInPlanning(page, 'Lost its conversation');
    await page.evaluate(() => {
      const seen = window as unknown as { notices: { taskId: string; message: string }[] };
      seen.notices = [];
      window.electronAPI.tasks.onSpawnBlocked((blocked, _title, message) => seen.notices.push({ taskId: blocked, message }));
    });
    const notices = () => page.evaluate(() => (window as unknown as { notices: { taskId: string; message: string }[] }).notices);

    await page.evaluate((id) => window.electronAPI.sessions.suspend(id), taskId);
    expect(await notices()).toEqual([]);
    await page.evaluate((id) => window.electronAPI.sessions.resume(id), taskId);

    await expect.poll(async () => (await notices()).length, { timeout: 60_000 }).toBe(1);
    const [notice] = await notices();
    expect(notice.taskId).toBe(taskId);
    expect(notice.message).toContain('No conversation found');
    await expect(page.getByText('No conversation found').first()).toBeVisible();
  } finally {
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});
