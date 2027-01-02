/**
 * The installers of Windows, as a person meets them: an installed app of Electron (`OLD_VERSION`) updates itself to the Rust app, an
 * earlier version of that one to a newer, and in the end the person goes back to the old app. Both update when the person asks for it,
 * after the app was closed, and as it is opened. What both update to is a version newer than either.
 *
 *   node scripts/port-moves/watched.mjs <folder of the old app> <folder of this version> <folder of the next one> <phone_after_update.exe>
 *
 * That one starts this script with a folder for its data, and watches it. Each folder has one installer, and the last two the
 * certificate it was signed with. It installs programs, sets variables of the user and changes whom the computer trusts, so it runs on
 * a computer of GitHub only.
 *
 * In the end an agent works while this version updates itself to the next one (`working-agent.mjs`).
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
import { freePort, sleep } from '../port-bench/cdp.mjs';
import { readProcesses, sendToWindow, windowStatesOf } from '../port-bench/system.mjs';
import { FEED_PORT, OLD_VERSION } from '../port-old-app.mjs';
import { releaseFile } from '../port-release-files.mjs';
import { powershell, quote, THROWAWAY } from '../port-sign-windows.mjs';
import { loadProtocol, startRelay } from '../port-tools/relay.mjs';
import { makeFeed, startFeed, tellLogs } from './feed.mjs';
import { installedApp, LONGEST_INSTALL_MS, only, onWindowsOfGitHubOnly } from './installed.mjs';
import { fillOldApp, installUpdate, LONGEST_UPDATE_MS, loadUpdate, makeFolders, openOldApp, PAUSED, phoneConnects, startGitLab, WAITS } from './old-app.mjs';
import { hasAll } from './what-stays.mjs';
import { agentWorksOn } from './working-agent.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const PAGE_BY_NAMES = path.join(ROOT, 'scripts', 'port-ci', 'window-hand', 'page-by-names.ps1');
const WM_COMMAND = 0x0111;
/** The buttons of a question of Windows, by the numbers it gives them. */
const [OK, CANCEL] = [1, 2];
/** The app looks for an update five seconds after its start. */
const LONGEST_LOAD_MS = 120_000;
/** How long nothing may open after an app that was closed for good. */
const QUIET_MS = 15_000;
/** A start that names its data is one of a script, and such a start installs nothing. This is for one that stands for a person. */
const LIKE_A_PERSON = '--like-a-person';

onWindowsOfGitHubOnly();
const [oldFolder, thisFolder, nextFolder, opener, home] = process.argv.slice(2).map((word) => path.resolve(word));
if (!home) throw new Error('port-moves: use <folder of the old app> <folder of this version> <folder of the next one> <phone_after_update.exe> with watched.mjs');

const [data, feed] = [path.join(home, 'data'), path.join(home, 'feed')];
const pictures = path.join(ROOT, 'dist', 'port-moves', 'pictures');
const UNINSTALL = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall';
const time = () => new Date().toISOString().slice(11, 19);
/** At once. Windows keeps what goes through `console.log` into a pipe until the script waits, and a call that hangs never lets it. */
const say = (text) => fs.writeSync(1, `== ${time()} ${text}\n`);
/** For who watches from outside: what comes next, in case it does not come back. */
const doing = (what) => fs.writeFileSync(path.join(home, 'doing'), `${what}, since ${time()}`);

const { names, place, program, running, shown, handleOf, close, stop, runInstaller, trust, versionIn } = installedApp({ doing });
const { product, command, old_app: oldApp } = names;
const loaded = path.join(process.env.LOCALAPPDATA, `${command}-updater`, 'pending');
const installers = { old: only(oldFolder, '.exe'), this: only(thisFolder, '.exe'), next: only(nextFolder, '.exe') };
const versions = { this: versionIn(installers.this), next: versionIn(installers.next) };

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

const start = (word) => {
  // As the start menu does it, and with the variables of the user.
  powershell(`Start-Process -FilePath ${quote(program)}${word ? ` -ArgumentList ${quote(word)}` : ''}`);
};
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

