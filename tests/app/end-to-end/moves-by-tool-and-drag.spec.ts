/**
 * A person loses work when a task they paused starts by itself, when two opens start two agents, when an agent's move
 * ends another agent's work, or when the monitor acts on a task of the open project in place of the row's own.
 *
 * `node scripts/port-box.mjs specs moves-by-tool-and-drag` plays it.
 */
import { expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import fs from 'node:fs';
import path from 'node:path';
import Database from 'better-sqlite3';
import {
  claudeHomeForDataDir,
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  createProject,
  createTask,
  createTempProject,
  dismissOnboardingChecklist,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  launchApp,
  moveTaskIpc,
  waitForBoard,
  waitForTaskSession,
} from './helpers';

/** The mock Claude, but it records each start and lives ten minutes where the mock ends after 30 seconds. */
function writeRecordingAgent(dataDir: string, recordFile: string): string {
  const mock = path.join(__dirname, '..', '..', 'fixtures', 'mock-claude.js');
  const script = path.join(dataDir, 'recording-claude.js');
  fs.writeFileSync(script, [
    '#!/usr/bin/env node',
    "const fs = require('node:fs');",
    `fs.appendFileSync(${JSON.stringify(recordFile)}, JSON.stringify(process.argv.slice(2)) + '\\n');`,
    'const later = global.setTimeout;',
    'global.setTimeout = (run, delay, ...rest) => later(run, delay === 30000 ? 600000 : delay, ...rest);',
    `require(${JSON.stringify(mock)});`,
    '',
  ].join('\n'));
  fs.chmodSync(script, 0o755);
  if (process.platform !== 'win32') return script;
  const command = path.join(dataDir, 'recording-claude.cmd');
  fs.writeFileSync(command, `@echo off\r\nnode "${script}" %*\r\n`);
  return command;
}

interface Run {
  dataDir: string;
  projectPath: string;
  app: ElectronApplication;
  page: Page;
  /** The arguments of each start of an agent, in order. */
  launches: () => string[][];
  /** The conversations the agents have on disk. */
  conversations: () => string[];
}

async function start(suite: string): Promise<Run> {
  cleanupTestDataDir(suite);
  const dataDir = getTestDataDir(suite);
  fs.mkdirSync(dataDir, { recursive: true });
  const recordFile = path.join(dataDir, 'claude-launches.jsonl');
  fs.writeFileSync(recordFile, '');
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: writeRecordingAgent(dataDir, recordFile) }, maxConcurrentSessions: 6 },
    git: { worktreesEnabled: false },
    skipDeleteConfirm: true,
  }));
  const projectPath = createTempProject(suite);
  // The mock writes a conversation there, as Claude does. A pause of an agent without one leaves nothing to resume.
  const { app, page } = await launchApp({ dataDir, extraEnv: { MOCK_CLAUDE_TRANSCRIPT_FOLDER: suite } });
  await createProject(page, path.basename(projectPath), projectPath);
  return {
    dataDir,
    projectPath,
    app,
    page,
    launches: () => fs.readFileSync(recordFile, 'utf8').split('\n').filter(Boolean)
      .map((line) => JSON.parse(line) as string[])
      .filter((args) => args.includes('--session-id') || args.includes('--resume')),
    conversations: () => {
      const folder = path.join(claudeHomeForDataDir(dataDir), 'projects', suite);
      return fs.existsSync(folder) ? fs.readdirSync(folder) : [];
    },
  };
}

async function projectId(page: Page): Promise<string> {
  const id = await page.evaluate(async () => (await window.electronAPI.projects.getCurrent())?.id ?? null);
  if (!id) throw new Error('No project is open');
  return id;
}

async function runningSessions(page: Page, taskId: string): Promise<string[]> {
  return page.evaluate(async (id) => (await window.electronAPI.sessions.list())
    .filter((session) => session.taskId === id && session.status === 'running')
    .map((session) => session.id), taskId);
}

async function taskInPlanning(page: Page, title: string): Promise<string> {
  await createTask(page, title, 'Stays as the person left it');
  const taskId = await getTaskIdByTitle(page, title);
  const { planning } = await getSwimlaneIds(page);
  await moveTaskIpc(page, taskId, planning);
  await waitForTaskSession(page, taskId, 30_000);
  return taskId;
}

async function columnOf(page: Page, taskId: string): Promise<string | null> {
  return page.evaluate(async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.swimlane_id ?? null, taskId);
}

