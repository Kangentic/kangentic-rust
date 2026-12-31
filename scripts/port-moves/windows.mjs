/**
 * The installers of Windows, as a person meets them: an installed 0.74.0 updates itself to the Rust app, an earlier version of that
 * one to a newer, and in the end the person goes back to 0.74.0. This version has the number of 0.74.0 too, so what both update to is
 * the next one.
 *
 *   node scripts/port-moves/watched.mjs <folder of 0.74.0> <folder of this version> <folder of the next one> <phone_after_update.exe>
 *
 * That one starts this script with a folder for its data, and watches it. Each folder has one installer, and the last two the
 * certificate it was signed with. It installs programs, sets variables of the user and changes whom the computer trusts, so it runs on
 * a computer of GitHub only.
 *
 * An installed app cannot be driven from outside. So the script reads its window as a screen reader does, presses the one button it
 * needs by its name, and looks into the files that the app leaves.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { environmentOf, until } from '../port-bench/app-window.mjs';
import { attachToPage, freePort, sleep } from '../port-bench/cdp.mjs';
import { executableOf, hasShownWindow, readProcesses, sendToWindow, windowStatesOf } from '../port-bench/system.mjs';
import { FEED_PORT, namesOfThePort } from '../port-old-app.mjs';
import { releaseFile } from '../port-release-files.mjs';
import { powershell, quote, THROWAWAY } from '../port-sign-windows.mjs';
import { loadProtocol, startRelay } from '../port-tools/relay.mjs';
import { makeFeed, startFeed, tellLogs } from './feed.mjs';
import { fillOldApp, installUpdate, LONGEST_UPDATE_MS, loadUpdate, makeFolders, OLD_VERSION, openOldApp, PAUSED, phoneConnects, startGitLab, WAITS } from './old-app.mjs';
import { hasAll } from './what-stays.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const PAGE_BY_NAMES = path.join(ROOT, 'scripts', 'port-ci', 'window-hand', 'page-by-names.ps1');
const WM_CLOSE = 0x0010;
const LONGEST_INSTALL_MS = 180_000;
/** The app looks for an update five seconds after its start. */
const LONGEST_LOAD_MS = 120_000;
/** How long nothing may open after an app that was closed for good. */
const QUIET_MS = 15_000;

if (process.env.GITHUB_ACTIONS !== 'true' || process.platform !== 'win32') throw new Error('port-moves: this installs programs, so it runs on a Windows computer of GitHub only');
const [oldFolder, thisFolder, nextFolder, opener, home] = process.argv.slice(2).map((word) => path.resolve(word));
if (!home) throw new Error('port-moves: use <folder of 0.74.0> <folder of this version> <folder of the next one> <phone_after_update.exe> with watched.mjs');

const names = namesOfThePort();
const { product, command, old_app: oldApp } = names;
const local = process.env.LOCALAPPDATA;
const place = path.join(local, 'Programs', command);
const program = path.join(place, `${product}.exe`);
const loaded = path.join(local, `${command}-updater`, 'pending');
const [data, feed] = [path.join(home, 'data'), path.join(home, 'feed')];
const pictures = path.join(ROOT, 'dist', 'port-moves', 'pictures');
const UNINSTALL = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall';
const time = () => new Date().toISOString().slice(11, 19);
/** At once. Windows keeps what goes through `console.log` into a pipe until the script waits, and a call that hangs never lets it. */
const say = (text) => fs.writeSync(1, `== ${time()} ${text}\n`);
/** For who watches from outside: what comes next, in case it does not come back. */
const doing = (what) => fs.writeFileSync(path.join(home, 'doing'), `${what}, since ${time()}`);

const only = (folder, ending) => {
  const found = fs.readdirSync(folder, { recursive: true }).filter((name) => name.endsWith(ending));
  assert.equal(found.length, 1, `one ${ending} in ${folder}: ${found.join(', ')}`);
  return path.join(folder, found[0]);
};
const installers = { old: only(oldFolder, '.exe'), this: only(thisFolder, '.exe'), next: only(nextFolder, '.exe') };
const versionIn = (file) => releaseFile(path.basename(file), names).version;
const versions = { this: versionIn(installers.this), next: versionIn(installers.next) };

/** Every process that runs a file of the installed app. */
const running = () => readProcesses().filter(({ pid }) => pid !== 0 && executableOf(pid)?.toLowerCase().startsWith(place.toLowerCase() + path.sep));
/** The app keeps a window ready for its next start, which nobody sees. */
const shown = () => running().filter(({ pid, name }) => name === path.basename(program).toLowerCase() && hasShownWindow(pid));
const handleOf = (pid) => windowStatesOf(pid).find((one) => one.isVisible && one.hasTitle)?.handle;

