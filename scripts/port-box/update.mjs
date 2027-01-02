/**
 * An installed version of the Rust app that updates itself to a newer one, as it does at a person. There are two ways.
 *
 *   node scripts/port-box/update.mjs home <the program> <its version> <the version it gets> <one that is later still>
 *   node scripts/port-box/update.mjs system <the program> <its version> <the version it gets>
 *
 * `home`: the newer version goes into the home folder, and nobody is asked for a password. First the disk there is full. Then the version
 * in the home folder updates itself once more. That later one is the same program under a higher number, because only two versions are built.
 *
 * `system`: the newer version needs a newer package, so the package manager installs it and asks for the password once. An rpm system has
 * loaded the deb for the home folder by then, and gets the rpm at the next start of the app.
 *
 * In both the app opens again by itself. A window that is closed installs nothing, because the app goes on without it.
 *
 * `install.sh update` starts it, for `node scripts/port-box.mjs moves`, and looks at the packages before and after. No package of the
 * port says where its updates are, so that script writes it beside the app: `FEED_PORT` of this computer.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { AppWindow, environmentOf, openWindow, until } from '../port-bench/app-window.mjs';
import { attachToPage, PORT_PAGE } from '../port-bench/cdp.mjs';
import { processesOf } from '../port-bench/linux-window.mjs';
import { isInstallBox } from '../port-spec/box.mjs';
import { namesOfThePort } from '../port-old-app.mjs';
import { makeReleaseFiles } from '../port-release-files.mjs';
import { makeFeed, startFeed, tellLogs } from '../port-moves/feed.mjs';

const TITLE = 'Add a search box';
const LONGEST_UPDATE_MS = 300_000;
/** The packages of each release that is offered. `install.sh` makes the last two out of the first. */
const RELEASES = { newer: '/box/in', later: '/box/work/later', needsPackage: '/box/work/needs-package' };
/** A disk that this fills until it has less room than an unpack asks for. No program can start from there, so nothing may be unpacked. */
const SMALL_DISK = '/dev/shm/versions';
const FILLER = '/dev/shm/filler';
/** What says where the updates of an app are. */
const PLACE_FILE = 'app-update.yml';

if (!isInstallBox()) throw new Error('This installs a package, so it runs in its container only: node scripts/port-box.mjs moves');
const [way, given, before, after, later] = process.argv.slice(2);
const program = fs.realpathSync(given);
const kind = fs.readFileSync(path.join(path.dirname(program), 'package-type'), 'utf8').trim();
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'update-'));
const data = path.join(home, 'data');
const project = path.join(data, 'test-projects', 'web-shop');
const feed = path.join(home, 'feed');
const env = environmentOf(data);
const say = (text) => console.log(text);
/** Where the versions in the home folder lie, and the program of one. */
const versions = path.join(os.homedir(), '.local', 'share', namesOfThePort().command, 'versions');
const programOf = (version) => path.join(versions, version, path.basename(program));
/** What lies there beside the two files that are no version. */
const unpackedIn = (folder) => fs.readdirSync(folder).filter((name) => name !== 'state.json' && name !== 'current');
const knownOf = (version) => JSON.parse(fs.readFileSync(path.join(versions, 'state.json'), 'utf8')).versions?.[version];

fs.mkdirSync(project, { recursive: true });
const git = (...words) => execFileSync('git', ['-C', project, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...words]);
git('init', '--quiet', '--initial-branch=main');
git('commit', '--quiet', '--allow-empty', '-m', 'start');
fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
  hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, autoUpdate: true, stayAwake: false,
}));
makeFeed(feed, before);

/** Every process that runs a file of the app's folder, also one whose file is gone since. */
const running = () => fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).map((pid) => {
  try { return fs.readlinkSync(`/proc/${pid}/exe`); } catch { return ''; }
}).filter((file) => file.startsWith(path.dirname(program)));
const isWindow = (words) => words.length === 0 || words[0].startsWith('--');
const isCore = (words) => words[0] === 'core';
const windowsOf = (executable) => processesOf(executable, isWindow);
const statusOf = (app) => app.ask('updater:getStatus');
const stop = () => say(execFileSync(program, ['stop'], { env, encoding: 'utf8', timeout: 30_000 }).trim());

