/**
 * An installed 0.74.0 that updates itself to the Rust app, as it does at a person: it finds the newer version, loads it, asks for
 * the password, and is started again by itself. What the person had is there afterwards.
 *
 *   node scripts/port-box/move.mjs <the program of 0.74.0> <the version it gets>
 *
 * `install.sh move` starts it, for `node scripts/port-box.mjs moves`, and looks at the packages before and after. The old app is the
 * one of `scripts/port-old-app.mjs`. It asks `FEED_PORT` of this computer for updates, and the files there have the names of a release.
 *
 * No agent of the Rust app starts here, so what was paused is compared and not taken up again. The link to a phone is off here as
 * well: its two files have to be the same ones, and a program of its own then lets the phone connect with them.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { AppWindow, environmentOf, until } from '../port-bench/app-window.mjs';
import { attachToPage, freePort, PORT_PAGE } from '../port-bench/cdp.mjs';
import { processesOf } from '../port-bench/linux-window.mjs';
import { startFeed, tellLogs } from '../port-moves/feed.mjs';
import { fillOldApp, installUpdate, loadUpdate, makeFolders, openOldApp, PAUSED, phoneConnects, phoneFiles, startGitLab, WAITS } from '../port-moves/old-app.mjs';
import { namesOfThePort } from '../port-old-app.mjs';
import { isInstallBox } from '../port-spec/box.mjs';
import { startRelay } from '../port-tools/relay.mjs';
import { openKeyring } from './keyring.mjs';

/** What the packages lie in, and the program that lets a phone connect. */
const PACKAGES = '/box/in';
/** That program needs the C library of the system it was built on, or a newer one. */
const OLDEST_C_LIBRARY = 2.39;

if (!isInstallBox()) throw new Error('This installs a package, so it runs in its container only: node scripts/port-box.mjs moves');
const [program, version] = process.argv.slice(2);
const checkout = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'move-'));
const data = path.join(home, 'data');
const feed = path.join(home, 'feed');
const log = path.join(home, 'old-app.txt');
const say = (text) => console.log(text);

makeFolders({ data, feed });
const [updates, gitLab, relay] = [await startFeed(feed), await startGitLab(), await startRelay()];
const keyring = await openKeyring('inherit');
const [oldPort, newPort] = [await freePort(), await freePort()];
const env = { ...environmentOf(data), KANGENTIC_BOX_DEBUGGING_PORT: String(newPort) };
let old;
let picture;
let passed = false;
try {
  old = await openOldApp({ program, data, env, log, port: oldPort });
  const { page } = old;
  say('0.74.0 is open');

  const protocol = await import(pathToFileURL(path.join(checkout, 'protocol.mjs')).href);
  const made = await fillOldApp(page, { data, gitLab, relay, protocol });
  say('it has two tasks, one of them paused, a sign-in and a phone');

  await loadUpdate(page, { from: PACKAGES, feed, version });
  say(`it loaded ${version}, and asked for: ${updates.asked.join(', ')}`);
  say(`0.74.0 ended with ${await installUpdate(old)}`);

  const isNew = ({ type, url }) => type === 'page' && url.startsWith(PORT_PAGE);
  const newPage = await attachToPage(newPort, { timeoutMs: 120_000, everyMs: 100, isAlive: () => true, choose: (targets) => targets.find(isNew) ?? null });
  const executable = fs.realpathSync(program);
  const isWindow = (words) => words.length === 0 || words[0].startsWith('--');
  const windows = () => processesOf(executable, isWindow);
  assert.equal(windows().length, 1, 'one window');
  const app = new AppWindow({ page: newPage });
  picture = () => app.picture(path.join(home, 'failed.png'));
  await app.boardIsThere();
  assert.equal(await app.ask('app:getVersion'), version);
  assert.deepEqual((await app.ask('project:list')).map(({ id }) => id).includes(made.project), true, 'the project');
  assert.equal(await app.cardOf(PAUSED), made.task, 'the task that was paused');
  assert.equal(await app.columnOf(made.task), 'Planning');
  await app.cardOf(WAITS);
  const sessions = await app.ask('session:list');
  assert.deepEqual(sessions.map(({ id, taskId, status }) => ({ id, taskId, status })), [{ id: made.session, taskId: made.task, status: 'suspended' }]);
  assert.equal((await app.ask('config:getGlobal')).showTaskPriority, false, 'the setting');
  assert.deepEqual(await app.ask('boards:gitlab:authStatus', { target: gitLab.project }), made.account, 'the sign-in');
  assert.deepEqual(phoneFiles(data), made.phoneFiles, 'the files of the phone');
  say('the Rust app opened by itself, and has the project, both tasks, the pause, the setting, the sign-in and the files of the phone');
  const cLibrary = Number(process.report.getReport().header.glibcVersionRuntime);
  if (cLibrary < OLDEST_C_LIBRARY) say(`left out: the phone. This system has version ${cLibrary} of the C library, and its program needs ${OLDEST_C_LIBRARY}`);
  else {
    await phoneConnects({ opener: path.join(PACKAGES, 'phone_after_update'), product: namesOfThePort().product, data, relay, phone: made.phone, env });
    say('the phone connected, with no new pairing');
  }

  await newPage.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
  await until('the window to close', () => windows().length === 0);
  newPage.close();
  say(execFileSync(executable, ['stop'], { env, encoding: 'utf8', timeout: 30_000 }).trim());
  const left = fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).filter((pid) => {
    try { return fs.readlinkSync(`/proc/${pid}/exe`).startsWith(path.dirname(program)); } catch { return false; }
  });
  assert.deepEqual(left, [], 'nothing of 0.74.0 runs');
  passed = true;
} catch (error) {
  await picture?.().catch(() => {});
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  tellLogs(home);
  throw error;
} finally {
  old?.kill();
  keyring.kill();
  for (const server of [updates, gitLab]) server.close();
  await relay.close();
  if (passed) fs.rmSync(home, { recursive: true, force: true });
}
// What a failed step left behind keeps nobody here.
process.exit();
