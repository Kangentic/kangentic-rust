/**
 * What the window looks like when the program starts again: its place, its language and its theme. Each of these is read
 * from the settings before the page is there, so no test of a page sees it. And that its page rests while it is minimized.
 *
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/drive-places.mjs [the program]
 *
 * It runs on a new data folder of its own, and starts no agent. The program in front keeps the keyboard. Windows only,
 * because it moves the window through Windows.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { AppWindow, environmentOf, openWindow, stopAtTheEnd, until } from '../../../scripts/port-bench/app-window.mjs';
import { attachToPage, sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { colorsInTheMiddle, foregroundPid, minimizeWindows, placeWindow, windowStatesOf } from '../../../scripts/port-bench/system.mjs';

const program = path.resolve(process.argv[2] ?? fileURLToPath(new URL('../../../target/debug/kangentic-app.exe', import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-windows-places-'));
const data = path.join(home, 'data');
const settings = path.join(data, 'config.json');
fs.mkdirSync(data);
const env = environmentOf(data);
const say = (text) => console.log(text);
let app = null;
let passed = false;

const saved = () => JSON.parse(fs.readFileSync(settings, 'utf8'));
const save = (change) => fs.writeFileSync(settings, JSON.stringify({ ...(fs.existsSync(settings) ? saved() : {}), ...change }));
const stopCore = () => execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim();

async function start() {
  app = await openWindow({ program, env });
  assert.notEqual(foregroundPid(), app.pid, 'it did not take the keyboard');
}

/** Closes the window and its core, so that the next start reads the disk. */
async function quit() {
  await app.close();
  app = null;
  stopCore();
}

const placeNow = () => app.page.evaluate(() => ({ x: screenX, y: screenY, width: innerWidth, height: innerHeight }));
const isOnTheScreen = ({ x, y, width, height }, screen) => x + width > screen.left && x < screen.left + screen.width && y + height > screen.top && y < screen.top + screen.height;
const screenOf = () => app.page.evaluate(() => ({ left: screen.availLeft, top: screen.availTop, width: screen.availWidth, height: screen.availHeight }));

async function theWindowComesBackWhereItWas() {
  save({ restoreWindowPosition: true, windowBounds: { x: 60, y: 40, width: 1000, height: 700 }, windowMaximized: false });
  await start();
  const before = await placeNow();
  const window = windowStatesOf(app.pid).find((one) => one.isVisible && one.hasTitle);
  placeWindow(window, { x: 140, y: 110, width: 1200, height: 760 });
  await until('the window to have moved', async () => (await placeNow()).x !== before.x);
  await until('its place to be saved', () => saved().windowBounds.x !== 60);
  // The page of a window that moves is told in steps, so what counts is where it rests.
  await sleep(600);
  const moved = await placeNow();
  await quit();
  await start();
  assert.deepEqual(await placeNow(), moved);
  await quit();
  say(`it came back where it was left: ${JSON.stringify(moved)}`);
}

/** What the page hears of its window, and how often it draws in half a second. */
const drawing = () => app.page.evaluate(() => new Promise((resolve) => {
  let frames = 0;
  let next = 0;
  const count = () => { frames += 1; next = requestAnimationFrame(count); };
  next = requestAnimationFrame(count);
  setTimeout(() => { cancelAnimationFrame(next); resolve({ state: document.visibilityState, frames, width: innerWidth }); }, 500);
}));

async function aMinimizedWindowDrawsNothing() {
  save({ windowBounds: { x: 60, y: 40, width: 1000, height: 700 }, windowMaximized: false });
  await start();
  const before = await drawing();
  assert.equal(before.state, 'visible');
  assert.ok(before.frames > 5, JSON.stringify(before));
  const window = windowStatesOf(app.pid).find((one) => one.isVisible && one.hasTitle);
  // A window with nothing in it has one color.
  const colors = colorsInTheMiddle(window);
  assert.ok(colors > 1, 'the middle of the board has more than one color');
  for (const time of ['first', 'second']) {
    minimizeWindows(app.pid, true);
    await until(`the page to rest the ${time} time`, async () => (await drawing()).state === 'hidden');
    const resting = await drawing();
    assert.deepEqual(resting, { state: 'hidden', frames: 0, width: before.width });
    minimizeWindows(app.pid, false);
    await until(`the page to draw again the ${time} time`, async () => (await drawing()).frames > 5);
    assert.equal((await drawing()).width, before.width);
    await until('the window to show its page', () => colorsInTheMiddle(window) >= colors);
  }
  await quit();
  say('its page rests while the window is minimized, and draws again when it is back');
}