/** Waits until the app says that its update is in this phase. */
async function reaches(app, phase) {
  try {
    return await until(`the update to be ${phase}`, async () => {
      const status = await statusOf(app);
      return status.phase === phase && status;
    }, LONGEST_UPDATE_MS);
  } catch (error) {
    throw new Error(`${error.message}: ${JSON.stringify(await statusOf(app))}`, { cause: error });
  }
}

const check = (app) => app.ask('updater:check', { reason: 'manual' });

async function offer(app, release) {
  makeReleaseFiles({ from: release, to: feed, notes: 'The next one.' });
  await check(app);
}

/** The window that the app opens by itself after the restart, which is one of `executable`. It has the environment of the one before it. */
async function restarts(app, executable) {
  // The app ends within this call.
  app.ask('updater:install').catch(() => {});
  assert.equal(await Promise.race([app.ended(), until('the old window to end', () => false, LONGEST_UPDATE_MS)]), 0);
  app.page.close();
  const isNew = ({ type, url }) => type === 'page' && url.startsWith(PORT_PAGE);
  const page = await attachToPage(app.port, { timeoutMs: 120_000, everyMs: 100, isAlive: () => true, choose: (targets) => targets.find(isNew) ?? null });
  const [{ pid }, ...others] = await until(`a window of ${executable}`, () => windowsOf(executable).length > 0 && windowsOf(executable));
  assert.deepEqual(others, [], 'one window');
  const again = new AppWindow({ page, pid, port: app.port, ended: () => until('the window to end', () => windowsOf(executable).length === 0 && 'ended'), kill: () => process.kill(pid, 'SIGKILL') });
  await again.boardIsThere();
  return again;
}

/** Closes a window that the app opened by itself. Nobody gets the code that such a program ends with. */
async function closeRestarted(app) {
  await app.page.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
  await app.ended();
  app.page.close();
}

async function hasAll(app, task) {
  assert.equal(await app.cardOf(TITLE), task, 'the task');
  assert.equal((await app.ask('config:getGlobal')).showTaskPriority, false, 'the setting');
}

/** A version in the home folder runs, with all that is its own. `port-moves/home-start.mjs` looks whether the helper it is told shuts its pages in. */
function runsAtHome(app, version) {
  assert.equal(fs.readlinkSync(`/proc/${app.pid}/exe`), programOf(version), 'the program of the window');
  assert.equal(processesOf(programOf(version), isCore).length, 1, 'the core of that version, and one');
  const environment = fs.readFileSync(`/proc/${app.pid}/environ`, 'utf8').split('\0');
  assert.ok(environment.includes(`CHROME_DEVEL_SANDBOX=${path.join(path.dirname(program), 'chromium', 'chrome-sandbox')}`), 'the helper of the package');
  assert.ok(!fs.existsSync(path.join(versions, version, 'chromium', 'chrome-sandbox')), 'a helper that is not of root is left out');
  assert.equal(fs.realpathSync(path.join(versions, 'current')), path.dirname(programOf(version)), 'the folder that agents are told');
}

/** Says in the record that a version would not start, or takes that back. No start chooses such a one. */
function setFailed(version, failed) {
  const file = path.join(versions, 'state.json');
  const state = JSON.parse(fs.readFileSync(file, 'utf8'));
  state.versions[version] = { ...state.versions[version], failed };
  fs.writeFileSync(file, JSON.stringify(state));
}

/** Leaves room for twice the size of the deb. An unpack asks for five times as much as that size. */
function fillSmallDisk() {
  const deb = fs.readdirSync(RELEASES.newer).find((name) => name.endsWith('.deb'));
  const { bavail, bsize } = fs.statfsSync(path.dirname(FILLER));
  const size = bavail * bsize - 2 * fs.statSync(path.join(RELEASES.newer, deb)).size;
  assert.ok(size > 0, 'the small disk is smaller than that already');
  fs.writeFileSync(FILLER, Buffer.alloc(size));
}

