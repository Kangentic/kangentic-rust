/**
 * Board files and project folders that change outside the app, while it runs or while it is closed.
 * Without it a teammate's change can be lost or asked about over and over, and a moved folder can
 * cost a project its cards. Play it with `node scripts/port-box.mjs specs outside-changes`.
 */
import { test, expect, type Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import {
  launchApp,
  closeApp,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  cleanupTempProject,
  getTestDataDir,
  cleanupTestDataDir,
  getTaskIdByTitle,
  waitForBoard,
  mockAgentPath,
} from './helpers';

interface BoardColumn {
  id?: string;
  name?: string;
  role?: string;
}

interface BoardFile {
  columns?: BoardColumn[];
  [key: string]: unknown;
}

function writeAppConfig(dataDir: string, extra: Record<string, unknown> = {}): void {
  fs.writeFileSync(
    path.join(dataDir, 'config.json'),
    JSON.stringify({
      hasCompletedFirstRun: true,
      agent: { cliPaths: { claude: mockAgentPath('claude') } },
      git: { worktreesEnabled: false },
      ...extra,
    }),
  );
}

function teamFile(projectDir: string): string {
  return path.join(projectDir, 'kangentic.json');
}

function localFile(projectDir: string): string {
  return path.join(projectDir, 'kangentic.local.json');
}

function readBoardFile(filePath: string): BoardFile {
  return JSON.parse(fs.readFileSync(filePath, 'utf8')) as BoardFile;
}

/** The app writes the team file when a project opens. Wait until it can be read. */
async function waitForTeamFile(projectDir: string): Promise<void> {
  await expect.poll(() => {
    try {
      return (readBoardFile(teamFile(projectDir)).columns?.length ?? 0) > 0;
    } catch {
      return false;
    }
  }, { timeout: 15_000 }).toBe(true);
}

/** What a teammate's pull does: one more column before Done. */
function addTeamColumn(projectDir: string, name: string): void {
  const board = readBoardFile(teamFile(projectDir));
  const columns = board.columns ?? [];
  const doneIndex = columns.findIndex((column) => column.role === 'done');
  columns.splice(doneIndex >= 0 ? doneIndex : columns.length, 0, { name });
  fs.writeFileSync(teamFile(projectDir), JSON.stringify({ ...board, columns }, null, 2));
}

/** A personal column, added by hand to the local file. */
function addLocalColumn(projectDir: string, name: string): void {
  const local: BoardFile = fs.existsSync(localFile(projectDir)) ? readBoardFile(localFile(projectDir)) : {};
  fs.writeFileSync(localFile(projectDir), JSON.stringify({ ...local, columns: [...(local.columns ?? []), { name }] }, null, 2));
}

function column(page: Page, name: string) {
  return page.locator('[data-testid="swimlane"]').filter({ hasText: name });
}

/**
 * The column shows, and the app has written its id into the local file. That write comes half a second after the
 * change was applied. A change by hand in the same moment could be lost, so the next one waits for it.
 */
async function expectLocalColumn(page: Page, projectDir: string, name: string): Promise<void> {
  await expect(column(page, name)).toBeVisible({ timeout: 15_000 });
  await expect.poll(() => {
    try {
      return readBoardFile(localFile(projectDir)).columns?.some((entry) => entry.name === name && Boolean(entry.id)) ?? false;
    } catch {
      return false;
    }
  }, { timeout: 15_000 }).toBe(true);
}

/**
 * The app ignores a team file change made just after its own write, so write again under a new name
 * until one of them shows. Returns the name that showed.
 */
async function changeTeamFileUntil(projectDir: string, prefix: string, shows: (name: string) => Promise<void>): Promise<string> {
  let attempt = 0;
  let name = '';
  await expect(async () => {
    attempt += 1;
    name = `${prefix} ${attempt}`;
    addTeamColumn(projectDir, name);
    await shows(name);
  }).toPass({ timeout: 30_000, intervals: [1_000] });
  return name;
}

async function currentProjectId(page: Page): Promise<string> {
  const id = await page.evaluate(async () => (await window.electronAPI.projects.getCurrent())?.id ?? null);
  if (!id) throw new Error('No project is open');
  return id;
}

async function switchByRow(page: Page, projectId: string): Promise<void> {
  await page.locator(`[data-testid="project-row-${projectId}"]`).click();
  await expect.poll(() => currentProjectId(page), { timeout: 15_000 }).toBe(projectId);
  await waitForBoard(page);
}

test('a board file changed while the app runs is applied at once, with no question', async () => {
  test.setTimeout(180_000);
  const suite = 'outside-auto-apply';
  const dataDir = getTestDataDir(suite);
  const openDir = createTempProject(`${suite}-open`);
  const otherDir = createTempProject(`${suite}-other`);
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  try {
    await createProject(page, `${suite}-other`, otherDir);
    await waitForTeamFile(otherDir);
    const otherId = await currentProjectId(page);
    await createProject(page, `${suite}-open`, openDir);
    await waitForTeamFile(openDir);
    const openId = await currentProjectId(page);
    const dialog = page.locator('[data-testid="config-change-dialog"]');

    await test.step('the team file of the open project', async () => {
      await changeTeamFileUntil(openDir, 'Pulled', (name) => expect(column(page, name)).toBeVisible({ timeout: 3_000 }));
      await expect(dialog).toHaveCount(0);
    });

    await test.step('the local file of the open project', async () => {
      addLocalColumn(openDir, 'Mine only');
      await expectLocalColumn(page, openDir, 'Mine only');
      await expect(dialog).toHaveCount(0);
    });

    await test.step('a project that is not open takes its change when it opens', async () => {
      addTeamColumn(otherDir, 'Changed while away');
      // Something later, in the project that is open, proves the watcher had its time.
      addLocalColumn(openDir, 'Later here');
      await expectLocalColumn(page, openDir, 'Later here');
      await expect(column(page, 'Changed while away')).toHaveCount(0);
      await expect(dialog).toHaveCount(0);
      await switchByRow(page, otherId);
      await expect(column(page, 'Changed while away')).toBeVisible({ timeout: 15_000 });
    });

    await test.step('the local file is still read after a switch away and back', async () => {
      await switchByRow(page, openId);
      addLocalColumn(openDir, 'After the switch');
      await expectLocalColumn(page, openDir, 'After the switch');
    });
  } finally {
    await closeApp(app);
    cleanupTempProject(`${suite}-open`);
    cleanupTempProject(`${suite}-other`);
    cleanupTestDataDir(suite);
  }
});

test('with Auto-apply off, a team file change asks once and the app never asks about its own write', async () => {
  test.setTimeout(180_000);
  const suite = 'outside-ask-first';
  const dataDir = getTestDataDir(suite);
  const projectDir = createTempProject(suite);
  // The marker keeps the one-time move to Auto-apply from turning the setting back on.
  writeAppConfig(dataDir, { skipBoardConfigConfirm: false, hasMigratedSkipBoardConfigConfirmDefault: true });
  const { app, page } = await launchApp({ dataDir });
  try {
    await createProject(page, suite, projectDir);
    await waitForTeamFile(projectDir);
    const dialog = page.locator('[data-testid="config-change-dialog"]');

    await test.step('a change asks, Apply applies it, and several writes make one question', async () => {
      let attempt = 0;
      await expect(async () => {
        attempt += 1;
        // Three writes back to back, as a tool that saves in steps does.
        addTeamColumn(projectDir, `First write ${attempt}`);
        addTeamColumn(projectDir, `Second write ${attempt}`);
        addTeamColumn(projectDir, `Third write ${attempt}`);
        await expect(dialog).toBeVisible({ timeout: 3_000 });
      }).toPass({ timeout: 30_000, intervals: [1_000] });
      await expect(column(page, `Third write ${attempt}`)).toHaveCount(0);
      await expect(dialog).toHaveCount(1);
      await dialog.getByRole('button', { name: 'Apply', exact: true }).click();
      await expect(column(page, `Third write ${attempt}`)).toBeVisible({ timeout: 15_000 });
      await expect(dialog).toHaveCount(0);
    });

    await test.step('a change the app writes itself asks nothing', async () => {
      await page.evaluate(() => window.electronAPI.swimlanes.create({ name: 'Made here' }));
      await expect.poll(() => fs.readFileSync(teamFile(projectDir), 'utf8').includes('Made here'), { timeout: 15_000 }).toBe(true);
      addLocalColumn(projectDir, 'Sentinel one');
      await expectLocalColumn(page, projectDir, 'Sentinel one');
      await expect(dialog).toHaveCount(0);
    });

    await test.step('a file removed and written again, as a checkout does, still asks', async () => {
      let attempt = 0;
      await expect(async () => {
        attempt += 1;
        const board = readBoardFile(teamFile(projectDir));
        fs.rmSync(teamFile(projectDir));
        fs.writeFileSync(teamFile(projectDir), JSON.stringify(board, null, 2));
        addTeamColumn(projectDir, `Checked out ${attempt}`);
        await expect(dialog).toBeVisible({ timeout: 3_000 });
      }).toPass({ timeout: 30_000, intervals: [1_000] });
    });

    await test.step('Dismiss changes nothing and the question does not come back', async () => {
      await dialog.getByRole('button', { name: 'Dismiss', exact: true }).click();
      await expect(dialog).toHaveCount(0);
      await expect(column(page, 'Checked out')).toHaveCount(0);
      addLocalColumn(projectDir, 'Sentinel two');
      await expectLocalColumn(page, projectDir, 'Sentinel two');
      await expect(dialog).toHaveCount(0);
    });
  } finally {
    await closeApp(app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('a team file changed while closed is applied at start, and a folder that is gone costs no cards', async () => {
  test.setTimeout(180_000);
  const suite = 'outside-while-closed';
  const dataDir = getTestDataDir(suite);
  const lastDir = createTempProject(`${suite}-last`);
  // The Rust app takes a project of a test only from this folder. The rig would leave a link where the project was, and
  // then the folder would not be gone.
  const movedDir = path.join(dataDir, 'test-projects', `${suite}-moved`);
  const awayDir = `${movedDir}-away`;
  fs.cpSync(createTempProject(`${suite}-moved`), movedDir, { recursive: true });
  writeAppConfig(dataDir, { skipBoardConfigConfirm: false, hasMigratedSkipBoardConfigConfirmDefault: true });
  let launched = await launchApp({ dataDir });
  try {
    let page = launched.page;
    await createProject(page, `${suite}-moved`, movedDir);
    const movedId = await currentProjectId(page);
    await createTask(page, 'Card in the moved folder', 'It has to still be there.');
    const taskId = await getTaskIdByTitle(page, 'Card in the moved folder');
    await createProject(page, `${suite}-last`, lastDir);
    await waitForTeamFile(lastDir);
    await closeAppAndWaitForExit(launched.app);

    addTeamColumn(lastDir, 'Pulled while closed');
    fs.renameSync(movedDir, awayDir);

    launched = await launchApp({ dataDir });
    page = launched.page;
    await waitForBoard(page);
    await expect(column(page, 'Pulled while closed')).toBeVisible({ timeout: 15_000 });
    await expect(page.locator('[data-testid="config-change-dialog"]')).toHaveCount(0);

    const movedRow = page.locator(`[data-testid="project-row-${movedId}"]`);
    await expect(movedRow).toBeVisible();
    await movedRow.click();
    await expect(page.getByRole('heading', { name: 'Project Folder Not Found' })).toBeVisible({ timeout: 15_000 });
    expect(fs.existsSync(movedDir), 'a folder that is gone is not made again').toBe(false);

    fs.renameSync(awayDir, movedDir);
    await page.reload();
    await waitForBoard(page);
    await switchByRow(page, movedId);
    await expect(column(page, 'Card in the moved folder')).toBeVisible({ timeout: 15_000 });
    expect(await getTaskIdByTitle(page, 'Card in the moved folder')).toBe(taskId);
  } finally {
    await closeApp(launched.app);
    cleanupTempProject(`${suite}-last`);
    cleanupTempProject(`${suite}-moved`);
    cleanupTestDataDir(suite);
  }
});
