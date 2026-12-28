/**
 * A person loses work when a running Command Terminal or a task window does not come back after a restart, comes back
 * twice, or comes back as a new conversation in place of the one they had.
 *
 * `node scripts/port-box.mjs specs terminals-come-back` plays it.
 */
import { expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import Database from 'better-sqlite3';
import {
  cleanupTempProject,
  cleanupTestDataDir,
  closeApp,
  closeAppAndWaitForExit,
  createProject,
  createTask,
  createTempProject,
  dismissOnboardingChecklist,
  getSwimlaneIds,
  getTaskIdByTitle,
  getTestDataDir,
  isProcessAlive,
  launchApp,
  moveTaskIpc,
  waitForBoard,
  waitForTaskSession,
} from './helpers';

/** The Claude home this run was started with. A fresh one holds a relaunch for half a minute. */
const REAL_CLAUDE_HOME = process.env.CLAUDE_CONFIG_DIR || path.join(os.homedir(), '.claude');

interface Launch {
  pid: number;
  args: string[];
}

interface TerminalRow {
  id: string;
  slot: string | null;
  agentSessionId: string | null;
  hasUserInput: boolean;
  label: string | null;
}

interface Run {
  dataDir: string;
  projectPath: string;
  environment: Record<string, string>;
  transcripts: string;
  /** Each start of an agent, in order. A new terminal names no conversation, but each start names its settings. */
  launches: () => Launch[];
}

/** The mock Claude, but it records each start and lives ten minutes where the mock ends after 30 seconds. */
function writeRecordingAgent(dataDir: string, recordFile: string): string {
  const mock = path.join(__dirname, '..', '..', 'fixtures', 'mock-claude.js');
  const script = path.join(dataDir, 'recording-claude.js');
  fs.writeFileSync(script, [
    '#!/usr/bin/env node',
    "const fs = require('node:fs');",
    `fs.appendFileSync(${JSON.stringify(recordFile)}, JSON.stringify({ pid: process.pid, args: process.argv.slice(2) }) + '\\n');`,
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

function prepare(suite: string): Run {
  cleanupTestDataDir(suite);
  const dataDir = getTestDataDir(suite);
  fs.mkdirSync(dataDir, { recursive: true });
  const recordFile = path.join(dataDir, 'claude-launches.jsonl');
  fs.writeFileSync(recordFile, '');
  const agent = writeRecordingAgent(dataDir, recordFile);
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { claude: agent }, permissionMode: 'default', maxConcurrentSessions: 5 },
    git: { worktreesEnabled: false },
  }));
  const projectPath = createTempProject(suite);
  const folder = projectPath.replace(/[^a-zA-Z0-9]/g, '-');
  return {
    dataDir,
    projectPath,
    environment: { CLAUDE_CONFIG_DIR: REAL_CLAUDE_HOME, MOCK_CLAUDE_TRANSCRIPT_FOLDER: folder },
    transcripts: path.join(REAL_CLAUDE_HOME, 'projects', folder),
    launches: () => fs.readFileSync(recordFile, 'utf8').split('\n').filter(Boolean)
      .map((line) => JSON.parse(line) as Launch)
      .filter(({ args }) => args.includes('--settings') && !args.includes('--print') && !args.includes('-p')),
  };
}

function cleanUp(suite: string, run: Run): void {
  cleanupTempProject(suite);
  cleanupTestDataDir(suite);
  fs.rmSync(run.transcripts, { recursive: true, force: true });
}

async function firstLaunch(run: Run): Promise<{ app: ElectronApplication; page: Page }> {
  const launched = await launchApp({ dataDir: run.dataDir, extraEnv: run.environment });
  await createProject(launched.page, path.basename(run.projectPath), run.projectPath);
  return launched;
}

async function relaunch(run: Run): Promise<{ app: ElectronApplication; page: Page }> {
  const launched = await launchApp({ dataDir: run.dataDir, extraEnv: run.environment });
  await launched.page.evaluate((folder) => window.electronAPI.projects.openByPath(folder), run.projectPath);
  await launched.page.reload();
  await dismissOnboardingChecklist(launched.page);
  await waitForBoard(launched.page);
  return launched;
}

async function terminals(page: Page): Promise<TerminalRow[]> {
  const rows = await page.evaluate(async () => (await window.electronAPI.sessions.list())
    .filter((session) => session.transient && session.status === 'running')
    .map((session) => ({
      id: session.id,
      slot: session.commandTerminalSlot ?? null,
      agentSessionId: session.agentSessionId ?? null,
      hasUserInput: session.hasUserInput === true,
      label: session.commandTerminalLabel ?? null,
    })));
  return rows.sort((first, second) => (first.slot ?? '').localeCompare(second.slot ?? ''));
}

