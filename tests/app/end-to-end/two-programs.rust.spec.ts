/**
 * A second core on the data folder of a running app. When it goes, the board can lose cards or settings to it.
 *
 * Only the port: `core` is its command, and 0.74.0 takes no lock of one instance under test. Only the container: the
 * second program is started by this spec with the environment of the spec.
 *
 * `node scripts/port-box.mjs specs two-programs.rust` plays it.
 */
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import { statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  dismissOnboardingChecklist,
  getTestDataDir,
  launchApp,
  waitForBoard,
} from './helpers';

const SUITE = 'two-programs';

const titles = (page: Page) => page.evaluate(async () => (await window.electronAPI.tasks.list()).map((task) => task.title).sort());

const settings = (page: Page) => page.evaluate(async () => {
  const config = await window.electronAPI.config.getGlobal();
  return { theme: config.theme, maxConcurrentSessions: config.agent.maxConcurrentSessions };
});

test('a second program on the same data folder ends by itself, and no card or setting is lost', async () => {
  test.skip(process.env.PORT_SPEC_PROGRAM === 'original' || process.platform !== 'linux', 'the port in the container only');
  test.setTimeout(120_000);
  cleanupTestDataDir(SUITE);
  const profile = getTestDataDir(SUITE);
  writeFileSync(path.join(profile, 'config.json'), JSON.stringify({ git: { worktreesEnabled: false } }));
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;
  let second: ChildProcess | undefined;

  try {
    const project = createTempProject(SUITE);
    let launched = await launchApp({ dataDir: profile });
    app = launched.app;
    let { page } = launched;
    await createProject(page, SUITE, project);
    await createTask(page, 'Written before');
    await page.evaluate(() => window.electronAPI.config.set({ theme: 'light' }));
    const database = statSync(path.join(profile, 'index.db')).ino;

    const executable = process.env.PORT_SPEC_EXECUTABLE;
    if (!executable) throw new Error('PORT_SPEC_EXECUTABLE is missing. Start this through scripts/port-spec.mjs.');
    // Not at the top: Playwright reads all files first, and what it read of this script then breaks the launch in each.
    const { boxEnvironment } = await import('../../../scripts/port-spec/box.mjs');
    // Another build than the first, as after an update.
    const started = spawn(executable, ['core', 'another-build'], {
      cwd: profile,
      env: boxEnvironment({ ...process.env, KANGENTIC_DATA_DIR: profile, NODE_ENV: 'test' }),
      stdio: 'ignore',
    });
    second = started;
    let ended: number | string | null = null;
    started.once('exit', (code, signal) => { ended = code ?? signal; });
    started.once('error', (error) => { ended = error.message; });
    await expect.poll(() => ended, { timeout: 30_000, message: 'the second program went on' }).toBe(0);

    await createTask(page, 'Written after');
    await page.evaluate(async () => {
      const config = await window.electronAPI.config.getGlobal();
      await window.electronAPI.config.set({ agent: { ...config.agent, maxConcurrentSessions: 3 } });
    });
    expect(statSync(path.join(profile, 'index.db')).ino).toBe(database);
    await closeAppAndWaitForExit(app);
    app = undefined;

    launched = await launchApp({ dataDir: profile });
    app = launched.app;
    page = launched.page;
    await page.evaluate((folder) => window.electronAPI.projects.openByPath(folder), project);
    await page.reload();
    await dismissOnboardingChecklist(page);
    await waitForBoard(page);
    expect(await titles(page)).toEqual(['Written after', 'Written before']);
    expect(await settings(page)).toEqual({ theme: 'light', maxConcurrentSessions: 3 });
  } finally {
    // Only the one this spec started, and only when it did not end by itself.
    if (second && second.exitCode === null) second.kill();
    await closeAppAndWaitForExit(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
  }
});
