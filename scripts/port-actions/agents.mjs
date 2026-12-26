// The rows that start agents, measured in the test container: node scripts/port-actions/port-box-agents.mjs.
//
//   node scripts/port-actions/agents.mjs <the port's program> <runs> <folder for what it finds> [--only <parts>] [--program port] [--against <build>]
//
// Every agent is the mock one of scripts/port-bench. The container draws without a graphics card and has six
// processors, so a number from here never stands beside one taken outside it. The two programs compare.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from '../port-bench/cdp.mjs';
import { gesturesOn } from '../port-bench/gestures.mjs';
import { droppedShare, format, median, runOrder, summarizeFrames } from '../port-bench/numbers.mjs';
import { BLOCK_COLORS, framesBetween, installProbes, pageNow, startFrameLog, stopFrameLog, waitForBoard } from '../port-bench/page-probes.mjs';
import { homeFolders, programsToCompare, repositoryRoot, startProgram } from '../port-bench/programs.mjs';
import { AGENT_LANE, seedHome } from '../port-bench/seed.mjs';
import { stopCore } from '../port-bench/start.mjs';
import { commandLineOf, displayRefreshRate, programProcesses, readProcesses, startWindow } from '../port-bench/system.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { readShapes } from '../port-spec/shapes.mjs';
import { readTable } from '../port-spec/table.mjs';
import { findTask } from './actions.mjs';
import { buildTable, compareRuns, skippedRows } from './numbers.mjs';
import { clickOn, installClock, timePress, waitUntilShown } from './press.mjs';
import { costParts, watchCost } from './running-cost.mjs';
import { callTools } from './tool-calls.mjs';

if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-actions/port-box-agents.mjs');

const { values: options, positionals } = parseArgs({ allowPositionals: true, options: { only: { type: 'string' }, program: { type: 'string' }, against: { type: 'string' } } });
const [executable, runs, out] = positionals;
const only = options.only?.split(',') ?? null;

const AGENTS = 20;
const MOST_AGENTS = 30;
const SETTLE_MS = 8000;
const COST_MS = 30_000;
const WINDOWS = 6;
const RESIZE_STEPS = 60;
const ASK_MS = 5000;
const TOOLS = ['list_tasks', 'board_summary', 'list_columns'].map((name) => ({ name: `kangentic_${name}`, arguments: {} }));
const FLOOD_BYTES = 40 * 1024 * 1024;
const TASK_WINDOW = '[data-testid="task-detail-dialog"]';

/** Runs in the page: note when the agent's own picture is first on a terminal. */
function watchForPicture() {
  const bench = window.__portBench;
  bench.result = null;
  bench.watch = { look: () => bench.lookFor.block(), resolve: ({ shownAt }) => { bench.result = { shownAt }; } };
}

const readPicture = () => window.__portBench.result;

/** Runs in the page: keep one terminal printing as fast as it is read. An agent that floods leaves the next `F` alone. */
function keepFlooding(sessionId) {
  const flood = () => window.electronAPI.sessions.write(sessionId, 'F');
  flood();
  window.__portActionsFlood = setInterval(flood, 200);
}

function endFlooding() {
  clearInterval(window.__portActionsFlood);
}

