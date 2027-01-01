/**
 * Checks what `/preview` promises, with real previews of this worktree. Windows only, because it asks Windows which
 * window is minimized and which one has the keyboard.
 *
 *   node crates/app/drive/preview-check.mjs [the part to check: board, edits, fresh, beside, ends, merges or electron]
 *
 * A preview can open with the program from before a change. Then it is restarted once, which builds the new one. After a change of what
 * holds a preview together that is not enough, and the first run stops with `A restart is needed`. The next run starts with the new program.
 *
 * It needs a worktree in which no preview runs. The first run builds the page, which takes minutes. Later ones take
 * about a minute a part. `merges` builds a clone of its own, which takes half an hour or more. It is a script because the window's page is reached with the browser's debugging protocol, for which
 * `scripts/port-bench/cdp.mjs` has the client. It ends no process: every preview is asked to stop.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { attachToPage, freePort, sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { watchFront } from '../../../scripts/port-bench/front-watch.mjs';
import { DRIVEN_PORT } from '../../../scripts/port-bench/programs.mjs';
import { colorsInTheMiddle, minimizeWindows, placeWindow, readProcesses, restoreWithoutFocus, sendToWindow, sendWindowsToBack, titleOf, windowStatesOf } from '../../../scripts/port-bench/system.mjs';
import { testProjectName } from '../../../scripts/port-bench/test-project.mjs';
// The original's own, which the app of a task reads and writes.
import exitRecords from '../../../scripts/preview-exit-record.js';

const checkout = path.resolve(fileURLToPath(new URL('../../..', import.meta.url)));
/** The command that people and agents type. The program in the build folder would keep Cargo from writing it anew while it waits. */
const commandOf = (folder) => path.join(folder, 'scripts', 'port-preview.mjs');
const ownOf = (folder) => path.join(folder, '.kangentic');
/** Where a preview was opened. What still runs there after a failure is asked to end. */
const used = new Set([checkout]);
/** Building the page for the first time. It can wait 10 minutes for memory, twice, and for the page of another worktree. */
const FIRST_PAGE_MS = 40 * 60_000;
const TITLE = 'This card outlives a restart';
const parts = { board: checkBoard, edits: checkEdits, fresh: checkFresh, beside: checkBeside, ends: checkEnds, merges: checkMerges, electron: checkElectron };

const started = performance.now();
/** From before the first window, so that it knows what was in front until then. */
const front = await watchFront();
const say = (text) => {
  console.log(`${((performance.now() - started) / 1000).toFixed(1).padStart(6)} s  ${text}`);
  front.step(text);
};

/** Runs the command to its end. */
const run = (...words) => runIn(checkout, ...words);
const runIn = (folder, ...words) => runFrom(process.execPath, [commandOf(folder), ...words], folder);

function runFrom(file, words, folder = checkout) {
  const child = spawn(file, words, { cwd: folder });
  let output = '';
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (text) => { output += text; });
  return new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('close', (code) => resolve({ code, output }));
  });
}

const worded = (output, name) => new RegExp(`^\\[preview\\] +${name}: +(.+)$`, 'm').exec(output)?.[1].trim();
const isAlive = (pid) => readProcesses().some((entry) => entry.pid === pid);
/** A worktree that never had a preview has no such folder. */
const protocolFiles = (folder = checkout) => (fs.existsSync(ownOf(folder)) ? fs.readdirSync(ownOf(folder)) : []).filter((name) => name.startsWith('preview-'));

async function until(what, isTrue, timeoutMs = 15_000) {
  const end = Date.now() + timeoutMs;
  while (!isTrue()) {
    if (Date.now() > end) throw new Error(`waited ${timeoutMs} ms for ${what}`);
    await sleep(100);
  }
}

/** Opens a preview and answers once its page is there. */
const open = (...words) => openIn(checkout, ...words);

async function openIn(folder, ...words) {
  used.add(folder);
  const debugging = await freePort();
  const asked = performance.now();
  const browser = `${DRIVEN_PORT}=${debugging}`;
  const { code, output } = await runIn(folder, '--env', browser, ...words);
  assert.equal(code, 0, output);
  const preview = {
    folder,
    debugging,
    output,
    port: Number(worded(output, 'Port')),
    pid: Number(worded(output, 'PID')),
    log: worded(output, 'Log'),
  };
  assert.ok(preview.port >= 5174 && preview.port <= 5273, output);
  assert.ok(isAlive(preview.pid), 'its process runs');
  say(`the command came back after ${Math.round(performance.now() - asked)} ms, with port ${preview.port}`);
  // As it says, because that one runs from a copy. One from the build folder would keep Cargo from writing there.
  const watch = worded(output, 'Watch')?.match(/^(?:"([^"]+)"|(\S+)) (.+)$/);
  assert.ok(watch || words.includes('--no-watch'), output);
  preview.watcher = watch ? runFrom(watch[1] ?? watch[2], watch[3].split(' '), folder) : runIn(folder, '--wait', `--port=${preview.port}`);
  await attach(preview);
  say(`its window has a page ${Math.round(performance.now() - asked)} ms after the command`);
  return preview;
}

async function attach(preview) {
  preview.page = await attachToPage(preview.debugging, { timeoutMs: FIRST_PAGE_MS, everyMs: 100, isAlive: () => isAlive(preview.pid) })
    .catch((error) => {
      throw new Error(`${error.message}. The log:\n${fs.readFileSync(preview.log, 'utf8').slice(-3000)}`);
    });
  preview.window = Number([...fs.readFileSync(preview.log, 'utf8').matchAll(/The window is process (\d+)/g)].at(-1)[1]);
}

/** Not now and not at any moment since it was opened. A failure says which window came to the front, when, and which one was there before. */
async function hasNoKeyboard(preview, what) {
  const taken = await front.changesTo(({ pid }) => pid === preview.window);
  if (taken.length > 0) assert.fail(`${what}. Who had the front:\n${await front.story(taken[0].at - 60_000)}`);
}

/** The page is there a moment before its window is shown. Once more later, because a window can come to the front after that. */
async function isOutOfTheWay(preview, when) {
  await until('the window to be on the taskbar', () => windowStatesOf(preview.window).some((window) => window.isVisible && window.hasTitle));
  for (let look = 0; look < 3; look += 1) {
    const shown = windowStatesOf(preview.window).filter((window) => window.isVisible && window.hasTitle);
    assert.ok(shown.length > 0, `${when}: the window is on the taskbar`);
    assert.ok(shown.length > 0 && shown.every((window) => window.isMinimized), `${when}: the window is minimized`);
    await hasNoKeyboard(preview, `${when}: the window does not have the keyboard`);
    await sleep(500);
  }
  const width = await preview.page.evaluate(() => innerWidth);
  assert.ok(width >= 900, `${when}: the page keeps its size, and has a width of ${width}`);
  say(`${when} the window is minimized and does not have the keyboard`);
}