const byNames = (handle, ...words) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', PAGE_BY_NAMES, String(handle), ...words], { encoding: 'utf8', timeout: 60_000 }).trim();
const namesIn = (handle) => JSON.parse(byNames(handle) || '[]');

/** Waits for the one window of the app, with these words on its page. */
async function windowShows(words, timeoutMs = LONGEST_INSTALL_MS) {
  doing('looks for a window of the app');
  const [{ pid }, ...others] = await until('a window of the app', () => shown().length > 0 && shown(), timeoutMs);
  assert.deepEqual(others, [], 'one window');
  doing('looks for its title');
  const handle = await until('its title', () => handleOf(pid));
  doing(`reads its page for ${words.join(', ')}`);
  let last = [];
  try {
    await until(`the page with ${words.join(', ')}`, () => {
      last = namesIn(handle);
      return words.every((word) => last.some((name) => name.includes(word)));
    }, 60_000);
  } catch (error) {
    throw new Error(`${error.message}. It has: ${JSON.stringify(last)}`);
  }
  return { pid, handle };
}

/** The first start of a version shows what is new over the board. */
async function boardShows() {
  const window = await windowShows(['Projects']);
  doing('closes what is new');
  byNames(window.handle, '-Press', 'Projects');
  return windowShows(['To Do', 'Planning', WAITS, PAUSED]);
}

const start = () => {
  // As the start menu does it, and with the variables of the user.
  powershell(`Start-Process -FilePath ${quote(program)}`);
};
const close = ({ handle }) => sendToWindow(handle, WM_CLOSE, 0);
const versionOfProgram = () => powershell(`(Get-Item -LiteralPath ${quote(program)}).VersionInfo.ProductVersion`);

/**
 * Somebody else's program, which only looks at the app's: it has the file open, and as a rule the same name. A scanner or a backup does the same.
 * It has a console of its own, because Windows ends such a program with an event that all on its console get.
 */
async function lookedAt(what, act, name = path.basename(program)) {
  const folder = fs.mkdtempSync(path.join(home, 'somebody-else-'));
  const [copy, ready] = [path.join(folder, name), path.join(folder, 'ready')];
  fs.copyFileSync(process.execPath, copy);
  const words = `const fs = require('node:fs'); fs.openSync(${JSON.stringify(program)}, 'r'); fs.writeFileSync(${JSON.stringify(ready)}, ''); setInterval(() => {}, 1000);`;
  const other = spawn(copy, ['-e', words], { detached: true, windowsHide: true, stdio: 'ignore' });
  let ended;
  other.once('exit', (code, signal) => { ended = `with ${code ?? signal}`; });
  other.once('error', (error) => { ended = error.message; });
  await until('somebody else to look at the program', () => fs.existsSync(ready), 30_000);
  await act();
  // Its end is heard of a moment later.
  await sleep(1_000);
  assert.equal(ended, undefined, `${what} ended a program of somebody else`);
  other.kill();
}

/** The windows first, because one whose core has gone starts another. */
async function stop() {
  doing('stops the app');
  for (const { pid } of shown()) close({ handle: handleOf(pid) });
  await until('the window to close', () => shown().length === 0, 60_000);
  execFileSync(program, ['stop'], { encoding: 'utf8', timeout: 60_000 });
  await until('the app to end', () => running().length === 0, 60_000);
}

function runInstaller(file, ...words) {
  doing(`runs ${path.basename(file)}`);
  const { status, error } = spawnSync(file, ['/S', ...words], { timeout: LONGEST_INSTALL_MS });
  assert.equal(status, 0, `${path.basename(file)} ended with ${error?.message ?? status}`);
}

const registry = (key) => JSON.parse(powershell(`if (Test-Path ${quote(key)}) { Get-ItemProperty ${quote(key)} | Select-Object * -Exclude PS* | ConvertTo-Json -Compress } else { 'null' }`));
const shortcuts = () => Object.fromEntries(['Desktop', 'Programs'].map((folder) => {
  const target = powershell(`$file = Join-Path ([Environment]::GetFolderPath('${folder}')) ${quote(`${product}.lnk`)}; if (Test-Path $file) { (New-Object -ComObject WScript.Shell).CreateShortcut($file).TargetPath }`);
  return [folder, target];
}));

/** What Windows knows of the app, and what lies in its folder. Nothing of 0.74.0 is among it. */
function isInstalled(version) {
  doing(`compares what is installed with ${version}`);
  assert.equal(versionOfProgram(), version);
  const entry = registry(`${UNINSTALL}\\${product}`);
  assert.equal(entry?.DisplayVersion, version);
  assert.equal(entry.InstallLocation.replaceAll('"', '').toLowerCase(), place.toLowerCase());
  for (const key of [`HKCU:\\Software\\${oldApp}`, `${UNINSTALL}\\${oldApp}`]) assert.equal(registry(key), null, key);
  for (const name of [`Uninstall ${product}.exe`, 'resources', 'locales', 'ffmpeg.dll']) assert.equal(fs.existsSync(path.join(place, name)), false, `${name} of 0.74.0`);
  doing('looks at the signatures');
  execFileSync('node', ['scripts/port-check-signed.mjs', '--as=throwaway', place], { cwd: ROOT, stdio: 'inherit', timeout: LONGEST_INSTALL_MS });
}