/** Waits until this many terminals run and each has reported its conversation. */
async function waitForTerminals(page: Page, count: number): Promise<TerminalRow[]> {
  await expect
    .poll(async () => {
      const rows = await terminals(page);
      return rows.length === count && rows.every((row) => row.agentSessionId !== null);
    }, { timeout: 30_000 })
    .toBe(true);
  return terminals(page);
}

async function type(page: Page, sessionId: string): Promise<void> {
  await page.evaluate((id) => window.electronAPI.sessions.write(id, 'hello\r'), sessionId);
  await expect
    .poll(async () => (await terminals(page)).find((row) => row.id === sessionId)?.hasUserInput, { timeout: 15_000 })
    .toBe(true);
}

async function startFirstTerminal(page: Page): Promise<void> {
  await page.keyboard.press('Control+Shift+P');
  await page.getByTestId('command-terminal-start-new').click({ timeout: 20_000 });
  await expect(page.getByTestId('command-terminal-window')).toHaveCount(1, { timeout: 20_000 });
}

async function scrollback(page: Page, sessionId: string): Promise<string> {
  return page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), sessionId);
}

async function projectId(page: Page): Promise<string> {
  const id = await page.evaluate(async () => (await window.electronAPI.projects.getCurrent())?.id ?? null);
  if (!id) throw new Error('No project is open');
  return id;
}

/** The processes that are the Rust app of this data folder. The window of the box is not one of them. */
function coreAndTerminalProcesses(dataDir: string): number[] {
  const found: number[] = [];
  for (const entry of fs.readdirSync('/proc')) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      const part = fs.readFileSync(`/proc/${entry}/cmdline`, 'utf8').split('\0')[1];
      if (part !== 'core' && part !== 'terminals') continue;
      const environment = fs.readFileSync(`/proc/${entry}/environ`, 'utf8').split('\0');
      if (environment.includes(`KANGENTIC_DATA_DIR=${dataDir}`)) found.push(Number(entry));
    } catch {
      // It ended while it was read, or it is another user's.
    }
  }
  return found;
}

/** Ends the app with no chance to save anything, and waits for what it ran to end too. */
async function killApp(app: ElectronApplication, run: Run): Promise<void> {
  const electron = app.process().pid;
  const program = process.env.PORT_SPEC_PROGRAM === 'port' ? coreAndTerminalProcesses(run.dataDir) : electron ? [electron] : [];
  expect(program.length, 'no process of the app was found to kill').toBeGreaterThan(0);
  for (const pid of program) process.kill(pid, 'SIGKILL');
  const all = [...program, ...run.launches().map((launch) => launch.pid)];
  await expect.poll(() => all.filter((pid) => isProcessAlive(pid)), { timeout: 30_000 }).toEqual([]);
  try {
    await closeApp(app);
  } catch {
    // The app is gone already.
  }
}

/** The used, not ended conversations on disk, by slot: what a restart has to restore from. */
function openRows(run: Run, project: string): string[] {
  const database = new Database(path.join(run.dataDir, 'projects', `${project}.db`), { readonly: true });
  try {
    const rows = database
      .prepare('SELECT agent_session_id FROM command_terminal_history WHERE touched_at IS NOT NULL AND ended_at IS NULL')
      .all() as { agent_session_id: string }[];
    return rows.map((row) => row.agent_session_id).sort();
  } finally {
    database.close();
  }
}

function savedFacts(run: Run, project: string, conversation: string): unknown {
  const database = new Database(path.join(run.dataDir, 'projects', `${project}.db`), { readonly: true });
  try {
    return database.prepare('SELECT label, model, effort FROM command_terminal_history WHERE agent_session_id = ?').get(conversation);
  } finally {
    database.close();
  }
}

/** The project whose panel a restart is to open again, as the settings file holds it. */
function panelOpenProject(run: Run): string | null {
  const config = JSON.parse(fs.readFileSync(path.join(run.dataDir, 'config.json'), 'utf8')) as { commandTerminalOpenProjectId?: string | null };
  return config.commandTerminalOpenProjectId ?? null;
}

function valueAfter(args: string[], flag: string): string | undefined {
  const index = args.indexOf(flag);
  return index === -1 ? undefined : args[index + 1];
}

