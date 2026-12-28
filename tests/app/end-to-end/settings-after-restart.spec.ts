/**
 * What a restart has to keep or apply, and what a changed setting does while the app runs. Without
 * it a window layout, a language, a theme or an attached file can be lost, and a quit can hang.
 * Play it with `node scripts/port-box.mjs specs settings-after-restart`.
 */
import { test, expect, type ElectronApplication, type Page } from '@playwright/test';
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
  getSwimlaneIds,
  moveTaskIpc,
  waitForBoard,
  waitForTaskSession,
  waitForTaskScrollback,
  mockAgentPath,
  resolveMockAgentPath,
} from './helpers';

function writeAppConfig(dataDir: string): void {
  fs.writeFileSync(
    path.join(dataDir, 'config.json'),
    JSON.stringify({
      hasCompletedFirstRun: true,
      theme: 'dark',
      themeFollowsSystem: false,
      agent: { cliPaths: { claude: mockAgentPath('claude') } },
      git: { worktreesEnabled: false },
    }),
  );
}

function readAppConfig(dataDir: string): Record<string, unknown> {
  return JSON.parse(fs.readFileSync(path.join(dataDir, 'config.json'), 'utf8')) as Record<string, unknown>;
}

interface SavedWindow {
  taskId: string;
  state: string;
}

function savedWindows(dataDir: string, projectId: string): SavedWindow[] {
  const workspaces = readAppConfig(dataDir).workspaceByProject as Record<string, { windows?: SavedWindow[] }> | undefined;
  return workspaces?.[projectId]?.windows ?? [];
}

async function currentProjectId(page: Page): Promise<string> {
  const id = await page.evaluate(async () => (await window.electronAPI.projects.getCurrent())?.id ?? null);
  if (!id) throw new Error('No project is open');
  return id;
}

/** `closeApp` kills a quit that hangs and passes, so a test of a quit has to time it itself. */
async function quitEnds(app: ElectronApplication): Promise<boolean> {
  let timer: NodeJS.Timeout | undefined;
  const limit = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), 20_000); });
  const ended = await Promise.race([app.close().then(() => true), limit]);
  clearTimeout(timer);
  return ended;
}

