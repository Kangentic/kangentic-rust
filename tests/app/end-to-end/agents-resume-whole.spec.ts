/**
 * A person loses a conversation when a paused task's agent comes back as a new one, and reads a card as working when
 * an agent that answers once has gone.
 *
 * `node scripts/port-box.mjs specs agents-resume-whole` plays it.
 */
import { expect, test } from '@playwright/test';
import type { ElectronApplication, Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import {
  cleanupGrokSessionsForCwd,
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
  moveTaskIpc,
  waitForTaskSession,
} from './helpers';

/** The agent's mock, but it records each start. `stays` keeps it up where the mock ends after 30 seconds. */
function writeRecordingAgent(dataDir: string, agent: string, recordFile: string, stays: boolean): string {
  const mock = path.join(__dirname, '..', '..', 'fixtures', `mock-${agent}.js`);
  const script = path.join(dataDir, `recording-${agent}.js`);
  fs.writeFileSync(script, [
    '#!/usr/bin/env node',
    "const fs = require('node:fs');",
    `fs.appendFileSync(${JSON.stringify(recordFile)}, JSON.stringify(process.argv.slice(2)) + '\\n');`,
    ...(stays ? [
      'const later = global.setTimeout;',
      'global.setTimeout = (run, delay, ...rest) => later(run, delay === 30000 ? 600000 : delay, ...rest);',
    ] : []),
    `require(${JSON.stringify(mock)});`,
    '',
  ].join('\n'));
  fs.chmodSync(script, 0o755);
  if (process.platform !== 'win32') return script;
  const command = path.join(dataDir, `recording-${agent}.cmd`);
  fs.writeFileSync(command, `@echo off\r\nnode "${script}" %*\r\n`);
  return command;
}

interface Run {
  projectPath: string;
  app: ElectronApplication;
  page: Page;
  /** The arguments of each start in the task's terminal, in order. Questions about the version are left out. */
  launches: () => string[][];
}

async function start(suite: string, agent: string, stays: boolean): Promise<Run> {
  cleanupTestDataDir(suite);
  const dataDir = getTestDataDir(suite);
  fs.mkdirSync(dataDir, { recursive: true });
  const recordFile = path.join(dataDir, 'launches.jsonl');
  fs.writeFileSync(recordFile, '');
  fs.writeFileSync(path.join(dataDir, 'config.json'), JSON.stringify({
    agent: { cliPaths: { [agent]: writeRecordingAgent(dataDir, agent, recordFile, stays) } },
    git: { worktreesEnabled: false },
  }));
  const projectPath = createTempProject(suite);
  const { app, page } = await launchApp({ dataDir });
  await createProject(page, path.basename(projectPath), projectPath);
  await page.evaluate(async (name) => {
    const project = await window.electronAPI.projects.getCurrent();
    await window.electronAPI.projects.setDefaultAgent(project!.id, name);
  }, agent);
  return {
    projectPath,
    app,
    page,
    launches: () => fs.readFileSync(recordFile, 'utf8').split('\n').filter(Boolean)
      .map((line) => JSON.parse(line) as string[])
      .filter((args) => !args.some((argument) => ['--version', '-v', '-V', '--help', 'models', 'list', 'dump-debug-info'].includes(argument))),
  };
}

async function toPlanning(page: Page, title: string): Promise<string> {
  await createTask(page, title, 'Remember this task');
  const taskId = await getTaskIdByTitle(page, title);
  const { planning } = await getSwimlaneIds(page);
  await moveTaskIpc(page, taskId, planning);
  return taskId;
}

async function sessionOf(page: Page, taskId: string): Promise<{ id: string; status: string; conversation: string | null } | null> {
  return page.evaluate(async (id) => {
    const all = (await window.electronAPI.sessions.list()).filter((session) => session.taskId === id);
    const found = all.find((session) => session.status === 'running') ?? all.at(-1);
    return found ? { id: found.id, status: found.status, conversation: found.agentSessionId ?? null } : null;
  }, taskId);
}

async function pauseAndResume(page: Page, taskId: string): Promise<void> {
  await page.evaluate((id) => window.electronAPI.sessions.suspend(id), taskId);
  await expect.poll(async () => (await sessionOf(page, taskId))?.status, { timeout: 30_000 }).not.toBe('running');
  await page.evaluate((id) => window.electronAPI.sessions.resume(id), taskId);
  await waitForTaskSession(page, taskId, 30_000);
}

function valueAfter(args: string[], ...flags: string[]): string | undefined {
  const index = args.findIndex((argument) => flags.includes(argument));
  return index === -1 ? undefined : args[index + 1];
}

for (const agent of ['gemini', 'grok', 'qwen', 'opencode']) {
  test(`${agent}: a paused task comes back to the conversation it had`, async () => {
    test.setTimeout(120_000);
    const suite = `resume-whole-${agent}`;
    let run: Run | undefined;
    try {
      run = await start(suite, agent, true);
      const { page, launches } = run;
      const taskId = await toPlanning(page, `Resumes on ${agent}`);
      await waitForTaskSession(page, taskId, 30_000);
      // Some agents are given an id at the start, others report one a little later.
      await expect.poll(async () => (await sessionOf(page, taskId))?.conversation ?? null, { timeout: 45_000 }).not.toBeNull();
      const conversation = (await sessionOf(page, taskId))!.conversation!;
      await expect.poll(() => launches().length, { timeout: 30_000 }).toBe(1);

      await pauseAndResume(page, taskId);

      await expect.poll(() => launches().length, { timeout: 30_000 }).toBe(2);
      expect(launches()[1].join(' ')).toContain(conversation);
      await expect.poll(async () => (await sessionOf(page, taskId))?.conversation, { timeout: 30_000 }).toBe(conversation);
    } finally {
      await closeApp(run?.app);
      if (run && agent === 'grok') cleanupGrokSessionsForCwd(run.projectPath);
      cleanupTempProject(suite);
      cleanupTestDataDir(suite);
    }
  });
}

test('goose: a resume names the session as the first start did, and gives its extension once', async () => {
  test.setTimeout(120_000);
  const suite = 'resume-whole-goose';
  let run: Run | undefined;
  try {
    run = await start(suite, 'goose', true);
    const { page, launches } = run;
    const taskId = await toPlanning(page, 'Resumes on goose');
    await waitForTaskSession(page, taskId, 30_000);
    await expect.poll(() => launches().length, { timeout: 30_000 }).toBe(1);

    await pauseAndResume(page, taskId);

    await expect.poll(() => launches().length, { timeout: 30_000 }).toBe(2);
    const [first, second] = launches();
    const name = valueAfter(first, '-n', '--name');
    expect(name).toBeTruthy();
    expect(valueAfter(second, '-n', '--name')).toBe(name);
    expect(second.some((argument) => argument === '-r' || argument === '--resume')).toBe(true);
    // Goose saves the extension with the session, and a second one of that name ends the launch.
    expect(valueAfter(first, '--with-extension')).toMatch(/^kangentic:/);
    expect(valueAfter(second, '--with-extension')).toBeUndefined();
    const session = await sessionOf(page, taskId);
    await expect
      .poll(() => page.evaluate((id) => window.electronAPI.sessions.getScrollback(id), session!.id), { timeout: 20_000 })
      .toContain(`MOCK_GOOSE_RESUMED:${name}`);
  } finally {
    await closeApp(run?.app);
    cleanupTempProject(suite);
    cleanupTestDataDir(suite);
  }
});

for (const agent of ['ollama', 'warp']) {
  test(`${agent}: after its one answer the card is not working, and Done and back starts it anew`, async () => {
    test.setTimeout(150_000);
    const suite = `resume-whole-${agent}`;
    let run: Run | undefined;
    try {
      run = await start(suite, agent, false);
      const { page, launches } = run;
      const taskId = await toPlanning(page, `One answer from ${agent}`);
      await expect.poll(() => launches().length, { timeout: 45_000 }).toBe(1);
      // Its shell stays, so the session still runs. What it does is the part that has to end.
      await expect.poll(async () => {
        const session = await sessionOf(page, taskId);
        const activity = await page.evaluate(() => window.electronAPI.sessions.getActivity());
        return session ? activity[session.id] : null;
      }, { timeout: 60_000 }).toBe('idle');

      const lanes = await getSwimlaneIds(page);
      await moveTaskIpc(page, taskId, lanes.done);
      await expect
        .poll(() => page.evaluate(async (id) => (await window.electronAPI.tasks.listArchived()).some((task) => task.id === id), taskId), { timeout: 30_000 })
        .toBe(true);
      await page.evaluate(
        ([id, lane]) => window.electronAPI.tasks.unarchive({ id, targetSwimlaneId: lane }),
        [taskId, lanes.planning] as const,
      );

      await expect.poll(() => launches().length, { timeout: 45_000 }).toBe(2);
      expect(launches()[1].filter((argument) => /^(-r|--resume|--continue|--session|--conversation)/.test(argument))).toEqual([]);
    } finally {
      await closeApp(run?.app);
      cleanupTempProject(suite);
      cleanupTestDataDir(suite);
    }
  });
}
