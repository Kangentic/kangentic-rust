/**
 * That a minimized window never takes the front of the screen, and with it the keyboard, from the program somebody works in. A preview
 * opens like that. It starts the app and starts it again on the same data, over and over, and notes every change of the front.
 *
 *   node scripts/port-chromium.mjs ready     (its browser)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app --features devtools     (only such a program knows `--minimized`)
 *   node crates/app/drive-front.mjs [the program] [--rounds=<how often>] [--alone=<phase>,<phase>]
 *
 * With `--alone` nobody sits at the computer. It then plays the rounds for each phase it names, with the time set to 0 for which
 * Windows keeps the front from other programs, so that one that asks gets it. It clicks for that, so only a computer of GitHub plays it.
 *
 *   asks     beside a program that has the front
 *   passing  beside windows that come and go
 *   leaving  the window in front closes just before the app's is shown, a little earlier each time. Such a start loads its page once
 *   nobody   with no window in front, as in the moment after one has closed. Such a start loads its page once
 *
 * It runs on new data folders of its own, and starts no agent. Windows only.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { environmentOf, openWindow, stopAtTheEnd, until } from '../../scripts/port-bench/app-window.mjs';
import { sleep } from '../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../scripts/port-bench/folders.mjs';
import { wasLeft, watchFront } from '../../scripts/port-bench/front-watch.mjs';
import { describeWindow, foregroundPid, frontHandle, windowStatesOf } from '../../scripts/port-bench/system.mjs';

const words = process.argv.slice(2);
const program = path.resolve(words.find((word) => !word.startsWith('--')) ?? fileURLToPath(new URL('../../target/debug/kangentic-app.exe', import.meta.url)));
const rounds = Number(words.find((word) => word.startsWith('--rounds='))?.slice('--rounds='.length) ?? 3);
assert.ok(Number.isInteger(rounds) && rounds > 0, 'the rounds are a number');
const phases = words.find((word) => word.startsWith('--alone='))?.slice('--alone='.length).split(',') ?? [];
for (const phase of phases) assert.ok(['asks', 'passing', 'leaving', 'nobody'].includes(phase), `${phase} is no phase`);
/** The class of every window that the app opens. */
const WINDOW_CLASS = 'Tauri Window';
/** A page can ask for the keyboard some time after it is there. */
const LINGER_MS = 700;

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-front-'));
const say = (text) => console.log(text);
const front = await watchFront();
/** Every process of a window that was opened here. */
const opened = new Set();
const isOurs = ({ pid, program: name }) => opened.has(pid) || name.toLowerCase() === 'kangentic-chromium.exe';
const taken = [];
/** The changes to a window that Windows names and nobody can describe. They are only said, because it may be anybody's. */
let nameless = 0;
/** The rounds that did not get to their end, with the reason. */
const broken = [];
const MOST_BROKEN = 4;

/** One start: the board, and its page loaded again, as a preview does when a newer page is built. `before` prepares the front. */
async function open(env, what, { before = async () => {}, loadsAgain = true } = {}) {
  await before();
  const from = Date.now();
  front.step(`${what}: the program starts`);
  const app = await openWindow({ program, env, args: ['--minimized'] });
  opened.add(app.pid);
  front.step(`${what}: the board is there`);
  try {
    const shown = windowStatesOf(app.pid).filter((window) => window.isVisible && window.hasTitle);
    assert.ok(shown.length > 0 && shown.every((window) => window.isMinimized), `${what}: the window is minimized`);
    await sleep(LINGER_MS);
    if (loadsAgain) {
      front.step(`${what}: the page loads again`);
      await app.page.evaluate(() => { window.isOfBefore = true; setTimeout(() => location.reload(), 0); });
      await app.page.waitFor(() => !window.isOfBefore && document.readyState === 'complete', undefined, { timeoutMs: 60_000, what: 'the page to load again' });
      await app.boardIsThere();
      front.step(`${what}: the board is there again`);
      await sleep(LINGER_MS);
    }
    front.step(`${what}: the window closes`);
    await app.close();
  } catch (error) {
    app.kill();
    throw error;
  }
  const own = (await front.changesTo(isOurs)).filter(({ at }) => at >= from);
  nameless += (await front.changesTo(({ pid }) => pid === 0)).filter(({ at }) => at >= from).length;
  if (own.length === 0) return;
  taken.push({ what, wasLeft: own.every(wasLeft) });
  say(`${what}: the app had the front.\n${await front.story(from)}`);
}

