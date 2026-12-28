/**
 * What a first run leaves on the computer beside the data folder. When it goes, the computer can start the app
 * unasked, other pages can open it through a link, or a saved setting can open a server for developers.
 *
 * It sees a first run of the built program and no installer. It cannot see what the app sends out: the container has
 * no network, and the spec cannot turn reports on there.
 *
 * `node scripts/port-box.mjs specs nothing-leaves` plays it.
 */
import { expect, test } from '@playwright/test';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  getTestDataDir,
  launchApp,
} from './helpers';

const SUITE = 'nothing-leaves';

/** Every file below a folder. A link is not followed. */
function filesBelow(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const found = path.join(folder, entry.name);
    return entry.isDirectory() ? filesBelow(found) : [found];
  });
}

/** Whether a file of a home folder starts a program with the system, or gives it links to open. */
function startsOrOpensByItself(file: string): boolean {
  const parts = file.split(path.sep);
  if (parts.includes('autostart') || parts.includes('LaunchAgents')) return true;
  if (file.endsWith('.desktop')) return true;
  return path.basename(file) === 'mimeapps.list' && readFileSync(file, 'utf8').includes('x-scheme-handler');
}

test('a first run adds no start with the system, no link scheme and no server for developers', async () => {
  // Windows keeps both in the registry, and only Linux says what environment a running program has.
  test.skip(process.platform !== 'linux', 'Linux only');
  test.setTimeout(90_000);
  cleanupTestDataDir(SUITE);
  const profile = getTestDataDir(SUITE);
  const home = mkdtempSync(path.join(os.tmpdir(), `${SUITE}-home-`));
  writeFileSync(path.join(profile, 'config.json'), JSON.stringify({
    developer: { previewInspectionServer: true, previewEvalEnabled: true },
    git: { worktreesEnabled: false },
  }));
  let app: Awaited<ReturnType<typeof launchApp>>['app'] | undefined;

  try {
    const project = createTempProject(SUITE);
    const launched = await launchApp({
      dataDir: profile,
      extraEnv: {
        HOME: home,
        XDG_CONFIG_HOME: path.join(home, '.config'),
        XDG_DATA_HOME: path.join(home, '.local', 'share'),
      },
    });
    app = launched.app;
    const { page } = launched;
    // The program that was started has the home folder of the test, so what it writes there is seen.
    const environment = readFileSync(`/proc/${String(app.process().pid)}/environ`, 'utf8').split('\0');
    expect(environment).toContain(`HOME=${home}`);
    await createProject(page, SUITE, project);
    await createTask(page, 'A first card');

    // 0.74.0's build of the tests has its tools for developers, and so has a port played with `--devtools`.
    if (process.env.PORT_SPEC_PROGRAM !== 'original') {
      const lockfile = path.join(project, '.kangentic', 'preview.lock');
      // A server that must not come gets the time that the wanted one has.
      const came = await expect.poll(() => existsSync(lockfile), { timeout: 5_000 }).toBe(true).then(() => true, () => false);
      expect(came).toBe(Boolean(process.env.PORT_SPEC_TOOLS));
    }

    await closeAppAndWaitForExit(app);
    app = undefined;
    expect(filesBelow(home).filter(startsOrOpensByItself)).toEqual([]);
  } finally {
    await closeAppAndWaitForExit(app);
    cleanupTempProject(SUITE);
    cleanupTestDataDir(SUITE);
    rmSync(home, { recursive: true, force: true });
  }
});
