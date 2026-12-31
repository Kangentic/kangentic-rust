/**
 * Opens the windows beside the app's main one, in the real program: one opens with its page, loads again, closes, one is
 * opened by its button and is then shown nowhere else, one that was built ahead is taken, and none is left when the main
 * window closes. The main window opens where the settings
 * say. The program in front keeps the keyboard all the time.
 *
 *   node scripts/port-chromium.mjs ready     (its browser, on Windows)
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive/drive-windows.mjs [the program]
 *
 * It runs on a new data folder of its own. Windows only, because it asks Windows whose window is in front.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Hand } from '../../../scripts/port-trials/board-both/hand.mjs';
import { stopAtTheEnd, withDebugging } from '../../../scripts/port-bench/app-window.mjs';
import { attachToPage, freePort, sleep } from '../../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../../scripts/port-bench/folders.mjs';
import { foregroundPid, insideOf, windowStatesOf } from '../../../scripts/port-bench/system.mjs';
import { firstProject } from '../../../scripts/port-bench/test-project.mjs';

const program = path.resolve(process.argv[2] ?? fileURLToPath(new URL('../../../target/debug/kangentic-app.exe', import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-windows-'));
const env = { ...process.env, ...firstProject(), KANGENTIC_DATA_DIR: path.join(home, 'data') };
fs.mkdirSync(env.KANGENTIC_DATA_DIR);
let passed = false;
const settings = path.join(env.KANGENTIC_DATA_DIR, 'config.json');
fs.writeFileSync(settings, JSON.stringify({
  restoreWindowPosition: true, windowBounds: { x: 60, y: 40, width: 1000, height: 700 }, windowMaximized: false,
}));
const say = (text) => console.log(text);

const port = await freePort();
const app = spawn(program, [], { env: withDebugging(env, port), stdio: 'inherit' });
const ended = new Promise((resolve) => { app.once('exit', resolve); });
let tookKeyboard = false;
const watching = setInterval(() => { tookKeyboard ||= foregroundPid() === app.pid; }, 20);

const targets = async () => {
  const listed = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  return listed.filter((target) => target.type === 'page');
};

async function until(what, find) {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    const found = await find();
    if (found) return found;
    await sleep(50);
  }
  throw new Error(`waited for ${what}`);
}

/** Asks the core as the page's own program does. */
const ask = async (page, name, params = {}) => JSON.parse(await page.evaluate(
  ([asked, given]) => window.__TAURI__.core.invoke('core_request', { name: asked, params: JSON.stringify(given) }),
  [name, params],
));
const shows = (page, text) => page.waitFor((wanted) => document.body?.innerText.includes(wanted), text, { what: `"${text}"` });

