/**
 * The app under other windows. Its page draws nothing there, and all else goes on: a terminal takes its output in, a notice comes,
 * a clock counts, a Browser pane works for its agent. The window keeps its picture, and shows the newest state when it is back.
 *
 *   node scripts/port-chromium.mjs ready     (its browser)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/drive-covered.mjs --in-front [the program]
 *
 * It runs on a new data folder of its own. The agents are played in the page (`scripts/port-bench/played-agents.mjs`), and none starts.
 * No window of it takes the keyboard, but they come in front of all others, and somebody who types could click one. So it plays only when it
 * is told so with `--in-front`: `node scripts/port-ci.mjs window covered` does that on a computer of GitHub. Windows only.
 */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { environmentOf, openWindow, RESTS_UNSEEN, stopAtTheEnd, until } from '../../../scripts/port-bench/app-window.mjs';
import { sleep } from '../../../scripts/port-bench/cdp.mjs';
import { bringUp, bringUpUnder, openCover } from '../../../scripts/port-bench/cover.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { BLOCK_COLORS, turnMarks } from '../../../scripts/port-bench/page-probes.mjs';
import { playAgents } from '../../../scripts/port-bench/played-agents.mjs';
import { SCREEN } from '../../../scripts/port-bench/programs.mjs';
import { foregroundPid, minimizeWindows, pictureOf, placeOf, placeWindow, windowStatesOf } from '../../../scripts/port-bench/system.mjs';

