/**
 * What happens around a window of the Rust app, which 0.74.0 has not: a core that goes on without a window.
 *
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/drive-starts.mjs [the program] [a folder for pictures]
 *
 * On Windows the core has the next window ready once the first is closed. The next start shows that very window, with
 * what changed meanwhile. A start that names a project opens a window of its own, and the one that waited ends. Another program
 * can close it, also when its message goes to the window that nobody sees. Below its page the window has the page's color and no white,
 * because a start shows it before the page has a picture.
 *
 * On Linux, in the container (`node scripts/port-box.mjs window starts`), because this ends a process and asks for the
 * keyboard: a second start brings no second window, and a core that is killed under an open window comes back under it, with
 * what was typed still there. The next window has what the page kept by itself. A list of the projects that is broken asks
 * before there is a board and is left as it is, and a data folder that cannot be used is named.
 *
 * It runs on a new data folder of its own.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { AppWindow, environmentOf, openWindow, stopAtTheEnd, until, withDebugging } from '../../../scripts/port-bench/app-window.mjs';
import { attachToPage, sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { findWaitingWindow } from '../../../scripts/port-bench/programs.mjs';
import {
  askToClose, colorBelowPage, commandLineOf, endProcesses, foregroundPid, hasShownWindow, identify, readProcesses, sendToWindow, windowsOf,
} from '../../../scripts/port-bench/system.mjs';
import { processesOf } from '../../../scripts/port-bench/linux-window.mjs';

const isLinux = process.platform === 'linux';
const program = path.resolve(process.argv[2] ?? fileURLToPath(new URL(`../../../target/debug/kangentic-app${isLinux ? '' : '.exe'}`, import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-starts-'));
const pictures = path.resolve(process.argv[3] ?? home);
const data = path.join(home, 'data');
fs.mkdirSync(data);
fs.mkdirSync(pictures, { recursive: true });
const env = environmentOf(data);
// Without it a window that a script opens is not the only one, and none waits after it.
const LIKE_A_PERSON = '--like-a-person';
const WM_CLOSE = 0x0010;
const say = (text) => console.log(text);
let app = null;
/** Ends the window that waited. Once it shows, it stays when the core ends. */
let endWaiting = () => {};
let passed = false;

/** Starts the program once more, and gives the code it ends with. */
function startAgain(environment) {
  const child = spawn(program, ['--unfocused', LIKE_A_PERSON], { env: environment, stdio: 'inherit' });
  const ended = new Promise((resolve) => { child.once('exit', resolve); });
  return Promise.race([ended, sleep(20_000).then(() => {
    child.kill();
    return 'a window of its own';
  })]);
}

function theWindowIsNotWhiteBelowItsPage() {
  const [window] = windowsOf((owner) => owner === app.pid, 'Tauri Window');
  // `#18181b`, which a window has in every theme as long as no settings are saved.
  assert.deepEqual(colorBelowPage(window), [0x18, 0x18, 0x1b]);
  say('the window has the color of its page below it, and no white');
}

async function theNextWindowWaits() {
  const first = app.pid;
  const { port } = app;
  const core = readProcesses().find((entry) => entry.parentPid === first && / core [\da-f]+-/.test(commandLineOf(entry.pid)));
  assert.ok(core, 'the window has a core');
  await app.beginTask('Kept');
  const kept = await app.createTask('Kept');
  await app.close();
  app = null;

  const own = { kind: 'port', executable: program };
  const waiting = await until('a window that waits', () => findWaitingWindow(own, core), 30_000);
  const isGone = () => identify(waiting.root.pid)?.startedAt !== waiting.root.startedAt;
  endWaiting = () => endProcesses([waiting.root]);
  // It is there before its page is, and the page has the port of the first one.
  await sleep(2_000);
  assert.equal(hasShownWindow(waiting.root.pid), false, 'nobody sees it');
  assert.notEqual(waiting.root.pid, first);
  say('the next window waits, and nobody sees it');

  const asked = performance.now();
  assert.equal(await startAgain(withDebugging(env, port)), 0, 'the start ends, because the window that waited shows');
  await until('it to show', () => hasShownWindow(waiting.root.pid));
  say(`it showed ${Math.round(performance.now() - asked)} ms after the start`);
  assert.notEqual(foregroundPid(), waiting.root.pid, 'it did not take the keyboard');

  const page = await attachToPage(port, { timeoutMs: 20_000, isAlive: () => !isGone() });
  app = new AppWindow({
    page,
    pid: waiting.root.pid,
    port,
    ended: async () => {
      await until('the window to end', isGone);
      return 0;
    },
    kill: endWaiting,
  });
  await app.boardIsThere();
  assert.equal(await app.cardOf('Kept'), kept, 'the board of now is in it');
  await app.beginTask('Made in the window that waited');
  await app.createTask('Made in the window that waited');
  say('the board can be used in it');

  // A program that takes the first window without a title for the main one, as .NET does, meets only the library's.
  const [hidden] = windowsOf((owner) => owner === waiting.root.pid, 'Tao Thread Event Target');
  assert.ok(hidden, 'the library has its own window');
  sendToWindow(hidden, WM_CLOSE, 0);
  await until('the window to go after a close message to the hidden one', isGone);
  app = null;
  say('a close message to the hidden window closed the app');
}