/** Says which task a worktree is of, as `/preview` does, for as long as `work` takes. What stood there before stands there again after it. */
async function ofTask(folder, task, work) {
  const file = path.join(ownOf(folder), 'task-of-preview.json');
  const before = fs.existsSync(file) ? fs.readFileSync(file) : null;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  try {
    fs.writeFileSync(file, JSON.stringify(task));
    await work();
  } finally {
    if (before) fs.writeFileSync(file, before);
    else fs.rmSync(file, { force: true });
  }
}

/** The title bar and the taskbar name the task. While the page is an earlier one, the taskbar says that behind the name. */
async function isNamed(preview, name, when) {
  const titles = windowStatesOf(preview.window).filter((window) => window.isVisible && window.hasTitle).map(({ handle }) => titleOf(handle));
  assert.ok(titles.length > 0, `${when}: the window has a title`);
  for (const title of titles) assert.equal(title.replace(/ \(earlier page, [^()]+\)$/, ''), name, when);
  await preview.page.waitFor((wanted) => [...document.querySelectorAll('span.rounded-full.whitespace-nowrap')].some((pill) => pill.textContent === wanted), name, { timeoutMs: FIRST_PAGE_MS, what: `the title bar to name the task ${when}` });
  say(`${when} the taskbar says "${titles.join('" and "')}", and the title bar names the same task`);
}

async function stop(preview, files = () => runIn(preview.folder, '--stop')) {
  const asked = performance.now();
  preview.page.close();
  const answer = await files();
  if (answer) assert.match(answer.output, /stopped cleanly/);
  await until('the preview to end', () => !isAlive(preview.pid));
  say(`it ended ${Math.round(performance.now() - asked)} ms after the stop`);
  const watched = await preview.watcher;
  assert.equal(watched.code, 0, watched.output);
  assert.match(watched.output, /exited cleanly/);
  assert.deepEqual(protocolFiles(preview.folder), [], 'no file of the preview stays');
  assert.ok(!isAlive(preview.window), 'the window is gone');
  const data = dataOf(preview);
  assert.ok(!fs.existsSync(data), 'the data is gone');
  // One with gigabytes takes a moment to go.
  const isOwn = (entry) => preview.children?.get(entry.pid) === entry.startedAt;
  await until('all processes of the preview to go', () => !readProcesses().some(isOwn));
  say(`the last of its processes was gone ${Math.round(performance.now() - asked)} ms after the stop`);
  const trash = `${path.basename(data)}.trash-`;
  await until('the data to be deleted', () => !fs.readdirSync(path.dirname(data)).some((name) => name.startsWith(trash)), 180_000);
  say(`nothing is left of its data ${Math.round(performance.now() - asked)} ms after the stop`);
}

/** The data folder, as the program that holds the preview together says it in the log. */
function dataOf(preview) {
  const named = /^\[preview\] [\d.]+ s: Data: (.+)$/m.exec(fs.readFileSync(preview.log, 'utf8'));
  assert.ok(named, 'the log names the data folder');
  return named[1].trim();
}

/** Every process below the supervisor, to see later that none is left. */
function noteChildren(preview) {
  const processes = readProcesses();
  const found = new Map([[preview.pid, processes.find((entry) => entry.pid === preview.pid).startedAt]]);
  for (let before = 0; before !== found.size;) {
    before = found.size;
    for (const entry of processes) {
      const parent = found.get(entry.parentPid);
      if (parent !== undefined && entry.startedAt >= parent) found.set(entry.pid, entry.startedAt);
    }
  }
  preview.children = found;
  return processes.filter((entry) => found.get(entry.pid) === entry.startedAt);
}

const center = (page, selector) => page.waitFor((wanted) => {
  const box = document.querySelector(wanted)?.getBoundingClientRect();
  return box?.width > 0 && { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}, selector, { what: selector });
const press = async (page, selector) => page.click(await center(page, selector));
const cards = (page) => page.evaluate(() => [...document.querySelectorAll('[data-task-id]')].map((card) => card.innerText.split('\n')[0]));

const theBoard = (page) => page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: FIRST_PAGE_MS, what: 'the board' });

/** What a new version shows first lies over the board. */
async function toTheBoard(page) {
  await theBoard(page);
  await page.waitFor(() => performance.getEntriesByName('first-contentful-paint').length, undefined, { timeoutMs: 60_000, what: 'the first paint' });
  if (await page.evaluate(() => !!document.querySelector('[data-testid="updates-page"]'))) await press(page, '[data-testid="app-rail-projects"]');
}

/** The board of a new preview, once its page is the one of these sources. The welcome of a first project lies over it until then. */
async function toTheFirstBoard(preview) {
  await toTheBoard(preview.page);
  say('the board is there');
  const status = () => run('--status', '--wait', '--within=2400');
  let answer = await status();
  if (answer.code === 3) {
    say('it opened with an earlier program');
    await restartFromOutside(preview);
    answer = await status();
  }
  assert.equal(answer.code, 0, answer.output);
  say('its page is the one of these sources');
  const { page } = preview;
  await toTheBoard(page);
  // The welcome comes only when the page read the projects before the first one was made, as in the original. So either is fine.
  const isWelcome = () => page.evaluate(() => !!document.querySelector('[data-testid="onboarding-skip"]'));
  for (const end = Date.now() + 5000; Date.now() < end && !(await isWelcome());) await sleep(100);
  if (!(await isWelcome())) return;
  await press(page, '[data-testid="onboarding-skip"]');
  await page.waitFor(() => !document.querySelector('[data-testid="onboarding-checklist"]'), undefined, { what: 'the welcome to close' });
}

