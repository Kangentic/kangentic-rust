/**
 * What the settings and the news do outside of the page, in the original's real window and in the port's: where the window
 * was left, the feed of announcements over two starts, the notes of older versions and the languages of the computer.
 * Then, in the port alone, the restart that a new language asks for.
 *
 * It opens no window beside the main one: a button's open fills the screen in both programs. `drive-windows.mjs` has those.
 *
 *   npm run build
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/compare-outside.mjs
 *
 * The feed is played by a server on 127.0.0.1. The notes come from the public list of releases, as in both programs, so
 * it needs the internet. No window takes the keyboard. Windows only. It takes a minute.
 *
 * It is no section of `compare-columns.mjs`: those run in the page, and this moves windows and changes the feed between
 * two starts.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { attachToPage, sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { buildEnvironment, describeProgram, homeFolders, startProgram } from '../../../scripts/port-bench/programs.mjs';
import { executableOf, foregroundPid, programProcesses, readProcesses } from '../../../scripts/port-bench/system.mjs';
import { firstProject } from '../../../scripts/port-bench/test-project.mjs';
import { bridgeScript } from '../../../scripts/port-spec/page-bridge.mjs';
import { readTable } from '../../../scripts/port-spec/table.mjs';

const checkout = fileURLToPath(new URL('../../..', import.meta.url));
/** Set for the program that does the work. The one that was called only waits for it. */
const WORK = 'COMPARE_OUTSIDE_WORK';
/** What the worker ends on when the programs differ, as in `compare-columns.mjs`. */
const DIFFERS = 10;
const work = process.env[WORK] ?? fs.mkdtempSync(path.join(os.tmpdir(), 'compare-outside-'));
/** The homes of the port, each with its own copy of the program, because one that ends looks for all that run from its file. */
const PORTS = { port: path.join(work, 'kangentic-app.exe'), 'port-alone': path.join(work, 'alone', 'kangentic-app.exe') };
const table = { ...readTable(checkout), platform: process.platform };
const say = (text) => console.log(text);

const koffi = createRequire(import.meta.url)('koffi');
const user32 = koffi.load('user32.dll');
koffi.struct('COMPARE_RECT', { left: 'long', top: 'long', right: 'long', bottom: 'long' });
koffi.struct('COMPARE_POINT', { x: 'long', y: 'long' });
const nextWindow = user32.func('intptr_t FindWindowExW(intptr_t, intptr_t, intptr_t, intptr_t)');
const windowProcess = user32.func('uint32_t GetWindowThreadProcessId(intptr_t, _Out_ uint32_t *)');
const isVisible = user32.func('int IsWindowVisible(intptr_t)');
const windowRect = user32.func('int GetWindowRect(intptr_t, _Out_ COMPARE_RECT *)');
const clientRect = user32.func('int GetClientRect(intptr_t, _Out_ COMPARE_RECT *)');
const toScreen = user32.func('int ClientToScreen(intptr_t, _Inout_ COMPARE_POINT *)');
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

/**
 * Where the page of a window is. Around it lies a border that nobody sees, and it is one pixel wider above the port's page. Both
 * programs keep the place of the page.
 */
function placeOf(handle) {
  const corner = { x: 0, y: 0 };
  const size = {};
  toScreen(handle, corner);
  clientRect(handle, size);
  return { x: corner.x, y: corner.y, width: size.right, height: size.bottom };
}

