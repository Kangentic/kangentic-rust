/**
 * Tells the original and the port that Windows ends the session, and compares what each writes down of its run. Nobody is
 * signed out: the two messages go to one window of the program that this script started, and to no other.
 *
 *   npm run build
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/compare-session-end.mjs [a debug build of the port]
 *
 * Each runs on a new home of its own. An end that is called off changes nothing. The one that comes is written as clean, by
 * the system, no core comes back after it, and the next start begins a new record. The port's core hears it without a window of
 * the app too. A sleep before that is written down once, however often Windows says it. Windows only.
 *
 * A debug build, because its core runs from a copy in the home. That is how this script knows its own core from any other.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { buildEnvironment, describeProgram, homeFolders, startProgram } from '../../../scripts/port-bench/programs.mjs';
import { executableOf, readProcesses, sendToWindow, windowsOf } from '../../../scripts/port-bench/system.mjs';
import { firstProject } from '../../../scripts/port-bench/test-project.mjs';

const WM_QUERYENDSESSION = 0x0011;
const WM_ENDSESSION = 0x0016;
const WM_POWERBROADCAST = 0x0218;
const PBT_APMSUSPEND = 0x0004;
const PBT_APMRESUMEAUTOMATIC = 0x0012;
/** The core's own, in `crates/main/core/src/startup/system_events.rs`. */
const CORE_WINDOW = 'KangenticPortSystemEvents';
/** Chromium's, which hears of a sleep for the original. */
const POWER_WINDOW = 'Base_PowerMessageWindow';
/** Longer than the 5 s after which a core starts its services without a board. */
const COMES_BACK_WITHIN = 8_000;

const port = path.resolve(process.argv[2] ?? fileURLToPath(new URL('../../../target/debug/kangentic-app.exe', import.meta.url)));
const work = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'compare-session-end-')));
const say = (text) => console.log(text);

async function until(what, find, longest = 30_000) {
  const deadline = Date.now() + longest;
  while (Date.now() < deadline) {
    const found = find();
    if (found) return found;
    await sleep(100);
  }
  throw new Error(`waited for ${what}`);
}

function makeHome(name) {
  const home = path.join(work, name);
  const folders = homeFolders(home);
  const inside = ['Roaming', 'Local'].map((one) => path.join(folders.user, 'AppData', one));
  for (const folder of [folders.project, folders.temporary, ...inside]) fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(folders.settings, JSON.stringify({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, autoUpdate: false, stayAwake: false,
    windowBounds: { x: 60, y: 40, width: 1000, height: 700 }, windowMaximized: false,
  }));
  return { home, folders };
}

/** A program that is being replaced leaves the file away for a moment. */
function recordOf({ data }) {
  try {
    return JSON.parse(fs.readFileSync(path.join(data, 'analytics-run.json'), 'utf8'));
  } catch {
    return null;
  }
}

/** A sleep writes down that the run is alive. Gives whether the second message of one sleep wrote nothing. */
async function sleeps(name, window, folders) {
  const at = () => recordOf(folders)?.at;
  const tell = (event) => assert.equal(sendToWindow(window, WM_POWERBROADCAST, event), 1, name);
  const began = at();
  tell(PBT_APMSUSPEND);
  await until('the sleep in the record', () => at() && at() !== began);
  const first = at();
  tell(PBT_APMSUSPEND);
  await sleep(1_000);
  const isOnce = at() === first;
  const last = at();
  tell(PBT_APMRESUMEAUTOMATIC);
  tell(PBT_APMSUSPEND);
  await until('the next sleep in the record', () => at() && at() !== last);
  tell(PBT_APMRESUMEAUTOMATIC);
  return isOnce;
}

async function play(program, { withoutWindow = false } = {}) {
  const isPort = program.kind === 'port';
  const name = `${program.kind}${withoutWindow ? '-without-window' : ''}`;
  const { home, folders } = makeHome(name);
  let current = null;
  const start = async () => {
    const running = await startProgram(program, home, { logFile: path.join(work, `${name}.log`), environment: firstProject() });
    current = running;
    running.sendToBack();
    return running;
  };
  const isOfThisCore = (pid) => executableOf(pid)?.toLowerCase().startsWith(`${home}${path.sep}`.toLowerCase());
  const running = await start();
  const hears = () => (isPort ? windowsOf(isOfThisCore, CORE_WINDOW) : windowsOf((pid) => pid === running.root.pid));
  try {
    const [window, ...others] = await until('the window that hears it', () => hears().length > 0 && hears());
    assert.equal(others.length, 0, `${name} has one window to tell, and not ${[window, ...others]}`);
    await until('the record of this run', () => recordOf(folders)?.exit === null);
    if (withoutWindow) {
      // The bench would end the core of a debug build with its window.
      running.page.send('Runtime.evaluate', { expression: 'window.close()' }).catch(() => {});
      await until('the window to go', () => executableOf(running.root.pid) === null);
    }

    const [power] = isPort ? [window] : windowsOf((pid) => pid === running.root.pid, POWER_WINDOW);
    const oneSleepOnce = await sleeps(name, power, folders);

    assert.equal(sendToWindow(window, WM_QUERYENDSESSION, 0), 1, `${name} does not hold Windows up`);
    sendToWindow(window, WM_ENDSESSION, 0);
    await sleep(500);
    assert.equal(recordOf(folders).exit, null, `${name} goes on after an end that was called off`);

    const began = Date.now();
    sendToWindow(window, WM_ENDSESSION, 1);
    say(`${name}: Windows waited ${Date.now() - began} ms`);
    const { exit, quitBy, ...rest } = recordOf(folders);
    if (isPort) await until('the core to end by itself', () => !hears().includes(window), 5_000);
    let coresAfter = 0;
    let exitLater = exit;
    if (isPort && !withoutWindow) {
      await sleep(COMES_BACK_WITHIN);
      coresAfter = readProcesses().filter((entry) => isOfThisCore(entry.pid)).length;
      exitLater = recordOf(folders)?.exit;
    }
    current = null;
    await running.stop({ closes: !withoutWindow });

    await start();
    const next = await until('the record of the next run', () => recordOf(folders)?.exit === null && recordOf(folders));
    return { exit, quitBy, oneSleepOnce, coresAfter, exitLater, keys: Object.keys(rest).sort(), next: { exit: next.exit, keys: Object.keys(next).sort() } };
  } finally {
    await current?.stop();
    if (isPort) execFileSync(program.executable, ['stop'], { env: buildEnvironment(home) });
  }
}

// Each has a home and a program of its own, so they play side by side.
const ofPort = describeProgram(`port:${port}`);
const plays = await Promise.allSettled([
  play(describeProgram('electron-build')),
  play(ofPort),
  play(ofPort, { withoutWindow: true }),
]);
const failed = plays.filter(({ status }) => status === 'rejected').map(({ reason }) => reason);
if (failed.length > 0) throw new AggregateError(failed, failed.map(({ message }) => message).join('\n'));
const [expected, ...ofThePort] = plays.map(({ value }) => value);
say(`the original: ${JSON.stringify(expected)}`);
assert.deepEqual([expected.exit, expected.quitBy, expected.oneSleepOnce], ['clean', 'os', true]);
for (const [index, played] of ofThePort.entries()) {
  say(`the port${index === 1 ? ', without a window of the app' : ''}: ${JSON.stringify(played)}`);
}
for (const played of ofThePort) assert.deepEqual(played, expected);
say('the port is equal, without a window of the app too');
removeFolder(work);