/** Somebody else keeps a file of the app so that nobody may write it. `free` lets it go. */
async function lock(file) {
  const ready = path.join(fs.mkdtempSync(path.join(home, 'locked-')), 'ready');
  const words = `$file = [IO.File]::Open(${quote(file)}, 'Open', 'Read', 'Read'); Set-Content -LiteralPath ${quote(ready)} -Value ''; Start-Sleep -Seconds 170`;
  const other = spawn('powershell', ['-NoProfile', '-Command', words], { windowsHide: true, stdio: 'ignore' });
  await until('the file to be locked', () => fs.existsSync(ready), 60_000);
  const free = async () => {
    other.kill();
    await until('the file to be free', () => other.exitCode !== null || other.signalCode !== null);
  };
  return { pid: other.pid, free };
}

/** The update gives up when a library of the app stays locked, and has changed nothing. */
async function lockedFile() {
  doing('updates while a file is locked');
  const other = await lock(path.join(place, 'chromium', 'libcef.dll'));
  const { status, error } = spawnSync(installers.next, ['--updated', '/S'], { timeout: LONGEST_INSTALL_MS });
  assert.equal(error, undefined);
  // Asked of Windows, because this script was held by the installer and has heard of no end.
  assert.ok(readProcesses().some(({ pid }) => pid === other.pid), 'the installer ended who had the file');
  // The code of an installer that stopped by itself. Any other one is another failure.
  assert.equal(status, 2, 'the installer did not stop for the locked file');
  await other.free();
  isInstalled(versions.this);
  say(`a locked file stopped the installer with ${status}, and ${versions.this} is there as before`);
}

/** Answers the question of the installer. The installer's own window behind it takes no click until then, and a screen reader finds the question in that one too. */
async function answer({ pid }, button) {
  let names;
  const handle = await until('the question of the installer', () => {
    const seen = windowStatesOf(pid).filter((one) => one.isVisible && one.hasTitle);
    const question = seen.find((one) => one.isEnabled);
    if (seen.length < 2 || !question) return false;
    names = namesIn(question.handle);
    return names.includes('OK') && question.handle;
  }, 60_000);
  assert.ok(names.some((name) => name.includes(`${product} is running!`)), `it asks: ${names.join(', ')}`);
  // By its number, because a screen reader is not told that these are buttons.
  sendToWindow(handle, WM_COMMAND, button);
  await until('the question to go away', () => !windowStatesOf(pid).some((one) => one.handle === handle && one.isVisible));
}

/** A person double-clicks the installer while the app runs, says Cancel, and does it again and says OK. */
async function doubleClicked() {
  const [{ pid }] = shown();
  doing('double-clicks the installer, for Cancel');
  const refused = spawn(installers.next, [], { stdio: 'ignore' });
  await answer(refused, CANCEL);
  await sleep(5_000);
  assert.ok(running().some((one) => one.pid === pid), 'Cancel ended the app');
  // Its window stays, and says that it was stopped.
  refused.kill();
  isInstalled(versions.next);
  doing('double-clicks the installer, for OK');
  const agreed = spawn(installers.next, [], { stdio: 'ignore' });
  await answer(agreed, OK);
  await until('the app to end', () => !running().some((one) => one.pid === pid), 60_000);
  await until('the installer to close by itself', () => agreed.exitCode !== null, LONGEST_INSTALL_MS);
  assert.equal(agreed.exitCode, 0);
  await boardShows();
  isInstalled(versions.next);
  say('the installer asked before it ended the app: Cancel left it running, and OK installed and opened it');
}

const registry = (key) => JSON.parse(powershell(`if (Test-Path ${quote(key)}) { Get-ItemProperty ${quote(key)} | Select-Object * -Exclude PS* | ConvertTo-Json -Compress } else { 'null' }`));
const shortcuts = () => Object.fromEntries(['Desktop', 'Programs'].map((folder) => {
  const target = powershell(`$file = Join-Path ([Environment]::GetFolderPath('${folder}')) ${quote(`${product}.lnk`)}; if (Test-Path $file) { (New-Object -ComObject WScript.Shell).CreateShortcut($file).TargetPath }`);
  return [folder, target];
}));