function moveTo(handle, wanted) {
  const [outer, page] = [{}, placeOf(handle)];
  windowRect(handle, outer);
  setWindowPosition(handle, 0, wanted.x - (page.x - outer.left), wanted.y - (page.y - outer.top),
    wanted.width + (outer.right - outer.left - page.width), wanted.height + (outer.bottom - outer.top - page.height), MOVES_ONLY);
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

/** Gives each program its own feed. */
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

const STARTS_AT = { x: 60, y: 60, width: 1200, height: 800 };

function makeHome(name) {
  const home = path.join(work, name);
  const folders = homeFolders(home);
  for (const folder of [folders.project, folders.temporary, path.join(folders.user, 'AppData', 'Roaming'), path.join(folders.user, 'AppData', 'Local')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  fs.writeFileSync(folders.settings, JSON.stringify({
    hasCompletedFirstRun: true, displayLanguage: 'en', hasAnsweredLanguageSuggestion: true, autoUpdate: false, stayAwake: false,
    stopLeftoverProcesses: false, notifications: { muted: true }, restoreWindowPosition: true,
    windowBounds: STARTS_AT, windowMaximized: false,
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

/** What runs now, with its home. */
const open = new Map();

/** Starts a program and waits until its page and its window are there. */
async function start(program, home, environment) {
  const running = await startProgram(program, home, { logFile: path.join(work, `${path.basename(home)}.log`), environment: { ...firstProject(), ...environment } });
  open.set(running, home);
  await ready(program, running.page);
  const [main] = await until('the window', () => { const all = windowsOf(running); return all.length > 0 && all; });
  running.sendToBack();
  return { running, page: running.page, main };
}

async function close(running) {
  const home = open.get(running);
  open.delete(running);
  const isPort = running.program.kind === 'port';
  let ended;
  try {
    if (isPort) {
      await running.page.evaluate(() => { setTimeout(() => window.close(), 0); }).catch(() => {});
      await sleep(1500);
      execFileSync(running.program.executable, ['stop'], { env: buildEnvironment(home) });
    }
  } finally {
    ended = await running.stop({ closes: !isPort });
  }
  assert.deepEqual(ended.endedByForce, [], `${running.program.label} ends by itself`);
}

const settingsOf = (home) => JSON.parse(fs.readFileSync(homeFolders(home).settings, 'utf8'));
const history = (page) => page.evaluate(() => window.electronAPI.announcements.getHistory());

/** Two starts of one program. All that comes back has to be the same in the other one. */
async function play(program, side) {
  const home = makeHome(side);
  const feed = await startFeed();
  const seen = {};
  try {
    let { running, page, main } = await start(program, home, feed.environment);
    seen['the window opens where it was left'] = placeOf(main);
    seen['no news yet'] = await history(page);
    moveTo(main, { x: 140, y: 90, width: 1100, height: 700 });
    await sleep(1500);
    const moved = settingsOf(home);
    assert.notDeepEqual(placeOf(main), seen['the window opens where it was left'], 'the window moved');
    assert.notDeepEqual(moved.windowBounds, STARTS_AT, 'the new place is saved');
    seen['a moved window is saved'] = [moved.windowBounds, moved.windowMaximized];
    seen['the languages of the computer'] = await page.evaluate(() => window.electronAPI.language.getInfo());
    const notes = await page.evaluate(() => window.electronAPI.updater.getReleaseHistory());
    assert.ok(notes.ok && notes.releases.length > 0, 'the notes of older versions came');
    seen['the notes of older versions'] = notes.releases;
    seen['the news of the first start'] = await until('the news', async () => { const all = await history(page); return all.length > 0 && all; });
    await page.evaluate(() => window.electronAPI.announcements.markRead('first'));
    await page.evaluate(() => window.electronAPI.announcements.markRead('nobody'));
    seen['one is read'] = await history(page);
    await close(running);
    seen['the archive on the disk'] = JSON.parse(fs.readFileSync(path.join(homeFolders(home).data, 'announcements-archive.json'), 'utf8'));

    feed.turn = 1;
    ({ running, page, main } = await start(program, home, feed.environment));
    seen['the window comes back where it was moved to'] = placeOf(main);
    seen['the news before the second look'] = await history(page);
    const before = seen['the news before the second look'].length;
    seen['the news of the second start'] = await until('the second news', async () => { const all = await history(page); return all.length > before && all; });
    seen['asked the server'] = feed.asked;
    await close(running);
  } finally {
    feed.close();
  }
  return seen;
}

/** Without what is another in each run: today's times. */
const plain = (value) => JSON.parse(JSON.stringify(value ?? null).replaceAll(/"(firstSeenAt|readAt)":"[^"]+"/g, '"$1":"<time>"'));

/** The restart. The original's would start the program without what the bench gave it. */
async function playPort(program) {
  const home = makeHome('port-alone');
  const { running, page } = await start(program, home);
  const debugPort = Number(new URL(page.socket.url).port);
  // The window goes and a new one comes, on the same debugging port, because it gets the environment of the old one.
  const old = running.root.pid;
  page.evaluate(() => window.electronAPI.language.setLanguageAndRestart('de')).catch(() => {});
  await until('the window to go', () => !readProcesses().some(({ pid, startedAt }) => pid === old && startedAt === running.root.startedAt));
  const next = await attachToPage(debugPort, { timeoutMs: 40_000, isAlive: () => true });
  await next.waitFor(() => document.body?.innerText.includes('Einstellungen') || document.documentElement.lang === 'de', undefined, { timeoutMs: 20_000, what: 'the German page' });
  say(`port    a new language restarts the app: ${await next.evaluate(() => document.documentElement.lang)}`);
  assert.equal(settingsOf(home).displayLanguage, 'de');
  const isOwn = (pid) => executableOf(pid)?.toLowerCase() === program.coreExecutable.toLowerCase();
  assert.ok(!isOwn(foregroundPid()), 'the new window does not take the keyboard');
  running.page.close();
  running.page = next;
  await close(running);
  const left = readProcesses().filter(({ pid, name }) => name === path.basename(program.executable).toLowerCase() && isOwn(pid));
  assert.equal(left.length, 0, `nothing of ${home} runs on`);
}

async function main() {
  const started = performance.now();
  for (const program of Object.values(PORTS)) {
    fs.mkdirSync(path.dirname(program), { recursive: true });
    fs.copyFileSync(path.join(checkout, 'target', 'debug', 'kangentic-app.exe'), program);
  }
  const played = await Promise.allSettled([
    play(describeProgram('electron-build'), 'original'),
    play(describeProgram(`port:${PORTS.port}`), 'port'),
    playPort(describeProgram(`port:${PORTS['port-alone']}`)),
  ]);
  for (const running of [...open.keys()]) await close(running).catch((error) => say(`a program was not closed: ${error.message}`));
  let count = 0;
  const [original, port] = played;
  if (original.status === 'fulfilled' && port.status === 'fulfilled') {
    for (const name of Object.keys(original.value)) {
      const [one, other] = [original, port].map(({ value }) => JSON.stringify(plain(value[name])));
      if (one !== other) count += 1;
      say(`${one === other ? 'equal  ' : 'DIFFERS'} ${name}${one === other ? '' : `\n  first:  ${one.slice(0, 900)}\n  second: ${other.slice(0, 900)}`}`);
    }
  }
  for (const { status, reason } of played) if (status === 'rejected') { count += 1; say(`FAILED  ${reason.stack}`); }
  say(count === 0 ? 'Both programs did the same.' : `${count} differences. Homes and logs: ${work}`);
  say(`took ${Math.round((performance.now() - started) / 1000)} s`);
  return count === 0 ? 0 : DIFFERS;
}

/** Does the work in a program of its own, as `compare-columns.mjs` does and for the same crash of Node. */
function watchOver() {
  const { status } = spawnSync(process.execPath, [fileURLToPath(import.meta.url)], { env: { ...process.env, [WORK]: work }, stdio: 'inherit' });
  if (status === 0) {
    // What a browser still holds stays in the folder for temporary files.
    try { removeFolder(work); } catch { /* see above */ }
    return 0;
  }
  if (status === DIFFERS) return 1;
  say(`The work ended early with ${status === null ? 'no code' : `0x${(status >>> 0).toString(16)}`}. 0xc0000409 is a crash of Node itself: run it again.\nHomes and logs: ${work}`);
  for (const [home, program] of Object.entries(PORTS)) {
    if (!fs.existsSync(path.join(work, home))) continue;
    try {
      execFileSync(program, ['stop'], { env: buildEnvironment(path.join(work, home)), stdio: 'inherit' });
    } catch (error) {
      say(`the core of ${home} may still run: ${error.message}`);
    }
  }
  return 2;
}

process.exit(process.env[WORK] === undefined ? watchOver() : await main());
