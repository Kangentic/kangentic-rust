/**
 * What the settings and the news do outside of the page, in the original's real window and in the port's: where the window
 * was left, the feed of announcements over two starts, the notes of older versions and the languages of the computer.
 * Then, in the port alone, what would cover the screen in the original: windows of their own with their places, and the
 * restart that a new language asks for.
 *
 *   npm run build
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/compare-outside.mjs
 *
 * The feed is played by a server on 127.0.0.1. The notes come from the public list of releases, as in both programs, and
 * are compared by their versions. No window takes the keyboard. Windows only. It takes a minute.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { attachToPage, sleep } from '../../scripts/port-bench/cdp.mjs';
import { buildEnvironment, describeProgram, homeFolders, startProgram } from '../../scripts/port-bench/programs.mjs';
import { executableOf, foregroundPid, programProcesses, readProcesses } from '../../scripts/port-bench/system.mjs';
import { bridgeScript } from '../../scripts/port-spec/page-bridge.mjs';
import { readTable } from '../../scripts/port-spec/table.mjs';

const checkout = fileURLToPath(new URL('../..', import.meta.url));
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'compare-outside-'));
const table = { ...readTable(checkout), platform: process.platform };
const say = (text) => console.log(text);

const koffi = createRequire(import.meta.url)('koffi');
const user32 = koffi.load('user32.dll');
koffi.struct('COMPARE_RECT', { left: 'long', top: 'long', right: 'long', bottom: 'long' });
const nextWindow = user32.func('intptr_t FindWindowExW(intptr_t, intptr_t, intptr_t, intptr_t)');
const windowProcess = user32.func('uint32_t GetWindowThreadProcessId(intptr_t, _Out_ uint32_t *)');
const isVisible = user32.func('int IsWindowVisible(intptr_t)');
const windowRect = user32.func('int GetWindowRect(intptr_t, _Out_ COMPARE_RECT *)');
const setWindowPosition = user32.func('int SetWindowPos(intptr_t, intptr_t, int, int, int, int, uint32_t)');
/** SWP_NOZORDER and SWP_NOACTIVATE. */
const MOVES_ONLY = 0x0004 | 0x0010;

/** The large windows of a program that are on the screen. */
function windowsOf(running) {
  const pids = new Set(programProcesses(readProcesses(), running.root, running.options).program.map(({ pid }) => pid));
  const found = [];
  for (let handle = nextWindow(0, 0, 0, 0); Number(handle) !== 0; handle = nextWindow(0, handle, 0, 0)) {
    const owner = [0];
    windowProcess(handle, owner);
    if (!pids.has(owner[0]) || !isVisible(handle)) continue;
    const rect = {};
    windowRect(handle, rect);
    if (rect.right - rect.left > 300 && rect.bottom - rect.top > 200) found.push(handle);
  }
  return found;
}

async function until(what, find, seconds = 25) {
  const deadline = Date.now() + seconds * 1000;
  while (Date.now() < deadline) {
    const found = await find();
    if (found) return found;
    await sleep(100);
  }
  throw new Error(`waited ${seconds} s for ${what}`);
}

const word = (id, more = {}) => ({ id, title: `About ${id}`, body: `The **text** of ${id}.\n\nMore of it.`, links: [], ...more });
const day = (away) => new Date(Date.now() + away * 24 * 3_600_000).toISOString();
/** What the server answers at the first start of a program, and at the second. The original from a bare build has Electron's version. */
const FEEDS = [
  [
    word('plain', { publishedAt: '2026-01-02T00:00:00Z' }),
    word('first', { priority: 5, links: [{ label: 'Read it', url: 'https://example.com/a' }, { label: 'Not safe', url: 'http://example.com/b' }] }),
    word('sections', { sections: [{ heading: 'One', body: 'Text', links: [{ label: 'Scan', url: 'https://example.com/c', qr: true }] }, {}] }),
    word('here', { platforms: ['win32'] }), word('elsewhere', { platforms: ['darwin', 'linux'] }),
    word('newer', { minVersion: '0.70.0' }), word('too new', { minVersion: '99.0.0' }), word('too old', { maxVersion: '0.1.0' }),
    word('over', { expiresAt: day(-1) }), word('soon', { publishedAt: day(1) }), word('still', { expiresAt: day(1) }),
    { id: 'no title', body: 'x', links: [] }, 'no announcement', word('first', { title: 'The same id again' }),
  ],
  [word('plain', { title: 'Another title', publishedAt: '2026-01-02T00:00:00Z' }), word('later')],
];