/** The server behind the `kangentic_devtools_*` tools, found by the file that leads them to a preview. */
async function toolsOf(preview) {
  const lockfile = path.join(ownOf(preview.folder), 'preview.lock');
  const read = () => { try { return JSON.parse(fs.readFileSync(lockfile, 'utf8')); } catch { return null; } };
  const ask = async (route, body) => {
    const post = body && { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
    const response = await fetch(`http://127.0.0.1:${read().port}${route}`, post);
    const text = await response.text();
    assert.equal(response.status, 200, `${route}: ${text}`);
    return JSON.parse(text);
  };
  await until('the file that leads the tools to the preview', () => isAlive(read()?.pid), 30_000);
  let info = await ask('/info');
  for (const end = Date.now() + 30_000; !info.mainWindowAttached && Date.now() < end; info = await ask('/info')) await sleep(100);
  assert.ok(info.mainWindowAttached && info.evalEnabled, JSON.stringify(info));
  assert.equal(path.resolve(info.worktreePath), preview.folder, 'the tools find it by its worktree');
  return { ask, pid: info.pid };
}

/** An agent looks at the minimized window and works in it, as it does with the tools. */
async function checkTools(preview, when) {
  const { ask, pid } = await toolsOf(preview);
  const lane = '[data-swimlane-name="To Do"]';
  const title = `Made by a tool ${when}`;
  assert.deepEqual((await ask('/eval', { expression: '[1 + 1, document.visibilityState]' })).value, [2, 'visible']);
  assert.match((await ask('/screenshot?format=png')).base64, /^iVBORw0KGgo/);
  assert.match((await ask(`/dom?selector=${encodeURIComponent(lane)}`)).outerHTML, /Add task/);
  await ask('/click', { selector: `${lane} [data-testid="swimlane-add-task"]` });
  await ask('/wait', { selector: 'input[placeholder="Task title"]', timeoutMs: 5000 });
  await ask('/type', { selector: 'input[placeholder="Task title"]', text: title });
  await ask('/click', { selector: '[data-testid="new-task-dialog"] button[type="submit"]' });
  await hasCard(preview.page, title, 'the card that a tool made');
  assert.ok(JSON.stringify(await ask('/store-state?store=board&path=tasks')).includes(title), 'the store of the page has it');
  // The test container has a stand-in for the window, with no menu of the system.
  const { opened, kind, closed } = (await ask('/click', { selector: lane, button: 'right' })).nativeMenu;
  assert.deepEqual({ opened, kind, closed }, { opened: true, kind: 'edit', closed: true });
  const shown = windowStatesOf(preview.window).filter((window) => window.isVisible && window.hasTitle);
  assert.ok(shown.length > 0 && shown.every((window) => window.isMinimized), 'the window is still minimized');
  await hasNoKeyboard(preview, 'the tools took no keyboard');
  say(`${when} the tools for developers saw the minimized window and made a card in it`);
  return pid;
}

/** A title with all that a shell or a page could take for something else. */
const AWKWARD = `Größe "x" & 'y' für $HOME, \`ls\`, %PATH% \\ <b> 日本`;
const OF_TASK = { number: Number(path.basename(checkout)) || 1007, title: AWKWARD };
const ITS_NAME = `#${OF_TASK.number} - ${AWKWARD}`;

function checkBoard() {
  return ofTask(checkout, OF_TASK, playBoard);
}

async function playBoard() {
  const preview = await open();
  await isOutOfTheWay(preview, 'after the start');
  await toTheFirstBoard(preview);
  const { page } = preview;
  await isNamed(preview, ITS_NAME, 'after the start');
  await page.waitFor(() => /Project 1[^]*Project 2|project-1[^]*project-2/.test(document.body.innerText), undefined, { what: 'the two projects' });
  say('the board of the first of two projects is there');
  assert.ok(await page.evaluate(() => !!document.querySelector('[data-testid="dev-test-harness"]')), 'the test buttons are there');

  const second = await run();
  assert.notEqual(second.code, 0);
  assert.match(second.output, /already running on port/);
  say('a second preview of the worktree is refused');

  await press(page, '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
  await page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
  await page.send('Input.insertText', { text: TITLE });
  await press(page, '[data-testid="new-task-dialog"] button[type="submit"]');
  await hasCard(page, TITLE, 'the new card');
  say('a card was made in the minimized window');

  const core = await checkTools(preview, 'after the start');
  await checkNewCore(preview);
  await isNamed(preview, ITS_NAME, 'with a new core');
  assert.notEqual(await checkTools(preview, 'with a new core'), core, 'the tools follow the core');
  const { ask: askNewCore } = await toolsOf(preview);
  // The panel is folded in a new window.
  if (await page.evaluate(() => !!document.querySelector('[data-testid="dev-test-harness-expand"]'))) await askNewCore('/click', { selector: '[data-testid="dev-test-harness-expand"]' });
  await askNewCore('/click', { selector: '[data-testid="dev-create-project"]' });
  await page.waitFor(() => [...document.querySelectorAll('[data-testid^="project-name-"]')].some((one) => one.innerText.trim() === 'Project 3'), undefined, { timeoutMs: 60_000, what: 'a third project' });
  say('the new core made one more project of the worktree');

  // From then on the window gets its page from the folder of `dx`, whether that is a new page or the kept one.
  await until('the builder of the page', () => /takes live updates now|window loads it|The page is built/.test(fs.readFileSync(preview.log, 'utf8')), 1_200_000);
  await restart(preview, 'a restart from inside the app');
  await isOutOfTheWay(preview, 'after the restart');
  await isNamed(preview, ITS_NAME, 'after the restart');
  assert.doesNotMatch(fs.readFileSync(preview.log, 'utf8'), /did not build/, 'the program was built before the restart');
  await checkFailedBuild(preview);

  const data = dataOf(preview);
  assert.ok(data.endsWith('-preview') && fs.existsSync(data), 'the preview has data of its own');
  const running = noteChildren(preview);
  const gigabytes = (list, what) => list.reduce((sum, entry) => sum + entry[what], 0) / 1e9;
  const dx = running.filter((entry) => entry.name.startsWith('dx'));
  say(`it runs ${running.length} processes with ${gigabytes(running, 'privateBytes').toFixed(1)} GB, and Windows promised them ${gigabytes(running, 'committedBytes').toFixed(1)}`);
  say(`dx has ${gigabytes(dx, 'privateBytes').toFixed(1)} GB of it, and was promised ${gigabytes(dx, 'peakCommittedBytes').toFixed(1)} at most`);
  // 7.5 GB when it keeps the code of every function (`page_step/two_pages.rs`).
  assert.ok(dx.length > 0 && gigabytes(dx, 'committedBytes') < 4, 'dx keeps the names of the page and not its code');
  await checkTools(preview, 'after the restart');
  // An agent can end it this way too.
  const { ask } = await toolsOf(preview);
  await stop(preview, async () => assert.deepEqual(await ask('/quit', {}), { ok: true }));
  assert.ok(!fs.existsSync(path.join(ownOf(checkout), 'preview.lock')), 'nothing leads the tools to it any more');
}

/** As an agent does it. It builds first, and the answer can come while that still runs. */
async function restartFromOutside(preview) {
  const window = preview.window;
  const asked = performance.now();
  preview.page.close();
  const answer = await run('--restart');
  say(`a restart from outside: ${Math.round(performance.now() - asked)} ms`);
  if (answer.code === 0) assert.ok(!isAlive(window), 'the old window is gone');
  // The window stays when the program does not build. After any other answer it can still go.
  assert.notEqual(answer.code, 2, answer.output);
  await until(`the old window to go. The restart ended with ${answer.code}: ${answer.output}`, () => !isAlive(window), 600_000);
  await attach(preview);
  return answer;
}

/** The keys that ask for it, and the same board once the next window is there. */
async function restart(preview, what) {
  const asked = performance.now();
  const before = preview.window;
  await preview.page.press({ key: 'F5', code: 'F5', keyCode: 116, modifiers: 2 + 8 });
  await until('the window to close for the restart', () => !isAlive(before), 30_000);
  preview.page.close();
  await attach(preview);
  await toTheBoard(preview.page);
  await hasCard(preview.page, TITLE, `the card after ${what}`);
  assert.equal((await cards(preview.page)).filter((title) => title === TITLE).length, 1);
  say(`${what} kept the board, and took ${Math.round(performance.now() - asked)} ms`);
}

/** An edit that does not compile must cost nobody the preview and its data. It is in the checkout for as long as this takes. */
async function checkFailedBuild(preview) {
  const source = path.join(checkout, 'crates', 'main', 'core', 'src', 'startup', 'quit.rs');
  const text = fs.readFileSync(source, 'utf8');
  const from = fs.readFileSync(preview.log, 'utf8').length;
  const said = (words) => () => fs.readFileSync(preview.log, 'utf8').slice(from).includes(words);
  let old;
  try {
    fs.writeFileSync(source, `${text}\ncompile_error!("left by preview-check.mjs, so take it out");\n`);
    await until('the build to fail', said('left by preview-check.mjs'), 600_000);
    await restart(preview, 'a restart with a program that does not build');
    assert.ok(said('so the last one opens again')(), 'the restart built, and that failed too');
    old = await coreOf(preview.page);
  } finally {
    fs.writeFileSync(source, text);
  }
  await until('the core of the mended source', said('A core of the new program takes over'), 600_000);
  await newCoreAnswers(preview.page, old);
  await hasCard(preview.page, TITLE, 'the card with the mended core');
  say('and the mended source brought a new core');
}

const hasCard = (page, title, what) => page.waitFor((wanted) => [...document.querySelectorAll('[data-task-id]')].some((card) => card.innerText.startsWith(wanted)), title, { what });

async function openProject(page, name) {
  const row = await page.evaluate((wanted) => [...document.querySelectorAll('[data-testid^="project-name-"]')].find((one) => one.innerText.trim() === wanted)?.dataset.testid, name);
  assert.ok(row, `${name} is in the sidebar`);
  await press(page, `[data-testid="${row}"]`);
}

/** Which build the core is of that answers the page now. */
const coreOf = (page) => page.evaluate(() => window.__TAURI__.core.invoke('core_request', { name: 'firstApp.build', params: '{}' }));
const newCoreAnswers = (page, old) => page.waitFor(async (before) => await window.__TAURI__.core.invoke('core_request', { name: 'firstApp.build', params: '{}' }) !== before, old, { timeoutMs: 30_000, what: 'an answer of the new core' });

/** A change behind the page, while a dialog is open and half filled in. */
async function checkNewCore({ page, log }) {
  // A new preview opens the first project, so only the second one shows that the new core carries on.
  await openProject(page, 'Project 2');
  await page.waitFor((other) => document.querySelectorAll('[data-swimlane-name]').length === 7 && ![...document.querySelectorAll('[data-task-id]')].some((card) => card.innerText.startsWith(other)), TITLE, { what: 'the board of the second project' });
  const old = await coreOf(page);
  await press(page, '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
  await page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
  await page.send('Input.insertText', { text: 'Half a ti' });
  await page.evaluate(() => { document.activeElement.isTheSame = true; });
  const asked = performance.now();
  const source = path.join(checkout, 'crates', 'main', 'core', 'src', 'startup', 'quit.rs');
  const text = fs.readFileSync(source, 'utf8');
  // The program can have been built right after the start too.
  const from = fs.readFileSync(log, 'utf8').length;
  const since = () => fs.readFileSync(log, 'utf8').slice(from);
  try {
    fs.writeFileSync(source, `${text}// left by preview-check.mjs\n`);
    await until('the build to start', () => /because \S*quit\.rs was saved/.test(since()), 5_000);
    await until('the new core', () => since().includes('A core of the new program takes over'), 600_000);
  } finally {
    fs.writeFileSync(source, text);
  }
  const built = performance.now();
  await newCoreAnswers(page, old);
  say(`a change of the core was built in ${Math.round(built - asked)} ms, and the new core answered ${Math.round(performance.now() - built)} ms later`);
  // Its services begin, and the page loads its lists again. All of that is over by then.
  await new Promise((resolve) => setTimeout(resolve, 3000));
  const typed = await page.evaluate(() => [document.activeElement.isTheSame, document.activeElement.value]);
  assert.deepEqual(typed, [true, 'Half a ti'], 'the dialog is still open, with what was typed');
  await page.send('Input.insertText', { text: 'tle' });
  await press(page, '[data-testid="new-task-dialog"] button[type="submit"]');
  await hasCard(page, 'Half a title', 'the card from the new core');
  assert.ok(!(await cards(page)).includes(TITLE), 'the second project is still the open one');
  say('the dialog stayed open with what was typed, and the new core made the card in the project that was open');
}

/** Each kind of edit, by the loop that the skill tells an agent: save, wait with `--status --wait`, look. */
async function checkEdits() {
  const preview = await open();
  await toTheFirstBoard(preview);
  const { page } = preview;
  const inCrates = (name) => path.join(checkout, 'crates', ...name.split('/'));
  const files = {
    board: inCrates('renderer/components/board/src/kanban_board.rs'),
    lane: inCrates('renderer/components/board/src/lanes/swimlane.rs'),
    badge: inCrates('renderer/components/common/src/badges/count_badge.rs'),
    shared: inCrates('shared/domain/src/release/announcements.rs'),
    manifest: inCrates('renderer/components/board/Cargo.toml'),
    core: inCrates('main/core/src/startup/quit.rs'),
    window: inCrates('app/src/window/files.rs'),
  };
  const before = Object.fromEntries(Object.values(files).map((name) => [name, fs.readFileSync(name, 'utf8')]));
  const now = { ...before };
  /** Puts it in place of the last one, so each edit is a change of what is on the screen. */
  const edit = (name, from, to) => {
    assert.equal(now[name].split(from).length, 2, `${from} is once in ${path.basename(name)}`);
    now[name] = now[name].replace(from, () => to);
    fs.writeFileSync(name, now[name]);
  };
  const has = (selector) => page.evaluate((wanted) => !!document.querySelector(wanted), selector);
  /** Answers only when the exit code is this one, and says how long the save took. */
  const waited = async (what, code) => {
    const asked = performance.now();
    const answer = await run('--status', '--wait', '--within=900');
    assert.equal(answer.code, code, `${what}: ${answer.output}`);
    say(`${what}: ${Math.round(performance.now() - asked)} ms`);
    return answer.output;
  };
  const isTyped = async (what) => {
    const typed = await page.evaluate(() => [document.activeElement.isTheSame, document.activeElement.value]);
    assert.deepEqual(typed, [true, 'Half a ti'], `${what}: the dialog is still open, with what was typed`);
  };
  try {
    // The builder of the page starts behind the window, so it is not there yet.
    edit(files.board, 'class: "h-full",', 'class: "h-full check-early",');
    await waited('an edit right after the start', 0);
    await toTheBoard(page);
    assert.ok(await has('.check-early'), 'the early edit is on the screen');

    // Beside the board. `dioxus` makes a component anew when its code or the markup around it changed, with all that is in it,
    // so the dialog for a new task goes with an edit of its lane.
    await press(page, '[data-testid="settings-button"]');
    await page.waitFor(() => !!document.querySelector('[data-testid="settings-search"]'), undefined, { what: 'the settings' });
    await sleep(500);
    await press(page, '[data-testid="settings-search"]');
    await page.waitFor(() => document.activeElement?.dataset.testid === 'settings-search', undefined, { what: 'the search to have the keyboard' });
    await page.send('Input.insertText', { text: 'Half a ti' });
    await page.evaluate(() => { document.activeElement.isTheSame = true; });

    edit(files.badge, 'class: "[text-box:trim-both_cap_alphabetic]"', 'class: "[text-box:trim-both_cap_alphabetic] check-markup"');
    await waited('an edit of markup', 0);
    assert.ok(await has('.check-markup'), 'the markup is on the screen');
    await isTyped('markup');

    const ground = (mark) => `"bg-surface-raised/70${mark}"`;
    edit(files.lane, ground(''), ground(' check-logic-1'));
    await waited('an edit of logic in ui-board', 0);
    assert.ok(await has('.check-logic-1'), 'the logic is on the screen');
    await isTyped('logic');

    edit(files.badge, '(true, _) => "border",', '(true, _) => "border check-shared",');
    await waited('an edit of logic in ui-common', 0);
    assert.ok(await has('.check-shared') && await has('.check-logic-1') && await has('.check-markup'), 'and all edits before it stay');

    // The core has this crate too, so a new one is built and takes over behind the page. Only the page asks for this number.
    const unread = () => page.evaluate(() => document.querySelector('[data-testid="announcements-unread-badge"]')?.innerText.trim() ?? '0');
    const wasUnread = Number(await unread());
    edit(files.shared, 'entry.read_at.is_none())\n        .count()\n', 'entry.read_at.is_none())\n        .count()\n        + 100\n');
    await waited('an edit of logic in shared-domain', 0);
    assert.equal(await unread(), String(wasUnread + 100), 'the logic of the shared crate is on the screen');
    assert.ok(await has('.check-shared') && await has('.check-logic-1'), 'and all edits before it stay');
    await isTyped('the shared crate');

    edit(files.lane, ground(' check-logic-1'), ground(' check-logic-2'));
    await sleep(100);
    edit(files.lane, ground(' check-logic-2'), ground(' check-logic-3'));
    await waited('two saves, one right after the other', 0);
    assert.ok(await has('.check-logic-3'), 'the second one is on the screen');

    edit(files.lane, ground(' check-logic-3'), ground(' check-logic-4'));
    await sleep(3000);
    assert.equal((await run('--status')).code, 4, 'it is being built');
    edit(files.badge, '"border check-shared"', '"border check-meanwhile"');
    await waited('a save while a build runs', 0);
    assert.ok(await has('.check-logic-4') && await has('.check-meanwhile'), 'both are on the screen');

    edit(files.lane, ground(' check-logic-4'), 'not_there_from_check');
    const words = await waited('code that does not compile', 2);
    assert.match(words, /not_there_from_check/, 'with the words of the compiler');
    assert.ok(await has('.check-logic-4'), 'the page goes on with what it had');
    edit(files.lane, 'not_there_from_check', ground(' check-mended'));
    await waited('its repair', 0);
    assert.ok(await has('.check-mended'), 'the repair is on the screen');
    await isTyped('the repair');

    const old = await coreOf(page);
    fs.writeFileSync(files.core, `${before[files.core]}// left by preview-check.mjs\n`);
    await waited('an edit of the core', 0);
    await newCoreAnswers(page, old);
    await isTyped('the core');

    // A screen right after the core: the answer is good only when that core runs, so it is asked for once and at once.
    const beforeBoth = await coreOf(page);
    fs.writeFileSync(files.core, `${before[files.core]}// left by preview-check.mjs, again\n`);
    await sleep(3000);
    edit(files.badge, '"border check-meanwhile"', '"border check-after-core"');
    await waited('an edit of the core, and then one of a screen', 0);
    assert.notEqual(await coreOf(page), beforeBoth, 'the core of the first edit runs');
    assert.ok(await has('.check-after-core'), 'and the second edit is on the screen');

    fs.writeFileSync(files.manifest, `${before[files.manifest]}# left by preview-check.mjs\n`);
    await waited('a Cargo.toml of the page', 0);
    // The page has loaded again, and draws its board a moment later.
    await toTheBoard(page);
    assert.ok(await has('.check-mended') && await has('.check-markup'), 'a page that was built again has all edits');
    assert.ok(Number(await unread()) >= 100, 'the one of the shared crate too');
    say('and that page has all edits');

    fs.writeFileSync(files.window, `${before[files.window]}// left by preview-check.mjs\n`);
    assert.match(await waited('an edit of the window', 3), /files\.rs/, 'it names the file');
    const restarted = await restartFromOutside(preview);
    assert.equal(restarted.code, 0, restarted.output);
    await isOutOfTheWay(preview, 'after a restart from outside');
    await toTheBoard(preview.page);
  } finally {
    for (const [name, text] of Object.entries(before)) if (fs.readFileSync(name, 'utf8') !== text) fs.writeFileSync(name, text);
  }
  await waited('all files as they were', 3);
  noteChildren(preview);
  await stop(preview);
}

async function checkFresh() {
  const preview = await open('--fresh', '--no-watch', '--env', 'KANGENTIC_PREVIEW_CHECK=1');
  assert.doesNotMatch(preview.output, /Watch:/, 'no watcher was asked for');
  assert.match(preview.output, /Env: .*KANGENTIC_PREVIEW_CHECK=1/);
  await preview.page.waitFor(() => /Kanban for AI coding agents\s+Open a project/.test(document.body?.innerText ?? ''), undefined, { timeoutMs: FIRST_PAGE_MS, what: 'the Welcome screen' });
  assert.deepEqual(await cards(preview.page), []);
  say('without a project it shows the Welcome screen');
  await isPaintedWhenRestored(preview);
  noteChildren(preview);
  // The very file that the app of the task writes when the task ends.
  const word = path.join(ownOf(checkout), `preview-${preview.port}`);
  await stop(preview, async () => {
    const asked = Date.now();
    fs.writeFileSync(`${word}.stop`, 'worktree-removal');
    await until('the answer to the stop', () => fs.existsSync(`${word}.stopping`), 1500);
    say(`the end of a task is heard after ${Date.now() - asked} ms`);
  });
}

/** What the user sees who clicks it on the taskbar. It goes behind all other windows, and never gets the keyboard. */
async function isPaintedWhenRestored(preview) {
  const window = windowStatesOf(preview.window).find((one) => one.isVisible && one.hasTitle);
  restoreWithoutFocus(window);
  sendWindowsToBack([preview.window]);
  await until('the window to be restored', () => windowStatesOf(preview.window).some((one) => one.handle === window.handle && !one.isMinimized));
  await until('the window to paint its page', () => colorsInTheMiddle(window) > 20);
  await hasNoKeyboard(preview, 'the restored window does not have the keyboard');
  say(`restored from the taskbar it shows its page, with ${colorsInTheMiddle(window)} colors in the middle`);
}

/** Two worktrees at once, started in the same second. The other one is a clone that goes again. */
async function checkBeside() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'preview-check-'));
  try {
    await checkTwo(root);
  } catch (error) {
    // The other worktree has to be there until its preview is asked to end.
    const other = otherIn(root);
    if (used.has(other)) console.error((await runIn(other, '--stop')).output);
    used.delete(other);
    throw error;
  } finally {
    try { removeFolder(root); } catch (error) { console.error(`${root} stays: ${error.message}`); }
  }
}