/** The original takes a place only when it is 400 by 300 or more and lies on a screen. */
async function aPlaceThatIsNoPlaceIsNotTaken() {
  for (const [why, windowBounds] of [
    ['off every screen', { x: -30_000, y: -30_000, width: 1000, height: 700 }],
    ['without a size', { x: 60, y: 40, width: 0, height: 0 }],
  ]) {
    save({ windowBounds, windowMaximized: false });
    await start();
    const place = await placeNow();
    assert.ok(isOnTheScreen(place, await screenOf()), `${why}: ${JSON.stringify(place)}`);
    // A window opens with 1400 by 900 by itself. Both sizes above would show as 1000 by 700 at most.
    assert.ok(place.width > 1000 && place.height > 700, `${why}: ${JSON.stringify(place)}`);
    await quit();
  }
  say('a saved place off every screen, and one without a size, are not taken');
}

async function thePlaceIsLeftAloneWhenAsked() {
  const windowBounds = { x: 200, y: 150, width: 980, height: 640 };
  save({ restoreWindowPosition: false, windowBounds, windowMaximized: false });
  await start();
  const { width, height } = await placeNow();
  assert.notDeepEqual({ width, height }, { width: 980, height: 640 }, 'the size of last time');
  await quit();
  save({ restoreWindowPosition: true });
  say('with "restore window position" off it does not come back there');
}

const wordsOfThePage = () => app.page.evaluate(() => ({ language: document.documentElement.lang, text: document.body.innerText }));

async function theLanguageIsTheSavedOne() {
  save({ displayLanguage: 'de', hasAnsweredLanguageSuggestion: true, windowBounds: { x: 60, y: 40, width: 1200, height: 800 } });
  await start();
  const german = await wordsOfThePage();
  assert.equal(german.language, 'de');
  assert.match(german.text, /Aufgabe/);
  await quit();
  save({ displayLanguage: 'xx' });
  await start();
  const english = await wordsOfThePage();
  assert.equal(english.language, 'en');
  assert.match(english.text, /Add task/);
  await quit();
  save({ displayLanguage: 'en' });
  say('it started in German, and in English for a language it does not have');
}

/** The next program of a restart answers on the port of the first, because it gets its environment. */
async function aNewLanguageStartsItAgain() {
  await start();
  const { pid, port } = app;
  await app.press('[data-testid="settings-button"]');
  await app.pressNamed('[data-testid="settings-tab-list"]', 'Language');
  await app.press('[data-testid="display-language"]');
  await app.press('[data-testid="display-language-option-de"]');
  await app.there('[data-testid="language-restart-confirm"]');
  await app.pressNamed('[data-testid="language-restart-confirm"]', 'Restart now');
  await app.ended();
  const page = await attachToPage(port, { timeoutMs: 60_000, isAlive: () => true });
  const isGone = async () => fetch(`http://127.0.0.1:${port}/json/list`).then(() => false, () => true);
  app = new AppWindow({
    page,
    pid,
    port,
    ended: async () => {
      await until('the window to end', isGone);
      return 0;
    },
    kill: () => { page.evaluate(() => { setTimeout(() => window.close(), 0); }).catch(() => {}); },
  });
  await page.waitFor(() => document.documentElement?.lang === 'de' && document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the German board' });
  await quit();
  save({ displayLanguage: 'en' });
  say('a new language started it again by itself, in German');
}

async function aThemeReachesEveryWindow() {
  save({ theme: 'night' });
  await start();
  assert.equal(await app.ask('popOut:open', { descriptor: { kind: 'monitor', params: {} }, seed: null }), true);
  const other = await until('the Agent Monitor', async () => {
    const targets = await (await fetch(`http://127.0.0.1:${app.port}/json/list`)).json();
    for (const target of targets.filter(({ type }) => type === 'page')) {
      const page = await app.page.constructor.connect(target.webSocketDebuggerUrl);
      const isIt = await page.evaluate(() => !document.querySelector('[data-swimlane-name]') && document.body.innerText.includes('Agent Monitor')).catch(() => false);
      if (isIt) return page;
      page.close();
    }
    return null;
  });
  const isLight = (page) => page.evaluate(() => document.documentElement.classList.contains('theme-light'));
  assert.equal(await isLight(other), false);
  await app.ask('config:set', { config: { theme: 'light' } });
  await until('the other window to be light', () => isLight(other));
  other.close();
  await quit();
  await start();
  assert.equal(await isLight(app.page), true, 'and the next start');
  await quit();
  say('a new theme reached the window beside it, and the next start');
}

try {
  await theWindowComesBackWhereItWas();
  await aMinimizedWindowDrawsNothing();
  await aPlaceThatIsNoPlaceIsNotTaken();
  await thePlaceIsLeftAloneWhenAsked();
  await theLanguageIsTheSavedOne();
  await aNewLanguageStartsItAgain();
  await aThemeReachesEveryWindow();
  passed = true;
} catch (error) {
  if (app) await app.picture(path.join(home, 'failed.png')).catch(() => {});
  throw error;
} finally {
  app?.kill();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  try { removeFolder(passed ? home : path.join(data, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}`);
}
