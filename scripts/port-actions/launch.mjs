// How long tasks, Command Terminals and worktrees take to start. In the test container only:
// node scripts/port-actions/port-box-agents.mjs --probe launch.
//
//   node scripts/port-actions/launch.mjs <the port's program> <runs> <folder for what it finds> [--only a,b] [--program port] [--hold 100] [--against <build>] [--slow-origin 1000] [--profile]
//
// Every start is taken apart. `git`, the shell and the agent are `stand-in.rs`, which notes when each of them ran, so
// what is left of a start is the app's own time. With --profile it also writes what the page's thread did in each start
// (profile.txt), which costs time itself: for leads, never for a number. Build the page with `screens --names` for that.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from '../port-bench/cdp.mjs';
import { gesturesOn } from '../port-bench/gestures.mjs';
import { format, median, runOrder } from '../port-bench/numbers.mjs';
import { waitForBoard } from '../port-bench/page-probes.mjs';
import { homeFolders, programsToCompare, repositoryRoot, startProgram } from '../port-bench/programs.mjs';
import { stopCore } from '../port-bench/start.mjs';
import { displayRefreshRate } from '../port-bench/system.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import { bridgeScript } from '../port-spec/page-bridge.mjs';
import { readShapes } from '../port-spec/shapes.mjs';
import { readTable } from '../port-spec/table.mjs';
import { partsOf, readCalls, storyOf } from './launch-calls.mjs';
import { clockGap, installLaunchClock, MARKS, timeLaunch } from './launch-page.mjs';
import { addWorktreeScript, LANES, seedLaunch, slowOrigin } from './launch-seed.mjs';
import { launchTable } from './launch-table.mjs';
import { clickOn, findPlace, installClock, waitUntilShown } from './press.mjs';
import { followPage } from './profile.mjs';

if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-actions/port-box-agents.mjs --probe launch');

const MOST_AGENTS = 200;
const TOGETHER = 20;
const SETTLE_MS = 8000;
/** The app asks origin again only this long after the last time (`fetch_throttle.rs`). */
const FETCH_AGAIN_MS = 32_000;
/** A person carries a card for about a second. In steps of one frame each. */
const SLOW_DRAG_STEPS = 60;
/** Work after a start, such as the status of its worktree, belongs to no later start. */
const QUIET_MS = 2500;
/** What installs something: slow in a new worktree, and quick in one that has it. `sleep` is a stand-in too. */
const SCRIPT = '[ -f setup-done ] || { sleep 1; touch setup-done; }';
/** The stand-in of the agent has become the mock agent, and that one has drawn. */
const AGENT_IS_UP_MS = 4000;

const id = (name) => `[data-testid="${name}"]`;
const PANEL = id('command-terminal-panel');
const WINDOW = id('command-terminal-window');
const TASK_WINDOW = id('task-detail-dialog');
const TOGGLE = id('context-toggle-session');
const DIALOG = id('new-task-dialog');
const PANEL_KEY = { key: 'P', code: 'KeyP', keyCode: 80, modifiers: 2 | 8 };

const { values: options, positionals } = parseArgs({
  allowPositionals: true,
  options: { only: { type: 'string' }, program: { type: 'string' }, hold: { type: 'string', default: '0' }, against: { type: 'string' }, 'slow-origin': { type: 'string' }, profile: { type: 'boolean' } },
});
const [executable, runs, out] = positionals;
// An origin that answers late would show in every other row, so its row comes alone.
const only = options['slow-origin'] ? ['slow-origin'] : options.only?.split(',') ?? null;

/** Runs in the page: set the tabs apart that are there now, so the next one can be found. */
function markTabs(selector) {
  for (const tab of document.querySelectorAll(selector)) tab.setAttribute('data-launch-old', '');
}

/** Runs in the page: move tasks through the app's own messages, all at once. Gives the page's time of the call. */
function moveAll({ taskIds, lane }) {
  const at = performance.timeOrigin + performance.now();
  window.__portMoves = Promise.allSettled(taskIds.map((taskId) => window.electronAPI.tasks.move({ taskId, targetSwimlaneId: lane, targetPosition: 0 })));
  return at;
}