test('a killed app brings its running terminal back as it was, and starts nothing for a conversation that is gone', async () => {
  test.skip(process.platform !== 'linux', 'the processes of the app are found in /proc');
  test.setTimeout(180_000);
  const suite = 'terminals-killed';
  const run = prepare(suite);
  let app: ElectronApplication | undefined;
  try {
    const first = await firstLaunch(run);
    app = first.app;
    let { page } = first;
    const project = await projectId(page);
    await startFirstTerminal(page);
    await waitForTerminals(page, 1);
    await page.getByTestId('command-terminal-new').click();
    const [gone, kept] = await waitForTerminals(page, 2);
    for (const terminal of [gone, kept]) await type(page, terminal.id);
    await page.evaluate((id) => window.electronAPI.sessions.renameTransient(id, 'Release notes'), kept.id);
    await page.evaluate(
      (id) => window.electronAPI.sessions.injectSettings({ sessionId: id, agent: 'claude', model: 'sonnet', effort: 'high' }),
      kept.id,
    );
    const both = [gone.agentSessionId!, kept.agentSessionId!].sort();
    await expect.poll(() => openRows(run, project), { timeout: 15_000 }).toEqual(both);
    await expect.poll(() => savedFacts(run, project, kept.agentSessionId!), { timeout: 15_000 })
      .toEqual({ label: 'Release notes', model: 'sonnet', effort: 'high' });
    await expect.poll(() => panelOpenProject(run), { timeout: 15_000 }).toBe(project);
    await killApp(app, run);
    fs.rmSync(path.join(run.transcripts, `${gone.agentSessionId}.jsonl`));
    const before = run.launches().length;

    const second = await relaunch(run);
    app = second.app;
    page = second.page;
    const [restored] = await waitForTerminals(page, 1);
    expect(restored).toMatchObject({ slot: kept.slot, agentSessionId: kept.agentSessionId, label: 'Release notes' });
    await expect.poll(() => scrollback(page, restored.id), { timeout: 20_000 }).toContain(`MOCK_CLAUDE_RESUMED:${kept.agentSessionId}`);
    // The panel opens once the restore is over, so a start for the gone conversation would be recorded by now.
    await expect(page.getByTestId('command-terminal-window')).toHaveCount(1, { timeout: 20_000 });
    const started = run.launches().slice(before);
    expect(started).toHaveLength(1);
    expect(valueAfter(started[0].args, '--resume')).toBe(kept.agentSessionId);
    expect(valueAfter(started[0].args, '--model')).toBe('sonnet');
    expect(valueAfter(started[0].args, '--effort')).toBe('high');
    // Earlier deletes a conversation whose transcript is gone, and never lists a running one.
    const earlier = await page.evaluate((id) => window.electronAPI.sessions.listCommandTerminalHistory(id), project);
    expect(earlier).toEqual([]);
  } finally {
    await closeApp(app);
    cleanUp(suite, run);
  }
});

test('the panel opens after a restart only when it was showing and a terminal came back', async () => {
  test.setTimeout(240_000);
  const suite = 'terminals-panel-reopen';
  const run = prepare(suite);
  let app: ElectronApplication | undefined;
  try {
    const first = await firstLaunch(run);
    app = first.app;
    let { page } = first;
    const project = await projectId(page);
    await startFirstTerminal(page);
    const [terminal] = await waitForTerminals(page, 1);
    await type(page, terminal.id);
    await page.keyboard.press('Control+Shift+P');
    await expect(page.getByTestId('command-terminal-window')).toHaveCount(0);
    await closeAppAndWaitForExit(app);

    await test.step('it was hidden: the terminal comes back and the panel stays closed', async () => {
      const next = await relaunch(run);
      app = next.app;
      page = next.page;
      const [restored] = await waitForTerminals(page, 1);
      await page.evaluate((id) => window.electronAPI.sessions.waitForCommandTerminalRestore(id), project);
      await expect.poll(() => scrollback(page, restored.id), { timeout: 20_000 }).toContain(`MOCK_CLAUDE_RESUMED:${terminal.agentSessionId}`);
      await expect(page.getByTestId('command-terminal-window')).toHaveCount(0);
      await page.keyboard.press('Control+Shift+P');
      await expect(page.getByTestId('command-terminal-window')).toHaveCount(1, { timeout: 15_000 });
      await expect.poll(() => panelOpenProject(run), { timeout: 15_000 }).toBe(project);
      await closeAppAndWaitForExit(next.app);
    });

    fs.rmSync(path.join(run.transcripts, `${terminal.agentSessionId}.jsonl`));
    const before = run.launches().length;

    await test.step('it was showing, and nothing can come back: the panel stays closed', async () => {
      const next = await relaunch(run);
      app = next.app;
      page = next.page;
      await page.evaluate((id) => window.electronAPI.sessions.waitForCommandTerminalRestore(id), project);
      expect(await terminals(page)).toEqual([]);
      await expect(page.getByTestId('command-terminal-window')).toHaveCount(0);
      // An open the person asks for is surely later than a reopen, and it starts nothing by itself.
      await page.keyboard.press('Control+Shift+P');
      await expect(page.getByTestId('command-terminal-start-new')).toBeVisible({ timeout: 15_000 });
      expect(run.launches()).toHaveLength(before);
    });
  } finally {
    await closeApp(app);
    cleanUp(suite, run);
  }
});