try {
  let main = await attachToPage(port, { timeoutMs: 60_000, isAlive: () => app.exitCode === null });
  await main.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
  const shown = windowStatesOf(app.pid).find((one) => one.isVisible && one.hasTitle);
  const place = [...insideOf(shown), ...await main.evaluate(() => [innerWidth, innerHeight])];
  say(`the main window is at ${place}`);
  assert.deepEqual(place, [60, 40, 1000, 700], 'the main window opens where it was left');

  const [{ id: mainId }] = await targets();
  const known = new Set([mainId]);
  /** The page that was not there before. */
  const newPage = async () => {
    const target = await until('a new page', async () => (await targets()).find((one) => !known.has(one.id)));
    known.add(target.id);
    // `attachToPage` takes the first page of a port, so this one is reached by its own address.
    const page = await main.constructor.connect(target.webSocketDebuggerUrl);
    return { id: target.id, page };
  };
  const goes = (id) => until('the page to go', async () => !(await targets()).some((target) => target.id === id));

  const monitor = { kind: 'monitor', params: {} };
  assert.equal(await ask(main, 'popOut:open', { descriptor: monitor, seed: null }), true);
  const first = await newPage();
  await shows(first.page, 'Agent Monitor');
  assert.deepEqual(await ask(main, 'popOut:listOpen'), ['monitor']);
  say('opened the Agent Monitor in a window of its own');

  await first.page.evaluate(() => { setTimeout(() => location.reload(), 0); });
  await sleep(500);
  await shows(first.page, 'Agent Monitor');
  assert.deepEqual(await ask(main, 'popOut:listOpen'), ['monitor']);
  assert.equal(await main.evaluate(() => document.querySelectorAll('[data-swimlane-name]').length), 7, 'the main page stays');
  say('loaded it again');

  await ask(main, 'popOut:close', { descriptor: monitor });
  await goes(first.id);
  assert.deepEqual(await ask(main, 'popOut:listOpen'), []);
  say('closed it from the main window');

  await ask(main, 'popOut:open', { descriptor: monitor, seed: null });
  const again = await newPage();
  await shows(again.page, 'Agent Monitor');
  await again.page.evaluate(() => { setTimeout(() => window.close(), 0); });
  await goes(again.id);
  await until('the core to know it', async () => (await ask(main, 'popOut:listOpen')).length === 0);
  say('opened it again, and it closed itself');

  const hand = new Hand(main);
  const inApp = '[data-testid="monitor-page"]';
  await hand.press('[data-testid="agent-monitor-button"]');
  await hand.there(inApp);
  await hand.mouseWith('left', await hand.place('[data-testid="pop-out-button-monitor"]'), 2);
  const byButton = await newPage();
  await shows(byButton.page, 'Agent Monitor');
  await hand.gone(inApp);
  await hand.press('[data-testid="agent-monitor-button"]');
  await sleep(500);
  assert.equal(await hand.has(inApp), false, 'the rail leads to the window, and the app shows no second monitor');
  assert.deepEqual(await ask(main, 'popOut:listOpen'), ['monitor']);
  assert.deepEqual((await targets()).filter((one) => !known.has(one.id)), [], 'a double click and the rail opened no second window');
  await byButton.page.evaluate(() => { setTimeout(() => window.close(), 0); });
  await goes(byButton.id);
  await until('the core to know it', async () => (await ask(main, 'popOut:listOpen')).length === 0);
  assert.equal(await hand.has(inApp), false, 'it does not come back by itself');
  await hand.press('[data-testid="agent-monitor-button"]');
  await hand.there(inApp);
  await hand.press('[data-testid="app-rail-projects"]');
  await hand.gone(inApp);
  say('its button moved it to one window, and the rail shows it in the app again once that is closed');

  // It never answers, because the page that would is gone.
  main.send('Page.crash').catch(() => {});
  main = await until('the page to load again after a crash', async () => {
    const target = (await targets()).find((one) => one.id === mainId);
    const page = target && await main.constructor.connect(target.webSocketDebuggerUrl).catch(() => undefined);
    const columns = page?.evaluate(() => document.querySelectorAll('[data-swimlane-name]').length).catch(() => 0);
    return await Promise.race([columns, sleep(1_000)]) === 7 && page;
  });
  const files = fs.readdirSync(env.KANGENTIC_DATA_DIR, { recursive: true });
  const crashes = files.filter((file) => path.basename(path.dirname(file)) === 'crashes');
  const [crash] = crashes.map((file) => JSON.parse(fs.readFileSync(path.join(env.KANGENTIC_DATA_DIR, file), 'utf8')));
  assert.deepEqual([crash?.kind, crash?.context.reason], ['render-process-gone', 'crashed']);
  say('crashed the main page, and it loaded again');

  await ask(main, 'popOut:prewarm', { kind: 'changes-file', wanted: true });
  const warm = await newPage();
  assert.deepEqual(await ask(main, 'popOut:listOpen'), [], 'one that is built ahead is not open');
  say('built one ahead');

  await ask(main, 'popOut:open', { descriptor: { kind: 'stats', params: {} }, seed: null });
  await newPage();
  await main.evaluate(() => { setTimeout(() => window.close(), 0); });
  const code = await Promise.race([ended, sleep(15_000).then(() => 'still there')]);
  assert.equal(code, 0, 'the program ends with its main window, the hidden one included');
  say(`closed the main window, and all went with it (${warm.id.slice(0, 4)} too)`);
  assert.equal(tookKeyboard, false, 'no window took the keyboard');
  passed = true;
} finally {
  clearInterval(watching);
  if (app.exitCode === null) app.kill();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  // What Windows still holds must not hide why the drive failed.
  try { removeFolder(passed ? home : path.join(env.KANGENTIC_DATA_DIR, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}`);
}
