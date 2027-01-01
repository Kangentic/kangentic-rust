/**
 * Times the browser pane and the artifacts in several programs, in turns. Windows only.
 *
 *   npm run build
 *   node scripts/port-panes.mjs --program electron-build --program port:<exe> [--runs 5] [--only panes|heavy|artifacts|view] [--out <folder>] [--work <folder>] [--parts] [--ready]
 *   node scripts/port-panes.mjs --together --program electron-build --program port:<exe> [--runs 21] [--out <folder>] [--work <folder>]
 *
 * With `--parts` it also says where the time of each pane and each artifact went.
 * With `--ready` the window of each pane's task is in front for 2 s before the press. The port holds a page ready for it, as
 * `expect_browser` of crates/app does. Without it the press comes at once, as an agent's does for a task nobody looks at.
 * With `--together` all programs are open at once and open a pane each in turns, so what else the computer does meets all
 * of them the same. On a busy computer only that tells two programs apart. The first round is not counted.
 * No agent runs, so nothing shows a pane for one. The page of the app opens it, with the jar and the messages of the app's
 * own pane: first the project's sign-ins come to the jar, then the page opens. Each pane is of a task that had none, but for
 * the row that says so. Each time is taken by the page inside, on the same clock. An agent's tools are called over the app's own
 * server. The program of the port needs what `shipped.rs` names beside it, as an installed one has.
 *
 * One round of a program is three starts: small pages and tools, heavy pages and memory, artifacts. Each takes 15 to 40 s.
 * It shows windows, behind all others, and never takes the keyboard.
 */
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { sleep } from './port-bench/cdp.mjs';
import { format, median, runOrder, summarizeFrames } from './port-bench/numbers.mjs';
import { placeOf, waitForBoard } from './port-bench/page-probes.mjs';
import { describeProgram, homeFolders, liveDataFolders, refuseLiveFolder, startProgram, stopRunningProgram } from './port-bench/programs.mjs';
import { seedHome } from './port-bench/seed.mjs';
import { displayRefreshRate, startWindow, waitForQuiet } from './port-bench/system.mjs';
import { bridgeScript } from './port-spec/page-bridge.mjs';
import { readTable } from './port-spec/table.mjs';
import { callTools } from './port-trials/board-both/agent.mjs';

const { values: options } = parseArgs({
  options: { program: { type: 'string', multiple: true, default: [] }, runs: { type: 'string', default: '5' }, only: { type: 'string' }, out: { type: 'string' }, work: { type: 'string' }, parts: { type: 'boolean' }, ready: { type: 'boolean' }, together: { type: 'boolean' } },
});
const ROWS = [
  ['paneFirst', 'First pane, until a local page shows', 'ms'],
  ['paneLater', 'Each pane after it', 'ms'],
  ['click', 'A click by an agent', 'ms'],
  ['read', 'A read by an agent', 'ms'],
  ['picture', 'A picture by an agent', 'ms'],
  ['wait', 'A wait by an agent, for what is there', 'ms'],
  ['load', 'A page loaded by an agent, the answer: the same site', 'ms'],
  ['loadShown', 'A page loaded by an agent, until it shows: the same site', 'ms'],
  ['siteShown', 'A page loaded by an agent, until it shows: another site', 'ms'],
  ['heavyFirst', 'Heavy page loaded: the first pane', 'ms'],
  ['heavyOther', 'Heavy page loaded: the first pane of another task', 'ms'],
  ['heavyAgain', 'Heavy page loaded: a task that had one before', 'ms'],
  ['memoryNone', 'Memory, the app with no pane', 'MB'],
  ['memoryOne', 'Memory one heavy pane adds', 'MB'],
  ['memoryTen', 'Memory ten heavy panes add', 'MB'],
  ['view', 'Artifacts view with 50 artifacts, until all show', 'ms'],
  ['artifactFirst', 'An artifact, until it shows: the first', 'ms'],
  ['artifactLater', 'An artifact, until it shows: later ones', 'ms'],
  ['canvasDropped', 'Frames dropped while a canvas of 12 boards moves and zooms', '%'],
];
/** The most one task holds. The goal says 100, which cannot be. */
const ARTIFACTS = 50;
const KEY = 9100;