const otherIn = (root) => path.join(root, ownOf(''), 'worktrees', 'beside');

async function checkTwo(root) {
  const other = otherIn(root);
  execFileSync('git', ['clone', '--quiet', '--shared', checkout, other]);
  say('another worktree is there, in which nothing was ever built');

  // The folder of the other one goes at the end, and its file with it.
  await ofTask(checkout, OF_TASK, () => ofTask(other, { number: 2008, title: 'Another task' }, () => playTwo(other)));
}

async function playTwo(other) {
  // Both to their end, or one that opens late would be left behind by the failure of the other.
  const opened = await Promise.allSettled([checkout, other].map((folder) => openIn(folder, '--fresh')));
  const failed = opened.find(({ status }) => status === 'rejected');
  if (failed) throw failed.reason;
  const [first, second] = opened.map(({ value }) => value);
  assert.notEqual(first.port, second.port);
  assert.notEqual(dataOf(first), dataOf(second));
  await isOutOfTheWay(first, 'beside another one');
  await isOutOfTheWay(second, 'in the other worktree');
  await isNamed(first, ITS_NAME, 'beside another one');
  await isNamed(second, '#2008 - Another task', 'in the other worktree');
  for (const preview of [first, second]) noteChildren(preview);
  await stop(second);
  await sleep(1000);
  assert.ok(isAlive(first.pid) && isAlive(first.window) && fs.existsSync(dataOf(first)), 'the first one goes on');
  assert.deepEqual(protocolFiles().filter((name) => name.endsWith('.stop') || name.endsWith('.stopping')), []);
  say('the stop of one left the other alone');
  await stop(first);

  // What the preview kept for the next one of that worktree, which will never come.
  const kept = dataOf(second).replace(/-preview$/, '');
  assert.match(path.basename(kept), /^beside-[0-9a-f]+$/);
  removeFolder(kept);
  used.delete(other);
}

