/**
 * How long an installed app takes from its start to its board, beside an installed Electron app (`OLD_VERSION`), on new computers of GitHub:
 *
 *   node scripts/port-moves/starts.mjs seed <folder of the old app> <file for the board>
 *   node scripts/port-moves/starts.mjs measure port <on|off> <that file> <folder of this version> <folder of the next one>
 *   node scripts/port-moves/starts.mjs measure old <on|off> <that file> <folder of the old app>
 *   node scripts/port-moves/starts.mjs table <folder with the results>
 *
 * `seed` fills a board of 100 tasks on a computer of its own, because a computer that measures may not have run the app before.
 * `measure` has one program on each computer: both go into the same folder, and share files of Windows that the first one would have
 * read. `on` and `off` are for the virus scanner of Windows, which people have and GitHub switches off. Nothing looks into the installed files before the first start, or that would be no first one. `table` runs anywhere.
 *
 * Its clock is the screen (`start-pictures.mjs`). For the Rust app the steps of the start stand beside it, and the old app is started once more at
 * the end with a port for its page, whose own clock is compared with the screen. These computers have no graphics card. So the numbers
 * compare the two programs, and say nothing of how long a person waits.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { attachToPage, freePort, sleep } from '../port-bench/cdp.mjs';
import { watchFirstClick } from '../port-bench/page-probes.mjs';
import { buildEnvironment, describeProgram, homeFolders, SCREEN, withoutNews } from '../port-bench/programs.mjs';
import { copyHome, seedHome } from '../port-bench/seed.mjs';
import { readMarks } from '../port-bench/start.mjs';
import { bytesFromDisk, placeOf, waitForQuiet, watchTheScreen } from '../port-bench/system.mjs';
import { OLD_VERSION } from '../port-old-app.mjs';
import { powershell } from '../port-sign-windows.mjs';
import { tellLogs } from './feed.mjs';
import { forgetFiles } from './file-cache.mjs';
import { installedApp, only } from './installed.mjs';
import { areaOf, hasTime, KINDS, pngOf, readStart, shareOfChange, startTables } from './start-pictures.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const RESULTS = path.join(ROOT, 'dist', 'port-moves', 'starts');
const CARDS = 100;
/** One pixel of this many, in both directions. */
const LOOK_STEP = 4;
/** Windows makes some 30 ms of it, with the look itself. */
const BETWEEN_LOOKS_MS = 15;
/** The board is settled when so little changed for so long, and never before the first of these. */
const [LEAST_MS, STILL_MS, LONGEST_MS] = [12_000, 5_000, 90_000];
const STILL = 0.002;
const QUIET_PERCENT = 10;
const LATER_STARTS = 2;
const COLD_STARTS = 3;
/** What the app writes when it no longer waits for its board to begin the rest. The board still comes, and the screen has its time. */
const GAVE_UP = ['the first board took too long', 'no window has said that its board can be used'];
const TAR = path.join(process.env.SystemRoot ?? '', 'System32', 'tar.exe');

/** At once, because Windows keeps what goes through `console.log` into a pipe until the script waits. */
const say = (text) => fs.writeSync(1, `== ${new Date().toISOString().slice(11, 19)} ${text}\n`);