/** What Windows knows of the app, and what lies in its folder. Nothing of the old app is among it. */
function isInstalled(version) {
  doing(`compares what is installed with ${version}`);
  assert.equal(versionOfProgram(), version);
  const entry = registry(`${UNINSTALL}\\${product}`);
  assert.equal(entry?.DisplayVersion, version);
  assert.equal(entry.InstallLocation.replaceAll('"', '').toLowerCase(), place.toLowerCase());
  for (const key of [`HKCU:\\Software\\${oldApp}`, `${UNINSTALL}\\${oldApp}`]) assert.equal(registry(key), null, key);
  for (const name of [`Uninstall ${product}.exe`, 'resources', 'locales', 'ffmpeg.dll']) assert.equal(fs.existsSync(path.join(place, name)), false, `${name} of the old app`);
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

/** Each way to install begins with nothing loaded and nothing tried. An app tries a version only once as it is opened. */
function forgetTheUpdate() {
  fs.rmSync(loaded, { recursive: true, force: true });
  fs.rmSync(path.join(data, 'update-install.json'), { force: true });
}

/** As Windows ends it when the computer is switched off: nothing of the app hears of it, and so nothing is installed. */
async function cutShort() {
  doing('ends the app as a power cut does');
  // One that is left can start another one.
  await until('everything of the app to end', () => {
    for (const { pid } of running()) try { process.kill(pid); } catch { /* It has ended with another one. */ }
    return running().length === 0;
  }, 60_000);
  assert.equal(isInstalling(), false, 'an app that was cut short installs nothing');
}

/** Opens the app while an update waits. What runs is the installer alone, and the next version opens when that is done. */
async function opensAsTheNext(word) {
  doing('opens the app, which installs what waits');
  start(word);
  await until('the installer to start', isInstalling, 60_000);
  await until('the app to make room', () => running().length === 0, 60_000);
  await until('the installer to end', () => !isInstalling(), LONGEST_UPDATE_MS);
  await boardShows();
  isInstalled(versions.next);
}

/** The person presses what the app shows once it has loaded an update, and the next version opens. */
async function restartToUpdate({ pid, handle }) {
  await until('the button of the update', () => namesIn(handle).includes('Updates'), 60_000);
  byNames(handle, '-Press', 'Updates');
  await until('the button of the restart', () => namesIn(handle).includes('Restart to update'), 60_000);
  byNames(handle, '-Press', 'Restart to update');
  await until('the old window to end', () => !running().some((one) => one.pid === pid), LONGEST_UPDATE_MS);
  await boardShows();
}

/** Installs the old app once more and lets it load the next version. Its feed has nothing newer before that. */
async function oldAppWithTheUpdate(log) {
  forgetTheUpdate();
  makeFeed(feed, OLD_VERSION);
  const one = await openOldApp({ program, data, env, log, port: await freePort() });
  await loadUpdate(one.page, { from: path.dirname(installers.next), feed, version: versions.next });
  return one;
}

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
trust(thisFolder, nextFolder);
makeFolders({ data, feed });
const [updates, gitLab, relay] = [await startFeed(feed), await startGitLab(), await startRelay()];
const protocol = await loadProtocol(home);
let old;
let passed = false;
try {
  gateRefuses();

  runInstaller(installers.old);
  assert.ok(fs.existsSync(path.join(place, `Uninstall ${product}.exe`)), `${OLD_VERSION} is not in ${place}`);
  assert.deepEqual(shortcuts(), { Desktop: program, Programs: program });
  // The person wants none there.
  powershell(`Remove-Item (Join-Path ([Environment]::GetFolderPath('Desktop')) ${quote(`${product}.lnk`)})`);
  const log = path.join(home, 'old-app.txt');
  old = await openOldApp({ program, data, env, log, port: await freePort() });
  const made = await fillOldApp(old.page, { data, gitLab, relay, protocol });
  say(`${OLD_VERSION} is installed, and has two tasks, one of them paused, a sign-in and a phone`);

  await loadUpdate(old.page, { from: path.dirname(installers.next), feed, version: versions.next });
  await lookedAt('the update of the old app', async () => {
    say(`${OLD_VERSION} loaded ${versions.next}, and ended with ${await installUpdate(old)}`);
    await boardShows();
    // The uninstaller of the old app can look for the app by the name of its program alone.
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
  forgetTheUpdate();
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
  forgetTheUpdate();
  start(LIKE_A_PERSON);
  await boardShows();
  await nextIsLoaded();
  await sleep(3_000);
  await cutShort();
  await opensAsTheNext(LIKE_A_PERSON);
  hasAll(data, made);
  say(`${versions.this} installed ${versions.next} as it was opened, and ${versions.next} opened in its place`);
  await stop();

  runInstaller(installers.this);
  isInstalled(versions.this);
  await lockedFile();
  fs.rmSync(path.join(place, 'app-update.yml'), { force: true });
  askTheFeed();
  forgetTheUpdate();
  start();
  const asked = await boardShows();
  await nextIsLoaded();
  // It is ready a moment after its file is there.
  await lookedAt('the update that the person asked for', () => restartToUpdate(asked));
  isInstalled(versions.next);
  hasAll(data, made);
  say(`${versions.this} installed ${versions.next} when the person asked for it, and opened again`);
  await doubleClicked();
  hasAll(data, made);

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
  old = await openOldApp({ program, data, env, log, port: await freePort() });
  const titles = await old.page.evaluate((id) => window.electronAPI.projects.open(id).then(() => window.electronAPI.tasks.list()).then((all) => all.map(({ title }) => title)), made.project);
  assert.deepEqual(titles.sort(), [WAITS, PAUSED].sort());
  say('the person took the Rust app away and installed the old app again, and it has both tasks');
  await cutShort();

  old = await oldAppWithTheUpdate(log);
  await cutShort();
  await opensAsTheNext();
  hasAll(data, made);
  say(`${OLD_VERSION} installed ${versions.next} as it was opened, and ${versions.next} opened in its place`);
  await stop();

  runInstaller(path.join(place, 'uninstall.exe'));
  await until('the app to be gone', () => !fs.existsSync(program), LONGEST_INSTALL_MS);
  runInstaller(installers.old);
  old = await oldAppWithTheUpdate(log);
  const [quits] = shown();
  // The installer waits for this file, so the person has the time to open the app before its files go.
  const kept = await lock(path.join(place, `Uninstall ${product}.exe`));
  doing('closes the old app, which installs what waits');
  close({ handle: handleOf(quits.pid) });
  await until('the installer to start', isInstalling, 60_000);
  doing('opens the old app while it is updated');
  start();
  await until('the old app to leave its note', () => fs.existsSync(path.join(loaded, 'reopen-after-update')), 30_000);
  await kept.free();
  await until('the installer to end', () => !isInstalling(), LONGEST_UPDATE_MS);
  await boardShows();
  isInstalled(versions.next);
  assert.equal(fs.existsSync(path.join(loaded, 'reopen-after-update')), false, 'the note would open the app after the next update too');
  hasAll(data, made);
  say(`${OLD_VERSION} was opened while it installed ${versions.next} after its end, and ${versions.next} opened when that was done`);
  await stop();

  runInstaller(installers.this);
  isInstalled(versions.this);
  fs.rmSync(path.join(place, 'app-update.yml'), { force: true });
  askTheFeed();
  forgetTheUpdate();
  await agentWorksOn({
    holder: path.join(path.dirname(opener), 'holds_a_preview.exe'), data, env, made, title: PAUSED, program, doing,
    app: { boardShows, stop },
    update: async () => {
      const [{ pid }] = shown();
      await nextIsLoaded();
      await restartToUpdate({ pid, handle: handleOf(pid) });
      isInstalled(versions.next);
    },
  });
  say(`an agent worked on while ${versions.this} installed ${versions.next}, which took it over`);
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
