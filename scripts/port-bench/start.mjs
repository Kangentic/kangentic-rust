/**
 * How long a start takes, step by step, for `scripts/port-bench.mjs --start`.
 *
 * Every kind of start has a home folder of its own and takes turns with the others. The program, its core
 * and its page write down when each step was done, and the script reads that afterwards. Until the board
 * shows it only looks for the page now and then, because looking often would slow the start it measures.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { POINTER } from '../port-chromium/ready.mjs';
import { freePort, sleep } from './cdp.mjs';
import {
  isThere, placeOf, readAllCardsAt, readClickAnswer, readClicks, readPageSteps, waitForFirstPaint, watchClicks, watchFirstClick,
} from './page-probes.mjs';
import { buildEnvironment, coreOf, findWaitingWindow, homeFolders, startProgram } from './programs.mjs';
import { startSteps } from './numbers.mjs';
import { startWindow } from './system.mjs';

/** Between two looks for the page. */
const LOOK_FOR_PAGE_MS = 40;
/** The browser saves the code it compiled some time after the page is there. */
const WARM_UP_MS = 12_000;
const STAY_OPEN_MS = 1500;
/** How long `--first-seconds` goes on clicking, and the pause between two clicks. */
const FIRST_SECONDS_MS = 10_000;
const BETWEEN_CLICKS_MS = 250;
const ESCAPE = { key: 'Escape', code: 'Escape', keyCode: 27 };
const STOP_TIMEOUT_MS = 20_000;
/**
 * The core starts the next window 3 s after the last one closed, and that one gives its memory back 5 s later. The run
 * waits for it right after the start, so that no start of another entry has that work beside it.
 */
export const NEXT_WINDOW_MS = 12_000;

const ADD_TASK = '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]';
const NEW_TASK_DIALOG = '[data-testid="new-task-dialog"]';

/**
 * The kinds of start. `needsCore` is one only a program with a core of its own has. One that is `onRequest` runs only when
 * `--cases` names it, because an older build does not know the word for it.
 */
export const START_CASES = [
  { id: 'ready', name: 'the next window waits', needsCore: true, onRequest: true },
  { id: 'running', name: 'the core runs', needsCore: true },
  { id: 'later', name: 'later start' },
  { id: 'first', name: 'first start of a build' },
];

/** The steps, in the order of the table. A program that does not have one leaves its cell empty. */
export const START_STEPS = [
  { id: 'window-runs', name: 'The program runs' },
  { id: 'core-runs', name: 'A new core runs' },
  { id: 'core-databases-open', name: 'The core has its databases open' },
  { id: 'core-found', name: 'The window has its core' },
  { id: 'browser-asked', name: 'The browser is asked for' },
  { id: 'tauri-asked', name: 'The window begins to set itself up' },
  { id: 'tauri-ready', name: 'The window is about to show' },
  { id: 'browser-runs', name: 'The browser has its settings' },
  { id: 'window', name: 'The window is on the screen' },
  { id: 'browser-ready', name: 'The browser is ready' },
  { id: 'page', name: 'The page starts to load' },
  { id: 'loaded', name: 'The page\'s program is loaded' },
  { id: 'program', name: 'The page\'s program is compiled and runs' },
  { id: 'opens', name: 'The page that waited begins' },
  { id: 'paint', name: 'First paint' },
  { id: 'board-read', name: 'The board\'s data is there' },
  { id: 'board', name: 'The board shows' },
  { id: 'click', name: 'A first click has opened a window' },
  { id: 'all-cards', name: 'Every card is there' },
];

/**
 * How long each part takes inside one start. The load of the computer moves a whole start by hundreds of
 * milliseconds, and moves these much less, so two builds are compared by them.
 */
export const START_PARTS = [
  { name: 'The core opens', from: 'core-runs', to: 'core-databases-open' },
  { name: 'The program is loaded', from: 'started', to: 'window-runs' },
  { name: 'The window shows', from: 'window-runs', to: 'window' },
  { name: 'The web view starts', from: 'window-runs', to: 'page' },
  { name: 'The page\'s program loads', from: 'page', to: 'loaded' },
  { name: 'It compiles and starts', from: 'loaded', to: 'program' },
  { name: 'The board\'s data arrives', from: 'program', to: 'board-read' },
  { name: 'The board is drawn', from: 'board-read', to: 'board' },
  { name: 'All after the web view', from: 'page', to: 'board' },
  { name: 'A click is answered', from: 'board', to: 'click' },
];

