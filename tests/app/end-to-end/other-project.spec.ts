/**
 * What acts on a project that is not the open one, and what an agent's tool changes on the page.
 * Without it agents can stay stopped after a start, a folder of another copy of the app can be taken
 * over, and a change can land on the wrong board. Play it with
 * `node scripts/port-box.mjs specs other-project`.
 */
import { test, expect, type Page } from '@playwright/test';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import fs from 'node:fs';
import path from 'node:path';
import {
  launchApp,
  closeApp,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  currentProjectId,
  cleanupTempProject,
  getTestDataDir,
  cleanupTestDataDir,
  getTaskIdByTitle,
  getSwimlaneIds,
  moveTaskIpc,
  waitForBoard,
  waitForTaskSession,
  mockAgentPath,
} from './helpers';

function writeAppConfig(dataDir: string): void {
  fs.writeFileSync(
    path.join(dataDir, 'config.json'),
    JSON.stringify({
      hasCompletedFirstRun: true,
      agent: { cliPaths: { claude: mockAgentPath('claude') }, maxConcurrentSessions: 5 },
      git: { worktreesEnabled: false },
    }),
  );
}

async function switchByRow(page: Page, projectId: string): Promise<void> {
  await page.locator(`[data-testid="project-row-${projectId}"]`).click();
  await expect.poll(() => currentProjectId(page), { timeout: 15_000 }).toBe(projectId);
  await waitForBoard(page);
}

async function startAgent(page: Page, title: string): Promise<{ taskId: string; sessionId: string }> {
  await createTask(page, title, 'Run for a while.');
  const taskId = await getTaskIdByTitle(page, title);
  await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
  const { sessionId } = await waitForTaskSession(page, taskId);
  return { taskId, sessionId };
}

function runningSessions(page: Page, taskId: string): Promise<number> {
  return page.evaluate(async (id) => {
    const sessions = await window.electronAPI.sessions.list();
    return sessions.filter((session) => session.taskId === id && session.status === 'running').length;
  }, taskId);
}

function card(page: Page, title: string) {
  return page.locator('[data-testid="swimlane"]').locator(`text=${title}`).first();
}

/** An MCP client on the server the app wrote down for this project, speaking as one session. */
async function connectAsSession(projectDir: string, sessionId: string): Promise<Client> {
  const configPath = path.join(projectDir, '.kangentic', 'mcp-config.json');
  await expect.poll(() => fs.existsSync(configPath), { timeout: 10_000 }).toBe(true);
  const config = JSON.parse(fs.readFileSync(configPath, 'utf8')) as {
    mcpServers: { kangentic: { url: string; headers: Record<string, string> } };
  };
  const server = config.mcpServers.kangentic;
  const transport = new StreamableHTTPClientTransport(new URL(`${server.url}/${sessionId}`), {
    requestInit: { headers: server.headers },
  });
  const client = new Client({ name: 'other-project-spec', version: '1.0.0' });
  await client.connect(transport);
  return client;
}

async function callTool(client: Client, name: string, toolArguments: Record<string, unknown>): Promise<string> {
  const result = await client.callTool({ name, arguments: toolArguments });
  const text = JSON.stringify(result.content);
  expect(result.isError === true, `${name}: ${text}`).toBe(false);
  return text;
}