/** The browser of the window that waits has the folder that the browser of the next window needs. */
async function aStartThatNamesAProjectOpensItsOwn() {
  app = await openWindow({ program, env, args: [LIKE_A_PERSON] });
  const first = app.pid;
  const core = readProcesses().find((entry) => entry.parentPid === first && / core [\da-f]+-/.test(commandLineOf(entry.pid)));
  assert.ok(core, 'the window has a core');
  await app.page.evaluate(() => localStorage.setItem('drive-starts', 'kept'));
  await app.close();
  app = null;
  const waiting = await until('a window that waits', () => findWaitingWindow({ kind: 'port', executable: program }, core), 30_000);
  endWaiting = () => endProcesses([waiting.root]);
  // Its browser runs by then.
  await sleep(2_000);
  // No project lies there, so the board is the one that was open last.
  app = await openWindow({ program, env, args: [LIKE_A_PERSON, `--cwd=${path.join(home, 'no project')}`] });
  assert.notEqual(app.pid, waiting.root.pid);
  await until('the window that waited to end', () => identify(waiting.root.pid)?.startedAt !== waiting.root.startedAt);
  assert.equal(await app.page.evaluate(() => localStorage.getItem('drive-starts')), 'kept');
  say('another browser has what the page kept by itself');
  await app.close();
  app = null;
  say('a start that names a project opened its own window, and the one that waited ended');
}

async function aProgramThatClosesAllClosesIt() {
  app = await openWindow({ program, env, args: [LIKE_A_PERSON] });
  const { pid } = app;
  const started = identify(pid)?.startedAt;
  say(`${askToClose(pid)} windows were asked to close`);
  await until('the window to go after a close message to each', () => identify(pid)?.startedAt !== started);
  app = null;
  say('a close message to every window closed the app');
}

/** The browser writes it into its folder when it ends, and another one reads it there. */
async function theNextWindowHasWhatThePageKept() {
  app = await openWindow({ program, env });
  const first = app.pid;
  await app.page.evaluate(() => localStorage.setItem('drive-starts', 'kept'));
  await app.close();
  app = await openWindow({ program, env });
  assert.notEqual(app.pid, first);
  assert.equal(await app.page.evaluate(() => localStorage.getItem('drive-starts')), 'kept');
  await app.close();
  app = null;
  say('the next window has what the page kept by itself');
}

async function aSecondStartOpensNoWindow() {
  const windows = () => processesOf(fs.realpathSync(program), (words) => words[0]?.startsWith('--')).map(({ pid }) => pid);
  const before = windows();
  assert.equal(before.length, 1);
  assert.equal(await startAgain(env), 0, 'the second start ends');
  assert.deepEqual(windows(), before, 'and the first window is the only one');
  say('a second start opened no second window');
}

async function aCoreThatDiesComesBack() {
  // It runs from a copy of the program, so it is found by what it was told and by its data folder.
  const cores = () => fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).filter((name) => {
    try {
      const isCore = fs.readFileSync(`/proc/${name}/cmdline`, 'utf8').split('\0')[1] === 'core';
      return isCore && fs.readFileSync(`/proc/${name}/environ`, 'utf8').split('\0').includes(`KANGENTIC_DATA_DIR=${data}`);
    } catch {
      // It ended in between.
      return false;
    }
  }).map(Number);
  const [core, ...more] = cores();
  assert.ok(core && more.length === 0, 'there is one core');

  await app.beginTask('Typed before the core died');
  process.kill(core, 'SIGKILL');
  await until('another core', () => cores().some((pid) => pid !== core), 30_000);
  const typed = await app.page.evaluate(() => document.querySelector('[data-testid="new-task-dialog"] input[placeholder="Task title"]')?.value);
  assert.equal(typed, 'Typed before the core died', 'the open dialog keeps what was typed');
  const made = await app.createTask('Typed before the core died');
  assert.equal(await app.columnOf(made), 'To Do');
  assert.ok((await app.ask('task:list')).some(({ id }) => id === made), 'the new core has it');
  say('the core was killed, came back under the open window, and saved what had been typed before');
}