test('a picked prompt is sent once to a terminal of its own, with the panel hidden before the next pick too', async () => {
  // Windows types a prompt of more than one line, which the mock does not take.
  test.skip(process.platform === 'win32', 'the mock agent takes no typed prompt of more than one line');
  test.setTimeout(120_000);
  const suite = 'terminals-prompt-once';
  const run = prepare(suite);
  let app: ElectronApplication | undefined;
  try {
    const first = await firstLaunch(run);
    app = first.app;
    const { page } = first;
    const body = 'Read the changes.\nThen say what is left.';
    const promptId = await page.evaluate(async ({ projectPath, text }) => {
      const saved = await window.electronAPI.boardConfig.applyPromptChange(projectPath, {
        kind: 'create', scope: 'team', prompt: { id: 'p', name: 'What is left', body: text, icon: 'workflow' },
      });
      if (!saved.ok) throw new Error(`The prompt was not saved: ${JSON.stringify(saved)}`);
      const entry = saved.files.team.find((candidate) => 'id' in candidate && candidate.name === 'What is left');
      return entry && 'id' in entry ? entry.id : '';
    }, { projectPath: run.projectPath, text: body });
    expect(promptId).not.toBe('');
    const sent = () => run.launches().filter((launch) => launch.args.includes(body)).length;
    const pick = async () => {
      await page.getByTestId('board-prompts-picker').click();
      await page.getByTestId(`board-prompt-option-${promptId}`).click();
    };

    await pick();
    const [one] = await waitForTerminals(page, 1);
    await expect.poll(sent, { timeout: 30_000 }).toBe(1);
    await page.keyboard.press('Control+Shift+P');
    await expect(page.getByTestId('command-terminal-window')).toHaveCount(0);

    await pick();
    const both = await waitForTerminals(page, 2);
    await expect(page.getByTestId('command-terminal-window')).toHaveCount(2, { timeout: 15_000 });
    await expect.poll(sent, { timeout: 30_000 }).toBe(2);
    expect(both.map((row) => row.id)).toContain(one.id);
    // A reload adopts both terminals. Typing into the second one afterwards is surely later than a repeated send.
    await page.reload();
    await dismissOnboardingChecklist(page);
    await waitForBoard(page);
    await type(page, both[1].id);
    expect(sent()).toBe(2);
    expect(run.launches()).toHaveLength(2);
  } finally {
    await closeApp(app);
    cleanUp(suite, run);
  }
});

test('picking another branch ends the agent of the terminal and starts one new one in its place', async () => {
  test.setTimeout(120_000);
  const suite = 'terminals-branch-pick';
  const run = prepare(suite);
  let app: ElectronApplication | undefined;
  try {
    execFileSync('git', ['branch', 'develop'], { cwd: run.projectPath });
    const head = () => execFileSync('git', ['branch', '--show-current'], { cwd: run.projectPath, encoding: 'utf8' }).trim();
    const first = await firstLaunch(run);
    app = first.app;
    const { page } = first;
    const project = await projectId(page);
    await startFirstTerminal(page);
    const [before] = await waitForTerminals(page, 1);
    await type(page, before.id);
    await expect.poll(() => run.launches().length, { timeout: 30_000 }).toBe(1);
    const [oldAgent] = run.launches();

    await page.getByTestId('branch-picker-chip').click();
    await page.locator('button:has-text("develop")').click();

    await expect.poll(async () => (await terminals(page)).map((row) => row.id !== before.id), { timeout: 30_000 }).toEqual([true]);
    const [after] = await waitForTerminals(page, 1);
    expect(after.slot).toBe(before.slot);
    expect(after.agentSessionId).not.toBe(before.agentSessionId);
    await expect.poll(head).toBe('develop');
    await expect.poll(() => isProcessAlive(oldAgent.pid), { timeout: 30_000 }).toBe(false);
    await expect(page.getByTestId('command-bar-terminal-pane')).toHaveAttribute('data-session-id', after.id);
    await type(page, after.id);
    await expect.poll(() => run.launches().length, { timeout: 30_000 }).toBe(2);
    // The conversation of the ended agent can still be resumed.
    const earlier = await page.evaluate((id) => window.electronAPI.sessions.listCommandTerminalHistory(id), project);
    expect(earlier.map((entry) => entry.agentSessionId)).toEqual([before.agentSessionId]);
  } finally {
    await closeApp(app);
    cleanUp(suite, run);
  }
});