/** The gate lets nothing pass that Windows would warn of. It is tried on files that it has to refuse. */
function gateRefuses() {
  const refused = (file) => {
    const { status, stdout } = spawnSync('node', ['scripts/port-check-signed.mjs', '--as=throwaway', file], { cwd: ROOT, encoding: 'utf8', timeout: LONGEST_INSTALL_MS });
    assert.notEqual(status, 0, `the gate let ${file} pass`);
    return stdout;
  };
  assert.match(refused(installers.old), /has no valid signature: NotSigned/);
  const own = path.join(home, 'own.exe');
  fs.copyFileSync(installers.old, own);
  execFileSync('node', ['scripts/port-sign-windows.mjs', 'make-throwaway', path.join(home, 'own.cer')], { cwd: ROOT, stdio: 'inherit', timeout: LONGEST_INSTALL_MS });
  powershell(`$signer = Get-ChildItem Cert:\\CurrentUser\\My -CodeSigningCert | Where-Object Subject -eq ${quote(`CN=${THROWAWAY}`)} | Select-Object -First 1
    Set-AuthenticodeSignature -LiteralPath ${quote(own)} -Certificate $signer -HashAlgorithm SHA256 | Out-Null`);
  assert.match(refused(own), /has a signature without a timestamp/);
  fs.rmSync(own);
  say('the gate refuses a program without a signature, and one without a timestamp');
}

/** Tells the installed app where the updates are. No package of the port says it. */
function askTheFeed() {
  const file = path.join(place, 'app-update.yml');
  assert.equal(fs.existsSync(file), false, 'a package of the port says where its updates are');
  fs.writeFileSync(file, `provider: generic\nurl: http://127.0.0.1:${FEED_PORT}/\nupdaterCacheDirName: ${command}-updater\n`);
}

const loadedName = releaseFile(path.basename(installers.next), names).name;

/** The app finds the next version by itself and loads it. */
async function nextIsLoaded() {
  await until('the next version to be loaded', () => ['update-info.json', loadedName].every((file) => fs.existsSync(path.join(loaded, file))), LONGEST_LOAD_MS);
}

/**
 * Whether the installer that the app loaded runs. It writes the program first and what Windows knows of the app last, so only its end
 * says that it is done.
 */
const isInstalling = () => readProcesses().some(({ name }) => name === loadedName.toLowerCase());

function pictureOfTheScreen(name) {
  fs.mkdirSync(pictures, { recursive: true });
  powershell(`Add-Type -AssemblyName System.Drawing, System.Windows.Forms; $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $size.Width, $size.Height; [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size); $picture.Save(${quote(path.join(pictures, `${name}.png`))})`);
}