/** As the idle timeout leaves a pause. The timeout itself takes minutes. */
function markPausedByIdleTimeout(run: Run, project: string, taskId: string): void {
  const database = new Database(path.join(run.dataDir, 'projects', `${project}.db`));
  try {
    const changed = database
      .prepare("UPDATE sessions SET suspended_by = 'auto' WHERE task_id = ? AND status = 'suspended'")
      .run(taskId).changes;
    expect(changed).toBeGreaterThan(0);
  } finally {
    database.close();
  }
}

async function pause(page: Page, taskId: string): Promise<void> {
  await page.evaluate((id) => window.electronAPI.sessions.suspend(id), taskId);
  await expect.poll(() => runningSessions(page, taskId), { timeout: 30_000 }).toEqual([]);
}

/** Connect as the task's own agent, whose URL names its session. */
async function connectAsSession(projectPath: string, sessionId: string): Promise<Client> {
  const configPath = path.join(projectPath, '.kangentic', 'mcp-config.json');
  await expect.poll(() => fs.existsSync(configPath), { timeout: 10_000 }).toBe(true);
  const config = JSON.parse(fs.readFileSync(configPath, 'utf8')) as {
    mcpServers: { kangentic: { url: string; headers: Record<string, string> } };
  };
  const server = config.mcpServers.kangentic;
  const client = new Client({ name: 'e2e-moves', version: '1.0.0' });
  await client.connect(new StreamableHTTPClientTransport(new URL(`${server.url}/${sessionId}`), {
    requestInit: { headers: server.headers },
  }));
  return client;
}

async function agentMoves(client: Client, taskId: string, column: string): Promise<string> {
  const result = await client.callTool({ name: 'kangentic_move_task', arguments: { taskId, column } });
  return JSON.stringify(result.content);
}