async function measure(program, home, seeded, { logFile, out, run, tools, withScript }) {
  const refreshMs = 1000 / displayRefreshRate();
  const { modeFile } = homeFolders(home);
  const callsFile = path.join(tools, 'calls.log');
  fs.writeFileSync(modeFile, 'quiet');
  const result = { rows: [], skipped: {}, stories: {} };
  const running = await startProgram(program, home, {
    logFile, environment: { PORT_BENCH_RUN_HOOKS: '1', PATH: `${tools}:${process.env.PATH}`, SHELL: path.join(tools, 'bash') },
  });
  const { page } = running;
  const { screen } = program;
  const callsSince = (offset) => readCalls(callsFile, offset);
  const here = () => callsSince(0).end;
  /** Wait until the app would ask origin again, and no longer. */
  const untilFetchAgain = async () => {
    const last = callsSince(0).events.findLast(({ event, program: who, args }) => who === 'git' && event === 'end' && args[0] === 'fetch');
    if (last) await sleep(Math.max(0, last.at + FETCH_AGAIN_MS - Date.now()));
  };

  /** Wait until the app has started nothing for a while, and nothing it started still runs. */
  const untilQuiet = async (longest = 30_000) => {
    const deadline = performance.now() + longest;
    let offset = here();
    let since = performance.now();
    while (performance.now() - since < QUIET_MS) {
      if (performance.now() > deadline) return;
      await sleep(100);
      const now = here();
      if (now !== offset) [offset, since] = [now, performance.now()];
    }
  };

  /** One start: press, wait for each sign, and take it apart. `ends` names the sign that ends it. */
  const start = async (name, { ends, first, ...how }) => {
    await untilQuiet();
    const offset = here();
    const following = options.profile ? await followPage(page) : null;
    const { pressedAt, pagePressedAt, seen } = await timeLaunch(page, how);
    await sleep(300);
    const { events } = callsSince(offset);
    const parts = partsOf(events, pressedAt, seen[ends]);
    result.rows.push({ name, first: seen[first], signs: seen, ...parts });
    result.stories[name] ??= storyOf(events, pressedAt, seen);
    if (following) {
      following.mark(name, { pressedAt: pagePressedAt, shownAt: pagePressedAt + seen[ends] });
      const [found] = await following.end();
      const steps = [
        ...storyOf(events, pressedAt, seen).map((line) => ({ at: Number.parseFloat(line), line })),
        ...found.calls.map((call) => ({ at: call.sentAfter, line: `${call.sentAfter} +${call.tookMs} asks ${call.name}` })),
        ...found.stretches.map((stretch) => ({ at: stretch.from, line: `${format(stretch.from)} +${format(stretch.for)} BUSY ${stretch.own.map((one) => `${one.name} ${one.milliseconds}`).join(', ')}\n          in ${stretch.whole.map((one) => `${one.name} ${one.milliseconds}`).join(' | ')}` })),
      ].sort((left, right) => left.at - right.at);
      fs.appendFileSync(path.join(out, 'profile.txt'), `\n${program.label}. ${name}\n${steps.map(({ line }) => `  ${line}`).join('\n')}\n`);
    }
    console.log(`  ${name}: ${Object.entries({ first: seen[first], ...parts }).map(([key, value]) => `${key} ${format(value)}`).join(', ')}`);
  };

  const part = async (name, work) => {
    if (only && !only.includes(name)) return;
    try {
      await work();
    } catch (error) {
      result.skipped[name] = error.message;
      console.log(`  ${name}: ${error.message}`);
      const shot = await page.send('Page.captureScreenshot').catch(() => null);
      if (shot) fs.writeFileSync(path.join(out, `${program.label.replaceAll(' ', '-')}-${run}-${name}.png`), Buffer.from(shot.data, 'base64'));
    }
  };

  try {
    await page.evaluateWhenReady(waitForBoard, { card: screen.card, count: seeded.count, timeoutMs: 60_000 }, 90_000);
    await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
    await page.evaluate(installClock, { holdMs: 0 });
    await page.evaluate(installLaunchClock, { marks: MARKS, refreshMs, holdMs: Number(options.hold) });
    if (program.kind === 'port') {
      const table = readTable(repositoryRoot);
      await page.send('Runtime.evaluate', { expression: bridgeScript({ ...table, platform: process.platform }, readShapes(repositoryRoot, table)) });
    }
    await sleep(SETTLE_MS);
    const { dragCard } = gesturesOn({ page, screen, refreshMs, openWindow: null });
    const cards = { plain: [...seeded.cards.plain].reverse(), tree: [...seeded.cards.tree].reverse() };
    const started = [];

    /** The terminal of a task shows in the panel once its tab is chosen, as a person who waits for it would do. */
    const chooseNewTab = async () => {
      const place = await page.waitFor((selector) => {
        const tab = [...document.querySelectorAll(selector)].find((one) => !one.hasAttribute('data-launch-old'));
        tab?.scrollIntoView({ block: 'nearest', inline: 'center' });
        const box = tab?.getBoundingClientRect();
        return box ? { x: box.x + box.width / 2, y: box.y + box.height / 2 } : null;
      }, screen.terminalTab, { timeoutMs: 60_000, what: 'the tab of the new agent' });
      await page.click(place);
    };
    const agentSigns = {
      tab: { present: [`${screen.terminalTab}:not([data-launch-old])`] },
      shell: { mark: 'shell', within: screen.terminal, isExtra: true },
      agent: { mark: 'agent', within: screen.terminal },
    };
    const startAgent = async (name, press, signs = {}) => {
      await page.evaluate(markTabs, screen.terminalTab);
      await start(name, { event: 'pointerup', ends: 'agent', first: Object.keys({ ...signs, ...agentSigns })[0], signs: { ...signs, ...agentSigns }, press, meanwhile: chooseNewTab });
    };
    const moveToAgent = async (name, kind, steps = 12) => {
      const taskId = cards[kind].shift();
      await findPlace(page, screen.cardOf(taskId));
      await startAgent(name, () => dragCard(taskId, LANES.agents, steps), { dropped: { present: [screen.cardInLane(taskId, LANES.agents)], gone: [screen.dragging] } });
      started.push(taskId);
      return taskId;
    };
    const toggle = async (taskId) => {
      await clickOn(page, screen.cardOf(taskId), 'right');
      await waitUntilShown(page, { present: [TOGGLE] });
      await clickOn(page, TOGGLE);
      await waitUntilShown(page, { gone: [TOGGLE] });
    };
    /** The same move for many tasks at once, from the page's own message, because nobody drags twenty cards at once. */
    const moveTogether = async (name, kind) => {
      const taskIds = cards[kind].splice(0, TOGETHER);
      await untilQuiet();
      const offset = here();
      const movedAt = await page.evaluate(moveAll, { taskIds, lane: seeded.lanes[LANES.agents] });
      const drawn = () => callsSince(offset).events.filter(({ program: who, event }) => who === 'claude' && event === 'drew');
      const deadline = performance.now() + 120_000;
      while (drawn().length < TOGETHER) {
        if (performance.now() > deadline) throw new Error(`${drawn().length} of ${TOGETHER} agents started`);
        await sleep(50);
      }
      const from = movedAt - await clockGap(page);
      const times = drawn().map(({ at }) => at - from).sort((left, right) => left - right);
      const { events } = callsSince(offset);
      const parts = partsOf(events, from, times.at(-1), { isMany: true });
      result.rows.push({ name: `${name}, until the last`, signs: {}, ...parts });
      result.rows.push({ name: `${name}, until the first`, signs: {}, whole: times[0] });
      result.stories[name] = storyOf(events, from, {});
      console.log(`  ${name}: first ${format(times[0])}, middle ${format(median(times))}, last ${format(times.at(-1))}, git ${parts.git}`);
      started.push(...taskIds);
    };
    const commandSigns = (count) => ({
      window: { least: [{ selector: WINDOW, count }] },
      shell: { mark: 'shell', within: WINDOW, isExtra: true },
      agent: { mark: 'agent', within: WINDOW },
    });
    const click = (selector) => async () => page.click(await findPlace(page, selector));
    const addTerminal = async (name) => {
      const count = await page.evaluate((selector) => document.querySelectorAll(selector).length, WINDOW);
      await start(name, { event: 'pointerdown', ends: 'agent', first: 'window', signs: commandSigns(count + 1), press: click(id('command-terminal-new')) });
    };
    const openPanel = (name, signs, ends) => start(name, { event: 'keydown', ends, first: 'panel', signs: { panel: { present: [PANEL] }, ...signs }, press: () => page.press(PANEL_KEY) });
    const closePanel = async () => {
      await page.press(PANEL_KEY);
      await waitUntilShown(page, { gone: [PANEL] });
      await sleep(500);
    };

    if (withScript) {
      await part('worktree-script', async () => {
        await moveToAgent('A card to an agent, new worktree with a script', 'tree');
      });
      await part('worktree-spare', async () => {
        for (let index = 0; index < 3; index += 1) {
          // The spare is made after the start that used the last one.
          await sleep(6000);
          await untilQuiet();
          await moveToAgent('A card to an agent, a spare worktree', 'tree');
        }
      });
      return result;
    }

    await part('command-terminal', async () => {
      await openPanel('Command Terminal: open the panel, the first', {}, 'panel');
      await start('Command Terminal: its first terminal', {
        event: 'pointerdown', ends: 'agent', first: 'window', signs: commandSigns(1), press: click(id('command-terminal-start-new')),
      });
      for (let index = 0; index < 2; index += 1) await addTerminal('Command Terminal: Add terminal');
      await sleep(AGENT_IS_UP_MS);
      await closePanel();
      for (let index = 0; index < 3; index += 1) {
        await openPanel('Command Terminal: open the panel again, until its terminals show', { picture: { mark: 'picture', within: WINDOW } }, 'picture');
        await closePanel();
      }
    });
    await part('create-task', async () => {
      if (await page.evaluate((selector) => document.querySelector(selector) !== null, PANEL)) await closePanel();
      for (let index = 0; index < 5; index += 1) {
        await clickOn(page, '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
        await page.click(await findPlace(page, `${DIALOG} input[placeholder="Task title"]`));
        const title = `made here ${run} ${index}`;
        await page.send('Input.insertText', { text: title });
        await sleep(300);
        await start('Create a task, until its card shows', {
          event: 'pointerdown', ends: 'card', first: 'card',
          signs: { card: { text: [{ selector: '[data-swimlane-name="To Do"] [data-task-id]', has: title }] }, closed: { gone: [DIALOG], isExtra: true } },
          press: click(`${DIALOG} button[type="submit"]`),
        });
        await waitUntilShown(page, { gone: [DIALOG] });
      }
    });
    await part('no-worktree', async () => {
      await moveToAgent('A card to an agent, no worktree, the first', 'plain');
      for (let index = 0; index < 3; index += 1) await moveToAgent('A card to an agent, no worktree', 'plain');
    });
    await part('open-running', async () => {
      await sleep(AGENT_IS_UP_MS);
      const those = started.slice(0, 2);
      for (const round of ['the first', 'again']) {
        for (const taskId of those) {
          await start(`Open a running task, ${round}`, {
            event: 'pointerdown', ends: 'picture', first: 'window',
            signs: { window: { present: [TASK_WINDOW] }, picture: { mark: 'picture', within: TASK_WINDOW } },
            press: click(screen.cardOf(taskId)),
          });
          await clickOn(page, `${TASK_WINDOW} ${id('task-detail-close')}`);
          await waitUntilShown(page, { gone: [TASK_WINDOW] });
          await sleep(500);
        }
      }
    });
    await part('resume', async () => {
      const [taskId] = started;
      for (let index = 0; index < 3; index += 1) {
        await sleep(AGENT_IS_UP_MS);
        await toggle(taskId);
        await sleep(3000);
        await clickOn(page, screen.cardOf(taskId), 'right');
        await waitUntilShown(page, { present: [TOGGLE] });
        await startAgent('Resume a session', click(TOGGLE));
      }
    });
    await part('own-session', async () => {
      for (const taskId of started.slice(1, 4)) {
        await startAgent('A card to a column with a session of its own', () => dragCard(taskId, LANES.ownSession, 12));
      }
    });
    await part('worktree', async () => {
      for (let index = 0; index < 3; index += 1) {
        await untilFetchAgain();
        await moveToAgent('A card to an agent, new worktree, after a fetch', 'tree');
        await moveToAgent('A card to an agent, new worktree, fetched just before', 'tree');
      }
    });
    // A usual run has an origin that answers at once.
    if (options['slow-origin']) await part('slow-origin', async () => {
      for (let index = 0; index < 5; index += 1) {
        await untilFetchAgain();
        await moveToAgent(`A card to an agent, new worktree, origin answers after ${options['slow-origin']} ms`, 'tree', SLOW_DRAG_STEPS);
      }
    });
    await part('together', () => moveTogether('20 cards to agents at once, no worktree', 'plain'));
    await part('worktree-together', async () => {
      await untilFetchAgain();
      await moveTogether('20 cards to agents at once, new worktrees', 'tree');
    });
    await part('at-20', async () => {
      if (started.length < TOGETHER) await moveTogether('20 cards to agents at once, no worktree', 'plain');
      fs.writeFileSync(modeFile, 'busy');
      await sleep(SETTLE_MS);
      for (let index = 0; index < 3; index += 1) await moveToAgent('A card to an agent, no worktree, the others at work', 'plain');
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

/** What standing in front of git costs each call, in ms. It counts as git's time. */
function costOfStandIn(tools) {
  const time = (command) => {
    const times = Array.from({ length: 50 }, () => {
      const startedAt = performance.now();
      execFileSync(command, ['--version'], { stdio: 'ignore', env: { PATH: process.env.PATH } });
      return performance.now() - startedAt;
    });
    return median(times);
  };
  return time(path.join(tools, 'git')) - time('git');
}

const programs = programsToCompare(executable, { against: options.against, only: options.program });
const measured = programs.filter(({ isMeasured }) => isMeasured);
const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'port-launch-')));
const [home, template, tools] = ['home', 'template', 'tools'].map((name) => path.join(work, name));
for (const folder of [home, tools]) fs.mkdirSync(folder);
const standIn = path.join(work, 'stand-in');
execFileSync('rustc', ['--edition', '2024', '-O', '-o', standIn, path.join(repositoryRoot, 'scripts', 'port-actions', 'stand-in.rs')], { stdio: 'inherit' });
for (const name of ['git', 'bash', 'claude', 'sleep']) fs.copyFileSync(standIn, path.join(tools, name));
fs.writeFileSync(path.join(tools, 'agent.conf'), `${process.execPath}\n${path.join(repositoryRoot, 'scripts', 'port-bench', 'mock-terminal-agent.js')}\n`);
const cost = costOfStandIn(tools);
console.log(`The stand-in adds ${format(cost)} ms to each git`);

const logFile = path.join(out, 'programs.log');
console.log('Making a repository of 3,400 files and the board');
const seeded = await seedLaunch(programs[0], home, logFile, { agent: path.join(tools, 'claude'), mostAgents: MOST_AGENTS });
fs.cpSync(home, template, { recursive: true, verbatimSymlinks: true });

const isScripted = (part) => ['worktree-script', 'worktree-spare'].includes(part);
const kinds = [false, true].filter((withScript) => !only || only.some((part) => isScripted(part) === withScript));
const results = measured.map(({ label }) => ({ label, runs: [] }));
for (const { round, program: index, warmUp } of runOrder(measured.length, Number(runs))) {
  if (warmUp) continue;
  for (const withScript of kinds) {
    console.log(`${measured[index].label}, run ${round} of ${runs}${withScript ? ', with a Post-Worktree Script' : ''}`);
    fs.rmSync(home, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    fs.cpSync(template, home, { recursive: true, verbatimSymlinks: true });
    // The seed ran in Electron, and the port's page begins with an empty browser folder. So both do.
    fs.rmSync(path.join(home, 'user-data'), { recursive: true, force: true });
    fs.rmSync(path.join(tools, 'calls.log'), { force: true });
    if (withScript) addWorktreeScript(home, SCRIPT);
    if (options['slow-origin']) slowOrigin(home, Number(options['slow-origin']));
    try {
      const result = await measure(measured[index], home, seeded, { logFile, out, run: round, tools, withScript });
      results[index].runs.push(result);
      if (Object.keys(result.skipped).length > 0) process.exitCode = 1;
    } catch (error) {
      process.exitCode = 1;
      results[index].runs.push({ rows: [], stories: {}, skipped: { 'the whole run': error.message } });
      console.log(`  the run failed: ${error.message}`);
    }
    const called = `${measured[index].label.replaceAll(' ', '-')}-${round}${withScript ? '-script' : ''}.log`;
    if (fs.existsSync(path.join(tools, 'calls.log'))) fs.copyFileSync(path.join(tools, 'calls.log'), path.join(out, `calls-${called}`));
    // The port writes its steps there. Electron's are in programs.log.
    const logs = path.join(homeFolders(home).project, '.kangentic', 'logs');
    for (const name of fs.existsSync(logs) ? fs.readdirSync(logs) : []) {
      if (name.endsWith('.log')) fs.appendFileSync(path.join(out, `app-${called}`), fs.readFileSync(path.join(logs, name)));
    }
    fs.writeFileSync(path.join(out, 'launch.json'), JSON.stringify({ standInMs: cost, results }, null, 2));
    fs.writeFileSync(path.join(out, 'launch.md'), `${launchTable(results).join('\n')}\n`);
  }
}
console.log(`\n${fs.readFileSync(path.join(out, 'launch.md'), 'utf8')}`);