test('the projects that are not open get their agents back, and a gone or foreign folder is left alone', async () => {
  test.setTimeout(180_000);
  const suite = 'other-recovery';
  const dataDir = getTestDataDir(suite);
  const openDir = createTempProject(`${suite}-open`);
  const hiddenDir = createTempProject(`${suite}-hidden`);
  const goneDir = createTempProject(`${suite}-gone`);
  const foreignDir = createTempProject(`${suite}-foreign`);
  writeAppConfig(dataDir);
  let launched = await launchApp({ dataDir });
  try {
    let page = launched.page;
    await createProject(page, `${suite}-gone`, goneDir);
    await createProject(page, `${suite}-foreign`, foreignDir);
    const foreign = await startAgent(page, 'Agent of another copy');
    await createProject(page, `${suite}-hidden`, hiddenDir);
    const hiddenId = await currentProjectId(page);
    const hidden = await startAgent(page, 'Agent nobody looks at');
    await createProject(page, `${suite}-open`, openDir);
    // Both still run at the quit, or nothing would be there to bring back.
    expect(await runningSessions(page, foreign.taskId)).toBe(1);
    expect(await runningSessions(page, hidden.taskId)).toBe(1);
    await closeAppAndWaitForExit(launched.app);

    fs.rmSync(goneDir, { recursive: true, force: true });
    // The marker now names a database of another copy of the app, one that is really there.
    const otherDatabase = path.join(dataDir, 'another-copy.db');
    fs.writeFileSync(otherDatabase, '');
    const markerPath = path.join(foreignDir, '.kangentic', 'project-owner.json');
    fs.writeFileSync(markerPath, JSON.stringify({ token: 'of-another-copy', database: otherDatabase, projectPath: foreignDir }));
    // A folder of no task, old enough to be cleared. In the project that is this app's own it has to go. The task's own
    // folder beside it, as an attachment leaves one, is what lets the app claim a project: a quit deletes the folders of
    // the sessions. So only the marker keeps the other project's.
    const old = new Date(Date.now() - 60 * 60 * 1000);
    const [orphan, ownOrphan] = [[foreignDir, foreign.taskId], [hiddenDir, hidden.taskId]].map(([folder, taskId]) => {
      fs.mkdirSync(path.join(folder, '.kangentic', 'tasks', taskId), { recursive: true });
      const place = path.join(folder, '.kangentic', 'tasks', 'not-on-this-board');
      fs.mkdirSync(place, { recursive: true });
      fs.writeFileSync(path.join(place, 'kept.txt'), 'kept');
      fs.utimesSync(place, old, old);
      return place;
    });
    const markerBefore = fs.readFileSync(markerPath, 'utf8');

    launched = await launchApp({ dataDir });
    page = launched.page;
    await waitForBoard(page);
    // Asked before the project is ever opened here: opening it would bring the agent back too.
    await expect.poll(() => runningSessions(page, hidden.taskId), { timeout: 30_000 }).toBe(1);
    await switchByRow(page, hiddenId);
    await expect(card(page, 'Agent nobody looks at')).toBeVisible();
    expect(await runningSessions(page, hidden.taskId)).toBe(1);

    await expect.poll(() => fs.existsSync(ownOrphan), { timeout: 30_000 }).toBe(false);
    expect(await runningSessions(page, foreign.taskId)).toBe(0);
    expect(fs.existsSync(path.join(orphan, 'kept.txt'))).toBe(true);
    expect(fs.readFileSync(markerPath, 'utf8')).toBe(markerBefore);
    expect(fs.existsSync(goneDir), 'a folder that is gone is not made again').toBe(false);
    expect((await page.evaluate(() => window.electronAPI.projects.list())).length).toBe(4);
  } finally {
    await closeApp(launched.app);
    cleanupTempProject(`${suite}-open`);
    cleanupTempProject(`${suite}-hidden`);
    cleanupTempProject(`${suite}-gone`);
    cleanupTempProject(`${suite}-foreign`);
    cleanupTestDataDir(suite);
  }
});