/** The time of one part in one start, or undefined when the program does not have both steps. */
export function partOfStart(steps, { from, to }) {
  return steps[from] === undefined || steps[to] === undefined ? undefined : steps[to] - steps[from];
}

/** What is measured: each program in each of its cases, and an empty page in the port's window as the floor. */
export function startEntries(programs, caseIds) {
  const cases = START_CASES.filter((one) => (caseIds ? caseIds.includes(one.id) : !one.onRequest));
  const firstPort = programs.find((program) => program.kind === 'port');
  return programs.flatMap((program) => {
    const isPort = program.kind === 'port';
    const own = cases.filter((one) => isPort || !one.needsCore).map((one) => ({ program, case: one, isEmpty: false }));
    // One floor is enough for two builds of the port.
    if (program !== firstPort) return own;
    const empty = { ...program, label: 'Empty page', argumentsFor: () => ['empty'] };
    // It has no core, so two of the cases are the same start.
    const floor = cases.filter((one) => !one.needsCore).map((one) => ({ program: empty, case: one, isEmpty: true }));
    return [...own, ...floor];
  }).map((entry) => ({ ...entry, label: `${entry.program.label}, ${entry.case.name}` }));
}

/** Take away the code a browser compiled in earlier starts, wherever it keeps its folder. */
function forgetCompiledCode(folder) {
  for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const inside = path.join(folder, entry.name);
    if (entry.name === 'Code Cache') fs.rmSync(inside, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
    else if (entry.name !== 'test-projects') forgetCompiledCode(inside);
  }
}

/** Ask the core of a home to end, and wait until it has. It answers for any build. */
export function stopCore(program, home) {
  execFileSync(program.executable, ['stop'], {
    cwd: homeFolders(home).project, env: buildEnvironment(home), stdio: 'ignore', timeout: STOP_TIMEOUT_MS,
  });
}

/**
 * End a program and the core it left running. The window goes first, because one that loses its core starts another, which would
 * hold the home. A core that does not end when asked is ended by force.
 */
export async function stopWithCore(running, home) {
  if (running.program.kind !== 'port') {
    await running.stop();
    return;
  }
  await running.stop({ keepCore: true });
  try {
    stopCore(running.program, home);
  } catch (error) {
    console.log(`  the core did not end when asked: ${error.message.split('\n')[0]}`);
    await running.stop({ closes: false });
  }
}

/**
 * The same program from files nobody ran before, as after an install, with its browser. It counts as another build, so the
 * core of the copy before it, which still runs, has to go. Electron is copied whole, because program and browser are one there.
 */