test('only an open by a person lifts an idle pause, and two opens at once start one agent', async () => {
  test.setTimeout(150_000);
  const suite = 'moves-paused-open';
  let run: Run | undefined;
  try {
    run = await start(suite);
    const { page, launches, conversations } = run;
    const project = await projectId(page);
    const title = 'Paused work';
    const taskId = await taskInPlanning(page, title);
    const open = () => page.evaluate(
      ([id, owner]) => window.electronAPI.sessions.resumeOnOpen(id, owner),
      [taskId, project] as const,
    );

    // The session runs before its agent does.
    await expect.poll(() => conversations().length, { timeout: 30_000 }).toBe(1);

    await test.step('a pause the person made stays', async () => {
      await pause(page, taskId);
      // It answers once it has decided, so a start would be there by then.
      await open();
      expect(await runningSessions(page, taskId)).toEqual([]);
      expect(launches()).toHaveLength(1);
    });

    await test.step('two opens at once of an idle pause start one agent', async () => {
      markPausedByIdleTimeout(run!, project, taskId);
      await Promise.all([open(), open()]);
      await waitForTaskSession(page, taskId, 30_000);
      await expect.poll(() => launches().length).toBe(2);
      expect(launches()[1]).toContain('--resume');
    });

    await test.step('a click on the card is such an open', async () => {
      await pause(page, taskId);
      markPausedByIdleTimeout(run!, project, taskId);
      await page.reload();
      await dismissOnboardingChecklist(page);
      await waitForBoard(page);
      expect(launches()).toHaveLength(2);
      await page.locator('[data-swimlane-name="Planning"]').getByText(title).first().click();
      await waitForTaskSession(page, taskId, 30_000);
      await expect.poll(() => launches().length).toBe(3);
      expect(await runningSessions(page, taskId)).toHaveLength(1);
    });
  } finally {
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('a move by an agent does what a drag does, and is refused where it would end another agent', async () => {
  test.setTimeout(180_000);
  const suite = 'moves-by-tool';
  let run: Run | undefined;
  let client: Client | undefined;
  try {
    run = await start(suite);
    const { page, projectPath, launches } = run;
    const mover = await taskInPlanning(page, 'Moves others');
    const other = await taskInPlanning(page, 'Is moved');
    const lanes = await page.evaluate(async () => (await window.electronAPI.swimlanes.list())
      .map((lane) => ({ id: lane.id, name: lane.name, role: lane.role ?? null })));
    const planning = lanes.find((lane) => lane.name === 'Planning')!;
    const done = lanes.find((lane) => lane.role === 'done')!;
    const todo = lanes.find((lane) => lane.role === 'todo')!;
    const next = lanes[lanes.findIndex((lane) => lane.id === planning.id) + 1];
    const otherNumber = String(await page.evaluate(
      async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)!.display_id,
      other,
    ));
    const [moverSession] = await runningSessions(page, mover);
    const otherSession = await runningSessions(page, other);
    client = await connectAsSession(projectPath, moverSession);

    await test.step('into the column it is in: nothing changes', async () => {
      expect(await agentMoves(client!, otherNumber, planning.name)).toContain('is already in');
      expect(await runningSessions(page, other)).toEqual(otherSession);
    });

    await test.step('into Done or To Do: refused, since the work of another agent would end', async () => {
      for (const column of [done, todo]) {
        expect(await agentMoves(client!, otherNumber, column.name)).toContain('has running work');
        expect(await columnOf(page, other)).toBe(planning.id);
        expect(await runningSessions(page, other)).toEqual(otherSession);
      }
    });

    await test.step('a drag and a move by an agent at once leave one column and one agent', async () => {
      await Promise.all([moveTaskIpc(page, other, next.id), agentMoves(client!, otherNumber, planning.name)]);
      await expect.poll(async () => (await runningSessions(page, other)).length, { timeout: 30_000 }).toBe(1);
      expect([planning.id, next.id]).toContain(await columnOf(page, other));
    });

    await test.step('the own task of the caller into Done: moved, and its agent ended', async () => {
      const ownNumber = String(await page.evaluate(
        async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)!.display_id,
        mover,
      ));
      await agentMoves(client!, ownNumber, done.name).catch(() => '');
      await expect.poll(() => runningSessions(page, mover), { timeout: 45_000 }).toEqual([]);
      await expect
        .poll(() => page.evaluate(async (id) => (await window.electronAPI.tasks.listArchived()).map((task) => task.id).includes(id), mover), { timeout: 30_000 })
        .toBe(true);
    });
  } finally {
    await client?.close().catch(() => {});
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

test('a row of the monitor acts on its own project while another one is open', async () => {
  test.setTimeout(180_000);
  const suite = 'moves-from-monitor';
  const otherSuite = 'moves-from-monitor-other';
  const otherPath = createTempProject(otherSuite);
  let run: Run | undefined;
  try {
    run = await start(suite);
    const { page } = run;
    const project = await projectId(page);
    await createProject(page, path.basename(otherPath), otherPath);
    const other = await projectId(page);
    const deleted = await taskInPlanning(page, 'Row to delete');
    const demoted = await taskInPlanning(page, 'Row for the backlog');
    const moved = await taskInPlanning(page, 'Row to move');
    const done = await page.evaluate(async () => (await window.electronAPI.swimlanes.list()).find((lane) => lane.role === 'done')!.id);
    const [deletedSession] = await runningSessions(page, deleted);
    const openProject = async (folder: string) => {
      await page.evaluate((target) => window.electronAPI.projects.openByPath(target), folder);
      await page.reload();
      await dismissOnboardingChecklist(page);
      await waitForBoard(page);
    };
    await openProject(run.projectPath);
    const kept = await taskInPlanning(page, 'Of the open project');

    await page.getByTestId('agent-monitor-button').click();
    await page.locator(`[data-session-id="${deletedSession}"]`).first().click({ button: 'right' });
    await page.getByTestId('monitor-row-menu').getByText('Delete', { exact: true }).click();
    await expect.poll(() => runningSessions(page, deleted), { timeout: 45_000 }).toEqual([]);

    // What the menu's other entries send, with the row's project.
    await page.evaluate(([id, owner]) => window.electronAPI.backlog.demote({ taskId: id }, owner), [demoted, other] as const);
    await page.evaluate(
      ([id, lane, owner]) => window.electronAPI.tasks.move({ taskId: id, targetSwimlaneId: lane, targetPosition: 0 }, owner),
      [moved, done, other] as const,
    );
    await expect.poll(() => runningSessions(page, moved), { timeout: 45_000 }).toEqual([]);

    expect(await projectId(page)).toBe(project);
    expect(await page.evaluate(async () => (await window.electronAPI.tasks.list()).map((task) => task.id))).toEqual([kept]);
    expect(await page.evaluate(async () => (await window.electronAPI.backlog.list()).length)).toBe(0);
    expect(await runningSessions(page, kept)).toHaveLength(1);

    await openProject(otherPath);
    expect(await page.evaluate(async () => (await window.electronAPI.tasks.list()).map((task) => task.id))).toEqual([]);
    expect(await page.evaluate(async () => (await window.electronAPI.backlog.list()).map((item) => item.title))).toEqual(['Row for the backlog']);
    expect(await page.evaluate(async () => (await window.electronAPI.tasks.listArchived()).map((task) => task.id))).toEqual([moved]);
  } finally {
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTempProject(otherSuite);
    cleanupTestDataDir(suite);
  }
});
