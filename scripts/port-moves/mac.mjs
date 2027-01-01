/**
 * The packages of macOS, as a person meets them: an installed app of Electron (`OLD_VERSION`) updates itself to the Rust app, and an
 * earlier version of that one to a newer. What both update to is a version newer than either.
 *
 *   node scripts/port-moves/mac.mjs <folder of the old app> <folder of this version> <folder of the next one>
 *
 * A Mac takes an update only from who signed the installed app, and each computer of GitHub signed with a certificate of its own. So
 * this script looks at the packages as they came, and then signs all three apps with one certificate that it makes here. It installs
 * apps, and changes the keychains and the variables of the user, so it runs on a computer of GitHub only.
 *
 * An installed app cannot be driven from outside. So the script reads the steps of its start, the files it leaves and what runs, and
 * takes pictures of the screen for a person. It presses nothing: "Restart to update" is pressed by hand on a real Mac. It leaves a
 * phone and a sign-in out, because their keys lie in the keychain, which asks a person before another app may read them.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { environmentOf, until } from '../port-bench/app-window.mjs';
import { freePort, sleep } from '../port-bench/cdp.mjs';
import { FEED_PORT, namesOfThePort, OLD_VERSION } from '../port-old-app.mjs';
import { releaseFile } from '../port-release-files.mjs';
import { identityOf, signApp, zip } from '../port-sign-mac.mjs';
import { startFeed, tellLogs } from './feed.mjs';
import { fillTasks, installUpdate, LONGEST_UPDATE_MS, loadUpdate, makeFolders, openOldApp } from './old-app.mjs';
import { hasAll } from './what-stays.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const LONGEST_CALL_MS = 180_000;
/** The app looks for an update five seconds after its start, and unpacks it. */
const LONGEST_LOAD_MS = 180_000;
/** The core waits so long for a page that says its board can be used. Then its services start without one. */
const PATIENCE_MS = 5_000;
/** The first start of an app is slow on a Mac, because the system looks at each file of it. */
const STARTS = 3;
/** How long nothing may open after an app that was ended for good. */
const QUIET_MS = 15_000;

if (process.env.GITHUB_ACTIONS !== 'true' || process.platform !== 'darwin') throw new Error('port-moves: this installs apps, so it runs on a Mac of GitHub only');
const folders = process.argv.slice(2).map((word) => path.resolve(word));
if (folders.length !== 3) throw new Error('port-moves: use <folder of the old app> <folder of this version> <folder of the next one>');

const names = namesOfThePort();
const { product, command } = names;
const installed = path.join('/Applications', `${product}.app`);
const cache = path.join(os.homedir(), 'Library', 'Caches', `${command}-updater`);
const home = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'moves-')));
const [data, feed, marks, packages] = ['data', 'feed', 'marks.txt', 'packages'].map((name) => path.join(home, name));
const pictures = path.join(ROOT, 'dist', 'port-moves', 'pictures');
const say = (text) => console.log(`== ${text}`);
const run = (program, words) => execFileSync(program, words, { encoding: 'utf8', timeout: LONGEST_CALL_MS, maxBuffer: 64 * 1024 * 1024 }).trim();

function only(folder, ending) {
  const found = fs.readdirSync(folder, { recursive: true }).filter((name) => name.endsWith(ending));
  assert.equal(found.length, 1, `one ${ending} in ${folder}: ${found.join(', ')}`);
  return path.join(folder, found[0]);
}

const [oldZip, thisDmg, nextZip] = [only(folders[0], '.zip'), only(folders[1], '.dmg'), only(folders[2], '.zip')];
const versions = { this: releaseFile(path.basename(thisDmg), names).version, next: releaseFile(path.basename(nextZip), names).version };

const about = (app, key) => run('plutil', ['-extract', key, 'raw', '-o', '-', path.join(app, 'Contents', 'Info.plist')]);
const versionOf = (app) => about(app, 'CFBundleShortVersionString');
const programOf = (app) => path.join(app, 'Contents', 'MacOS', about(app, 'CFBundleExecutable'));

const running = () => run('ps', ['-axo', 'pid=,comm=']).split('\n').map((line) => /^\s*(\d+) (.*)$/.exec(line)).filter((found) => found?.[2].startsWith(`${installed}/`)).map(([, pid, program]) => ({ pid, program }));

function picture(name) {
  fs.mkdirSync(pictures, { recursive: true });
  const { status } = spawnSync('screencapture', ['-x', path.join(pictures, `${name}.png`)], { timeout: LONGEST_CALL_MS });
  if (status !== 0) say(`no picture of ${name}`);
}

