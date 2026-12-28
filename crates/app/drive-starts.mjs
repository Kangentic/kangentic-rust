/**
 * What happens around a window of the Rust app, which 0.74.0 has not: a core that goes on without a window.
 *
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive-starts.mjs [the program]
 *
 * On Windows the core has the next window ready once the first is closed. The next start shows that very window, with
 * what changed meanwhile.
 *
 * On Linux, in the container (`node scripts/port-box.mjs window starts`), because this ends a process and asks for the
 * keyboard: a second start brings no second window, and a core that is killed under an open window comes back under it, with
 * what was typed still there.
 *
 * It runs on a new data folder of its own.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { AppWindow, environmentOf, openWindow, until, withDebugging } from '../../scripts/port-bench/app-window.mjs';
import { attachToPage, sleep } from '../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../scripts/port-bench/folders.mjs';
import { findWaitingWindow } from '../../scripts/port-bench/programs.mjs';
import { commandLineOf, foregroundPid, hasShownWindow, identify, readProcesses } from '../../scripts/port-bench/system.mjs';
import { processesOf } from '../../scripts/port-bench/webdriver.mjs';

const isLinux = process.platform === 'linux';
const program = path.resolve(process.argv[2] ?? fileURLToPath(new URL(`../../target/debug/kangentic-app${isLinux ? '' : '.exe'}`, import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-starts-'));
const data = path.join(home, 'data');
fs.mkdirSync(data);
const env = environmentOf(data);
// Without it a window that a script opens is not the only one, and none waits after it.
const LIKE_A_PERSON = '--like-a-person';
const say = (text) => console.log(text);
let app = null;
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

  const page = await attachToPage(port, { timeoutMs: 20_000, isAlive: () => identify(waiting.root.pid) !== null });
  const isGone = () => identify(waiting.root.pid)?.startedAt !== waiting.root.startedAt;
  app = new AppWindow({
    page,
    pid: waiting.root.pid,
    port,
    ended: async () => {
      await until('the window to end', isGone);
      return 0;
    },
    kill: () => { if (!isGone()) process.kill(waiting.root.pid); },
  });
  await app.boardIsThere();
  assert.equal(await app.cardOf('Kept'), kept, 'the board of now is in it');
  await app.beginTask('Made in the window that waited');
  await app.createTask('Made in the window that waited');
  say('the board can be used in it');
  await app.close();
  app = null;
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

try {
  app = await openWindow({ program, env, args: [LIKE_A_PERSON] });
  if (isLinux) {
    await aSecondStartOpensNoWindow();
    await aCoreThatDiesComesBack();
    await app.close();
    app = null;
  } else {
    await theNextWindowWaits();
  }
  passed = true;
} catch (error) {
  if (app) await app.picture(path.join(home, 'failed.png')).catch(() => {});
  throw error;
} finally {
  app?.kill();
  // The window that waits goes with its core.
  say(execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim());
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  try { removeFolder(passed ? home : path.join(data, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}`);
}
