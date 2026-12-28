// Runs one program for hours with everything on, and says what only grows. In the test container only, because it starts
// agents: node scripts/port-actions/port-box-agents.mjs --probe soak [--minutes 120] [--program electron]
//
//   node scripts/port-actions/soak.mjs <the port's program> <folder for what it finds> [--minutes <n>] [--program <p>]
//
// Twenty mock agents work all the time. Beside them it does what a day does, again and again: pauses and resumes, moves
// between columns, new and deleted tasks, tools with twenty callers, searches, task windows, floods of output and changes
// of the project. Each minute it writes down the memory, the open files and the threads of each process, and how large
// the files of the app are. At the end all agents are paused, and it looks once more.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { callTools } from './tool-calls.mjs';
import { findTask } from './actions.mjs';
import { clickOn, ESCAPE, installClock, waitUntilShown } from './press.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { readShapes } from '../port-spec/shapes.mjs';
import { readTable } from '../port-spec/table.mjs';
import { sleep } from '../port-bench/cdp.mjs';
import { growthTable, kindOfProcess } from '../port-bench/numbers.mjs';
import { waitForBoard } from '../port-bench/page-probes.mjs';
import { buildEnvironment, homeFolders, programsToCompare, repositoryRoot, startProgram } from '../port-bench/programs.mjs';
import { AGENT_LANE, SEARCH_WORD, seedHome } from '../port-bench/seed.mjs';
import { stopCore } from '../port-bench/start.mjs';
import { commandLineOf, programProcesses, readProcesses } from '../port-bench/system.mjs';

const AGENTS = 20;
const SAMPLE_MS = 60_000;
const BETWEEN_ACTIONS_MS = 1500;
/** Long enough for the browser and the port to give back what they keep only for a while. */
const QUIET_MS = 3 * 60_000;
const id = (name) => `[data-testid="${name}"]`;
const TASK_WINDOW = id('task-detail-dialog');

if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-actions/port-box-agents.mjs --probe soak');
const { values: options, positionals: [executable, out] } = parseArgs({
  allowPositionals: true, options: { minutes: { type: 'string', default: '120' }, program: { type: 'string', default: 'port' } },
});
const minutes = Number(options.minutes);
if (!(minutes > 0)) throw new Error('--minutes has to be a number above 0');

/** What is in a folder, however deep. One below it can go while it is read, and then it is read again. */
function entriesOf(folder) {
  for (let attempt = 0; fs.existsSync(folder); attempt += 1) {
    try {
      return fs.readdirSync(folder, { withFileTypes: true, recursive: true });
    } catch (error) {
      if (error.code !== 'ENOENT' || attempt === 4) throw error;
    }
  }
  return [];
}

/** Bytes of the files in a folder whose name ends in one of these, however deep. */
function bytesOf(folder, endings) {
  let bytes = 0;
  for (const entry of entriesOf(folder)) {
    if (!entry.isFile() || !endings.some((ending) => entry.name.endsWith(ending))) continue;
    // It can be gone since the list was read.
    bytes += fs.statSync(path.join(entry.parentPath, entry.name), { throwIfNoEntry: false })?.size ?? 0;
  }
  return bytes;
}

function openFilesOf(pid) {
  try {
    return fs.readdirSync(`/proc/${pid}/fd`).length;
  } catch {
    // It ended since the list was read.
    return 0;
  }
}

/** Every number of one moment, by its name. */
function takeSample(running, home) {
  const { program, agents } = programProcesses(readProcesses(), running.root, running.options);
  const values = {};
  const add = (name, value) => { values[name] = (values[name] ?? 0) + value; };
  const browserFolders = new Set();
  for (const entry of program) {
    const commandLine = commandLineOf(entry.pid);
    const kind = kindOfProcess(entry.name, commandLine);
    const browserFolder = /--user-data-dir=([^\s\0]+)/.exec(commandLine)?.[1];
    if (browserFolder) browserFolders.add(browserFolder);
    add(`${kind}: MB`, entry.privateBytes / 1024 / 1024);
    add(`${kind}: threads`, entry.threads);
    add(`${kind}: open files`, openFilesOf(entry.pid));
    add(`${kind}: processes`, 1);
  }
  const { data, project } = homeFolders(home);
  return {
    ...values,
    'processes of agents': agents.length,
    // Every file of it: the browser can store the page's program again and again.
    'files of the browser: MB': [...browserFolders].reduce((sum, folder) => sum + bytesOf(folder, ['']), 0) / 1024 / 1024,
    'databases: MB': bytesOf(data, ['.db', '.db-wal']) / 1024 / 1024,
    'logs: MB': (bytesOf(path.join(data, 'logs'), ['.log']) + bytesOf(path.join(project, '.kangentic', 'logs'), ['.log'])) / 1024 / 1024,
  };
}