/** The original, from its own launcher. */
async function checkElectron() {
  const launcher = (...words) => runFrom(process.execPath, ['scripts/worktree-preview.js', ...words]);
  const { code, output } = await launcher('--fresh');
  assert.equal(code, 0, output);
  const log = worded(output, 'Log');
  const pid = Number(worded(output, 'PID'));
  await until('the original to load its page', () => fs.readFileSync(log, 'utf8').includes('did_finish_load'), 180_000);
  say('the original opened from its own launcher');
  const refused = await run();
  assert.notEqual(refused.code, 0);
  assert.match(refused.output, /already running on port/);
  say('a preview of the Rust app is refused beside it');
  const stopped = await launcher('--stop');
  assert.match(stopped.output, /stopped cleanly/);
  await until('the original to end', () => !isAlive(pid));
  assert.deepEqual(protocolFiles(), [], 'no file of the original stays');
  say('and its own launcher stopped it');
}

/** How a watcher ends when a program that ends by itself stands in for the preview, and leaves this code or none. */
async function watchedEnd(port, exitCode) {
  const standIn = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 3000)'], { stdio: 'ignore' });
  const ended = once(standIn, 'exit');
  const file = path.join(ownOf(checkout), `preview-${port}.pid`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, String(standIn.pid));
  const watcher = run('--wait', `--port=${port}`);
  await ended;
  if (exitCode !== undefined) exitRecords.writeExitRecord(checkout, port, { pid: standIn.pid, exitCode });
  const answer = await watcher.finally(() => fs.rmSync(file));
  assert.equal(exitRecords.readExitRecord(checkout, port), null, 'the next preview on this port is another one');
  return answer;
}