/** The core ends in between, as it does at a restart that a preview is asked for from outside. */
async function play(phase, how) {
  const began = Date.now();
  const before = taken.length;
  for (let round = 1; round <= rounds; round += 1) {
    const roundBegan = Date.now();
    const data = path.join(home, `data-${opened.size}-${round}`);
    fs.mkdirSync(data);
    const env = environmentOf(data);
    try {
      await open(env, `${phase}, start ${round}`, how);
      execFileSync(program, ['stop'], { env, encoding: 'utf8' });
      await open(env, `${phase}, restart ${round}`, how);
    } catch (error) {
      // The others still say who had the front.
      broken.push(`${phase}, round ${round}: ${error.message}`);
      say(`${broken.at(-1)}\n${await front.story(roundBegan)}`);
      if (broken.length > MOST_BROKEN) throw error;
    } finally {
      const said = stopAtTheEnd(program, env);
      if (broken.length > 0) say(said);
    }
    removeFolder(data);
  }
  say(`${phase}: ${rounds} rounds of a start and a restart in ${Math.round((Date.now() - began) / 1000)} s, and the app had the front in ${taken.length - before}. A window that nobody can describe had it ${nameless} times so far`);
}

const helper = (...given) => spawn('powershell', ['-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', fileURLToPath(new URL('../../scripts/port-ci/window-hand/passing-program.ps1', import.meta.url)), ...given], { stdio: 'inherit' });
const isShown = (pid) => windowStatesOf(pid).some((window) => window.isVisible && window.hasTitle);

/** The windows of that program have to be seen in front once for each window of the app, or the phase shows nothing. */
async function playBeside(phase, given, how) {
  const beside = helper(...given);
  try {
    await until('the windows of the other program', () => isShown(beside.pid));
    await play(phase, how);
    const seen = (await front.changesTo(({ pid }) => pid === beside.pid)).length;
    say(`${phase}: the other program had the front ${seen} times`);
    assert.ok(seen >= rounds * 2, 'its windows had the front for each window of the app');
  } finally {
    beside.kill();
  }
}

async function playAlone() {
  const hand = await import('../../scripts/port-ci/window-hand/input.mjs');
  const other = foregroundPid();
  assert.notEqual(other, 0, 'a program is in front');

  /** Sets the time through a window that has the front, because Windows takes it from no other. Gives that window's process. */
  const setLockTime = async (milliseconds) => {
    const passing = helper('-LockTime', String(milliseconds));
    await until('the passing window', () => isShown(passing.pid));
    await sleep(300);
    front.step('a passing window is clicked, and closes');
    await hand.click({ x: 1300, y: 900 });
    await until('the passing window to go', () => passing.exitCode !== null);
    assert.equal(hand.lockTime(), milliseconds, 'Windows took the time');
    await hand.click({ x: 1700, y: 900 });
    await until('the program in front to be the one from before', () => foregroundPid() === other);
    return passing.pid;
  };

  const usual = hand.lockTime();
  say(`Windows keeps the front from other programs for ${usual} ms after an input`);
  const passed = await setLockTime(0);
  try {
    // The watch has to see that window come and go, or it would say nothing of the app either.
    assert.ok((await front.changesTo(({ pid }) => pid === passed)).length > 0, 'the watch saw the passing window');
    if (phases.includes('leaving')) await playBeside('as the window in front closes', ['-LeavesFor', WINDOW_CLASS], { loadsAgain: false });
    if (phases.includes('asks')) await play('without the lock of Windows');
    if (phases.includes('passing')) await playBeside('beside windows that come and go', ['-ComesAndGoes']);
    if (phases.includes('nobody')) {
      const hidden = [];
      try {
        // Windows leaves the front to a hidden window. Only when one in front closes and no other can be seen, nobody has it.
        const before = async () => {
          for (let tries = 0; tries < 10 && frontHandle() !== 0; tries += 1) {
            const inFront = describeWindow(frontHandle());
            if (inFront.isVisible) {
              hand.hide(inFront.handle);
              hidden.push(inFront);
              say(`out of sight: "${inFront.title}" (class ${inFront.className}) of ${inFront.program}`);
            }
            const passing = helper('-LockTime', '0');
            await until('the passing window', () => isShown(passing.pid));
            await sleep(300);
            await hand.click({ x: 1300, y: 900 });
            await until('the passing window to go', () => passing.exitCode !== null);
            await sleep(300);
          }
          const left = frontHandle();
          assert.equal(left, 0, `no window is in front, and not ${left === 0 ? '' : JSON.stringify(describeWindow(left))}`);
        };
        await play('with no window in front', { before, loadsAgain: false });
      } finally {
        for (const { handle } of hidden) hand.showAgain(handle);
      }
    }
  } finally {
    await hand.click({ x: 1700, y: 900 });
    await setLockTime(usual);
  }
}

try {
  if (phases.length > 0) await playAlone();
  else await play('as usual');
  assert.deepEqual(taken, [], 'the minimized window never had the front');
  assert.deepEqual(broken, [], 'every round got to its end');
  say('Front: passed');
} finally {
  await front.end();
  try { removeFolder(home); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
}