const words = process.argv.slice(2);
if (!words.includes('--in-front')) {
  console.error('Its windows come in front of all others. Play it where nobody works, on GitHub, or say --in-front.');
  process.exit(2);
}
const program = path.resolve(words.find((word) => word !== '--in-front') ?? fileURLToPath(new URL('../../../target/debug/kangentic-app.exe', import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-covered-'));
const data = path.join(home, 'data');
fs.mkdirSync(data);
fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({ windowBounds: { x: 60, y: 40, width: 1000, height: 700 }, windowMaximized: false }));
const env = { ...environmentOf(data), ...RESTS_UNSEEN };
let lastSaid = 'the start';
const say = (text) => { lastSaid = text; console.log(text); };
/** A page that has just come draws for ten seconds, and one that was seen rests after one. */
const LONGEST_UNTIL_REST_MS = 20_000;
/** The picture of a page that rested goes after half a second at the latest. */
const LONGEST_OLD_PICTURE_MS = 500;
const OLD_STATE = [255, 120, 0];
const NEW_STATE = [0, 120, 255];

let app = null;
let cover = null;
let passed = false;
/** What was said last when a window of the app had the keyboard. Nobody else's program is named. */
let tookKeyboard = null;

/** What the page hears of its window, how often it draws in half a second, and how often a clock of 50 ms rings. */
const drawing = () => app.page.evaluate(() => new Promise((resolve) => {
  let frames = 0;
  let rings = 0;
  let next = 0;
  const count = () => { frames += 1; next = requestAnimationFrame(count); };
  next = requestAnimationFrame(count);
  const clock = setInterval(() => { rings += 1; }, 50);
  setTimeout(() => { cancelAnimationFrame(next); clearInterval(clock); resolve({ state: document.visibilityState, frames, rings }); }, 525);
}));
const rests = (when) => until(`the page to rest ${when}`, async () => (await drawing()).state === 'hidden', LONGEST_UNTIL_REST_MS);
const draws = (when) => until(`the page to draw ${when}`, async () => (await drawing()).frames > 5);

/** How many pixels of the window have this color. */
function pixelsOf(window, [red, green, blue]) {
  const { pixels } = pictureOf(window);
  let count = 0;
  for (let at = 0; at < pixels.length; at += 4) if (pixels[at] === blue && pixels[at + 1] === green && pixels[at + 2] === red) count += 1;
  return count;
}

/** The colors that most of the window's picture has, for a check that failed. */
function colorsOf(window) {
  const { pixels, width, height } = pictureOf(window);
  const counts = new Map();
  for (let at = 0; at < pixels.length; at += 4) {
    const color = `${pixels[at + 2]},${pixels[at + 1]},${pixels[at]}`;
    counts.set(color, (counts.get(color) ?? 0) + 1);
  }
  const most = [...counts].sort((one, other) => other[1] - one[1]).slice(0, 8);
  return `${width}x${height}: ${most.map(([color, count]) => `${color} (${count})`).join(', ')}`;
}

/** A field over a part of the board that shows the newest state as a color. */
const addField = (color) => {
  const field = document.createElement('div');
  field.id = 'drive-field';
  field.style.cssText = `position:fixed;left:200px;top:200px;width:200px;height:100px;z-index:99999;pointer-events:none;background:rgb(${color})`;
  document.body.append(field);
};
const colorField = (color) => app.page.evaluate((now) => { document.querySelector('#drive-field').style.background = `rgb(${now})`; }, color);

async function openWithPlayedAgents() {
  app = await openWindow({ program, env });
  const titles = ['Covered one', 'Covered two'];
  const taskIds = [];
  for (const title of titles) {
    await app.beginTask(title);
    taskIds.push(await app.createTask(title));
  }
  const { id: projectId } = await app.ask('project:getCurrent');
  const played = JSON.stringify({ colors: BLOCK_COLORS, projectId, taskIds, isHosted: false });
  await app.page.send('Page.enable');
  await app.page.send('Page.addScriptToEvaluateOnNewDocument', { source: `document.addEventListener('readystatechange', () => { (${playAgents})(${played}); }, { once: true });` });
  await app.page.send('Page.reload');
  await sleep(1000);
  await app.boardIsThere();
  await app.page.evaluate(() => window.__played.start(2));
  await app.page.waitFor((tab) => document.querySelectorAll(tab).length >= 2, SCREEN.terminalTab, { what: 'two terminals' });
  await app.page.evaluate(addField, OLD_STATE);
  await app.page.evaluate(turnMarks, 1);
  return projectId;
}

async function aPartOfItIsEnough(window) {
  bringUp(window);
  cover = openCover(window, { leavesFree: 60 });
  await sleep(LONGEST_UNTIL_REST_MS / 2 + 2000);
  const inPart = await drawing();
  assert.equal(inPart.state, 'visible');
  assert.ok(inPart.frames > 5, JSON.stringify(inPart));
  assert.ok(pixelsOf(window, OLD_STATE) > 10_000, `the field is in the picture of a window that draws: ${colorsOf(window)}`);
  say('a window that is covered in part draws on');
}

async function itRestsBehindItsPicture(window) {
  cover.leaveFree(0);
  await rests('under the cover');
  const resting = await drawing();
  assert.equal(resting.frames, 0);
  assert.ok(resting.rings >= 9, `a clock goes on: ${resting.rings} of 10`);
  assert.ok(pixelsOf(window, OLD_STATE) > 10_000, `the window keeps its picture, for the taskbar and for whoever shares it: ${colorsOf(window)}`);
  say('covered whole it draws nothing, keeps its picture, and its clocks go on');
}

async function allElseGoesOn(projectId) {
  const outputOf = () => app.page.evaluate(() => window.__played.agents.map(({ step, isDrawn, updates, waiting }) => ({ step, isDrawn, isHeard: updates !== null, waiting: waiting.length })));
  const before = await outputOf();
  await sleep(2000);
  const after = await outputOf();
  const heard = after.filter(({ isHeard }) => isHeard);
  assert.ok(heard.length > 0, 'a terminal is open');
  for (const [at, agent] of after.entries()) assert.ok(agent.step >= before[at].step + 15, `agent ${at} goes on: ${JSON.stringify([before[at], agent])}`);
  // What waits is one picture at most, so the page took the ones before it in.
  await until('the terminals to have taken their output in', async () => (await outputOf()).every(({ isHeard, waiting }) => !isHeard || waiting < 20_000));

  await app.page.evaluate((project) => {
    window.__played.push('workflow:completed', 'tasks.onWorkflowCompleted', { event: { workflowId: 'drive-covered', title: 'Under a cover', taskCount: 2, projectId: project } });
  }, projectId);
  await until('the notice', () => app.page.evaluate(() => window.__played.notices.some(({ name }) => name === 'notification:show')));
  say('a terminal took its output in, and a notice came');
}

async function aPaneWorksForItsAgent() {
  const site = http.createServer((_, response) => {
    response.setHeader('content-type', 'text/html');
    response.end('<title>pane</title><body style="margin:0;background:#1a7f37"><button style="width:300px;height:200px" onclick="document.title=\'pressed\'">Press</button>');
  });
  await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
  try {
    const key = 7;
    const opened = await app.ask('pane.open', { key, src: `http://127.0.0.1:${site.address().port}/`, partition: 'persist:kng-covered', allowsPopups: false, hearsFrames: false });
    const run = (script) => app.ask('pane.run', { key, script });
    await until('the page in the pane', async () => await run('document.title') === 'pane');
    await app.page.evaluate(([pane, place]) => window.__TAURI__.core.invoke('pane_place', { pane, place }), [
      opened.pane, { bounds: { x: 450, y: 120, width: 400, height: 300 }, cuts: [], isShown: true, takesInput: true },
    ]);
    // An agent waits for a frame, presses and takes a picture.
    await until('a frame in the pane', () => run('new Promise((drawn) => requestAnimationFrame(() => drawn(true)))'));
    await run('document.querySelector("button").click()');
    assert.equal(await run('document.title'), 'pressed');
    const picture = await app.ask('pane.capture', { key });
    assert.ok(picture.width > 0 && picture.dataUrl.startsWith('data:image/png;base64,'), 'a picture of the pane');
    await app.ask('pane.act', { key, act: 'close' });
  } finally {
    site.close();
  }
  assert.equal((await drawing()).state, 'hidden', 'the page of the app went on resting');
  say('a pane draws, is pressed and gives a picture under the cover');
}

async function theNewestStateIsThereAtOnce(window) {
  await colorField(NEW_STATE);
  assert.ok(pixelsOf(window, OLD_STATE) > 10_000, 'it is not drawn yet');
  // Somebody at the computer may have put a window of their own over both.
  bringUpUnder(cover, window);
  cover.close();
  cover = null;
  const seenAt = performance.now();
  let oldFor = 0;
  // `until` asks again after an error, so what it saw is judged when it is over.
  const empty = [];
  await until('the newest state', () => {
    const [before, now] = [OLD_STATE, NEW_STATE].map((color) => pixelsOf(window, color));
    if (now > 10_000) return true;
    if (before <= 10_000) empty.push([before, now]);
    oldFor = performance.now() - seenAt;
    return false;
  });
  assert.deepEqual(empty, [], 'the window is never empty');
  assert.ok(oldFor < LONGEST_OLD_PICTURE_MS, `the old picture stood for ${Math.round(oldFor)} ms`);
  await draws('when it is seen again');
  say(`the old picture stood for ${Math.round(oldFor)} ms`);
  say('uncovered it shows the newest state at once, and it was never empty');
}

/** Another program can put the window in front of its cover or move it, and nobody types into it. Then no cover goes and no window takes the front. */
async function raisedItDrawsAgain(window) {
  bringUp(window);
  cover = openCover(window);
  await rests('under a cover that stays');
  bringUp(window);
  await draws('when it lies over its cover');
  bringUpUnder(cover, window);
  await rests('under the same cover again');
  const place = placeOf(window);
  placeWindow(window, { ...place, x: place.x + 200 });
  await draws('when it was moved out from under its cover');
  placeWindow(window, place);
  cover.close();
  cover = null;
  say('put in front of its cover without the keyboard, or moved out from under it, it draws again');
}

async function minimizedAndBackUnderTheCover(window) {
  bringUp(window);
  cover = openCover(window);
  await rests('under a second cover');
  minimizeWindows(app.pid, true);
  await sleep(500);
  cover.close();
  cover = null;
  await sleep(1500);
  assert.equal((await drawing()).state, 'hidden', 'a minimized window does not wake when its cover goes');
  minimizeWindows(app.pid, false);
  await draws('when it is back from the taskbar');
  bringUp(window);
  await until('its newest state', () => pixelsOf(window, NEW_STATE) > 10_000);
  say('minimized under a cover it rests on, and it is back when it is restored');
}

const watching = setInterval(() => { if (app !== null && foregroundPid() === app.pid) tookKeyboard ??= lastSaid; }, 20);
try {
  const projectId = await openWithPlayedAgents();
  const window = windowStatesOf(app.pid).find((one) => one.isVisible && one.hasTitle);
  await aPartOfItIsEnough(window);
  await itRestsBehindItsPicture(window);
  await allElseGoesOn(projectId);
  await aPaneWorksForItsAgent();
  await theNewestStateIsThereAtOnce(window);
  await raisedItDrawsAgain(window);
  await minimizedAndBackUnderTheCover(window);
  await app.close();
  app = null;
  assert.equal(tookKeyboard, null, 'a window of it had the keyboard after this was said');
  passed = true;
} catch (error) {
  if (app) await app.picture(path.join(home, 'failed.png')).catch(() => {});
  throw error;
} finally {
  clearInterval(watching);
  cover?.close();
  app?.kill();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  try { removeFolder(passed ? home : path.join(data, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}`);
}