/** What the browser counts in the page: its parts, who listens, its heap, and the buffers beside it. The memory of WebAssembly is in none of them. */
async function lookIntoPage(page) {
  const { metrics } = await page.send('Performance.getMetrics');
  const heap = await page.send('Runtime.getHeapUsage');
  const count = (name) => metrics.find((metric) => metric.name === name)?.value ?? 0;
  return {
    'in the page: elements': count('Nodes'),
    'in the page: listeners': count('JSEventListeners'),
    'in the page: heap: MB': heap.usedSize / 1024 / 1024,
    'in the page: beside the heap: MB': (heap.backingStorageSize ?? 0) / 1024 / 1024,
  };
}

/** Runs in the page: the ids a run needs, once the second project is there. */
async function lookAround({ project, other }) {
  const bridge = window.electronAPI;
  const second = await bridge.projects.openByPath(other);
  const first = await bridge.projects.openByPath(project);
  const lanes = Object.fromEntries((await bridge.swimlanes.list(first.id)).map((lane) => [lane.name, lane.id]));
  return { projectId: first.id, otherId: second.id, lanes };
}

/** Runs in the page: one call of the app's own messages, by its name. */
function ask({ group, method, values }) {
  return window.electronAPI[group][method](...values).then((answer) => answer ?? null);
}

async function run(program, home, seeded, { logFile, say, note }) {
  const { modeFile, project, data } = homeFolders(home);
  const other = path.join(data, 'test-projects', 'soak-other');
  fs.mkdirSync(other, { recursive: true });
  const git = (...words) => execFileSync('git', words, { cwd: other, env: buildEnvironment(home), stdio: 'ignore' });
  git('init', '-b', 'main');
  git('config', 'user.name', 'port-bench');
  git('config', 'user.email', 'port-bench@example.invalid');
  git('commit', '--allow-empty', '-m', 'start');
  fs.writeFileSync(modeFile, 'quiet');

  const running = await startProgram(program, home, {
    logFile, environment: { PORT_BENCH_RUN_HOOKS: '1', PORT_BENCH_FLOOD_BYTES: String(5 * 1024 * 1024) },
  });
  const { page } = running;
  const samples = [];
  const failures = new Map();
  try {
    const { screen } = program;
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.send('Performance.enable');
    if (program.kind === 'port') {
      const table = readTable(repositoryRoot);
      await page.send('Runtime.evaluate', { expression: bridgeScript({ ...table, platform: process.platform }, readShapes(repositoryRoot, table)) });
    }
    await page.evaluate(installClock, { holdMs: 0 });
    const { projectId, otherId, lanes } = await page.evaluate(lookAround, { project, other });
    const call = (name, ...values) => {
      const [group, method] = name.split('.');
      return page.evaluate(ask, { group, method, values });
    };
    const moveTo = (taskId, lane) => call('tasks.move', { taskId, targetSwimlaneId: lanes[lane], targetPosition: 0 }, projectId);
    // Both answers of `openByPath` changed what is open. The page itself shows the first project again after this.
    await page.send('Page.reload');
    await sleep(3000);
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    if (program.kind === 'port') {
      const table = readTable(repositoryRoot);
      await page.send('Runtime.evaluate', { expression: bridgeScript({ ...table, platform: process.platform }, readShapes(repositoryRoot, table)) });
    }
    await page.evaluate(installClock, { holdMs: 0 });

    const working = seeded.cards['To Do'].slice(0, AGENTS);
    const resting = seeded.cards.Executing;
    for (const taskId of working) await moveTo(taskId, AGENT_LANE);
    await sleep(10_000);
    fs.writeFileSync(modeFile, 'busy');

    const show = async (projectRow) => {
      await clickOn(page, id(`project-row-${projectRow}`));
      await waitUntilShown(page, { present: [`${id(`project-row-${projectRow}`)}[data-active="true"]`] }, 15_000);
      await sleep(500);
    };
    let turn = 0;
    /** What a day does, one after the other. `turn` picks another card each time. */
    const actions = {
      'pause and resume': async () => {
        const those = [0, 1, 2].map((step) => working[(turn + step) % AGENTS]);
        for (const taskId of those) await call('sessions.suspend', taskId, projectId);
        await sleep(2000);
        for (const taskId of those) await call('sessions.resume', taskId, null, projectId);
      },
      'move away and back': async () => {
        const taskId = working[(turn * 7) % AGENTS];
        await moveTo(taskId, 'Executing');
        await sleep(1500);
        await moveTo(taskId, AGENT_LANE);
      },
      'move a card without an agent': async () => {
        const taskId = resting[turn % resting.length];
        await moveTo(taskId, 'Testing');
        await moveTo(taskId, 'Executing');
      },
      'make and delete a task': async () => {
        const task = await call('tasks.create', { title: `made in turn ${turn}`, description: 'It goes again.', swimlane_id: lanes['To Do'], useWorktree: turn % 4 === 0 });
        await moveTo(task.id, AGENT_LANE);
        await sleep(3000);
        await call('tasks.delete', task.id, projectId);
      },
      tools: async () => {
        await callTools(project, [
          { name: 'kangentic_list_tasks', arguments: {} }, { name: 'kangentic_search_tasks', arguments: { query: SEARCH_WORD } },
          { name: 'kangentic_board_summary', arguments: {} },
        ]);
      },
      search: async () => {
        await findTask({ page, program }, `Executing card ${1 + (turn % 15)}:`);
        await page.press(ESCAPE);
        await waitUntilShown(page, { gone: [screen.searchInput] });
      },
      'a task window': async () => {
        await clickOn(page, screen.cardOf(working[(turn * 3) % AGENTS]));
        await waitUntilShown(page, { present: [TASK_WINDOW] }, 10_000);
        await sleep(2000);
        await clickOn(page, `${TASK_WINDOW} ${id('task-detail-close')}`);
        await waitUntilShown(page, { gone: [TASK_WINDOW] }, 10_000);
      },
      'a flood of output': async () => {
        const sessions = (await call('sessions.list')).filter(({ status }) => status === 'running');
        await page.evaluate((sessionId) => { window.electronAPI.sessions.write(sessionId, 'F'); }, sessions[turn % sessions.length].id);
      },
      'another project and back': async () => {
        await show(otherId);
        await show(projectId);
      },
    };

    const startedAt = Date.now();
    const endsAt = startedAt + minutes * 60_000;
    let nextSample = startedAt;
    const sample = async (phase) => {
      const values = { ...takeSample(running, home), ...await lookIntoPage(page) };
      const taken = { minute: (Date.now() - startedAt) / 60_000, phase, turn, values };
      samples.push(taken);
      note(taken);
      say(`  ${taken.minute.toFixed(0)} min, turn ${turn}: ${Object.entries(values).filter(([name]) => name.endsWith('MB')).map(([name, value]) => `${name.replace(': MB', '')} ${value.toFixed(0)}`).join(', ')} MB, ${values['processes of agents']} processes of agents`);
    };
    while (Date.now() < endsAt) {
      for (const [name, work] of Object.entries(actions)) {
        if (Date.now() >= nextSample) {
          await sample('work');
          nextSample += SAMPLE_MS;
        }
        try {
          await work();
        } catch (error) {
          const why = error.message.split('\n')[0];
          const { count = 0, first = why } = failures.get(name) ?? {};
          failures.set(name, { count: count + 1, first });
          if (count === 0) {
            say(`  ${name}: ${why}`);
            const shot = await page.send('Page.captureScreenshot').catch(() => null);
            if (shot) fs.writeFileSync(path.join(path.dirname(logFile), `failed-${name.replaceAll(' ', '-')}.png`), Buffer.from(shot.data, 'base64'));
          }
          await page.press(ESCAPE);
          // A failed one can leave the other project open, or a window.
          await show(projectId).catch(() => {});
        }
        await sleep(BETWEEN_ACTIONS_MS);
      }
      turn += 1;
    }
    await sample('work');
    fs.writeFileSync(modeFile, 'quiet');
    for (const session of await call('sessions.list')) {
      if (session.status === 'running') await call('sessions.suspend', session.taskId, projectId).catch(() => {});
    }
    await sleep(QUIET_MS);
    await sample('quiet');
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    try {
      if (program.kind === 'port') stopCore(program, home);
    } catch (error) {
      say(`  the core did not end when asked: ${error.message.split('\n')[0]}`);
    }
    await running.stop({ closes: program.kind !== 'port' });
  }
  return { samples, failures: Object.fromEntries(failures) };
}