/** The ends that no preview above has. */
async function checkEnds() {
  const [nothing, noPort, stopped, refused] = await Promise.all([
    run('--wait', '--port=5273'), run('--wait'), run('--stop'), run('--env', 'A=b&c'),
  ]);
  assert.equal(nothing.code, 1, nothing.output);
  assert.equal(noPort.code, 1, noPort.output);
  assert.match(noPort.output, /requires --port/);
  assert.equal(stopped.code, 0, stopped.output);
  assert.match(stopped.output, /No running preview found/);
  assert.notEqual(refused.code, 0, refused.output);
  assert.match(refused.output, /may not contain/);
  say('a watcher and a stop without a preview say so');
  const [crashed, vanished] = await Promise.all([watchedEnd(5272, 1), watchedEnd(5271)]);
  assert.equal(crashed.code, 2, crashed.output);
  assert.match(crashed.output, /crashed/);
  assert.equal(vanished.code, 3, vanished.output);
  assert.match(vanished.output, /vanished/);
  say('a watcher tells a crash from a preview that is gone without a word');
}

/**
 * The app that somebody works in, in a clone that each merge moves forward (`--live`). The clone and its data go again at the end.
 * It has a project to work in and starts no agent: without the job of a preview nothing may.
 */
async function checkMerges() {
  // The data folder is removed at the end, so it is never one that the shell names for another app.
  delete process.env.KANGENTIC_DATA_DIR;
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'merges-check-'));
  const app = { folder: path.join(root, 'app') };
  try {
    await playMerges(root, app);
  } finally {
    // One that is only just starting hears a later question.
    while (app.ended && app.code === undefined) {
      console.error((await runIn(app.folder, '--stop')).output);
      await sleep(1000);
    }
    used.delete(app.folder);
    for (const folder of [root, app.data].filter(Boolean)) {
      try { removeFolder(folder); } catch (error) { console.error(`${folder} stays: ${error.message}`); }
    }
  }
}