const before = new Set(readProcesses().map(({ pid }) => pid));
const env = environmentOf(data);
// What an installer opens has the variables of the user, and none of this script.
for (const [name, value] of Object.entries(env)) {
  if (name.startsWith('KANGENTIC_')) powershell(`[Environment]::SetEnvironmentVariable(${quote(name)}, ${quote(value)}, 'User')`);
}
Object.assign(process.env, env);
execFileSync('node', ['scripts/port-sign-windows.mjs', 'trust', only(thisFolder, '.cer'), only(nextFolder, '.cer')], { cwd: ROOT, stdio: 'inherit', timeout: LONGEST_INSTALL_MS });
makeFolders({ data, feed });
const [updates, gitLab, relay] = [await startFeed(feed), await startGitLab(), await startRelay()];
const protocol = await loadProtocol(home);
let old;
let passed = false;
try {
  gateRefuses();

  runInstaller(installers.old);
  assert.ok(fs.existsSync(path.join(place, `Uninstall ${product}.exe`)), `0.74.0 is not in ${place}`);
  assert.deepEqual(shortcuts(), { Desktop: program, Programs: program });
  // The person wants none there.
  powershell(`Remove-Item (Join-Path ([Environment]::GetFolderPath('Desktop')) ${quote(`${product}.lnk`)})`);
  const log = path.join(home, 'old-app.txt');
  old = await openOldApp({ program, data, env, log, port: await freePort() });
  const made = await fillOldApp(old.page, { data, gitLab, relay, protocol });
  say('0.74.0 is installed, and has two tasks, one of them paused, a sign-in and a phone');

  await loadUpdate(old.page, { from: path.dirname(installers.next), feed, version: versions.next });
  await lookedAt('the update of 0.74.0', async () => {
    say(`0.74.0 loaded ${versions.next}, and ended with ${await installUpdate(old)}`);
    await boardShows();
    // The uninstaller of 0.74.0 can look for the app by the name of its program alone.
  }, 'looks-on.exe');
  isInstalled(versions.next);
  assert.deepEqual(shortcuts(), { Desktop: '', Programs: program }, 'the shortcut that the person took away');
  hasAll(data, made);
  doing('lets the phone connect');
  await phoneConnects({ opener, product, data, relay, phone: made.phone, env });
  say(`${versions.next} took its place and opened by itself, with all that was there. The phone connected with no new pairing`);
  await stop();

  runInstaller(installers.this);
  isInstalled(versions.this);
  askTheFeed();
  // The old app has loaded the same file into the same folder.
  fs.rmSync(loaded, { recursive: true });
  start();
  const closed = await boardShows();
  await nextIsLoaded();
  // It is ready a moment after its file is there.
  await sleep(3_000);
  await lookedAt('the update after the close', async () => {
    doing('waits for the update after the close');
    close(closed);
    await until('the installer to start', isInstalling, 60_000);
    await until('the installer to end', () => !isInstalling(), LONGEST_UPDATE_MS);
  });
  say('the installer has ended');
  await sleep(QUIET_MS);
  assert.deepEqual(shown(), [], 'nobody asked for a window');
  isInstalled(versions.next);
  start();
  await boardShows();
  hasAll(data, made);
  say(`${versions.this} installed ${versions.next} once its window was closed, and opened nothing`);
  await stop();

  runInstaller(installers.this);
  isInstalled(versions.this);
  fs.rmSync(path.join(place, 'app-update.yml'), { force: true });
  askTheFeed();
  fs.rmSync(loaded, { recursive: true, force: true });
  start();
  const asked = await boardShows();
  await nextIsLoaded();
  // It is ready a moment after its file is there.
  await until('the button of the update', () => namesIn(asked.handle).includes('Updates'), 60_000);
  byNames(asked.handle, '-Press', 'Updates');
  await until('the button of the restart', () => namesIn(asked.handle).includes('Restart to update'), 60_000);
  await lookedAt('the update that the person asked for', async () => {
    byNames(asked.handle, '-Press', 'Restart to update');
    await until('the old window to end', () => !running().some(({ pid }) => pid === asked.pid), LONGEST_UPDATE_MS);
    await boardShows();
  });
  isInstalled(versions.next);
  hasAll(data, made);
  say(`${versions.this} installed ${versions.next} when the person asked for it, and opened again`);

  // The app still runs, so it is ended here.
  await lookedAt('the uninstaller', async () => {
    runInstaller(path.join(place, 'uninstall.exe'));
    // It goes on from a copy of itself.
    await until('the app to be gone', () => !fs.existsSync(program) && registry(`${UNINSTALL}\\${product}`) === null, LONGEST_INSTALL_MS);
  });
  assert.deepEqual(running(), [], 'the uninstaller left a program of the app running');
  assert.deepEqual(shortcuts(), { Desktop: '', Programs: '' });
  hasAll(data, made);
  makeFeed(feed, OLD_VERSION);
  runInstaller(installers.old);
  const port = await freePort();
  old = await openOldApp({ program, data, env, log, port });
  const titles = await old.page.evaluate((id) => window.electronAPI.projects.open(id).then(() => window.electronAPI.tasks.list()).then((all) => all.map(({ title }) => title)), made.project);
  assert.deepEqual(titles.sort(), [WAITS, PAUSED].sort());
  say('the person took the Rust app away and installed 0.74.0 again, and it has both tasks');
  passed = true;
} catch (error) {
  // At once, because what is closed below can take its time.
  say(error.stack);
  try { pictureOfTheScreen('failed'); } catch (failed) { say(`no picture: ${failed.message}`); }
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  say(`what runs: ${running().map(({ name, pid }) => `${name} ${pid}`).join(', ')}`);
  say(`what lies in ${place}: ${fs.existsSync(place) ? fs.readdirSync(place).join(', ') : 'nothing'}`);
  tellLogs(home, say);
  throw error;
} finally {
  doing('ends');
  old?.kill();
  // The helpers of an app can outlive it.
  say(`new since the start: ${readProcesses().filter(({ pid }) => !before.has(pid)).map(({ name, pid }) => `${name} ${pid}`).join(', ')}`);
  for (const { name, pid } of running()) {
    say(`still there, and ended now: ${name} ${pid}`);
    try { process.kill(pid); } catch { /* It has ended with another one. */ }
  }
  for (const server of [updates, gitLab]) server.close();
  await relay.close();
}
say(passed ? 'passed' : 'failed');
// What a failed step left behind keeps nobody here.
process.exit();