/** Gives each program its own feed. An answer that is no list comes from a feed of its own. */
async function startFeed() {
  const feed = { turn: 0, asked: [] };
  const server = http.createServer((request, answer) => {
    feed.asked.push(request.method);
    answer.setHeader('content-type', 'application/json');
    answer.end(JSON.stringify({ version: 1, announcements: FEEDS[feed.turn] }));
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  feed.environment = { KANGENTIC_ANNOUNCEMENTS_URL: `http://127.0.0.1:${server.address().port}/announcements.json` };
  feed.close = () => server.close();
  return feed;
}

function makeHome(name, settings) {
  const home = path.join(work, name);
  const folders = homeFolders(home);
  for (const folder of [folders.project, folders.temporary, path.join(folders.user, 'AppData', 'Roaming'), path.join(folders.user, 'AppData', 'Local')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  fs.writeFileSync(folders.settings, JSON.stringify({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, autoUpdate: false, stayAwake: false,
    stopLeftoverProcesses: false, notifications: { muted: true }, restoreWindowPosition: true,
    windowBounds: { x: 60, y: 60, width: 1200, height: 800 }, windowMaximized: false, ...settings,
  }));
  fs.writeFileSync(folders.modeFile, 'quiet');
  return home;
}

/** The port's page has no `electronAPI`. The bridge of the specs gives it the original's. */
async function ready(program, page) {
  if (program.kind === 'port') {
    await page.evaluateWhenReady(() => !!window.__TAURI__?.core && document.readyState === 'complete');
    await page.send('Runtime.evaluate', { expression: bridgeScript(table, { takes: {}, types: {} }) });
  }
  await page.evaluateWhenReady(() => typeof window.electronAPI?.projects?.list === 'function'
    && window.electronAPI.projects.list().then(Array.isArray));
}

async function open(program, home, environment) {
  const running = await startProgram(program, home, { logFile: path.join(work, `${path.basename(home)}.log`), environment });
  await ready(program, running.page);
  running.sendToBack();
  return running;
}

async function close(running, home) {
  if (running.program.kind !== 'port') return running.stop();
  await running.page.evaluate(() => { setTimeout(() => window.close(), 0); }).catch(() => {});
  await sleep(1500);
  execFileSync(running.program.executable, ['stop'], { env: buildEnvironment(home) });
  return running.stop({ closes: false });
}

const settingsOf = (home) => JSON.parse(fs.readFileSync(homeFolders(home).settings, 'utf8'));
const standsAt = (page) => page.evaluate(() => [window.screenX, window.screenY, window.outerWidth, window.outerHeight]);
const history = (page) => page.evaluate(() => window.electronAPI.announcements.getHistory());

/** Two starts of one program. All that comes back has to be the same in the other one. */
async function play(program, side) {
  const home = makeHome(side);
  const feed = await startFeed();
  const seen = {};
  try {
    let running = await open(program, home, feed.environment);
    let { page } = running;
    const [main] = await until('the window', () => { const all = windowsOf(running); return all.length > 0 && all; });
    seen['the window opens where it was left'] = await standsAt(page);
    seen['no news yet'] = await history(page);
    setWindowPosition(main, 0, 140, 90, 1100, 700, MOVES_ONLY);
    await sleep(1500);
    const moved = settingsOf(home);
    seen['a moved window is saved'] = [moved.windowBounds, moved.windowMaximized];
    seen['the languages of the computer'] = await page.evaluate(() => window.electronAPI.language.getInfo());
    const notes = await page.evaluate(() => window.electronAPI.updater.getReleaseHistory().catch((error) => ({ refused: String(error) })));
    seen['the notes of older versions'] = Array.isArray(notes) ? notes : (notes?.releases ?? notes?.entries ?? notes);
    seen['the news of the first start'] = await until('the news', async () => { const all = await history(page); return all.length > 0 && all; });
    await page.evaluate(() => window.electronAPI.announcements.markRead('first'));
    await page.evaluate(() => window.electronAPI.announcements.markRead('nobody'));
    seen['one is read'] = await history(page);
    await close(running, home);
    seen['the archive on the disk'] = JSON.parse(fs.readFileSync(path.join(homeFolders(home).data, 'announcements-archive.json'), 'utf8'));

    feed.turn = 1;
    running = await open(program, home, feed.environment);
    ({ page } = running);
    seen['the window comes back where it was moved to'] = await standsAt(page);
    seen['the news before the second look'] = await history(page);
    const before = seen['the news before the second look'].length;
    seen['the news of the second start'] = await until('the second news', async () => { const all = await history(page); return all.length > before && all; });
    seen['asked the server'] = feed.asked;
    await close(running, home);
  } finally {
    feed.close();
  }
  return seen;
}

/** Without what is another in each run: today's times. */
const plain = (value) => JSON.parse(JSON.stringify(value ?? null).replaceAll(/"(firstSeenAt|readAt)":"[^"]+"/g, '"$1":"<time>"')
  .replaceAll(/"expiresAt":"[^"]+"/g, '"expiresAt":"<a day>"'));

/** Windows of their own and the restart. The original maximizes each such window over the screen, so only the port shows them. */
async function playPort(program) {
  const home = makeHome('port-alone', { windowBounds: undefined });
  const folder = homeFolders(home);
  let running = await open(program, home);
  const { page } = running;
  const [main] = windowsOf(running);
  const debugPort = Number(new URL(page.socket.url).port);
  const targets = async () => (await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json()).filter((one) => one.type === 'page');
  const known = new Set([main]);
  const places = {};
  for (const [kind, text] of [['workflows', 'Workflows'], ['knowledge-graph', 'Knowledge Graph'], ['monitor', 'Agent Monitor']]) {
    const before = new Set((await targets()).map(({ id }) => id));
    const openIt = () => page.evaluate((one) => window.electronAPI.popOut.open(one, {}), kind);
    assert.equal(await openIt(), true);
    const connect = async () => page.constructor.connect((await until(`the page of ${kind}`, async () => (await targets()).find(({ id }) => !before.has(id)))).webSocketDebuggerUrl);
    let own = await connect();
    await own.waitFor((wanted) => document.body?.innerText.includes(wanted) || document.title.includes(wanted), text, { what: text });
    say(`port    ${kind} opens in a window of its own, "${await own.evaluate(() => document.title)}"`);
    const window = await until(`the window of ${kind}`, () => windowsOf(running).find((one) => !known.has(one)));
    setWindowPosition(window, 0, 180, 120, 900, 640, MOVES_ONLY);
    await sleep(1500);
    const saved = settingsOf(home).popOutBounds?.[kind];
    assert.ok(saved, `the place of ${kind} is saved`);
    assert.equal(saved.maximized, false);
    await page.evaluate((one) => window.electronAPI.popOut.close(one, {}), kind);
    own.close();
    await until(`${kind} to go`, async () => (await targets()).length === before.size);
    await openIt();
    own = await connect();
    await own.waitFor(() => document.readyState === 'complete', undefined, { what: `${kind} again` });
    await until(`${kind} at its place`, async () => {
      const [x, y] = await standsAt(own);
      return Math.abs(x - saved.bounds.x) <= 1 && Math.abs(y - saved.bounds.y) <= 1;
    }, 5);
    places[kind] = saved.bounds;
    await page.evaluate((one) => window.electronAPI.popOut.close(one, {}), kind);
    own.close();
    await until(`${kind} to go again`, async () => (await targets()).length === before.size);
  }
  assert.deepEqual(Object.keys(settingsOf(home).popOutBounds).sort(), ['knowledge-graph', 'monitor', 'workflows'], 'each keeps a place of its own');
  say(`port    each window opens again where it was left: ${JSON.stringify(places)}`);

  // The window goes and a new one comes, on the same debugging port, because it gets the environment of the old one.
  const old = running.root.pid;
  page.evaluate(() => window.electronAPI.language.setLanguageAndRestart('de')).catch(() => {});
  await until('the window to go', () => !readProcesses().some(({ pid, startedAt }) => pid === old && startedAt === running.root.startedAt));
  const next = await attachToPage(debugPort, { timeoutMs: 40_000, isAlive: () => true });
  await next.waitFor(() => document.body?.innerText.includes('Einstellungen') || document.documentElement.lang === 'de', undefined, { timeoutMs: 20_000, what: 'the German page' });
  say(`port    a new language restarts the app: ${await next.evaluate(() => document.documentElement.lang)}`);
  assert.equal(settingsOf(home).displayLanguage, 'de');
  const front = foregroundPid();
  assert.notEqual(executableOf(front)?.toLowerCase(), program.executable.toLowerCase(), 'the new window does not take the keyboard');
  await next.evaluate(() => { setTimeout(() => window.close(), 0); }).catch(() => {});
  await sleep(1500);
  execFileSync(program.executable, ['stop'], { env: buildEnvironment(home) });
  await running.stop({ closes: false });
  running = null;
  const left = readProcesses().filter(({ pid, name }) => name === path.basename(program.executable).toLowerCase() && executableOf(pid)?.toLowerCase() === program.executable.toLowerCase());
  assert.equal(left.length, 0, `nothing of ${folder.data} runs on`);
}

const started = performance.now();
const executable = path.join(work, 'kangentic-app.exe');
fs.copyFileSync(path.join(checkout, 'target', 'debug', 'kangentic-app.exe'), executable);
const alone = path.join(work, 'alone', 'kangentic-app.exe');
fs.mkdirSync(path.dirname(alone));
fs.copyFileSync(executable, alone);
const played = await Promise.allSettled([
  play(describeProgram('electron-build'), 'original'),
  play(describeProgram(`port:${executable}`), 'port'),
  playPort(describeProgram(`port:${alone}`)),
]);
let open_ = 0;
const [original, port, own] = played;
if (original.status === 'fulfilled' && port.status === 'fulfilled') {
  for (const name of Object.keys(original.value)) {
    const [one, other] = [original, port].map(({ value }) => JSON.stringify(plain(value[name])));
    if (one !== other) open_ += 1;
    say(`${one === other ? 'equal  ' : 'DIFFERS'} ${name}${one === other ? '' : `\n  first:  ${one.slice(0, 900)}\n  second: ${other.slice(0, 900)}`}`);
  }
}
for (const { status, reason } of [original, port, own]) if (status === 'rejected') { open_ += 1; say(`FAILED  ${reason.stack}`); }
say(open_ === 0 ? 'Both programs did the same.' : `${open_} differences.`);
say(`took ${Math.round((performance.now() - started) / 1000)} s, homes and logs: ${work}`);
process.exitCode = open_ === 0 ? 0 : 1;