test('the task windows of a project come back after a switch away and after a restart', async () => {
  test.setTimeout(180_000);
  const suite = 'terminals-workspace';
  const otherSuite = 'terminals-workspace-other';
  const run = prepare(suite);
  const otherPath = createTempProject(otherSuite);
  let app: ElectronApplication | undefined;
  try {
    const first = await firstLaunch(run);
    app = first.app;
    let { page } = first;
    const project = await projectId(page);
    const titles = ['Window one', 'Window two'];
    const { planning } = await getSwimlaneIds(page);
    const taskIds: string[] = [];
    for (const title of titles) {
      await createTask(page, title, 'Keeps its window');
      const taskId = await getTaskIdByTitle(page, title);
      await moveTaskIpc(page, taskId, planning);
      await waitForTaskSession(page, taskId, 30_000);
      taskIds.push(taskId);
    }
    await page.reload();
    await dismissOnboardingChecklist(page);
    await waitForBoard(page);
    const dialogs = page.getByTestId('task-detail-dialog');
    for (const [index, title] of titles.entries()) {
      // The first window can lie over the second card, so the click is handed to the card itself.
      await page.locator('[data-swimlane-name="Planning"]').getByText(title).first().dispatchEvent('click');
      await expect(dialogs).toHaveCount(index + 1);
    }
    const saved = () => {
      const config = JSON.parse(fs.readFileSync(path.join(run.dataDir, 'config.json'), 'utf8')) as {
        workspaceByProject?: Record<string, { windows: { taskId: string; geometry: unknown; state: string }[] }>;
      };
      return (config.workspaceByProject?.[project]?.windows ?? [])
        .map(({ taskId, geometry, state }) => ({ taskId, geometry, state }))
        .sort((one, two) => one.taskId.localeCompare(two.taskId));
    };
    await expect.poll(() => saved().map((entry) => entry.taskId), { timeout: 15_000 }).toEqual([...taskIds].sort());
    const layout = saved();

    await test.step('another project shows none of them, and they are there on the way back', async () => {
      await createProject(page, path.basename(otherPath), otherPath);
      const other = await projectId(page);
      await expect(dialogs).toHaveCount(0);
      // Both switches by the sidebar, with the page kept, which is the path that puts the windows back.
      await page.getByTestId(`project-name-${project}`).click();
      await expect(dialogs).toHaveCount(2, { timeout: 20_000 });
      await page.getByTestId(`project-name-${other}`).dispatchEvent('click');
      await expect(dialogs).toHaveCount(0);
      await page.getByTestId(`project-name-${project}`).click();
      await expect(dialogs).toHaveCount(2, { timeout: 20_000 });
    });

    const places = async () => {
      const boxes = [];
      for (const title of titles) boxes.push((await page.getByTestId('task-detail-dialog').filter({ hasText: title }).boundingBox())!);
      return boxes.flatMap((box) => [box.x, box.y, box.width, box.height]);
    };
    // Past the entrance of the windows, two readings in a row agree.
    let shown: number[] = [];
    await expect.poll(async () => {
      const previous = shown;
      shown = await places();
      return JSON.stringify(previous) === JSON.stringify(shown);
    }, { intervals: [500] }).toBe(true);
    await closeAppAndWaitForExit(app);
    const second = await relaunch(run);
    app = second.app;
    page = second.page;
    for (const taskId of taskIds) await waitForTaskSession(page, taskId, 30_000);
    await expect(page.getByTestId('task-detail-dialog')).toHaveCount(2, { timeout: 20_000 });
    for (const title of titles) await expect(page.getByTestId('task-detail-dialog').filter({ hasText: title })).toHaveCount(1);
    await expect(page.getByTestId('task-detail-dialog').locator('.xterm')).toHaveCount(2, { timeout: 20_000 });
    await expect.poll(async () => Math.max(...(await places()).map((value, index) => Math.abs(value - shown[index])))).toBeLessThanOrEqual(3);
    expect(saved()).toEqual(layout);
  } finally {
    await closeApp(app);
    cleanUp(suite, run);
    cleanupTempProject(otherSuite);
  }
});