test('an agent tool change shows on the board it belongs to, without a reload', async () => {
  test.setTimeout(180_000);
  const suite = 'other-tools';
  const dataDir = getTestDataDir(suite);
  const agentDir = createTempProject(`${suite}-agent`);
  const otherDir = createTempProject(`${suite}-other`);
  // The Rust app takes a project of a test only from this folder, and a path in a tool call is not put there by the rig.
  const registeredDir = path.join(dataDir, 'test-projects', `${suite}-registered`);
  fs.cpSync(createTempProject(`${suite}-registered`), registeredDir, { recursive: true });
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  let client: Client | undefined;
  try {
    await createProject(page, `${suite}-other`, otherDir);
    const otherId = await currentProjectId(page);
    await createProject(page, `${suite}-agent`, agentDir);
    const agentProjectId = await currentProjectId(page);
    await createTask(page, 'Renamed by a tool', 'Starts in To Do.');
    const renamedId = await getTaskIdByTitle(page, 'Renamed by a tool');
    const agent = await startAgent(page, 'The agent that calls');
    await page.reload();
    await waitForBoard(page);
    client = await connectAsSession(agentDir, agent.sessionId);

    await test.step('a task and a column of the open project', async () => {
      await callTool(client as Client, 'kangentic_update_task', { taskId: renamedId, title: 'New name from the tool' });
      await expect(card(page, 'New name from the tool')).toBeVisible({ timeout: 10_000 });
      await callTool(client as Client, 'kangentic_update_column', { column: 'Planning', description: 'Said by the tool' });
      await expect.poll(async () => (await page.evaluate(() => window.electronAPI.swimlanes.list()))
        .find((lane) => lane.name === 'Planning')?.description, { timeout: 10_000 }).toBe('Said by the tool');
    });

    await test.step('the backlog fills while something is being typed', async () => {
      await page.locator('[data-testid="view-toggle-backlog"]').click();
      await page.locator('[data-testid="new-backlog-task-btn"]').click();
      await page.locator('[data-testid="backlog-task-title"]').last().fill('Half typed by me');
      await callTool(client as Client, 'kangentic_create_task', { title: 'Filed by the agent', column: 'Backlog' });
      const row = page.locator('[data-testid="backlog-task-row"]').filter({ hasText: 'Filed by the agent' });
      await expect(row).toBeVisible({ timeout: 10_000 });
      await expect(page.locator('[data-testid="backlog-task-title"]').last()).toHaveValue('Half typed by me');

      const itemId = await page.evaluate(async () => (await window.electronAPI.backlog.list())
        .find((item) => item.title === 'Filed by the agent')?.id ?? null);
      expect(itemId).not.toBeNull();
      await callTool(client as Client, 'kangentic_update_backlog_item', { itemId, title: 'Changed by the agent' });
      await expect(page.locator('[data-testid="backlog-task-row"]').filter({ hasText: 'Changed by the agent' })).toBeVisible({ timeout: 10_000 });
      await callTool(client as Client, 'kangentic_delete_backlog_item', { itemId });
      await expect(page.locator('[data-testid="backlog-task-row"]')).toHaveCount(0, { timeout: 10_000 });
    });

    await test.step('a project that is not open changes on its own board only', async () => {
      await page.reload();
      await page.locator('[data-testid="view-toggle-board"]').click();
      await waitForBoard(page);
      await switchByRow(page, otherId);
      await callTool(client as Client, 'kangentic_create_task', { title: 'For the agent backlog', column: 'Backlog' });
      await callTool(client as Client, 'kangentic_update_task', { taskId: renamedId, title: 'Renamed while away' });
      expect(await page.evaluate(async () => (await window.electronAPI.backlog.list()).length)).toBe(0);
      await expect(page.locator('[data-testid="view-toggle-backlog"]')).not.toContainText('1');
      await expect(card(page, 'Renamed while away')).toHaveCount(0);
      await switchByRow(page, agentProjectId);
      await expect(card(page, 'Renamed while away')).toBeVisible({ timeout: 10_000 });
    });

    await test.step('a project the agent registers shows in the sidebar', async () => {
      await callTool(client as Client, 'kangentic_register_project', { path: registeredDir, name: 'Registered by the agent' });
      await expect(page.locator('[data-testid^="project-name-"]').filter({ hasText: 'Registered by the agent' }))
        .toBeVisible({ timeout: 15_000 });
      expect(await currentProjectId(page)).toBe(agentProjectId);
    });
  } finally {
    await client?.close();
    await closeApp(app);
    cleanupTempProject(`${suite}-agent`);
    cleanupTempProject(`${suite}-other`);
    cleanupTempProject(`${suite}-registered`);
    cleanupTestDataDir(suite);
  }
});

test('a switch away and back keeps the open task window, and an agent cannot open the view of a To Do or Done task', async () => {
  test.setTimeout(180_000);
  const suite = 'other-windows';
  const dataDir = getTestDataDir(suite);
  const firstDir = createTempProject(`${suite}-first`);
  const secondDir = createTempProject(`${suite}-second`);
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  let client: Client | undefined;
  const dialog = page.locator('[data-testid="task-detail-dialog"]');
  try {
    await createProject(page, `${suite}-second`, secondDir);
    const secondId = await currentProjectId(page);
    await createProject(page, `${suite}-first`, firstDir);
    const firstId = await currentProjectId(page);
    await createTask(page, 'Still waiting', 'Has no agent.');
    const waitingId = await getTaskIdByTitle(page, 'Still waiting');
    const agent = await startAgent(page, 'Window stays');
    await page.reload();
    await waitForBoard(page);

    await test.step('an agent cannot switch a To Do or Done task to its artifacts', async () => {
      client = await connectAsSession(firstDir, agent.sessionId);
      const source = path.join(firstDir, 'report.html');
      fs.writeFileSync(source, '<!doctype html><title>Report</title><p>Report</p>');
      const saved = await callTool(client, 'kangentic_artifact_save', { path: source, name: 'Short report', taskId: waitingId });
      const artifactId = /artifact ([A-Za-z0-9_-]+)\)/.exec(saved)?.[1];
      expect(artifactId, saved).toBeDefined();
      const refusalOf = async (): Promise<string> => {
        const result = await (client as Client).callTool({ name: 'kangentic_artifact_open', arguments: { artifactId, taskId: waitingId } });
        expect(result.isError).toBe(true);
        return JSON.stringify(result.content);
      };
      expect(await refusalOf()).toContain('is in To Do');
      await moveTaskIpc(page, waitingId, (await getSwimlaneIds(page)).done);
      expect(await refusalOf()).toContain('is in Done');
      await expect(dialog).toHaveCount(0);
    });

    await test.step('the window is there again after a switch', async () => {
      await page.reload();
      await waitForBoard(page);
      await card(page, 'Window stays').click();
      await expect(dialog).toContainText('Window stays');
      await switchByRow(page, secondId);
      await expect(dialog).toHaveCount(0);
      await switchByRow(page, firstId);
      await expect(dialog).toContainText('Window stays', { timeout: 15_000 });
    });

    await test.step('two switches one right after the other end on the last one', async () => {
      await page.locator(`[data-testid="project-row-${secondId}"]`).click();
      await page.locator(`[data-testid="project-row-${firstId}"]`).click();
      await expect.poll(() => currentProjectId(page), { timeout: 15_000 }).toBe(firstId);
      await expect(card(page, 'Window stays')).toBeVisible({ timeout: 15_000 });
      await expect(dialog).toHaveCount(1);
    });
  } finally {
    await client?.close();
    await closeApp(app);
    cleanupTempProject(`${suite}-first`);
    cleanupTempProject(`${suite}-second`);
    cleanupTestDataDir(suite);
  }
});