/** Unpacks an app, from the dmg as a person does, or from the zip as an update does. */
function unpack(file, name) {
  const folder = path.join(home, name);
  fs.mkdirSync(folder);
  const app = path.join(folder, `${product}.app`);
  if (file.endsWith('.zip')) {
    run('ditto', ['-x', '-k', file, folder]);
    return app;
  }
  const volume = path.join(home, `volume-${name}`);
  run('hdiutil', ['attach', file, '-nobrowse', '-readonly', '-mountpoint', volume]);
  try {
    assert.equal(fs.readlinkSync(path.join(volume, 'Applications')), '/Applications', 'where the person drags it');
    run('ditto', [path.join(volume, `${product}.app`), app]);
  } finally {
    run('hdiutil', ['detach', volume, '-force']);
  }
  return app;
}

const gate = (...places) => spawnSync('node', ['scripts/port-check-signed.mjs', '--as=throwaway', ...places], { cwd: ROOT, encoding: 'utf8', timeout: LONGEST_CALL_MS });

function passesTheGate(...places) {
  const { status, stdout, stderr } = gate(...places);
  assert.equal(status, 0, `${stdout}\n${stderr}`);
  say(stdout.trim().split('\n').at(-1));
}

/** It is tried on files that it has to refuse, too. */
function gateRefuses(identity) {
  const file = path.join(home, 'program');
  for (const [words, said] of [
    [['--sign', '-', '--options', 'runtime'], /has a signature without a timestamp/],
    [['--sign', identity, '--options', 'runtime', '--timestamp=none'], /has a signature without a timestamp/],
    [['--sign', identity, '--timestamp'], /runs without the hardened runtime/],
  ]) {
    fs.copyFileSync('/usr/bin/true', file);
    run('codesign', ['--force', ...words, file]);
    const { status, stdout } = gate(file);
    assert.notEqual(status, 0, `the gate let a program pass that was signed with ${words.join(' ')}`);
    assert.match(stdout, said);
  }
  fs.appendFileSync(file, 'one more byte');
  assert.match(gate(file).stdout, /has no valid signature/);
  fs.rmSync(file);
  say('the gate refuses a changed program, and one without a name, a timestamp or the hardened runtime');
}

/** Puts an app where a person drags it. */
function install(app) {
  assert.deepEqual(running(), [], 'nothing of the app runs');
  fs.rmSync(installed, { recursive: true, force: true });
  run('ditto', [app, installed]);
}

const settingsFile = path.join(data, 'config.json');
const settings = () => JSON.parse(fs.readFileSync(settingsFile, 'utf8'));

/** The core of the app has a word behind its name, and the window has none. */
const windowsOf = (program) => run('ps', ['-axo', 'command=']).split('\n').filter((line) => line.trim() === program);

/** As Cmd+Q does it. */
async function quit() {
  // Read before, because an update may take the app away in the moment it has ended.
  const program = programOf(installed);
  if (windowsOf(program).length === 0) return;
  run('osascript', ['-e', `tell application id "${about(installed, 'CFBundleIdentifier')}" to quit`]);
  await until('the window to end', () => windowsOf(program).length === 0, 60_000);
}

/** The window first, because one whose core has gone starts another. */
async function stop() {
  await quit();
  // With the variables of the trial. Without them it looks for the core of another data folder, and finds none.
  execFileSync(programOf(installed), ['stop'], { env, stdio: 'inherit', timeout: LONGEST_CALL_MS });
  await until('the app to end', () => running().length === 0, 60_000);
}

/** When each step of a start was done. */
const steps = () => Object.fromEntries((fs.existsSync(marks) ? fs.readFileSync(marks, 'utf8') : '').split('\n').filter(Boolean).map((line) => line.split(' ')).map(([step, at]) => [step, Number(at)]));

/** Whether a page has said that its board can be used. Only the page of the window says it, and Chromium has to run for that. */
async function pageSaidIt() {
  const { 'core-runs': began, 'core-services-start': started } = await until('the services of the app', () => { const now = steps(); return now['core-services-start'] && now; }, LONGEST_CALL_MS);
  say(`the services started ${Math.round(started - began)} ms after the core`);
  return started - began < PATIENCE_MS;
}

/** The app is there or comes by itself, and shows its board. */
async function boardShows(name) {
  await until('the app to open', () => running().length > 0, LONGEST_UPDATE_MS);
  for (let start = 1; !(await pageSaidIt()); start += 1) {
    picture(`${name}-late-${start}`);
    assert.ok(start < STARTS, 'no page said that its board can be used');
    await stop();
    open();
  }
  const helpers = run('ps', ['-axo', 'command=']).split('\n').filter((line) => line.startsWith(`${installed}/`)).map((line) => / --type=([\w-]+)/.exec(line)?.[1]).filter(Boolean);
  assert.ok(helpers.includes('renderer'), `a program that draws a page: ${helpers.join(', ')}`);
  await sleep(2_000);
  picture(name);
}