/** Starts it as somebody does, in a terminal that it stays in, and answers once its page is there. */
async function openLive(app) {
  used.add(app.folder);
  app.debugging = await freePort();
  app.output = '';
  app.code = undefined;
  const browser = `${DRIVEN_PORT}=${app.debugging}`;
  const child = spawn(process.execPath, [commandOf(app.folder), '--live', '--unfocused', '--env', browser], { cwd: app.folder });
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (text) => { app.output += text; });
  app.ended = once(child, 'close').then(([code]) => { app.code = code; return code; });
  await until('the app to say its number', () => app.code !== undefined || /PID: +\d+/.test(app.output), FIRST_PAGE_MS);
  assert.equal(app.code, undefined, app.output);
  app.pid = Number(worded(app.output, 'PID'));
  app.log = worded(app.output, 'Log');
  await until('its window', () => logOf(app).includes('The window is process'), 60_000);
  const data = dataOf(app);
  assert.equal(path.dirname(data), path.join(process.env.LOCALAPPDATA, 'kangentic-port'), 'its data is where a checkout has it');
  assert.match(path.basename(data), /^app-[0-9a-f]+$/, 'and has the name of the clone');
  app.data = data;
  await attach(app);
}

const logOf = (app) => fs.readFileSync(app.log, 'utf8');
/** What the cross of a window sends it. */
const WM_CLOSE = 0x0010;
const NOTICE = 'Main process changed';
const hasNotice = (page) => page.evaluate((title) => [...document.querySelectorAll('[data-testid="toast-title"]')].some((one) => one.innerText.trim() === title), NOTICE);
const notice = (page) => page.waitFor((title) => [...document.querySelectorAll('[data-testid="toast-title"]')].some((one) => one.innerText.trim() === title), NOTICE, { timeoutMs: 30_000, what: 'the notice' });

/** The place of the window on the screen. It is minimized, so it comes up behind all others for this. */
async function placeOf(app, wanted) {
  const window = windowStatesOf(app.window).find((one) => one.isVisible && one.hasTitle);
  restoreWithoutFocus(window);
  sendWindowsToBack([app.window]);
  if (wanted) placeWindow(window, wanted);
  await sleep(1000);
  const place = await app.page.evaluate(() => [screenX, screenY, outerWidth, outerHeight]);
  minimizeWindows(app.window, true);
  return place;
}