test('the Agent Monitor and quick find open a task of another project as that project has it', async () => {
  test.setTimeout(180_000);
  const suite = 'other-monitor';
  const dataDir = getTestDataDir(suite);
  const farDir = createTempProject(`${suite}-far`);
  const nearDir = createTempProject(`${suite}-near`);
  writeAppConfig(dataDir);
  const { app, page } = await launchApp({ dataDir });
  const dialog = page.locator('[data-testid="task-detail-dialog"]');
  try {
    await createProject(page, `${suite}-far`, farDir);
    const farId = await currentProjectId(page);
    await page.evaluate(() => window.electronAPI.swimlanes.create({ name: 'Only over there' }));
    await page.reload();
    await waitForBoard(page);
    await createTask(page, 'zebrafish far away', 'The task of the other project.');
    const taskId = await getTaskIdByTitle(page, 'zebrafish far away');
    await moveTaskIpc(page, taskId, (await getSwimlaneIds(page)).planning);
    await waitForTaskSession(page, taskId);

    await createProject(page, `${suite}-near`, nearDir);
    await createTask(page, 'zebrafish right here', 'The task of the open project.');
    const numberOf = () => page.evaluate(async () => (await window.electronAPI.tasks.list())[0].display_id);
    expect(await numberOf(), 'both projects number their first task alike').toBe(1);

    await test.step('a Monitor card shows the columns of its own project', async () => {
      await page.locator('[data-testid="agent-monitor-button"]').click();
      await page.locator('[data-testid="monitor-card"]').filter({ hasText: 'zebrafish far away' }).click();
      await expect(dialog).toContainText('zebrafish far away', { timeout: 15_000 });
      await dialog.getByRole('button', { name: 'Actions', exact: true }).click();
      await page.getByText('Move to', { exact: true }).hover();
      await expect(page.getByRole('button', { name: 'Only over there', exact: true })).toBeVisible();
    });

    await test.step('a search hit of another project opens that project and that task', async () => {
      // The first Escape closes the open menu.
      await page.keyboard.press('Escape');
      await page.locator('[data-testid="task-detail-close"]').click();
      await expect(dialog).toHaveCount(0);
      await page.keyboard.press('Escape');
      await expect(page.locator('[data-testid="monitor-card"]')).toHaveCount(0);
      await page.keyboard.press('Control+Shift+F');
      await page.getByRole('button', { name: 'All projects', exact: true }).click();
      await page.getByTestId('search-palette-input').fill('zebrafish');
      await page.locator('[data-testid="search-palette-result"][data-result-kind="task"]')
        .filter({ hasText: 'zebrafish far away' }).click();
      await expect.poll(() => currentProjectId(page), { timeout: 15_000 }).toBe(farId);
      await expect(dialog).toContainText('zebrafish far away', { timeout: 15_000 });
      await expect(dialog).not.toContainText('zebrafish right here');
    });
  } finally {
    await closeApp(app);
    cleanupTempProject(`${suite}-far`);
    cleanupTempProject(`${suite}-near`);
    cleanupTestDataDir(suite);
  }
});