function freshCopy(program, home, round) {
  const builds = path.join(home, 'builds');
  const folder = path.join(builds, String(round));
  // Each has some 400 MB. The core of the last one still runs, so that one stays.
  if (fs.existsSync(builds)) {
    for (const name of fs.readdirSync(builds).filter((one) => Number(one) < round - 1)) fs.rmSync(path.join(builds, name), { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
  fs.mkdirSync(folder, { recursive: true });
  const executable = path.join(folder, path.basename(program.executable));
  if (!program.kind.startsWith('port')) {
    fs.cpSync(path.dirname(program.executable), folder, { recursive: true });
    return { ...program, executable };
  }
  fs.copyFileSync(program.executable, executable);
  // It says where the browser lies. Without it the copy ends before it shows a page.
  const pointer = path.join(path.dirname(program.executable), POINTER);
  if (fs.existsSync(pointer)) {
    const browser = path.join(folder, 'chromium');
    fs.cpSync(fs.readFileSync(pointer, 'utf8').trim(), browser, { recursive: true });
    fs.writeFileSync(path.join(folder, POINTER), browser);
  }
  // Windows copies the time too, and the program tells builds apart by it.
  fs.utimesSync(executable, new Date(), new Date());
  return { ...program, executable, coreExecutable: executable };
}

/** The first time of each step from `since` on. The core of a later window can note one again. */
export function readMarks(file, since = 0) {
  if (!fs.existsSync(file)) return {};
  const marks = {};
  for (const line of fs.readFileSync(file, 'utf8').split('\n')) {
    const [step, at] = line.split(' ');
    if (at !== undefined && Number(at) >= since) marks[step] ??= Number(at);
  }
  return marks;
}

/** Opens and closes the same window again and again, while everything that waited for the board begins. */
async function clickOn(page) {
  await page.evaluate(watchClicks, { answer: NEW_TASK_DIALOG });
  const until = Date.now() + FIRST_SECONDS_MS;
  const isOpen = () => page.evaluate(isThere, { selector: NEW_TASK_DIALOG });
  while (Date.now() < until) {
    await page.press(ESCAPE);
    for (let look = 0; look < 40 && await isOpen(); look += 1) await sleep(25);
    await sleep(BETWEEN_CLICKS_MS);
    const button = await page.evaluate(placeOf, { selector: ADD_TASK });
    if (!button) continue;
    await page.click(button);
    await sleep(BETWEEN_CLICKS_MS);
  }
  return page.evaluate(readClicks);
}

/**
 * What a start needs that finds a window waiting. That window has the environment of the core, which has that of the first
 * start. So all starts of the home share one port and one file for the steps.
 */
async function forNextWindow(entry, home, warmUp) {
  if (warmUp) {
    entry.next = { port: await freePort(), marksFile: path.join(home, 'marks-ready.txt') };
    return { port: entry.next.port };
  }
  const waiting = findWaitingWindow(entry.program, entry.next.core);
  if (!waiting) throw new Error(`${entry.label}: no window waits for this start`);
  return { port: entry.next.port, waiting };
}

/** One start of one entry. `entry.now` keeps the program that ran last, whose core may still be there. */
export async function measureStart(entry, home, { count, round, warmUp, logFile, firstSeconds = false }) {
  const { program, isEmpty } = entry;
  const isPort = program.kind === 'port';
  let starts = program;
  if (entry.case.id === 'first') {
    starts = freshCopy(program, home, round);
    if (!warmUp) forgetCompiledCode(home);
  } else if (entry.case.id === 'later' && isPort && !isEmpty && !warmUp) {
    stopCore(program, home);
  }
  entry.now = starts;
  const isReady = entry.case.id === 'ready';
  const next = isReady ? await forNextWindow(entry, home, warmUp) : {};
  if (isReady) starts = { ...starts, argumentsFor: () => ['--like-a-person'] };
  const marksFile = isReady ? entry.next.marksFile : path.join(home, `marks-${round}.txt`);

  let running = null;
  const end = startWindow(() => running?.root ?? null, { agentHosts: [], coreExecutable: null });
  running = await startProgram(starts, home, {
    logFile, environment: { KANGENTIC_START_MARKS: marksFile }, lookForPageMs: LOOK_FOR_PAGE_MS, ...next,
  });
  try {
    const { page } = running;
    let shown;
    if (isEmpty) {
      shown = await page.evaluateWhenReady(waitForFirstPaint, undefined);
    } else {
      shown = await page.evaluateWhenReady(watchFirstClick, {
        card: program.screen.card, count, button: ADD_TASK, answer: NEW_TASK_DIALOG,
      });
      await page.click(shown.button);
      shown.click = await page.waitFor(readClickAnswer, undefined, { what: 'the answer to the first click', everyMs: 20 });
      shown['all-cards'] = await page.waitFor(readAllCardsAt, undefined, { what: 'every card', everyMs: 20 });
    }
    shown.window = running.windowShownAt;
    const { outsidePercent } = end();
    if (isReady && warmUp) entry.next.core = coreOf(running);
    const marks = readMarks(marksFile, running.spawnedAt);
    // A core that died, or a debug build, whose core has another name and is ended with its window.
    if (entry.case.id === 'running' && !warmUp && marks['core-runs'] !== undefined) {
      throw new Error(`${entry.label}: this start made a new core. Measure a release build.`);
    }
    if (isReady && !warmUp && marks['window-opens'] === undefined) {
      throw new Error(`${entry.label}: the start opened a window of its own`);
    }
    const steps = startSteps({
      spawnedAt: running.spawnedAt, marks, page: await page.evaluate(readPageSteps), shown,
    });
    // What the window did while it waited is no part of this start.
    for (const step of Object.keys(steps)) if (steps[step] < 0) delete steps[step];
    const tookForeground = running.tookForeground();
    running.sendToBack();
    const clicks = firstSeconds && !isEmpty && !warmUp ? await clickOn(page) : null;
    await sleep(warmUp ? WARM_UP_MS : STAY_OPEN_MS);
    return { steps, outsidePercent, tookForeground, clicks, waited: next.waiting && { megabytes: next.waiting.megabytes, askedMegabytes: next.waiting.askedMegabytes } };
  } finally {
    await running.stop({ keepCore: true, closes: !isEmpty });
  }
}