async function playMerges(root, app) {
  // Whoever merges, and the checkout that the merges move forward.
  const work = path.join(root, 'work');
  const git = (folder, ...words) => execFileSync('git', ['-C', folder, '-c', 'user.name=dev', '-c', 'user.email=dev@example.com', ...words], { encoding: 'utf8' });
  execFileSync('git', ['clone', '--quiet', '--shared', checkout, work]);
  execFileSync('git', ['clone', '--quiet', '--shared', work, app.folder]);
  const at = {
    board: 'crates/renderer/components/board/src/kanban_board.rs',
    settings: 'crates/renderer/components/settings/panel/src/settings/settings_panel_shell.rs',
    core: 'crates/main/core/src/startup/quit.rs',
  };
  /** One merge: what is committed elsewhere comes into the checkout that the app runs from. */
  const merge = (what, name, change) => {
    const file = path.join(work, name);
    const before = fs.readFileSync(file, 'utf8');
    const after = change(before);
    assert.notEqual(after, before, `${what} changes ${name}`);
    fs.writeFileSync(file, after);
    git(work, 'commit', '--quiet', '--no-verify', '-am', what);
    git(app.folder, 'pull', '--quiet', '--ff-only');
    say(`merged: ${what}`);
    return performance.now();
  };
  const took = (since) => `${((performance.now() - since) / 1000).toFixed(1)} s`;

  await openLive(app);
  const project = path.join(app.data, 'test-projects', testProjectName('merges-check'));
  execFileSync('git', ['init', '--quiet', project]);
  git(project, 'commit', '--quiet', '--allow-empty', '-m', 'first');
  await app.page.waitFor(() => !!window.__TAURI__?.core, undefined, { timeoutMs: FIRST_PAGE_MS, what: 'the page' });
  await app.page.evaluate((params) => window.__TAURI__.core.invoke('core_request', { name: 'project:openByPath', params }), JSON.stringify({ path: project }));
  // The builds of a new checkout, and the new page and program, if there are any. A restart takes them.
  let settled = await runIn(app.folder, '--status', '--wait', '--within=2400');
  assert.ok([0, 3].includes(settled.code), settled.output);
  if (settled.output.includes('holds the preview together')) {
    say('it was opened by an earlier program, so it starts once more with the one of this commit');
    await until('the program to be kept', () => logOf(app).includes('The program is kept'), FIRST_PAGE_MS);
    app.page.close();
    await runIn(app.folder, '--stop');
    await app.ended;
    await openLive(app);
    settled = await runIn(app.folder, '--status', '--wait', '--within=2400');
  }
  assert.ok(!settled.output.includes('holds the preview together'), settled.output);
  let from = 0;
  const since = () => logOf(app).slice(from);
  const mark = () => { from = logOf(app).length; };
  await until('the program to be kept, if one is built', () => !logOf(app).includes('Building the program') || /The program is kept|The program is not kept/.test(logOf(app)), FIRST_PAGE_MS);

  // A screen that is merged before this waits for the restart. A new page that is held is on the screen after the restart below.
  await until('dx to have its page', () => /takes live updates now|gets it when the app starts again/.test(logOf(app)), FIRST_PAGE_MS);
  say('dx has its page');

  /** One click on the button of the notice, or the keys, and the board of the next window. */
  const again = async (what, act) => {
    const before = app.window;
    const asked = performance.now();
    await act();
    await until('the window to close', () => !isAlive(before), 30_000);
    app.page.close();
    await attach(app);
    await toTheBoard(app.page);
    say(`${what}: the board was there after ${took(asked)}`);
  };
  await again('a restart by the keys', () => app.page.press({ key: 'F5', code: 'F5', keyCode: 116, modifiers: 2 + 8 }));
  await isOutOfTheWay(app, 'after the restart');
  await sleep(3000);
  assert.ok(!(await hasNotice(app.page)), 'nothing waits');
  const placed = await placeOf(app, { x: 90, y: 70, width: 1240, height: 810 });

  /** A change of markup goes to the page at once, and is compiled after it, because the page keeps it only then. */
  const isCompiled = async (what) => {
    await until(`${what} to be compiled`, () => since().includes('Hot-patching'), 300_000);
    const settledAgain = await runIn(app.folder, '--status', '--wait', '--within=900');
    assert.equal(settledAgain.code, 0, settledAgain.output);
    say(`${what} came as ${since().includes('Hotreloading') ? 'markup, and was compiled then' : 'a patch, because dx saw more than markup in it'}`);
  };
  mark();
  merge('a dialog that is closed', at.settings, (text) => text.replace('class: "flex items-center justify-between px-6 py-4",', 'class: "flex items-center justify-between px-6 py-4 check-closed",'));
  await isCompiled('the closed dialog');

  // Somebody is in the middle of something from here on.
  const { page } = app;
  // A window that is built ahead, out of sight, has a page of its own. The notice is still for the main one.
  const pagesNow = async () => (await (await fetch(`http://127.0.0.1:${app.debugging}/json`)).json()).filter((one) => one.type === 'page').length;
  const alone = await pagesNow();
  await page.evaluate(() => window.__TAURI__.core.invoke('core_request', { name: 'popOut:prewarm', params: '{"kind":"changes-file","wanted":true}' }));
  for (const end = Date.now() + 60_000; await pagesNow() === alone;) {
    assert.ok(Date.now() < end, 'a second window is built ahead');
    await sleep(200);
  }
  await press(page, '[data-testid="settings-button"]');
  await page.waitFor(() => !!document.querySelector('[data-testid="settings-search"]'), undefined, { what: 'the settings' });
  assert.ok(await page.evaluate(() => !!document.querySelector('.check-closed')), 'it opens as it was merged');
  await sleep(500);
  await press(page, '[data-testid="settings-search"]');
  await page.waitFor(() => document.activeElement?.dataset.testid === 'settings-search', undefined, { what: 'the search to have the keyboard' });
  await page.send('Input.insertText', { text: 'Half a ti' });
  await page.evaluate(() => { document.activeElement.isTheSame = true; });
  const core = await coreOf(page);
  const isUntouched = async (what) => {
    assert.deepEqual(await page.evaluate(() => [document.activeElement.isTheSame, document.activeElement.value]), [true, 'Half a ti'], `${what}: the dialog is still open, with what was typed`);
    assert.equal(await coreOf(page), core, `${what}: the core is the same one`);
  };

  mark();
  let merged = merge('a screen', at.board, (text) => text.replace('class: "h-full",', 'class: "h-full check-merged",'));
  await page.waitFor(() => !!document.querySelector('.check-merged'), undefined, { timeoutMs: 900_000, what: 'the merged screen' });
  say(`the merged screen was there after ${took(merged)}`);
  await isUntouched('a screen');
  await isCompiled('the screen');
  await isUntouched('its patch');
  assert.ok(!since().includes('Building the program'), 'the program has nothing of this screen');
  assert.ok(!(await hasNotice(page)), 'a screen brings no notice');
  // A patch for something else takes away what the page has only as markup.
  await page.evaluate(() => {
    window.checkMissed = 0;
    setInterval(() => { window.checkMissed += document.querySelector('.check-merged') ? 0 : 1; }, 50);
  });
  const keepsScreen = async (what) => assert.equal(await page.evaluate(() => window.checkMissed), 0, `${what}: the merged screen is still there, and was all the time`);

  mark();
  merged = merge('a comment in the core', at.core, (text) => `// left by preview-check.mjs\n${text}`);
  await until('the program with the comment', () => since().includes('The program is kept'), 900_000);
  await sleep(1000);
  assert.ok(!(await hasNotice(page)), 'a comment brings no notice');
  say(`a comment was built in ${took(merged)}, and nobody hears of it`);
  await runIn(app.folder, '--status', '--wait', '--within=300');
  await keepsScreen('a comment');

  mark();
  merged = merge('a core that does not build', at.core, (text) => `${text}\ncompile_error!("left by preview-check.mjs");\n`);
  await until('the build to fail', () => since().includes('error: left by preview-check.mjs'), 900_000);
  assert.equal((await runIn(app.folder, '--status', '--wait', '--within=60')).code, 2, 'the status says so too');
  await isUntouched('a core that does not build');
  assert.ok(!(await hasNotice(page)), 'a failed build brings no notice');
  say('the app went on with the core that it had, and the log has the words of the compiler');

  // The second one comes while the first is being built.
  mark();
  merge('its repair', at.core, (text) => text.replace(/\ncompile_error!.*\n$/, '\npub const MERGED: &str = "the first";\n'));
  await until('the build of the repair', () => /because \S*quit\.rs was saved/.test(since()), 60_000);
  await sleep(3000);
  assert.ok(!(await hasNotice(page)), 'the notice waits for the program');
  merged = merge('a second one right after it', at.core, (text) => text.replace('"the first"', '"the second"'));
  await until('the notice', () => since().includes('The window offers a restart'), 900_000);
  await notice(page);
  say(`the notice was there ${took(merged)} after the second merge`);
  assert.equal(since().split('The window offers a restart').length, 2, 'one notice for both');
  await until('the program of the second one', () => since().includes('The program is kept'), 60_000);
  await isUntouched('two merges in a row');
  await keepsScreen('two merges in a row');

  const pressed = async () => {
    await page.evaluate(() => [...document.querySelectorAll('[data-testid="toast"]')].find((toast) => toast.innerText.includes('Main process changed')).querySelector('[data-testid="toast-action"]').click());
  };
  await again('the click on Restart', pressed);
  await isOutOfTheWay(app, 'after the click');
  assert.notEqual(await coreOf(app.page), core, 'the new core runs');
  assert.ok(await app.page.evaluate(() => !!document.querySelector('.check-merged')), 'with the merged screen');
  assert.deepEqual(await placeOf(app), placed, 'the window is where it was');
  await sleep(3000);
  assert.ok(!(await hasNotice(app.page)), 'and nothing waits any more');

  const second = await runIn(app.folder, '--live', '--unfocused');
  assert.equal(second.code, 0, second.output);
  assert.match(second.output, /is open already/);
  await isOutOfTheWay(app, 'after a second start that nobody looks at');

  app.page.close();
  const stopped = await runIn(app.folder, '--stop');
  assert.match(stopped.output, /stopped cleanly/);
  assert.equal(await app.ended, 0, 'and so did the command in the terminal');
  assert.ok(fs.existsSync(path.join(app.data, 'index.db')), 'the data stays');

  await openLive(app);
  await toTheBoard(app.page);
  say('the next start has the same project');
  // As by its cross.
  sendToWindow(windowStatesOf(app.window).find((one) => one.isVisible && one.hasTitle).handle, WM_CLOSE, 0);
  app.page.close();
  await until('the end of the command, because its window was closed', () => app.code !== undefined, 45_000);
  assert.equal(app.code, 0, app.output);
  say('a window that somebody closes ends the command in the terminal too');
}

const named = process.argv[2];
if (named && !parts[named]) throw new Error(`no such part: ${named}`);
assert.deepEqual(protocolFiles(), [], 'no preview runs in this worktree');
try {
  for (const [name, check] of Object.entries(parts)) if (!named || named === name) await check();
  say('Preview: passed');
} catch (error) {
  console.error(error);
  // What still runs is asked to end, and only asked.
  for (const folder of used) console.error((await runIn(folder, '--stop')).output);
  process.exitCode = 1;
}
process.exit();