const programs = programsToCompare(executable, { only: options.program });
const [electron] = programs;
const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-soak-')));
const [home, template, agent] = ['home', 'template', 'mock-agent'].map((name) => path.join(work, name));
const logFile = path.join(out, 'programs.log');
fs.writeFileSync(agent, `#!/bin/sh\nexec '${process.execPath}' '${path.join(repositoryRoot, 'scripts', 'port-bench', 'mock-terminal-agent.js')}' "$@"\n`, { mode: 0o755 });
fs.mkdirSync(home);
console.log('Making the board of 100 tasks');
const seeded = await seedHome(electron, home, logFile, 100, { mostAgents: AGENTS + 10, agent });
fs.cpSync(home, template, { recursive: true });

const report = [];
for (const program of programs.filter(({ isMeasured }) => isMeasured)) {
  console.log(`${program.label}, ${minutes} minutes`);
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  fs.cpSync(template, home, { recursive: true });
  fs.rmSync(path.join(home, 'user-data'), { recursive: true, force: true });
  const file = path.join(out, `${program.kind}.jsonl`);
  const { samples, failures } = await run(program, home, seeded, {
    logFile, say: console.log, note: (sample) => fs.appendFileSync(file, `${JSON.stringify(sample)}\n`),
  });
  report.push(`${program.label}, ${minutes} minutes and ${samples.at(-1).turn} turns:`, '', ...growthTable(samples), '');
  report.push(...Object.entries(failures).map(([name, { count, first }]) => `- ${name} failed ${count} times: ${first}`), '');
  fs.writeFileSync(path.join(out, 'soak.md'), `${report.join('\n')}\n`);
  const logs = path.join(homeFolders(home).project, '.kangentic', 'logs');
  for (const name of fs.existsSync(logs) ? fs.readdirSync(logs) : []) {
    if (name.endsWith('.log')) fs.appendFileSync(path.join(out, `app-${program.kind}.log`), fs.readFileSync(path.join(logs, name)));
  }
}
console.log(`\n${report.join('\n')}`);