/** As a double click does it, and with the variables of the user. */
function open() {
  fs.rmSync(marks, { force: true });
  run('open', [installed]);
}

function isInstalled(version) {
  assert.equal(versionOf(installed), version);
  assert.equal(fs.existsSync(path.join(installed, 'Contents', 'Resources', 'app.asar')), false, 'nothing of the old app');
  run('codesign', ['--verify', '--deep', '--strict', installed]);
  assert.deepEqual(fs.readdirSync('/Applications').filter((name) => name.includes(product) && name !== path.basename(installed)), [], 'nothing beside it');
}

const env = { ...environmentOf(data), KANGENTIC_START_MARKS: marks };
// What the system opens has the variables of the user, and none of this script.
for (const [name, value] of Object.entries(env)) if (name.startsWith('KANGENTIC_')) run('launchctl', ['setenv', name, value]);
execFileSync('node', ['scripts/port-sign-mac.mjs', 'make-throwaway'], { cwd: ROOT, stdio: 'inherit' });
const identity = identityOf('throwaway');
makeFolders({ data, feed });
const updates = await startFeed(feed);
let old;
let passed = false;
try {
  const apps = { old: unpack(oldZip, 'old'), this: unpack(thisDmg, 'this'), next: unpack(nextZip, 'next') };
  passesTheGate(thisDmg, apps.this);
  passesTheGate(apps.next);
  gateRefuses(identity);

  // Whoever has it got it signed. Its own rights belong to the hardened runtime, which a trial of it does not need.
  run('codesign', ['--force', '--deep', '--sign', identity, apps.old]);
  const feedOf = path.join(apps.this, 'Contents', 'Resources', 'app-update.yml');
  assert.equal(fs.existsSync(feedOf), false, 'a package of the port says where its updates are');
  fs.writeFileSync(feedOf, `provider: generic\nurl: http://127.0.0.1:${FEED_PORT}/\nupdaterCacheDirName: ${command}-updater\n`);
  for (const app of [apps.this, apps.next]) signApp(identity, app);
  fs.mkdirSync(packages);
  zip(apps.next, path.join(packages, path.basename(nextZip)));

  install(apps.old);
  old = await openOldApp({ program: programOf(installed), data, env, log: path.join(home, 'old-app.txt'), port: await freePort() });
  const made = await fillTasks(old.page, { data });
  picture('old-app');
  say(`${OLD_VERSION} is installed, and has two tasks, one of them paused`);
  await loadUpdate(old.page, { from: packages, feed, version: versions.next });
  say(`${OLD_VERSION} loaded ${versions.next}, and ended with ${await installUpdate(old)}`);
  await until(`${versions.next} to be installed`, () => fs.existsSync(installed) && versionOf(installed) === versions.next, LONGEST_UPDATE_MS);
  await boardShows('after-the-old-app');
  isInstalled(versions.next);
  hasAll(data, made);
  say(`${versions.next} took its place and opened by itself, with all that was there`);
  await stop();

  install(apps.this);
  // The old app has loaded the same file into the same folder.
  fs.rmSync(cache, { recursive: true, force: true });
  // The page notes the version that it told of, once that is unpacked and checked. It tells nothing over the news of a first start.
  const { lastSeenReleaseNotesVersion: _told, ...rest } = settings();
  fs.writeFileSync(settingsFile, JSON.stringify({ ...rest, lastWhatsNewShownVersion: versions.this }));
  open();
  await boardShows('this-version');
  await until('the page to tell of the next version', () => settings().lastSeenReleaseNotesVersion === versions.next, LONGEST_LOAD_MS);
  picture('update-ready');
  await quit();
  await until(`${versions.next} to be installed`, () => fs.existsSync(installed) && versionOf(installed) === versions.next, LONGEST_UPDATE_MS);
  await sleep(QUIET_MS);
  assert.deepEqual(running(), [], 'nobody asked for a window');
  isInstalled(versions.next);
  open();
  await boardShows('after-this-version');
  hasAll(data, made);
  say(`${versions.this} installed ${versions.next} once it was ended, and opened nothing`);
  await stop();
  passed = true;
} catch (error) {
  picture('failed');
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  say(`what runs: ${running().map(({ pid, program }) => `${program} ${pid}`).join(', ')}`);
  say(`the steps of the last start: ${JSON.stringify(steps())}`);
  tellLogs(home);
  const shipIt = path.join(os.homedir(), 'Library', 'Caches', `${names.app_id}.ShipIt`);
  if (fs.existsSync(shipIt)) tellLogs(shipIt);
  // An app that is left open keeps the step of the workflow from ending.
  for (const { pid } of running()) spawnSync('kill', ['-9', String(pid)]);
  throw error;
} finally {
  old?.kill();
  updates.close();
}
say(passed ? 'passed' : 'failed');
// What a failed step left behind keeps nobody here.
process.exit();