/** Fills the board of the old app, and packs all but what its browser kept. */
async function seed(oldFolder, file) {
  const app = installedApp();
  app.runInstaller(only(oldFolder, '.exe'));
  // `seedHome` starts nothing that could look for an update.
  fs.rmSync(path.join(app.place, 'resources', 'app-update.yml'), { force: true });
  const home = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'starts-')), 'home');
  await seedHome(describeProgram(`electron-packaged:${app.program}`), home, path.join(path.dirname(home), 'seed.txt'), CARDS);
  fs.rmSync(path.join(home, 'user-data'), { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  fs.mkdirSync(path.dirname(path.resolve(file)), { recursive: true });
  execFileSync(TAR, ['-cf', path.resolve(file), '-C', home, '.'], { stdio: 'inherit' });
  say(`a board of ${CARDS} tasks lies in ${path.basename(file)}, with ${Math.round(fs.statSync(file).size / 1024 / 1024)} MB`);
}

/** Whether Windows looks for viruses here. */
const scanner = () => JSON.parse(powershell(`$is = Get-MpComputerStatus; $set = Get-MpPreference
  [ordered]@{ mode = $is.AMRunningMode; realTime = $is.RealTimeProtectionEnabled; onAccess = $is.OnAccessProtectionEnabled; behavior = $is.BehaviorMonitorEnabled; isOff = $set.DisableRealtimeMonitoring; leftOut = @($set.ExclusionPath) } | ConvertTo-Json -Compress`));

/** What a start without a window leaves behind: who may read the folder, what the browser wrote, and what Windows noted of the last minutes. */
function tellWhy({ place }) {
  const tell = (what, read) => {
    try { say(`${what}: ${read()}`); } catch (error) { say(`${what}: not there, ${error.message.split('\n')[0]}`); }
  };
  for (const folder of [place, path.join(place, 'chromium')]) tell(`who may read ${path.basename(folder)}`, () => execFileSync('icacls', [folder], { encoding: 'utf8' }));
  tell('the browser wrote', () => fs.readFileSync(path.join(place, 'chromium', 'debug.log'), 'utf8'));
  const since = '(Get-Date).AddMinutes(-3)';
  const event = 'ForEach-Object { "$($_.TimeCreated) $($_.ProviderName) $($_.Id) $($_.Message)" }';
  for (const log of ['Application', 'System', 'Microsoft-Windows-Windows Defender/Operational', 'Microsoft-Windows-CodeIntegrity/Operational']) {
    tell(`Windows noted in ${log}`, () => powershell(`Get-WinEvent -FilterHashtable @{ LogName = '${log}'; StartTime = ${since} } -MaxEvents 20 -ErrorAction SilentlyContinue | ${event}`));
  }
}

/** People have the scanner of Windows. GitHub may have switched it off, or left out whole drives. Both programs get it the same way. */
async function setScanner(isOn) {
  const before = scanner();
  say(`the scanner before: ${JSON.stringify(before)}`);
  const after = isOn ? await switchScannerOn() : before;
  // Its numbers would stand in the table of the other setting.
  assert.ok([after.realTime, after.onAccess].every((is) => is === isOn), `the scanner is not ${isOn ? 'on' : 'off'}`);
  return { before, after };
}

async function switchScannerOn() {
  try {
    powershell(`$left = @((Get-MpPreference).ExclusionPath | Where-Object { $_ }); if ($left.Count -gt 0) { Remove-MpPreference -ExclusionPath $left }
      Set-MpPreference -DisableRealtimeMonitoring $false -DisableBehaviorMonitoring $false -DisableIOAVProtection $false`);
    await sleep(10_000);
  } catch (error) {
    say(`the scanner cannot be changed: ${error.message.split('\n')[0]}`);
  }
  const after = scanner();
  say(`the scanner now: ${JSON.stringify(after)}`);
  return after;
}

/** How often the app has written that it gave up on its board. */
function timesGivenUp(data) {
  const logs = fs.readdirSync(data, { recursive: true }).filter((name) => name.endsWith('.log')).map((name) => fs.readFileSync(path.join(data, name), 'utf8'));
  return GAVE_UP.reduce((total, words) => total + logs.reduce((sum, log) => sum + log.split(words).length - 1, 0), 0);
}

/** When the page itself says that its first cards are there, in milliseconds since the start. */
async function boardOfThePage(port, isAlive, spawnedAt) {
  const page = await attachToPage(port, { timeoutMs: LONGEST_MS, isAlive, everyMs: 40 });
  try {
    const words = { card: SCREEN.card, count: CARDS, button: '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]', answer: '[data-testid="new-task-dialog"]' };
    return (await page.evaluateWhenReady(watchFirstClick, words)).board - spawnedAt;
  } finally {
    page.close();
  }
}

function pictureOfTheScreen(name) {
  const screen = watchTheScreen(1);
  fs.writeFileSync(path.join(RESULTS, `${name}.png`), pngOf({ ...screen, pixels: screen.look() }));
  screen.close();
}

/** Starts the app and looks at the screen until nothing changes any more. */
async function watchStart({ app, home, isPort, kind, name, hasPage }) {
  const { project, data } = homeFolders(home);
  const marksFile = path.join(home, `marks-${name}.txt`);
  const env = buildEnvironment(home, { KANGENTIC_START_MARKS: marksFile });
  const port = hasPage ? await freePort() : null;
  const words = isPort ? [] : [`--user-data-dir=${path.join(home, 'user-data')}`, ...(hasPage ? [`--remote-debugging-port=${port}`] : [])];
  const givenUp = timesGivenUp(data);
  await waitForQuiet(QUIET_PERCENT);
  const screen = watchTheScreen(LOOK_STEP);
  const all = { left: 0, top: 0, right: screen.width, bottom: screen.height };
  try {
    const frames = [{ at: 0, disk: 0, pixels: screen.look() }];
    if (kind === 'cold') {
      forgetFiles();
      await sleep(1_000);
    }
    const disk = bytesFromDisk();
    const spawnedAt = Date.now();
    const child = spawn(app.program, words, { cwd: project, env, stdio: 'ignore' });
    let ended = false;
    child.once('error', (error) => { ended = error.message; });
    child.once('exit', (code) => { ended = `with ${code}`; });
    const ofThePage = hasPage ? boardOfThePage(port, () => !ended, spawnedAt).catch((error) => error.message) : null;
    let [changedAt, lookedAt, longestGap] = [0, 0, 0];
    for (;;) {
      const at = Date.now() - spawnedAt;
      const pixels = screen.look();
      longestGap = Math.max(longestGap, at - lookedAt);
      lookedAt = at;
      const last = frames.at(-1);
      if (!pixels.equals(last.pixels)) {
        if (shareOfChange(pixels, last.pixels, screen.width, all) > STILL) changedAt = at;
        frames.push({ at, disk: bytesFromDisk() - disk, pixels });
      }
      if (at > LEAST_MS && at - changedAt > STILL_MS) break;
      assert.ok(at < LONGEST_MS, `${name}: the screen does not come to rest`);
      await sleep(BETWEEN_LOOKS_MS);
    }
    const [window, ...others] = app.shown();
    assert.ok(window && others.length === 0, `${name}: ${others.length + (window ? 1 : 0)} windows${ended ? `, and the program ended ${ended}` : ''}`);
    const area = areaOf(placeOf({ handle: app.handleOf(window.pid) }), screen);
    const read = readStart(frames, screen.width, area);
    const keep = (index, what) => fs.writeFileSync(path.join(RESULTS, `${name}-${what}.png`), pngOf({ ...screen, pixels: frames[index].pixels }));
    // The one before the board shows whether the clock took the right moment.
    keep(Math.max(read.board - 1, 0), 'before');
    keep(read.board, 'board');
    if (read.back >= 0) keep(read.back, 'back');
    pictureOfTheScreen(`${name}-settled`);
    const marks = Object.fromEntries(Object.entries(readMarks(marksFile, spawnedAt)).map(([step, at]) => [step, at - spawnedAt]));
    return {
      settled: frames.at(-1).pixels,
      width: screen.width,
      start: {
        kind, name, board: frames[read.board].at, window: frames[read.window]?.at ?? null, back: frames[read.back]?.at ?? null, megabytes: frames[read.board].disk / 1024 / 1024,
        longestGap, area, course: read.course, marks, page: await ofThePage, gaveUp: timesGivenUp(data) - givenUp,
      },
    };
  } finally {
    screen.close();
  }
}

/** Where the browser of a program keeps what it makes at its first start. */
const browserFolder = (home, isPort) => (isPort ? path.join(homeFolders(home).data, 'panes') : path.join(home, 'user-data'));

async function measure(program, scannerIs, board, folder, nextFolder) {
  const isPort = program === 'port';
  assert.ok(isPort || program === 'old', `${program} is neither port nor old`);
  assert.ok(['on', 'off'].includes(scannerIs), `the scanner is on or off, not ${scannerIs}`);
  const app = installedApp();
  const installers = [folder, nextFolder ?? folder].map((from) => only(from, '.exe'));
  const versions = isPort ? installers.map((file) => app.versionIn(file)) : [OLD_VERSION, OLD_VERSION];
  fs.mkdirSync(RESULTS, { recursive: true });
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'starts-'));
  const [seeded, home] = [path.join(work, 'seeded'), path.join(work, 'home')];
  fs.mkdirSync(seeded);
  execFileSync(TAR, ['-xf', path.resolve(board), '-C', seeded], { stdio: 'inherit' });
  copyHome(seeded, home);
  const result = {
    program, versions, scannerIs, scanner: await setScanner(scannerIs === 'on'), processor: os.cpus()[0].model, processors: os.cpus().length,
    memory: Math.round(os.totalmem() / 1024 ** 3), windows: os.release(), starts: [],
  };
  const pictures = [];
  const end = () => app.stop({ hasCore: isPort, env: buildEnvironment(home) });
  const play = async (kind, count, { version, hasPage = false }) => {
    for (let round = 1; round <= count; round += 1) {
      const name = `${kind}-${round}`;
      withoutNews(home, version);
      let watched;
      try {
        watched = await watchStart({ app, home, isPort, kind, name, hasPage });
      } catch (error) {
        // The next one shows whether it is the first start alone that fails.
        say(error.stack);
        result.starts.push({ kind, name, failed: error.message });
        pictureOfTheScreen(`${name}-failed`);
        tellWhy(app);
        await end();
        continue;
      }
      const { start, settled, width } = watched;
      pictures.push(settled);
      start.fromFirst = shareOfChange(settled, pictures[0], width, start.area);
      result.starts.push(start);
      fs.writeFileSync(path.join(RESULTS, 'starts.json'), `${JSON.stringify(result, null, 2)}\n`);
      const { course, marks, ...rest } = start;
      say(`${name}: ${JSON.stringify(rest)}`);
      say(`  what was still to come: ${course.map(({ at, left }) => `${at} ms ${(left * 100).toFixed(1)}%`).join(', ')}`);
      if (isPort) say(`  its own steps: ${JSON.stringify(marks)}`);
      await end();
    }
  };
  try {
    if (isPort) app.trust(folder, nextFolder);
    app.runInstaller(installers[0]);
    say(`${versions[0]} is installed`);
    await play('first', 1, { version: versions[0] });
    await play('later', LATER_STARTS, { version: versions[0] });
    await play('cold', COLD_STARTS, { version: versions[0] });
    app.runInstaller(installers[1]);
    say(`${versions[1]} is installed over it`);
    await play('updated', 1, { version: versions[1] });
    // Whether the first start is slow because its browser has no folder yet, or because Windows never ran such a program.
    fs.rmSync(browserFolder(home, isPort), { recursive: true, maxRetries: 20, retryDelay: 250 });
    await play('new-folder', 1, { version: versions[1] });
    // The page of an installed Rust app answers nobody.
    if (!isPort) await play('asked', 1, { version: versions[1], hasPage: true });
  } catch (error) {
    say(error.stack);
    say(`what runs: ${app.running().map(({ name, pid }) => `${name} ${pid}`).join(', ')}`);
    pictureOfTheScreen('failed');
    tellLogs(home, say);
    throw error;
  }
  fs.writeFileSync(path.join(RESULTS, 'starts.json'), `${JSON.stringify(result, null, 2)}\n`);
  const wrong = result.starts.filter((start) => !hasTime(start));
  assert.deepEqual(wrong.map(({ name, failed, fromFirst }) => ({ name, failed, fromFirst })), [], 'these starts have no time');
  // All of them could end on one screen that is no board. Each program says once by itself that its board was there.
  if (isPort) assert.ok(result.starts.some(({ gaveUp, marks }) => gaveUp === 0 && 'core-services-start' in marks), 'no start said that its board can be used');
  else assert.deepEqual(result.starts.filter(({ kind, page }) => kind === 'asked' && !Number.isFinite(page)).map(({ page }) => page), [], 'the page has no board');
  say(`all ${result.starts.length} starts are there`);
}

/** Every result below a folder, as `gh run download` leaves them. */
function table(folder) {
  const files = fs.readdirSync(folder, { recursive: true }).filter((name) => path.basename(name) === 'starts.json').sort();
  const computers = files.map((name) => JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8')));
  assert.ok(computers.length > 0, `no starts.json below ${folder}`);
  for (const { program, starts } of computers) {
    const missing = KINDS.filter(({ id }) => !starts.some((start) => start.kind === id && hasTime(start)));
    if (missing.length > 0) console.log(`A computer with ${program} has no ${missing.map(({ id }) => id).join(', ')}`);
  }
  console.log(startTables(computers).join('\n'));
}

const [command, ...words] = process.argv.slice(2);
const commands = { seed, measure, table };
if (!commands[command]) throw new Error('port-moves: use seed, measure or table, as the head of starts.mjs says');
await commands[command](...words);