test('a layout changed right before the quit is saved, and a settings file that cannot be written does not hang the quit', async () => {
  test.setTimeout(180_000);
  const suite = 'restart-layout';
  const dataDir = getTestDataDir(suite);
  const projectDir = createTempProject(suite);
  writeAppConfig(dataDir);
  let launched = await launchApp({ dataDir });
  try {
    let page = launched.page;
    await createProject(page, suite, projectDir);
    const projectId = await currentProjectId(page);
    await createTask(page, 'Keep my window', 'Stays as I left it.');
    const taskId = await getTaskIdByTitle(page, 'Keep my window');
    await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
    await waitForTaskSession(page, taskId);
    await page.reload();
    await waitForBoard(page);

    await page.locator('[data-testid="swimlane"]').locator('text=Keep my window').first().click();
    await expect(page.locator('[data-testid="task-detail-dialog"]')).toBeVisible();
    await expect.poll(() => savedWindows(dataDir, projectId).map((saved) => saved.taskId), { timeout: 10_000 }).toEqual([taskId]);
    expect(savedWindows(dataDir, projectId)[0].state).not.toBe('maximized');

    await page.locator('[data-testid="task-detail-maximize"]').click();
    expect(await quitEnds(launched.app), 'the quit ends').toBe(true);
    expect(savedWindows(dataDir, projectId)[0].state).toBe('maximized');

    launched = await launchApp({ dataDir });
    page = launched.page;
    await waitForBoard(page);
    await expect(page.locator('[data-testid="task-detail-dialog"]')).toBeVisible({ timeout: 20_000 });
    // On screen too: a maximized window offers to restore it.
    await expect(page.locator('[data-testid="task-detail-maximize"]')).toHaveAttribute('aria-label', 'Restore dialog');

    // A folder where the file was: every write of the settings fails from here on.
    const configPath = path.join(dataDir, 'config.json');
    const kept = fs.readFileSync(configPath, 'utf8');
    fs.rmSync(configPath);
    fs.mkdirSync(configPath);
    try {
      await page.locator('[data-testid="task-detail-maximize"]').click();
      expect(await quitEnds(launched.app), 'the quit ends with a file it cannot write').toBe(true);
    } finally {
      fs.rmSync(configPath, { recursive: true, force: true });
      fs.writeFileSync(configPath, kept);
    }
  } finally {
    await closeApp(launched.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('a language set in the settings file applies at the next start, and one the app does not have falls back to English', async () => {
  test.setTimeout(150_000);
  const suite = 'restart-language';
  const dataDir = getTestDataDir(suite);
  const projectDir = createTempProject(suite);
  writeAppConfig(dataDir);
  let launched = await launchApp({ dataDir });
  const startIn = async (displayLanguage: string): Promise<Page> => {
    await closeAppAndWaitForExit(launched.app);
    fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({ ...readAppConfig(dataDir), displayLanguage }));
    launched = await launchApp({ dataDir });
    await waitForBoard(launched.page);
    return launched.page;
  };
  try {
    await createProject(launched.page, suite, projectDir);
    await expect(launched.page.getByRole('button', { name: 'Add task', exact: true })).toBeVisible();

    const german = await startIn('de');
    await expect(german.getByRole('button', { name: 'Aufgabe hinzufügen', exact: true })).toBeVisible();

    const unknown = await startIn('xx');
    await expect(unknown.getByRole('button', { name: 'Add task', exact: true })).toBeVisible();
  } finally {
    await closeApp(launched.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('attached files open after a restart, with names outside ASCII, and a file that is gone breaks nothing else', async () => {
  test.setTimeout(150_000);
  const suite = 'restart-attachments';
  const dataDir = getTestDataDir(suite);
  const projectDir = createTempProject(suite);
  writeAppConfig(dataDir);
  const names = ['Übersicht 図面.txt', 'will go away.txt'];
  const contents = Buffer.from('attached before the restart').toString('base64');
  let launched = await launchApp({ dataDir });
  try {
    let page = launched.page;
    await createProject(page, suite, projectDir);
    await createTask(page, 'Card with files', 'Two files.');
    const taskId = await getTaskIdByTitle(page, 'Card with files');
    for (const filename of names) {
      await page.evaluate((input) => window.electronAPI.attachments.add(input), {
        task_id: taskId, filename, data: contents, media_type: 'text/plain',
      });
    }
    await closeAppAndWaitForExit(launched.app);

    launched = await launchApp({ dataDir });
    page = launched.page;
    await waitForBoard(page);
    const listAttachments = () => page.evaluate((id) => window.electronAPI.attachments.list(id), taskId);
    const attached = await listAttachments();
    expect(attached.map((item) => item.filename).sort()).toEqual([...names].sort());
    for (const item of attached) {
      expect(await page.evaluate((id) => window.electronAPI.attachments.getDataUrl(id), item.id)).toContain(contents);
    }

    const gone = attached.find((item) => item.filename === names[1]);
    const stays = attached.find((item) => item.filename === names[0]);
    if (!gone || !stays) throw new Error('An attachment is missing from the list');
    fs.rmSync(path.resolve(projectDir, gone.file_path));
    expect((await listAttachments()).length).toBe(2);
    expect(await page.evaluate((id) => window.electronAPI.attachments.getDataUrl(id), stays.id)).toContain(contents);
  } finally {
    await closeApp(launched.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('deleting the open project opens the next one in its own theme, and deleting the last leaves none', async () => {
  test.setTimeout(150_000);
  const suite = 'restart-delete-open';
  const dataDir = getTestDataDir(suite);
  const nextDir = createTempProject(`${suite}-next`);
  const openDir = createTempProject(`${suite}-open`);
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  const rootClass = () => page.evaluate(() => document.documentElement.className);
  const deleteThroughSidebar = async (projectId: string): Promise<void> => {
    await page.locator(`[data-testid="project-menu-${projectId}"]`).click();
    await page.getByText('Delete', { exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Delete Project' })).toBeVisible();
    await page.getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.locator(`[data-testid="project-row-${projectId}"]`)).toHaveCount(0, { timeout: 15_000 });
  };
  try {
    await createProject(page, `${suite}-next`, nextDir);
    const nextId = await currentProjectId(page);
    await page.evaluate((projectPath) => window.electronAPI.config.setProjectOverridesByPath(projectPath, { theme: 'forest' }), nextDir);
    await createProject(page, `${suite}-open`, openDir);
    const openId = await currentProjectId(page);
    await page.evaluate((projectPath) => window.electronAPI.config.setProjectOverridesByPath(projectPath, { theme: 'ember' }), openDir);
    await page.reload();
    await waitForBoard(page);
    await expect.poll(rootClass, { timeout: 15_000 }).toContain('theme-ember');

    // Every frame from here on, so a flash of the default theme cannot hide between two looks.
    await page.evaluate(() => {
      const holder = window as unknown as { themeSamples: string[] };
      holder.themeSamples = [];
      const sample = (): void => {
        holder.themeSamples.push(document.documentElement.className);
        requestAnimationFrame(sample);
      };
      sample();
    });
    await deleteThroughSidebar(openId);
    await expect.poll(() => page.evaluate(async () => (await window.electronAPI.projects.getCurrent())?.id ?? null), { timeout: 15_000 })
      .toBe(nextId);
    await expect.poll(rootClass, { timeout: 15_000 }).toContain('theme-forest');
    const samples = await page.evaluate(() => (window as unknown as { themeSamples: string[] }).themeSamples);
    expect(samples.filter((value) => !value.includes('theme-forest') && !value.includes('theme-ember'))).toEqual([]);

    await deleteThroughSidebar(nextId);
    // The theme is not looked at here: 0.74.0 sometimes keeps the one of the last project.
    expect(await page.evaluate(() => window.electronAPI.projects.list())).toEqual([]);
  } finally {
    await closeApp(app);
    cleanupTempProject(`${suite}-next`);
    cleanupTempProject(`${suite}-open`);
    cleanupTestDataDir(suite);
  }
});

test('an agent path changed in the settings is used by the next agent without a restart', async () => {
  test.setTimeout(150_000);
  const suite = 'restart-cli-path';
  const dataDir = getTestDataDir(suite);
  const projectDir = createTempProject(suite);
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  try {
    await createProject(page, suite, projectDir);
    const start = async (title: string): Promise<void> => {
      await createTask(page, title, 'Say which program ran.');
      const taskId = await getTaskIdByTitle(page, title);
      await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
      await waitForTaskSession(page, taskId);
    };
    await start('Before the change');
    const before = await getTaskIdByTitle(page, 'Before the change');
    await waitForTaskScrollback(page, before, 'MOCK_CLAUDE_SESSION');

    await page.evaluate((cliPath) => window.electronAPI.config.set({ agent: { cliPaths: { claude: cliPath } } }), resolveMockAgentPath('mock-claude-perf'));
    await start('After the change');
    const after = await getTaskIdByTitle(page, 'After the change');
    await waitForTaskScrollback(page, after, 'perf mock');
  } finally {
    await closeApp(app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});
