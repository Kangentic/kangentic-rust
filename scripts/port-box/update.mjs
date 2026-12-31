/**
 * An installed version of the Rust app that updates itself to a newer one, as it does at a person: it finds the version, loads it and
 * asks for the password once the person wants the restart. It opens again by itself. A window that is closed installs nothing here,
 * because nobody would be there to give the password.
 *
 *   node scripts/port-box/update.mjs <the program> <its version> <the version it gets>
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
import { makeReleaseFiles } from '../port-release-files.mjs';
import { makeFeed, startFeed, tellLogs } from '../port-moves/feed.mjs';

const TITLE = 'Add a search box';
const LONGEST_UPDATE_MS = 300_000;

if (!isInstallBox()) throw new Error('This installs a package, so it runs in its container only: node scripts/port-box.mjs moves');
const [given, before, after] = process.argv.slice(2);
const program = fs.realpathSync(given);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'update-'));
const data = path.join(home, 'data');
const project = path.join(data, 'test-projects', 'web-shop');
const feed = path.join(home, 'feed');
const env = environmentOf(data);
const say = (text) => console.log(text);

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
const windows = () => processesOf(program, isWindow);

async function loadUpdate(app) {
  const status = () => app.ask('updater:getStatus');
  assert.equal((await status()).supported, true, 'the app looks for updates');
  await app.ask('updater:check', { reason: 'manual' });
  await until('the app to be the newest', async () => (await status()).phase === 'up-to-date', 60_000);
  makeReleaseFiles({ from: '/box/in', to: feed, notes: 'The next one.' });
  await app.ask('updater:check', { reason: 'manual' });
  try {
    await until('the update to be loaded', async () => (await status()).phase === 'ready', LONGEST_UPDATE_MS);
  } catch (error) {
    throw new Error(`${error.message}: ${JSON.stringify(await status())}`);
  }
  assert.equal((await status()).version, after);
}

/** The window that the app opens by itself after the restart. It has the environment of the one before it. */
async function openedAgain(app) {
  assert.equal(await Promise.race([app.ended(), until('the old window to end', () => false, LONGEST_UPDATE_MS)]), 0);
  app.page.close();
  const isNew = ({ type, url }) => type === 'page' && url.startsWith(PORT_PAGE);
  const page = await attachToPage(app.port, { timeoutMs: 120_000, everyMs: 100, isAlive: () => true, choose: (targets) => targets.find(isNew) ?? null });
  const [{ pid }, ...others] = await until('the new window', () => windows().length > 0 && windows());
  assert.deepEqual(others, [], 'one window');
  const again = new AppWindow({ page, pid, port: app.port, ended: () => until('the window to end', () => windows().length === 0 && 'ended'), kill: () => process.kill(pid, 'SIGKILL') });
  await again.boardIsThere();
  return again;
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
  await loadUpdate(app);
  say(`${before} loaded ${after}, and asked for: ${updates.asked.join(', ')}`);

  await app.close();
  app = await openWindow({ program, env });
  assert.equal(await app.ask('app:getVersion'), before);
  assert.equal((await app.ask('updater:getStatus')).phase, 'ready', 'the app went on without its window');
  say('its window was closed and opened again, and that installed nothing');

  // The app ends within this call.
  app.ask('updater:install').catch(() => {});
  app = await openedAgain(app);
  assert.equal(await app.ask('app:getVersion'), after);
  assert.equal(await app.cardOf(TITLE), task, 'the task');
  assert.equal((await app.ask('config:getGlobal')).showTaskPriority, false, 'the setting');
  assert.deepEqual(running().filter((file) => file.endsWith(' (deleted)')), [], 'nothing of the old version runs');
  say('the new version opened by itself, with the task and the setting');

  await app.page.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
  await app.ended();
  app.page.close();
  app = undefined;
  say(execFileSync(program, ['stop'], { env, encoding: 'utf8', timeout: 30_000 }).trim());
  passed = true;
} catch (error) {
  await app?.picture(path.join(home, 'failed.png')).catch(() => {});
  say(`the feed was asked for: ${updates.asked.join(', ')}`);
  tellLogs(home);
  throw error;
} finally {
  app?.kill();
  updates.close();
  if (passed) fs.rmSync(home, { recursive: true, force: true });
}
// What a failed step left behind keeps nobody here.
process.exit();
