/**
 * E2E tests for config changes during active sessions.
 *
 * Verifies that:
 *  1. Two sessions run under maxConcurrentSessions=5
 *  2. Lowering maxConcurrentSessions to 1 via IPC does NOT kill either of them
 *  3. A new task moved to Planning queues (because 2 running > new limit of 1)
 *  4. It still waits when one of the two has ended, and starts when both have
 *
 * Uses the mock Claude CLI (tests/fixtures/mock-claude) which stays alive
 * for 30 seconds, giving tests time to inspect state before exit.
 */
import { test, expect } from '@playwright/test';
import {
  launchApp,
  createProject,
  createTask,
  createTempProject,
  cleanupTempProject,
  getTestDataDir,
  cleanupTestDataDir,
  closeApp,
  getSwimlaneIds,
  getTaskIdByTitle,
  moveTaskIpc,
  waitForTaskScrollback,
} from './helpers';
import type { ElectronApplication, Page } from '@playwright/test';
import path from 'node:path';
import fs from 'node:fs';

const TEST_NAME = 'config-changes';
const runId = Date.now();

/**
 * How long nothing may happen to the sessions after the limit went down. A
 * killed young session reads `running` for up to 1500 ms more, so a shorter
 * look would not see a kill.
 */
const NO_KILL_OBSERVATION_MS = 2500;

/** How long the waiting session is watched while one agent still fills the limit. A wrong start comes with the exit before it. */
const NO_START_OBSERVATION_MS = 1000;

/** Resolve the platform-appropriate mock Claude path */
function mockClaudePath(): string {
  const fixturesDir = path.join(__dirname, '..', '..', 'fixtures');
  if (process.platform === 'win32') {
    return path.join(fixturesDir, 'mock-claude.cmd');
  }
  const jsPath = path.join(fixturesDir, 'mock-claude.js');
  fs.chmodSync(jsPath, 0o755);
  return jsPath;
}

/** Pre-write config.json with mock Claude CLI */
function writeTestConfig(dataDir: string, maxConcurrent: number): void {
  fs.writeFileSync(
    path.join(dataDir, 'config.json'),
    JSON.stringify({
      claude: {
        cliPath: mockClaudePath(),
        permissionMode: 'default',
        maxConcurrentSessions: maxConcurrent,
      },
      git: {
        worktreesEnabled: false,
      },
    }),
  );
}

/** The ids of the sessions with this status, in the order of the alphabet. */
async function sessionsWith(page: Page, status: string): Promise<string[]> {
  return page.evaluate(async (wanted) => {
    const sessions = await window.electronAPI.sessions.list();
    return sessions.filter((session) => session.status === wanted).map((session) => session.id).sort();
  }, status);
}

/** How many sessions run and how many wait, as one comparable value. */
async function sessionCounts(page: Page): Promise<{ running: number; queued: number }> {
  return {
    running: (await sessionsWith(page, 'running')).length,
    queued: (await sessionsWith(page, 'queued')).length,
  };
}

/** Whether a session has ended. Its row reads `running` until its PTY exits. */
async function hasExited(page: Page, sessionId: string): Promise<boolean> {
  return (await sessionsWith(page, 'exited')).includes(sessionId);
}

async function killSession(page: Page, sessionId: string): Promise<void> {
  await page.evaluate(async (id) => {
    await window.electronAPI.sessions.kill(id);
  }, sessionId);
}

// =========================================================================
// Test: Config changes during active sessions
// =========================================================================
test.describe('Claude Agent -- Config Changes During Active Sessions', () => {
  let app: ElectronApplication;
  let page: Page;
  let tmpDir: string;
  let dataDir: string;

  test.beforeAll(async () => {
    tmpDir = createTempProject(`${TEST_NAME}-live`);
    dataDir = getTestDataDir(`${TEST_NAME}-live`);
    writeTestConfig(dataDir, 5); // Start with a high limit so nothing queues initially

    const result = await launchApp({ dataDir });
    app = result.app;
    page = result.page;
    await createProject(page, `Config Changes ${runId}`, tmpDir);
  });

  test.afterAll(async () => {
    await closeApp(app);
    cleanupTempProject(`${TEST_NAME}-live`);
    cleanupTestDataDir(`${TEST_NAME}-live`);
  });

  test('lowering maxConcurrentSessions does not kill existing sessions but queues new ones', async () => {
    const titles = [`CfgChg A ${runId}`, `CfgChg B ${runId}`, `CfgChg C ${runId}`];
    for (const title of titles) await createTask(page, title, 'Config change test task');
    const { planning } = await getSwimlaneIds(page);
    const taskIds: string[] = [];
    for (const title of titles) taskIds.push(await getTaskIdByTitle(page, title));
    const [taskA, taskB, taskC] = taskIds;

    // --- Step 1: Two sessions run under limit=5 ---
    await moveTaskIpc(page, taskA, planning);
    await moveTaskIpc(page, taskB, planning);
    await expect
      .poll(() => sessionCounts(page), { timeout: 15_000, intervals: [100, 250, 500] })
      .toEqual({ running: 2, queued: 0 });

    // A row reads `running` once its shell is up. This is about agents at work, so wait for both.
    const { sessionId: sessionA } = await waitForTaskScrollback(page, taskA, 'MOCK_CLAUDE_SESSION:');
    const { sessionId: sessionB } = await waitForTaskScrollback(page, taskB, 'MOCK_CLAUDE_SESSION:');

    // --- Step 2: Lower maxConcurrentSessions to 1 via IPC ---
    // config.set deep-merges, so only the nested key is needed. The key is agent.*: the app reads
    // claude.* in a file from before that name, and nowhere else.
    await page.evaluate(async () => {
      // A partial patch, not a full AppConfig: the cast names the parameter
      // type instead of widening to any.
      await window.electronAPI.config.set({
        agent: {
          maxConcurrentSessions: 1,
        },
      } as unknown as Parameters<typeof window.electronAPI.config.set>[0]);
    });

    // Intentional fixed wait: see NO_KILL_OBSERVATION_MS.
    await page.waitForTimeout(NO_KILL_OBSERVATION_MS);
    expect(await sessionsWith(page, 'running')).toEqual([sessionA, sessionB].sort());

    // --- Step 3: A third task queues (2 running > limit of 1) ---
    await moveTaskIpc(page, taskC, planning);
    await expect
      .poll(() => sessionCounts(page), { timeout: 10_000, intervals: [100, 250, 500] })
      .toEqual({ running: 2, queued: 1 });
    const [waiting] = await sessionsWith(page, 'queued');

    // --- Step 4: One of the two ends. The other still fills the limit of 1 ---
    await killSession(page, sessionA);
    await expect
      .poll(() => hasExited(page, sessionA), { timeout: 15_000, intervals: [100, 250, 500] })
      .toBe(true);
    // Intentional fixed wait: see NO_START_OBSERVATION_MS.
    await page.waitForTimeout(NO_START_OBSERVATION_MS);
    expect(await sessionsWith(page, 'running')).toEqual([sessionB]);
    expect(await sessionsWith(page, 'queued')).toEqual([waiting]);

    // --- Step 5: The other ends, and the one that waited starts. A promotion keeps its id ---
    await killSession(page, sessionB);
    await expect
      .poll(() => sessionsWith(page, 'running'), { timeout: 15_000, intervals: [100, 250, 500] })
      .toEqual([waiting]);
    expect(await hasExited(page, sessionB)).toBe(true);
    expect(await sessionsWith(page, 'queued')).toEqual([]);
  });
});