if (options.program.length === 0) throw new Error('name the programs with --program');
const programs = options.program.map(describeProgram);
// With `--work` the seed stays, so the next run there starts at once. A seed names its folder, so it works in no other.
if (options.work) {
  // Before anything is made there, and below once more with its links resolved.
  refuseLiveFolder(path.resolve(options.work), liveDataFolders());
  fs.mkdirSync(options.work, { recursive: true });
}
const work = fs.realpathSync.native(options.work ? path.resolve(options.work) : fs.mkdtempSync(path.join(os.tmpdir(), 'port-panes-')));
refuseLiveFolder(work, liveDataFolders());
const out = options.out ? path.resolve(options.out) : work;
fs.mkdirSync(out, { recursive: true });
const home = path.join(work, 'home');
const logFile = path.join(out, 'programs.log');
const refreshMs = 1000 / displayRefreshRate();
const say = (words) => console.log(words);
process.on('SIGINT', () => { stopRunningProgram().finally(() => process.exit(130)); });

/** The page says when it was drawn, and when it had loaded. */
const TELL = `<script>
addEventListener('load', () => { const loaded = Date.now(); requestAnimationFrame(() => setTimeout(() => {
  fetch('/told' + location.search, { method: 'POST', body: JSON.stringify({ loaded, shown: Date.now() }) }); })); });</script>`;
const LIGHT = `<!doctype html><title>light</title><body style="margin:0;background:#1a7f37"><h1 id="head">A page</h1>
<button id="go" style="width:120px;height:40px" onclick="this.textContent = 'pressed'">Press</button>${TELL}`;
/** As \`busy\` of crates/main/browser/app-window/examples/pane_check/pages.rs, whose numbers for Electron are in the goals. */
const HEAVY = `<!doctype html><title>busy</title><body style="font:12px sans-serif"><h3 id="count">0</h3><table id="rows"></table>${TELL}<script>
const rows = document.getElementById('rows');
rows.innerHTML = Array.from({ length: 3000 }, (_, i) => \`<tr><td>\${i}</td><td>row \${i}</td><td>\${'word '.repeat(8)}</td></tr>\`).join('');
window.kept = new Float64Array(2000000).fill(1.5); window.ticks = 0;
setInterval(() => { ticks++; count.textContent = ticks; rows.rows[ticks % 3000].cells[1].textContent = 'changed ' + ticks; }, 250);</script>`;
const told = new Map();
const answerPage = (request, response) => {
  const { pathname, search } = new URL(request.url, 'http://127.0.0.1');
  if (pathname !== '/told') return void response.writeHead(200, { 'Content-Type': 'text/html' }).end(pathname === '/heavy' ? HEAVY : LIGHT);
  let body = '';
  request.on('data', (part) => { body += part; });
  request.on('end', () => { told.set(search, JSON.parse(body)); response.end(); });
  return undefined;
};
const [site, otherSite] = [http.createServer(answerPage), http.createServer(answerPage)];
await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
await new Promise((resolve) => { otherSite.listen(0, '127.0.0.2', resolve); });
const SITE = `http://127.0.0.1:${site.address().port}`;
/** Another address is another site, so the browser changes the process of the page. */
const OTHER_SITE = `http://127.0.0.2:${otherSite.address().port}`;
let visit = 0;

const until = async (what, find, timeoutMs = 20_000) => {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const found = await find();
    if (found) return found;
    if (Date.now() > deadline) throw new Error(`waited for ${what}`);
    await sleep(5);
  }
};

const board = (color, words) => `<!doctype html><title>${words}</title><style>body{margin:0;background:${color};font:16px Arial}.row{display:flex;gap:12px;padding:12px}
.card{flex:1;padding:16px;border-radius:12px;background:#fff;box-shadow:0 2px 8px #0004}</style><h1>${words}</h1>
${Array.from({ length: 12 }, (_, row) => `<div class="row">${Array.from({ length: 3 }, (_unused, at) => `<div class="card"><b>Card ${row}.${at}</b><p>Some words that fill it.</p></div>`).join('')}</div>`).join('')}`;