/** Runs in the page: how long a small question to the core takes, asked again and again. */
async function askOften(milliseconds) {
  const times = [];
  const until = performance.now() + milliseconds;
  while (performance.now() < until) {
    const askedAt = performance.now();
    await window.electronAPI.sessions.list();
    times.push(performance.now() - askedAt);
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
  return times.sort((left, right) => left - right);
}

/** Runs in the page: a running session of one of these tasks. */
async function sessionOf(taskIds) {
  return (await window.electronAPI.sessions.list()).find(({ taskId, status }) => status === 'running' && taskIds.includes(taskId))?.id ?? null;
}

/** Runs in the page: note when a terminal of the task windows last changed its size on the screen or in its picture. */
function watchSizes({ selector }) {
  const watch = { lastChangeAt: null, sizes: '', isOn: true };
  window.__portActionsSizes = watch;
  const look = (now) => {
    const sizes = [...document.querySelectorAll(selector)].map((canvas) => {
      const box = canvas.getBoundingClientRect();
      return `${canvas.width}x${canvas.height} ${Math.round(box.width)}x${Math.round(box.height)}`;
    }).join(',');
    if (sizes !== watch.sizes) Object.assign(watch, { sizes, lastChangeAt: now });
    if (watch.isOn) requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

function readSizes() {
  const { lastChangeAt, sizes } = window.__portActionsSizes;
  window.__portActionsSizes.isOn = false;
  return { lastChangeAt, sizes };
}

/** Runs in the page: the middle of the first of these that no other window lies over. */
function placeOnTop(selector) {
  for (const element of document.querySelectorAll(selector)) {
    const box = element.getBoundingClientRect();
    const place = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    if (element.contains(document.elementFromPoint(place.x, place.y))) return place;
  }
  return null;
}

/** How many of the mock agents run below the program. */
function agentsOf(running) {
  const { agents } = programProcesses(readProcesses(), running.root, running.options);
  return agents.filter((entry) => commandLineOf(entry.pid).includes('mock-terminal-agent.js') && entry.name.startsWith('node')).length;
}

async function untilAgents(running, count, what) {
  const deadline = performance.now() + 60_000;
  while (agentsOf(running) !== count) {
    if (performance.now() > deadline) throw new Error(`${what}: ${agentsOf(running)} agents run, and ${count} should`);
    await sleep(10);
  }
  return performance.now();
}

/** Pause or resume each of these from its card's menu, one right after the other, as quickly as the page follows. */
async function toggleAll(page, screen, taskIds) {
  let firstPressAt = null;
  for (const taskId of taskIds) {
    await clickOn(page, screen.cardOf(taskId), 'right');
    await waitUntilShown(page, { present: ['[data-testid="context-toggle-session"]'] });
    firstPressAt ??= performance.now();
    await clickOn(page, '[data-testid="context-toggle-session"]');
    await waitUntilShown(page, { gone: ['[data-testid="context-toggle-session"]'] });
  }
  return firstPressAt;
}

async function resize(page, refreshMs) {
  const size = await page.evaluate(() => ({ width: window.innerWidth, height: window.innerHeight, deviceScaleFactor: window.devicePixelRatio }));
  await page.evaluate(startFrameLog);
  await page.evaluate(watchSizes, { selector: `${TASK_WINDOW} canvas` });
  await sleep(300);
  const start = await page.evaluate(pageNow);
  for (let step = 1; step <= RESIZE_STEPS; step += 1) {
    // Smaller and back to a little less than it was, so the last step is a change too.
    const share = step <= RESIZE_STEPS / 2 ? step / (RESIZE_STEPS / 2) : 2 - step / (RESIZE_STEPS / 2);
    await page.send('Emulation.setDeviceMetricsOverride', {
      width: Math.round(size.width - 20 - 400 * share), height: Math.round(size.height - 20 - 200 * share), deviceScaleFactor: size.deviceScaleFactor, mobile: false,
    });
    await sleep(16);
  }
  const end = await page.evaluate(pageNow);
  await sleep(2500);
  await page.evaluate(stopFrameLog);
  const frames = summarizeFrames(await page.evaluate(framesBetween, { start, end }), refreshMs);
  const { lastChangeAt, sizes } = await page.evaluate(readSizes);
  await page.send('Emulation.clearDeviceMetricsOverride');
  await sleep(1000);
  const terminals = sizes === '' ? 0 : sizes.split(',').length;
  // Without these it would look sharp at once.
  if (terminals < WINDOWS) throw new Error(`${terminals} terminals are open in task windows, and ${WINDOWS} should`);
  if (!(lastChangeAt > start)) throw new Error('no terminal changed its size');
  return { frames, sharpMs: lastChangeAt - end, sizes };
}

async function measure(program, home, seeded, { logFile, out, run }) {
  const refreshMs = 1000 / displayRefreshRate();
  const { modeFile } = homeFolders(home);
  fs.writeFileSync(modeFile, 'quiet');
  const running = await startProgram(program, home, { logFile, environment: { PORT_BENCH_RUN_HOOKS: '1', PORT_BENCH_FLOOD_BYTES: String(FLOOD_BYTES) } });
  const { page } = running;
  const { screen } = program;
  const result = { numbers: {}, notes: {}, skipped: {} };
  const openWindow = () => startWindow(() => running.root, running.options);
  const record = (row, name, kind, value, unit) => {
    result.numbers[name] = { kind, row, unit, value };
    console.log(`  ${name}: ${format(value)}`);
  };
  /** One part. When it fails the next ones still run. */
  const part = async (name, work) => {
    if (only && !only.includes(name)) return;
    try {
      await work();
    } catch (error) {
      result.skipped[name] = error.message;
      console.log(`  ${name}: ${error.message}`);
      const shot = await page.send('Page.captureScreenshot').catch(() => null);
      if (shot) fs.writeFileSync(path.join(out, `${run}-${name}.png`), Buffer.from(shot.data, 'base64'));
    }
  };
  const recordCost = async (what) => {
    const cost = await watchCost(running, home, COST_MS);
    result.notes[`${what}: changed files`] = cost.changedFiles;
    result.notes[`${what}: by process`] = cost.parts;
    console.log(costParts(cost.parts).map((line) => `    ${line}`).join('\n'));
    record('idle', `${what}: written in a minute`, 'cost', cost.kilobytesPerMinute, 'KB');
    if (cost.diskKilobytesPerMinute !== undefined) record('idle', `${what}: reached the disk in a minute`, 'cost', cost.diskKilobytesPerMinute, 'KB');
    record('idle', `${what}: writes in a minute`, 'cost', cost.writesPerMinute);
    record('idle', `${what}: wake-ups in a second`, 'cost', cost.wakeUpsPerSecond);
  };

  try {
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installProbes, { terminal: screen.terminal, colors: BLOCK_COLORS, refreshMs });
    await page.evaluate(installClock, { holdMs: 0 });
    if (program.kind === 'port') {
      const table = readTable(repositoryRoot);
      await page.send('Runtime.evaluate', { expression: bridgeScript({ ...table, platform: process.platform }, readShapes(repositoryRoot, table)) });
    }
    await sleep(SETTLE_MS);
    const { dragCard, startAgents, timeFlood, timeKeys } = gesturesOn({ page, screen, refreshMs, openWindow });
    const cards = [...seeded.cards['To Do']].reverse();
    const started = [];
    /** Drag the next card to the column that starts agents, and time from letting go until the terminal is there. */
    const move = async () => {
      const taskId = cards.shift();
      const tabs = await page.evaluate((selector) => document.querySelectorAll(selector).length, screen.terminalTab);
      const time = await timePress(page, 'pointerup', { least: [{ selector: screen.terminalTab, count: tabs + 1 }] }, () => dragCard(taskId, AGENT_LANE));
      started.push(taskId);
      return time;
    };

    await part('idle', () => recordCost('Idle'));
    await part('move-to-agent-alone', async () => {
      await page.evaluate(watchForPicture);
      const time = await move();
      record('move-to-agent', 'Move a card to an agent, alone, until its terminal is there', 'action', time.value);
      const { shownAt } = await page.waitFor(readPicture, undefined, { timeoutMs: 30_000, what: 'the agent\'s picture' });
      record('move-to-agent', 'Move a card to an agent, alone, until the agent\'s picture shows', 'action', shownAt - time.pressedAt);
      await sleep(3000);
    });
    await part('output', async () => {
      if (started.length === 0) await move();
      await sleep(3000);
      const rates = [];
      for (let index = 0; index < 3; index += 1) rates.push((await timeFlood(FLOOD_BYTES)).rate);
      record('output', 'Terminal output on the screen', 'fact', median(rates), 'MB a second');
    });

    await part('start-agents', async () => {
      const more = cards.splice(0, AGENTS - started.length);
      await startAgents(more, AGENTS);
      started.push(...more);
    });
    // Every part from here on needs them all.
    if (started.length < AGENTS) return result;
    await part('key-in-flood', async () => {
      const timed = async (name) => {
        const times = (await timeKeys()).times.sort((left, right) => left - right);
        record('key-in-flood', `A key, ${name}`, 'action', median(times));
        record('key-in-flood', `A key, ${name}, 9 of 10`, 'action', times[Math.floor(times.length * 0.9)]);
      };
      await timed('20 quiet terminals');
      // The one on the screen is the one that started last.
      const flooded = await page.evaluate(sessionOf, started.slice(0, 5));
      if (!flooded) throw new Error('no session runs that could flood');
      await page.evaluate(keepFlooding, flooded);
      await sleep(1000);
      try {
        await timed('a hidden terminal floods');
      } finally {
        await page.evaluate(endFlooding);
        await sleep(3000);
      }
    });
    fs.writeFileSync(modeFile, 'busy');
    await sleep(SETTLE_MS);
    await part('cost-20', () => recordCost('20 agents at work'));
    await part('page-beside-tools', async () => {
      const timed = async (name) => {
        const times = await page.evaluate(askOften, ASK_MS);
        record('page-beside-tools', `A question of the page, ${name}`, 'action', median(times));
        record('page-beside-tools', `A question of the page, ${name}, 99 of 100`, 'action', times[Math.floor(times.length * 0.99)]);
      };
      await timed('20 agents at work');
      let calls = true;
      let failure = null;
      // Heard at once: one that nobody hears ends Node, and leaves the program and its agents running.
      const calling = (async () => {
        while (calls) await callTools(homeFolders(home).project, TOOLS);
      })().catch((error) => { failure = error; });
      try {
        await timed('and 20 callers of tools');
      } finally {
        calls = false;
        await calling;
      }
      if (failure) throw failure;
    });
    await part('move-to-agent-20', async () => {
      const times = [];
      for (let index = 0; index < 3; index += 1) {
        times.push((await move()).value);
        await sleep(3000);
      }
      record('move-to-agent', 'Move a card to an agent, 20 at work, until its terminal is there', 'action', median(times));
    });

    await part('resize', async () => {
      for (const taskId of started.slice(0, WINDOWS)) {
        const open = await page.evaluate((selector) => document.querySelectorAll(selector).length, TASK_WINDOW);
        // From Quick Find, because a window that is open can lie over the card.
        await clickOn(page, await findTask({ page, program }, `To Do card ${seeded.cards['To Do'].indexOf(taskId) + 1}:`));
        await waitUntilShown(page, { least: [{ selector: TASK_WINDOW, count: open + 1 }] }, 10_000);
        await sleep(700);
      }
      const { frames, sharpMs, sizes } = await resize(page, refreshMs);
      result.notes['the six terminals'] = sizes;
      const shot = await page.send('Page.captureScreenshot');
      fs.writeFileSync(path.join(out, `${run}-six-windows.png`), Buffer.from(shot.data, 'base64'));
      record('resize', 'Change the window\'s size with six terminals', 'frames', droppedShare([frames]));
      record('resize', 'Change the window\'s size with six terminals, the longest frame', 'fact', frames.longestGapMs, 'ms');
      record('resize', 'Change the window\'s size with six terminals, until each has its last size', 'action', Math.max(0, sharpMs));
    });
    await part('close-windows', async () => {
      const count = () => page.evaluate((selector) => document.querySelectorAll(selector).length, TASK_WINDOW);
      for (let tries = 0; tries < 2 * WINDOWS && await count() > 0; tries += 1) {
        const place = await page.evaluate(placeOnTop, `${TASK_WINDOW} [data-testid="task-detail-close"]`);
        if (place) await page.click(place);
        await sleep(600);
      }
      if (await count() > 0) throw new Error(`${await count()} task windows stay open`);
    });

    fs.writeFileSync(modeFile, 'quiet');
    await sleep(3000);
    await part('pause-resume', async () => {
      const total = agentsOf(running);
      const those = started.slice(0, AGENTS);
      const pausedFrom = await toggleAll(page, screen, those);
      const pressedMs = performance.now() - pausedFrom;
      record('pause-resume', 'Pause 20 sessions, until every agent has ended', 'action', await untilAgents(running, total - AGENTS, 'pause') - pausedFrom);
      record('pause-resume', 'Pause 20 sessions, the presses alone', 'fact', pressedMs, 'ms');
      await sleep(5000);
      const resumedFrom = await toggleAll(page, screen, those);
      const resumePressedMs = performance.now() - resumedFrom;
      record('pause-resume', 'Resume 20 sessions, until every agent runs', 'action', await untilAgents(running, total, 'resume') - resumedFrom);
      record('pause-resume', 'Resume 20 sessions, the presses alone', 'fact', resumePressedMs, 'ms');
    });
  } finally {
    fs.writeFileSync(modeFile, 'quiet');
    try {
      if (program.kind === 'port') stopCore(program, home);
    } catch (error) {
      console.log(`  the core did not end when asked: ${error.message.split('\n')[0]}`);
    }
    await running.stop({ closes: program.kind !== 'port' });
  }
  return result;
}

const programs = programsToCompare(executable, { against: options.against, only: options.program });
const [electron, ...ports] = programs;
const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-agents-')));
const [home, template, agent] = ['home', 'template', 'mock-agent'].map((name) => path.join(work, name));
const logFile = path.join(out, 'programs.log');
const mock = path.join(repositoryRoot, 'scripts', 'port-bench', 'mock-terminal-agent.js');
fs.writeFileSync(agent, `#!/bin/sh\nexec '${process.execPath}' '${mock}' "$@"\n`, { mode: 0o755 });
fs.mkdirSync(home);
console.log('Making the board of 100 tasks');
const seeded = await seedHome(electron, home, logFile, 100, { mostAgents: MOST_AGENTS, agent });
fs.cpSync(home, template, { recursive: true });

const results = programs.map(() => []);
for (const { round, program: index, warmUp } of runOrder(programs.length, Number(runs))) {
  if (warmUp || !programs[index].isMeasured) continue;
  console.log(`${programs[index].label}, run ${round} of ${runs}`);
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  fs.cpSync(template, home, { recursive: true });
  // The seed ran in Electron, and the port's page begins with an empty browser folder. So both do.
  fs.rmSync(path.join(home, 'user-data'), { recursive: true, force: true });
  try {
    const result = await measure(programs[index], home, seeded, { logFile, out, run: `${programs[index].label.replaceAll(' ', '-')}-${round}` });
    results[index].push(result);
    if (Object.keys(result.skipped).length > 0) process.exitCode = 1;
  } catch (error) {
    process.exitCode = 1;
    results[index].push({ numbers: {}, notes: {}, skipped: { 'the whole run': error.message } });
    console.log(`  the run failed: ${error.message}`);
  }
  const skipped = programs.flatMap((program, at) => skippedRows(program.label, results[at]));
  const table = [
    ...ports.flatMap((port, at) => [`${port.label}:`, '', ...buildTable(compareRuns(results[0], results[at + 1], 1000 / displayRefreshRate())), '']),
    ...(skipped.length > 0 ? ['Not measured:', '', ...skipped] : []),
  ].join('\n');
  fs.writeFileSync(path.join(out, 'table.md'), `${table}\n`);
  fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify(results, null, 2));
}
console.log(`\n${fs.readFileSync(path.join(out, 'table.md'), 'utf8')}`);