async function throughHome(app, task) {
  fillSmallDisk();
  await offer(app, RELEASES.newer);
  const blocked = await reaches(app, 'blocked');
  assert.equal(blocked.version, after);
  assert.deepEqual(unpackedIn(SMALL_DISK), [], 'nothing of it is on the full disk');
  say(`the disk had no room for ${after}, and the app said so: ${blocked.blocked.message}`);

  // A running app keeps the disk that it found behind the link, so it ends before the folder gets one with room.
  await app.close();
  stop();
  fs.unlinkSync(versions);
  fs.rmSync(FILLER);
  app = await openWindow({ program, env });
  await check(app);
  const ready = await reaches(app, 'ready');
  assert.equal(ready.version, after);
  assert.equal(ready.passwordRequired, false, 'it needs no password');
  assert.ok(fs.existsSync(programOf(after)), 'the version lies in the home folder');
  // As `install.sh` has it beside the package. In a release the deb holds it.
  fs.copyFileSync(path.join(path.dirname(program), PLACE_FILE), path.join(path.dirname(programOf(after)), PLACE_FILE));
  say(`once there was room ${before} unpacked ${after} in the home folder`);

  await app.close();
  app = await openWindow({ program, env });
  assert.equal(await app.ask('app:getVersion'), before);
  assert.equal((await statusOf(app)).phase, 'ready', 'the app went on without its window');
  say('its window was closed and opened again, and that installed nothing');

  app = await restarts(app, programOf(after));
  assert.equal(await app.ask('app:getVersion'), after);
  await hasAll(app, task);
  runsAtHome(app, after);
  await until('the version to be one that works', () => knownOf(after)?.confirmed);
  await until('the package to end', () => windowsOf(program).length === 0);
  say('the version in the home folder opened by itself, with the task and the setting');

  await closeRestarted(app);
  assert.equal(processesOf(programOf(after), isCore).length, 1, 'the app goes on without its window');
  // By the record the package would open itself, so only the core that runs can name this version.
  setFailed(after, true);
  app = await openWindow({ program, env });
  runsAtHome(app, after);
  await hasAll(app, task);
  setFailed(after, false);
  say('the package opened the version whose core was running');

  await offer(app, RELEASES.later);
  const again = await reaches(app, 'ready');
  assert.deepEqual([again.version, again.passwordRequired], [later, false]);
  app = await restarts(app, programOf(later));
  await hasAll(app, task);
  runsAtHome(app, later);
  say(`${after} updated itself to ${later} from the home folder`);
  return app;
}

async function throughThePackageManager(app, task) {
  await offer(app, RELEASES.needsPackage);
  if (kind === 'rpm') {
    await until('the deb to be tried', () => knownOf(after)?.needsPackage, LONGEST_UPDATE_MS);
    await app.close();
    stop();
    app = await openWindow({ program, env });
    await check(app);
  }
  const ready = await reaches(app, 'ready');
  assert.equal(ready.version, after);
  assert.equal(ready.passwordRequired, true, 'it says that it needs the password');
  assert.deepEqual(unpackedIn(versions), [], 'no version lies in the home folder');

  await app.close();
  app = await openWindow({ program, env });
  assert.equal(await app.ask('app:getVersion'), before);
  assert.equal((await statusOf(app)).phase, 'ready', 'the app went on without its window');
  say('its window was closed, and nobody was asked for the password');

  app = await restarts(app, program);
  assert.equal(await app.ask('app:getVersion'), after);
  await hasAll(app, task);
  assert.deepEqual(running().filter((file) => file.endsWith(' (deleted)')), [], 'nothing of the old version runs');
  say('the new version opened by itself, with the task and the setting');
  return app;
}

if (way === 'home') {
  fs.mkdirSync(SMALL_DISK);
  fs.mkdirSync(path.dirname(versions), { recursive: true });
  fs.symlinkSync(SMALL_DISK, versions);
}
const updates = await startFeed(feed);
let app;
let passed = false;
try {
  app = await openWindow({ program, env });
  assert.equal(await app.ask('app:getVersion'), before);
  await app.ask('project:openByPath', { path: project });
  await app.ask('config:set', { config: { showTaskPriority: false } });
  await app.close();
  app = await openWindow({ program, env });
  await app.beginTask(TITLE);
  const task = await app.createTask(TITLE);
  assert.equal((await statusOf(app)).supported, true, 'the app looks for updates');
  await check(app);
  await reaches(app, 'up-to-date');

  app = await (way === 'home' ? throughHome : throughThePackageManager)(app, task);
  say(`it asked for: ${updates.asked.join(', ')}`);
  await closeRestarted(app);
  app = undefined;
  stop();
  passed = true;
} catch (error) {
  await app?.picture(path.join(home, 'failed.png')).catch(() => {});
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  tellLogs(home);
  throw error;
} finally {
  app?.kill();
  updates.close();
  for (const made of [SMALL_DISK, FILLER]) fs.rmSync(made, { recursive: true, force: true });
  if (passed) fs.rmSync(home, { recursive: true, force: true });
}
// What a failed step left behind keeps nobody here.
process.exit();