/** All the artifacts of one task, among them a page and a canvas of 12 boards. */
async function saveArtifacts(run, taskId) {
  const drawn = path.join(path.dirname(run.project), 'drawn');
  fs.mkdirSync(path.join(drawn, 'canvas'), { recursive: true });
  fs.writeFileSync(path.join(drawn, 'page.html'), board('#ddf4ff', 'A page'));
  fs.writeFileSync(path.join(drawn, 'canvas', 'canvas.json'), JSON.stringify({ boards: Array.from({ length: 12 }, (_, at) => ({ file: `${at}.html`, title: `Board ${at}`, width: 800 })) }));
  for (let at = 0; at < 12; at += 1) fs.writeFileSync(path.join(drawn, 'canvas', `${at}.html`), board('#fff8c5', `Board ${at}`));
  const save = (name, file) => [name, 'kangentic_artifact_save', { taskId, name, path: path.join(drawn, file) }];
  const answers = await callTools(run, [...Array.from({ length: ARTIFACTS - 1 }, (_, at) => save(`Page ${at}`, 'page.html')), save('The canvas', 'canvas')]);
  const failed = Object.entries(answers).find(([, answer]) => !answer?.content || answer.isError);
  if (failed) throw new Error(`an artifact was not saved: ${JSON.stringify(failed)}`);
}

async function start(program, at = home) {
  const running = await startProgram(program, at, { logFile });
  try {
    return await prepare(program, running, at);
  } catch (error) {
    await running.stop();
    throw error;
  }
}

async function prepare(program, running, at) {
  const { page } = running;
  const board = () => page.evaluate(waitForBoard, { card: program.screen.card, count: 20, timeoutMs: 60_000 });
  // The first page can still be the empty one, which goes when the app's own comes.
  const isThere = await board().catch((error) => {
    if (!String(error).includes('context was destroyed')) throw error;
    return board();
  });
  if (!isThere) throw new Error('the board never showed');
  running.sendToBack();
  const isPort = program.kind === 'port';
  if (isPort) await page.send('Runtime.evaluate', { expression: bridgeScript({ ...readTable(process.cwd()), platform: process.platform }, { takes: {}, types: {} }) });
  await page.evaluate(() => window.electronAPI.config.set({ browserAutomation: { enabled: true, allowInteraction: true, allowNavigation: true, allowEval: false, restrictNavigationToLocalhost: false } }));
  // What the app still does after its start would be in the first number.
  await sleep(6000);
  return { running, page, isPort, project: homeFolders(at).project };
}

/** The tasks that own the panes of one start, by the name of their jar. */
const owners = new Map();

/** Opens a pane of a task and gives the times until its page had loaded and showed. */
async function openPane({ page, isPort }, at, address, { jar = at, taskId = null, isReady = options.ready === true } = {}) {
  visit += 1;
  const search = `?${visit}`;
  if (!owners.has(jar)) owners.set(jar, randomUUID());
  const { pressedAt: pressed, parts: spent } = await page.evaluate(async ([isOfPort, key, src, owner, task, isInFront]) => {
    const { id: projectId } = await window.electronAPI.projects.getCurrent();
    const partition = `persist:kng-${projectId.replaceAll('-', '')}-${owner.replaceAll('-', '')}`;
    const expect = (isExpected) => window.__TAURI__.core.invoke('core_request', { name: 'pane.expect', params: JSON.stringify({ partition, isExpected }) });
    if (isInFront) {
      if (isOfPort) {
        setTimeout(() => {
          expect(true);
          window.electronAPI.browser.ensureJar(owner, projectId);
        }, 500);
      }
      await new Promise((done) => { setTimeout(done, 2000); });
    }
    const pressedAt = Date.now();
    const box = { x: 40 + (key % 10) * 30, y: 80 + (key % 10) * 20, width: 900, height: 600 };
    let guest;
    const parts = {};
    await window.electronAPI.browser.ensureJar(owner, projectId);
    parts.jar = Date.now() - pressedAt;
    if (isOfPort) {
      const { invoke } = window.__TAURI__.core;
      const opening = invoke('core_request', { name: 'pane.open', params: JSON.stringify({ key, src, partition, allowsPopups: true, hearsFrames: false }) });
      const opened = JSON.parse(await opening);
      parts.opened = Date.now() - pressedAt;
      const bounds = Object.fromEntries(Object.entries(box).map(([name, value]) => [name, Math.round(value * devicePixelRatio)]));
      await invoke('pane_place', { pane: opened.pane, place: { bounds, cuts: [], isShown: true, takesInput: true } });
      parts.placed = Date.now() - pressedAt;
      if (isInFront) expect(false);
      guest = opened.guest;
    } else {
      const view = document.createElement('webview');
      view.id = `trial-${key}`;
      Object.assign(view.style, { position: 'fixed', left: `${box.x}px`, top: `${box.y}px`, width: `${box.width}px`, height: `${box.height}px`, zIndex: 9999 });
      for (const [name, value] of Object.entries({ partition, src, allowpopups: 'true' })) view.setAttribute(name, value);
      const ready = new Promise((done) => { view.addEventListener('dom-ready', done, { once: true }); });
      document.body.append(view);
      await ready;
      parts.ready = Date.now() - pressedAt;
      guest = view.getWebContentsId();
    }
    if (task) {
      await window.electronAPI.browser.registerPane({ sessionId: '11111111-2222-4333-8444-555555555555', taskId: task, projectId, webContentsId: guest, url: src, visibility: 'showing' });
    }
    return { pressedAt, parts };
  }, [isPort, KEY + at, `${SITE}${address}${search}`, owners.get(jar), taskId, isReady]);
  const { loaded, shown } = await until('the page in the pane', () => told.get(search));
  const times = { loaded: loaded - pressed, shown: shown - pressed };
  if (options.parts) say(`    pane ${at}: ${Object.entries({ ...spent, ...times }).map(([name, ms]) => `${name} ${ms}`).join(', ')}`);
  return times;
}