/** The browser of a window that was ended goes later than the window. Each start of a script has a port of its own, so that browser has other options. */
async function aStartWaitsForTheLastBrowser() {
  for (let round = 0; round < 5; round += 1) {
    app = await openWindow({ program, env });
    app.kill();
    app = await openWindow({ program, env });
    await app.close();
    app = null;
  }
  say('a start right after a window was ended opened its own, five times');
}

/** Starts the program with no driver, for what shows before there is a page. */
function startAlone(environment) {
  const child = spawn(program, ['--unfocused'], { env: environment, stdio: ['ignore', 'pipe', 'pipe'] });
  const started = { child, code: null, said: '' };
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (bytes) => { started.said += bytes; });
  child.once('exit', (code) => { started.code = code; });
  return started;
}

/** The names of the windows of the app that are on the screen. */
function namesOfWindows() {
  const ask = (...words) => execFileSync('xdotool', words, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  try {
    return ask('search', '--onlyvisible', '--class', 'kangentic').split('\n').map((id) => ({ id, name: ask('getwindowname', id) }));
  } catch {
    // It answers with an error when there is none.
    return [];
  }
}

const pictureOfTheScreen = (name) => execFileSync('import', ['-window', 'root', path.join(pictures, name)]);

/** The database of all projects holds junk. The question comes, Quit ends the program, and the file is as it was. */
async function aBrokenListOfProjectsAsks() {
  const broken = path.join(home, 'broken');
  fs.mkdirSync(broken);
  const file = path.join(broken, 'index.db');
  const junk = Buffer.from('this is no database '.repeat(500));
  fs.writeFileSync(file, junk);
  const environment = environmentOf(broken);
  const started = startAlone(environment);
  try {
    // The window of the app has a longer name.
    const question = await until('the question', () => namesOfWindows().find(({ name }) => name === 'Kangentic'), 30_000).catch((error) => {
      pictureOfTheScreen('no-question.png');
      throw new Error(`${error.message}. It said "${started.said.trim()}", ended with ${started.code} and showed ${JSON.stringify(namesOfWindows())}`);
    });
    await sleep(1_000);
    pictureOfTheScreen('broken-database.png');
    assert.deepEqual(fs.readFileSync(file), junk, 'the file waits for the answer');
    execFileSync('xdotool', ['windowactivate', '--sync', question.id, 'key', 'Escape']);
    await until('the program to end', () => started.code !== null).catch((error) => {
      pictureOfTheScreen('after-quit.png');
      throw new Error(`${error.message}. It said "${started.said.trim()}", and showed ${JSON.stringify(namesOfWindows())}`);
    });
    assert.deepEqual(fs.readFileSync(file), junk, 'the file is as it was');
    say(`a broken list of the projects asked ("${question.name}"), and Quit left the file alone`);
  } finally {
    started.child.kill();
    say(stopAtTheEnd(program, environment));
  }
}

/** A file has the name of the data folder. */
async function aFolderThatCannotBeUsedIsNamed() {
  const place = path.join(home, 'no-folder');
  fs.writeFileSync(place, 'a file');
  const started = startAlone(environmentOf(place));
  try {
    await until('the program to end or to show something', () => started.code !== null || namesOfWindows().length > 0, 30_000);
    await sleep(2_000);
    pictureOfTheScreen('no-folder.png');
    const shown = namesOfWindows().map(({ name }) => name);
    assert.ok(started.said.includes(place), `it names the folder. It said "${started.said.trim()}", ended with ${started.code} and showed ${JSON.stringify(shown)}`);
    assert.equal(fs.readFileSync(place, 'utf8'), 'a file');
    say(`a data folder that cannot be used is named: ${started.said.trim()}`);
  } finally {
    started.child.kill();
  }
}

try {
  app = await openWindow({ program, env, args: [LIKE_A_PERSON] });
  if (isLinux) {
    await aSecondStartOpensNoWindow();
    await aCoreThatDiesComesBack();
    await app.close();
    app = null;
    await theNextWindowHasWhatThePageKept();
    await aBrokenListOfProjectsAsks();
    await aFolderThatCannotBeUsedIsNamed();
  } else {
    theWindowIsNotWhiteBelowItsPage();
    await theNextWindowWaits();
    execFileSync(program, ['stop'], { env, stdio: 'ignore' });
    await aStartThatNamesAProjectOpensItsOwn();
    execFileSync(program, ['stop'], { env, stdio: 'ignore' });
    await aProgramThatClosesAllClosesIt();
    execFileSync(program, ['stop'], { env, stdio: 'ignore' });
    await aStartWaitsForTheLastBrowser();
  }
  passed = true;
} catch (error) {
  if (app) await app.picture(path.join(pictures, 'failed.png')).catch(() => {});
  throw error;
} finally {
  app?.kill();
  if (app?.kill !== endWaiting) endWaiting();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  try { removeFolder(passed ? home : path.join(data, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}, pictures: ${pictures}`);
}