const closePane = ({ page, isPort }, at) => page.evaluate(async ([isOfPort, key]) => {
  if (isOfPort) await window.__TAURI__.core.invoke('core_request', { name: 'pane.act', params: JSON.stringify({ key, act: 'close' }) });
  else document.getElementById(`trial-${key}`).remove();
}, [isPort, KEY + at]);

const PARTS = {
  async panes(run, taskOf) {
    const values = { paneFirst: [], paneLater: [], click: [], read: [], picture: [], wait: [], load: [], loadShown: [], siteShown: [] };
    values.paneFirst.push((await openPane(run, 0, '/light', { taskId: taskOf.id })).shown);
    for (let at = 1; at <= 4; at += 1) {
      await sleep(500);
      values.paneLater.push((await openPane(run, at, '/light')).shown);
    }
    for (let at = 1; at <= 4; at += 1) await closePane(run, at);
    await sleep(1000);
    const own = { taskId: taskOf.id };
    const times = {};
    const calls = Array.from({ length: 11 }, (_, at) => [
      [`click ${at}`, 'kangentic_browser_click', { ...own, selector: '#go' }],
      [`read ${at}`, 'kangentic_browser_query_dom', { ...own, selector: '#head' }],
      [`picture ${at}`, 'kangentic_browser_screenshot', { ...own, format: 'png' }],
      [`wait ${at}`, 'kangentic_browser_wait', { ...own, selector: '#head' }],
    ]).flat();
    const answers = await callTools(run, calls, { onTime: (name, milliseconds) => { times[name] = milliseconds; } });
    const failed = Object.entries(answers).find(([, answer]) => !answer?.content || answer.isError);
    if (failed) throw new Error(`a tool failed: ${JSON.stringify(failed).slice(0, 500)}`);
    // The first of each attaches to the page.
    for (const kind of ['click', 'read', 'picture', 'wait']) for (let at = 1; at <= 10; at += 1) values[kind].push(times[`${kind} ${at}`]);
    // The pane is on the first site. So each pair stays on its site once and then leaves it.
    let lastSite = SITE;
    for (const address of [SITE, OTHER_SITE, OTHER_SITE, SITE, SITE, OTHER_SITE, OTHER_SITE, SITE]) {
      visit += 1;
      const search = `?${visit}`;
      const isSame = address === lastSite;
      lastSite = address;
      let asked = 0;
      // The first call of a row waits up to 2 s for a screen that says it is ready, and a bare pane has none. So a click goes ahead.
      const answer = (await callTools(run, [['before', 'kangentic_browser_click', { ...own, selector: '#go' }],
        ['load', 'kangentic_browser_navigate', { ...own, url: `${address}/light${search}` }]], {
        onTime: (name, milliseconds) => {
          if (name === 'before') asked = Date.now();
          else if (isSame) values.load.push(milliseconds);
        },
      })).load;
      if (!answer?.content || answer.isError) throw new Error(`a page was not loaded: ${JSON.stringify(answer).slice(0, 500)}`);
      const { shown } = await until('the page an agent loads', () => told.get(search));
      values[isSame ? 'loadShown' : 'siteShown'].push(shown - asked);
      await sleep(500);
    }
    return values;
  },

  async heavy(run) {
    const megabytes = () => startWindow(() => run.running.root, run.running.options)().programBytes / 1024 / 1024;
    const values = { memoryNone: [megabytes()] };
    values.heavyFirst = [(await openPane(run, 0, '/heavy')).loaded];
    await sleep(4000);
    values.memoryOne = [megabytes() - values.memoryNone[0]];
    values.heavyOther = [(await openPane(run, 1, '/heavy')).loaded];
    await closePane(run, 1);
    await sleep(1500);
    values.heavyAgain = [(await openPane(run, 1, '/heavy')).loaded];
    for (let at = 2; at <= 9; at += 1) await openPane(run, at, '/heavy');
    await sleep(4000);
    values.memoryTen = [megabytes() - values.memoryNone[0]];
    return values;
  },

  async artifacts(run, taskOf) {
    const { page } = run;
    const press = async (selector, what = selector) => page.click(await page.waitFor(placeOf, { selector, scroll: true }, { what }));
    const isThere = (selector) => page.evaluate(placeOf, { selector });
    /** The time of the press, as the page got it. */
    const watchPress = () => page.evaluate(() => { window.__pressed = null; addEventListener('pointerdown', () => { window.__pressed ??= Date.now(); }, { capture: true, once: true }); });
    const pressed = () => page.evaluate(() => window.__pressed);
    const VIEWER = '[data-testid="artifact-viewer-webview"]';
    const inViewer = (script) => page.evaluate(([selector, given]) => {
      const view = document.querySelector(selector);
      if (!view) return null;
      return Promise.race([(async () => view.executeJavaScript(given))(), new Promise((done) => { setTimeout(done, 3000, null); })]).catch(() => null);
    }, [VIEWER, script]);
    const LAID_OUT = `new Promise((done) => {
      const asked = Date.now();
      const tell = () => {
        const [load] = performance.getEntriesByType('navigation');
        const at = (time) => Math.round(performance.timeOrigin + time);
        done({ began: at(0), answered: at(load.responseEnd), ready: at(load.domContentLoadedEventEnd), asked, shown: Date.now() });
      };
      const look = () => requestAnimationFrame(document.documentElement.dataset.viewerState === 'laid-out' ? tell : look);
      if (document.documentElement.dataset.viewerState === 'laid-out') requestAnimationFrame(tell); else look();
    })`;
    const values = { view: [], artifactFirst: [], artifactLater: [], canvasDropped: [] };

    const card = `[data-task-id="${taskOf.id}"]`;
    await page.waitFor(placeOf, { selector: card, scroll: true }, { what: 'the card' });
    await sleep(300);
    // Its title. The middle of the card is the button with its artifacts.
    await page.click(await page.evaluate((selector) => {
      const { left, top } = document.querySelector(selector).getBoundingClientRect();
      return { x: left + 40, y: top + 20 };
    }, card));
    await page.waitFor(placeOf, { selector: '[data-testid="artifacts-view-toggle"]' }, { what: 'the window of the task' });
    await sleep(1500);
    // Over a viewer that has just loaded, a press can go to the viewer. So it is pressed until the list is there.
    const back = async () => {
      for (let turn = 0; turn < 8 && !(await isThere('[data-testid="artifacts-view-card"]')); turn += 1) {
        await press('[data-testid="artifacts-view-back"]');
        await sleep(1200);
      }
    };
    // The view is open on an artifact, or closed and still remembers one. So: open, back to the list, and put away.
    if (!(await isThere('[data-testid="artifacts-view"]'))) await press('[data-testid="artifacts-view-toggle"]');
    await page.waitFor(placeOf, { selector: '[data-testid="artifacts-view"]' }, { what: 'the view' });
    await sleep(1000);
    await back();
    if (await isThere('[data-testid="artifacts-intro-dismiss"]')) await press('[data-testid="artifacts-intro-dismiss"]');
    for (let turn = 1; turn <= 6; turn += 1) {
      await press('[data-testid="artifacts-view-toggle"]');
      await until('the view to go', () => page.evaluate(() => !document.querySelector('[data-testid="artifacts-view"]')));
      await sleep(1000);
      await page.evaluate((count) => {
        window.__allShown = null;
        const times = {};
        addEventListener('click', () => { times.click = Date.now(); }, { capture: true, once: true });
        const look = () => {
          const cards = document.querySelectorAll('[data-testid="artifacts-view-card"]').length;
          if (document.querySelector('[data-testid="artifacts-view"]')) times.view ??= Date.now();
          if (cards > 0) times.cards ??= Date.now();
          if (cards >= count) requestAnimationFrame(() => { window.__allShown = { ...times, all: Date.now() }; });
          else requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      }, ARTIFACTS);
      await watchPress();
      await press('[data-testid="artifacts-view-toggle"]');
      const times = await until('all the artifacts', () => page.evaluate(() => window.__allShown));
      const from = await pressed();
      if (options.parts) {
        const list = await page.evaluate(async (id) => {
          const { id: projectId } = await window.electronAPI.projects.getCurrent();
          const asked = performance.now();
          await window.electronAPI.localArtifacts.list(id, projectId);
          return performance.now() - asked;
        }, taskOf.id);
        times.list = from + Math.round(list);
      }
      if (options.parts) say(`    the view: ${Object.entries(times).map(([part, at]) => `${part} ${at - from}`).join(', ')}`);
      values.view.push(times.all - from);
    }
    if (options.only === 'view') return values;
    await sleep(1500);
    if (await isThere('[data-testid="artifacts-intro-dismiss"]')) await press('[data-testid="artifacts-intro-dismiss"]');
    await sleep(500);

    /** What the viewer shows. It is a page of its own, so the picture of the window that a failure leaves has no board in it. */
    const HOW_IT_STANDS = `JSON.stringify({ state: document.documentElement.dataset.viewerState, boards: [...document.querySelectorAll(".board iframe")].map((one) => one.style.height) })`;
    const cardOf = (name) => page.evaluate((wanted) => {
      const card = [...document.querySelectorAll('[data-testid="artifacts-view-card"]')].find((one) => one.textContent.includes(wanted));
      card.dataset.trial = 'press';
    }, name);
    const openArtifact = async (name) => {
      await cardOf(name);
      await watchPress();
      await press('[data-trial="press"]', name);
      const times = await until(`${name} in the viewer`, () => inViewer(LAID_OUT)).catch(async (error) => { throw new Error(`${error.message}, which stands at ${await inViewer(HOW_IT_STANDS)}`, { cause: error }); });
      const from = await pressed();
      if (options.parts) say(`    ${name}: ${Object.entries(times).map(([part, at]) => `${part} ${at - from}`).join(', ')}`);
      return times.shown - from;
    };
    values.artifactFirst.push(await openArtifact('Page 47'));
    for (const name of ['Page 46', 'Page 45', 'Page 44']) {
      await back();
      values.artifactLater.push(await openArtifact(name));
    }
    await back();
    await openArtifact('The canvas');
    await sleep(2000);
    const frames = await inViewerLong(page, VIEWER, `new Promise((done) => {
      const canvas = document.getElementById('canvas');
      const box = canvas.getBoundingClientRect();
      const times = [];
      const from = performance.now();
      const turn = (now) => {
        times.push(now);
        const passed = now - from;
        if (passed > 4000) return void done(times);
        const isZoom = Math.floor(passed / 500) % 2 === 0;
        const way = Math.floor(passed / 1000) % 2 === 0 ? 1 : -1;
        canvas.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: isZoom, deltaY: way * (isZoom ? 12 : 24), deltaX: isZoom ? 0 : way * 16, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 }));
        requestAnimationFrame(turn);
      };
      requestAnimationFrame(turn);
    })`);
    const summary = summarizeFrames(frames, refreshMs);
    values.canvasDropped.push((summary.dropped / (summary.frames + summary.dropped)) * 100);
    say(`    ${summary.frames} frames, usually ${summary.usualGapMs.toFixed(1)} ms, at most ${summary.longestGapMs.toFixed(0)}`);
    return values;
  },
};

const inViewerLong = (page, selector, script) => page.evaluate(([wanted, given]) => document.querySelector(wanted).executeJavaScript(given), [selector, script]);

const wanted = options.only === 'view' ? 'artifacts' : options.only;
const parts = Object.keys(PARTS).filter((name) => !wanted || wanted.split(',').includes(name));
const results = programs.map(() => Object.fromEntries(ROWS.map(([id]) => [id, []])));
const outside = [];
/** A program that has ended lets go of its files a moment later. `cpSync` would end this whole process over such a file. */
const replace = async (from, to) => {
  for (let turn = 1; ; turn += 1) {
    try {
      await fs.promises.rm(to, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
      return await fs.promises.cp(from, to, { recursive: true });
    } catch (error) {
      if (turn === 40 || !['EPERM', 'EBUSY', 'EACCES'].includes(error.code)) throw error;
      await sleep(250);
    }
  }
};

/** A pane of each program in turns, for each row one, while all of them are open. */
async function together() {
  const open = [];
  try {
    for (const [index, program] of programs.entries()) {
      const own = path.join(work, `together-${index}`);
      if (!fs.existsSync(`${own}.seeded`)) {
        await seedHome(describeProgram('electron-build'), own, logFile, 100);
        fs.writeFileSync(`${own}.seeded`, '');
      }
      open.push(await start(program, own));
    }
    for (const [index, run] of open.entries()) await openPane(run, 0, '/light', { jar: `first ${index}` });
    const KINDS = [
      { name: 'Each pane after the first, until it shows: its window is in front', address: '/light', time: 'shown', isReady: true },
      { name: 'The same, of a window that is not', address: '/light', time: 'shown', isReady: false },
      { name: 'Heavy page loaded, the first pane of another task: its window is in front', address: '/heavy', time: 'loaded', isReady: true },
      { name: 'The same, of a window that is not', address: '/heavy', time: 'loaded', isReady: false },
      { name: 'Heavy page loaded, a task that had one before: its window is in front', address: '/heavy', time: 'loaded', isReady: true, isAgain: true },
      { name: 'The same, of a window that is not', address: '/heavy', time: 'loaded', isReady: false, isAgain: true },
    ];
    const slots = KINDS.flatMap((kind) => open.map((run, index) => ({ kind, run, index, times: [] })));
    for (let round = 0; round < Number(options.runs); round += 1) {
      for (let step = 0; step < slots.length; step += 1) {
        const at = (step + round) % slots.length;
        const { kind, run, index, times } = slots[at];
        const jar = kind.isAgain ? `again ${index} ${kind.isReady}` : `${round} ${at}`;
        const spent = await openPane(run, 1, kind.address, { jar, isReady: kind.isReady });
        if (round > 0) times.push(spent[kind.time]);
        await sleep(250);
        await closePane(run, 1);
        await sleep(350);
      }
    }
    const quarter = (some, part) => some.toSorted((one, other) => one - other)[Math.floor((some.length - 1) * part)];
    const cell = ({ times }) => `${format(median(times))} (${quarter(times, 0.25)} to ${quarter(times, 0.75)})`;
    say([`| Number, ms | ${programs.map((program) => program.label).join(' | ')} |`, `|---|${programs.map(() => '---|').join('')}`,
      ...KINDS.map((kind) => `| ${kind.name} | ${slots.filter((slot) => slot.kind === kind).map(cell).join(' | ')} |`)].join('\n'));
    say(`\nThe middle of ${Number(options.runs) - 1} rounds, and where the middle half of them lies.`);
    fs.writeFileSync(path.join(out, 'together.json'), JSON.stringify(slots.map(({ kind, index, times }) => ({ row: kind.name, program: options.program[index], times })), null, 1));
  } finally {
    for (const run of open) await run.running.stop();
  }
}

async function inTurns() {
  say(`everything of this run is in ${work}`);
  const template = path.join(work, 'template');
  const seeded = path.join(work, 'task.json');
  let task;
  if (fs.existsSync(seeded)) task = JSON.parse(fs.readFileSync(seeded, 'utf8'));
  else {
    await seedHome(describeProgram('electron-build'), home, logFile, 100);
    {
      const run = await start(programs.find((program) => program.kind !== 'port') ?? describeProgram('electron-build'));
      try {
        task = await run.page.evaluate(async () => { const { id, display_id } = (await window.electronAPI.tasks.list()).find((one) => one.title.startsWith('Merge card')); return { id, display_id }; });
        await saveArtifacts(run, String(task.display_id));
        // Each save has its small picture made.
        await sleep(15_000);
      } finally {
        await run.running.stop();
      }
    }
    // A program that has ended lets go of its files a moment later.
    await until('the files of the first start', () => {
      try {
        fs.renameSync(home, template);
        return true;
      } catch (error) {
        if (error.code !== 'EPERM' && error.code !== 'EBUSY') throw error;
        return false;
      }
    });
    fs.writeFileSync(seeded, JSON.stringify(task));
  }
  const own = programs.map((_program, index) => path.join(work, `template-${index}`));
  for (const { round, program: index, warmUp } of runOrder(programs.length, Number(options.runs))) {
    const program = programs[index];
    const left = parts.map((part) => ({ part, isAgain: false }));
    while (left.length > 0) {
      const { part, isAgain } = left.shift();
      if (warmUp && part === parts[0]) await replace(template, home);
      else if (!warmUp) await replace(own[index], home);
      await waitForQuiet(15, { timeoutMs: 20_000 });
      const endWindow = startWindow(() => null, { agentHosts: [], coreExecutable: null });
      const run = await start(program);
      if (options.parts) say(`  ${program.label}, ${part}${warmUp ? ', not counted' : ''}`);
      owners.clear();
      let values;
      try {
        values = await PARTS[part](run, task);
      } catch (error) {
        const { data } = await run.page.send('Page.captureScreenshot').catch(() => ({}));
        if (data) fs.writeFileSync(path.join(out, `failed-${index}-${part}.png`), Buffer.from(data, 'base64'));
        // A window that another one covers can stop drawing. Once is told and played again, and twice is a fault.
        if (isAgain) throw new Error(`${program.label}, ${part}`, { cause: error });
        say(`  round ${round}, ${program.label}, ${part} is played again: ${error.message}`);
        left.unshift({ part, isAgain: true });
        continue;
      } finally {
        await run.running.stop();
      }
      if (warmUp) continue;
      outside.push(endWindow().outsidePercent);
      values = Object.fromEntries(Object.entries(values).filter(([, some]) => some.length > 0));
      for (const [id, some] of Object.entries(values)) results[index][id].push(median(some));
      say(`  round ${round}, ${program.label}, ${Object.entries(values).map(([id, some]) => `${id} ${format(median(some))}`).join(', ')}`);
    }
    if (warmUp) await replace(home, own[index]);
  }
  const cell = (some) => (some.length === 0 ? '' : `${format(median(some))} (${format(Math.min(...some))} to ${format(Math.max(...some))})`);
  const lines = [`| Number | ${programs.map((program) => program.label).join(' | ')} |`, `|---|${programs.map(() => '---|').join('')}`,
    ...ROWS.filter(([id]) => results.some((one) => one[id].length > 0)).map(([id, name, unit]) => `| ${name}, ${unit} | ${results.map((one) => cell(one[id])).join(' | ')} |`)];
  say(`\n${lines.join('\n')}\n\nThe middle of ${options.runs} rounds, and the lowest to the highest.`);
  fs.writeFileSync(path.join(out, 'panes.json'), JSON.stringify({ programs: options.program, results }, null, 2));
}

try {
  await (options.together ? together() : inTurns());
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  for (const server of [site, otherSite]) {
    server.closeAllConnections();
    server.close();
  }
  try {
    if (options.out && !options.work) fs.rmSync(work, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  } catch (error) {
    say(`left behind: ${work} (${error.code})`);
  }
}
