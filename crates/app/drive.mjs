/**
 * Drives the app's real window: ten tasks, one through every column, the backlog, a terminal, and two restarts.
 *
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive.mjs [the program] [a folder for pictures]
 *
 * It runs on a new data folder of its own, and the window never takes the keyboard. It is a script because the
 * window's page is reached with the browser's debugging protocol, for which `scripts/port-bench/cdp.mjs` has the
 * client.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { attachToPage, freePort, sleep } from '../../scripts/port-bench/cdp.mjs';

const checkout = fileURLToPath(new URL('../..', import.meta.url));
const name = process.platform === 'win32' ? 'kangentic-app.exe' : 'kangentic-app';
const program = path.resolve(process.argv[2] ?? path.join(checkout, 'target', 'debug', name));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'join-board-'));
const pictures = path.resolve(process.argv[3] ?? home);
const data = path.join(home, 'data');
fs.mkdirSync(data);
const env = { ...process.env, KANGENTIC_DATA_DIR: data };
const COLUMNS = ['To Do', 'Planning', 'Executing', 'Code Review', 'Testing', 'Merge', 'Done'];

const say = (text) => console.log(text);

/** The window that is open. */
let app = null;

/**
 * Runs in the page from its first moment, and writes down where each press lands and when "Add task" is another
 * element. The first press after a first start was lost three times, before the script waited for the first paint.
 */
function watchPresses() {
  if (window.pressLog) return;
  const log = window.pressLog = [];
  const note = (text) => {
    log.push(`${Math.round(performance.now())} ms ${text}`);
    if (log.length > 40) log.shift();
  };
  for (const type of ['pointerdown', 'pointerup', 'click']) {
    document.addEventListener(type, ({ target }) => note(`${type} on ${target.closest?.('[data-testid]')?.dataset.testid ?? target.nodeName}`), true);
  }
  let button = null;
  new MutationObserver(() => {
    const now = document.querySelector('[data-testid="swimlane-add-task"]');
    if (now !== button) note(`"Add task" is ${!now ? 'gone' : button ? 'another element' : 'there'}`);
    button = now;
  }).observe(document, { subtree: true, childList: true });
}

/** Opens the window. One that shows no page is ended here, because nothing else knows of it. */
async function open() {
  const port = await freePort();
  const started = performance.now();
  const window = spawn(program, [], {
    env: {
      ...env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
        `--disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --remote-debugging-port=${port}`,
    },
    stdio: 'inherit',
  });
  const page = await attachToPage(port, { timeoutMs: 60_000, isAlive: () => window.exitCode === null })
    .catch((error) => {
      window.kill();
      throw error;
    });
  app = { window, page };
  page.socket.on('message', (text) => {
    const message = JSON.parse(text.toString());
    if (message.method === 'Runtime.exceptionThrown') say(`page error: ${message.params.exceptionDetails.exception?.description}`);
    if (message.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(message.params.type)) {
      say(`page ${message.params.type}: ${message.params.args.map((argument) => argument.value ?? argument.description).join(' ')}`);
    }
  });
  await page.send('Runtime.enable');
  // The page that is there now can still be the empty one before the app's.
  await page.send('Page.enable');
  await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${watchPresses})()` });
  await page.evaluate(watchPresses);
  await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
  // The browser can drop a press that comes before it has drawn the page once, and the elements are there earlier.
  await page.waitFor(() => performance.getEntriesByName('first-contentful-paint').length, undefined, { timeoutMs: 60_000, what: 'the first paint' });
  say(`the board is there ${Math.round(performance.now() - started)} ms after the start`);
  return app;
}

/** Closes the window as its cross does, and waits until its process has ended. */
async function close({ window, page }) {
  const ended = window.exitCode ?? new Promise((resolve) => window.once('exit', resolve));
  await page.evaluate(() => { setTimeout(() => window.close(), 0); });
  const code = await Promise.race([ended, sleep(15_000).then(() => 'still there')]);
  page.close();
  assert.equal(code, 0, 'the window closes by itself');
  app = null;
}

const board = (page) => page.evaluate(() => Object.fromEntries(
  [...document.querySelectorAll('[data-swimlane-name]')].map((column) => [
    column.dataset.swimlaneName,
    [...column.querySelectorAll('[data-task-id]')].map((card) => card.innerText.replaceAll('\n', ' | ').replace(/ [|] (now|[^|]* ago)$/, '')),
  ]),
));

const center = (page, selector) => page.waitFor((wanted) => {
  const element = document.querySelector(wanted);
  if (!element) return null;
  const { x, y, width, height } = element.getBoundingClientRect();
  return width > 0 && { x: x + width / 2, y: y + height / 2, width, height };
}, selector, { what: selector });

const press = async (page, selector) => page.click(await center(page, selector));
const gone = (page, selector) => page.waitFor((wanted) => !document.querySelector(wanted), selector, { what: `${selector} to go` });
const write = (page, text) => page.send('Input.insertText', { text });
const idOf = (page, title) => page.waitFor(
  (wanted) => [...document.querySelectorAll('[data-task-id]')].find((card) => card.innerText.split('\n')[0] === wanted)?.dataset.taskId,
  title, { what: `the card ${title}` },
);
const columnOf = (page, id) => page.evaluate((wanted) =>
  document.querySelector(`[data-task-id="${wanted}"]`)?.closest('[data-swimlane-name]')?.dataset.swimlaneName, id);
const settled = (page, id, column) => page.waitFor(
  ({ id: wanted, column: name }) => !document.querySelector('.drag-overlay')
    && document.querySelector(`[data-task-id="${wanted}"]`)?.closest('[data-swimlane-name]')?.dataset.swimlaneName === name,
  { id, column }, { what: `the card in ${column}` },
);

const showView = (page, view) => press(page, `[data-testid="view-toggle-${view}"]`);
const backlog = (page) => page.evaluate(() => [...document.querySelectorAll('[data-testid="backlog-view"] [data-testid="backlog-row-menu-btn"]')].map((button) => button.closest('tr').innerText.trim()));

async function replace(page, selector, text) {
  await press(page, selector);
  await page.evaluate((wanted) => document.querySelector(wanted).select(), selector);
  await write(page, text);
}

async function drag(page, id, target) {
  // A card held near the edge of the window scrolls the board, so both ends go in the middle first.
  await page.evaluate((selectors) => {
    const [from, to] = selectors.map((selector) => document.querySelector(selector).getBoundingClientRect());
    const middle = (from.left + from.right + to.left + to.right) / 4;
    document.querySelector('[data-board-lanes]').parentElement.scrollBy({ left: middle - window.innerWidth / 2, behavior: 'instant' });
  }, [`[data-task-id="${id}"]`, target]);
  const from = await center(page, `[data-task-id="${id}"]`);
  const to = await center(page, target);
  await page.mouse('mouseMoved', from);
  await page.mouse('mousePressed', from, 1);
  for (let step = 1; step <= 12; step += 1) {
    const share = step / 12;
    await page.mouse('mouseMoved', { x: from.x + (to.x - from.x) * share, y: from.y + (to.y - from.y) * share }, 1);
    await sleep(16);
  }
  await page.mouse('mouseReleased', to);
}

async function dragTo(page, id, column) {
  await drag(page, id, column === 'Done' ? '[data-done-drop-zone]' : `[data-swimlane-name="${column}"] [data-swimlane-task-list]`);
  await settled(page, id, column);
}

/** Gives a card the keyboard with Tab, as a person does. */
async function tabTo(page, id) {
  await press(page, 'input[type="text"]');
  for (let turn = 0; turn < 80; turn += 1) {
    await page.press(KEYS.Tab);
    if (await page.evaluate((wanted) => document.activeElement?.dataset.taskId === wanted, id)) return;
  }
  throw new Error('Tab never reached the card');
}

async function dragByKeyboard(page, id, arrow) {
  await tabTo(page, id);
  await page.press(KEYS.Space);
  await page.waitFor(() => document.querySelector('.drag-overlay'), undefined, { what: 'the card to be held' });
  await sleep(300);
  await page.press(arrow);
  await sleep(300);
  await page.press(KEYS.Space);
}

/** The numbers of the cards in To Do, once the drop is over and the core has had time to answer. */
async function expectOrder(page, order) {
  await page.waitFor((wanted) => {
    const cards = [...document.querySelectorAll('[data-swimlane-name="To Do"] [data-task-id]')];
    return !document.querySelector('.drag-overlay') && cards.map((card) => /Task (\d+)/.exec(card.innerText)?.[1]).join() === wanted;
  }, order.join(), { what: `the order ${order}` });
  await sleep(500);
  const cards = (await board(page))['To Do'].map((card) => Number(/Task (\d+)/.exec(card)?.[1]));
  assert.deepEqual(cards, order, 'the order after the core has answered');
}

const MOD = process.platform === 'darwin' ? 4 : 2;
const KEYS = {
  Tab: { key: 'Tab', code: 'Tab', keyCode: 9 },
  Space: { key: ' ', code: 'Space', keyCode: 32, text: ' ' },
  ArrowRight: { key: 'ArrowRight', code: 'ArrowRight', keyCode: 39 },
  ArrowDown: { key: 'ArrowDown', code: 'ArrowDown', keyCode: 40 },
  Enter: { key: 'Enter', code: 'Enter', keyCode: 13, text: '\r' },
  Backspace: { key: 'Backspace', code: 'Backspace', keyCode: 8 },
  Escape: { key: 'Escape', code: 'Escape', keyCode: 27 },
  // 2 is Ctrl, 4 is Cmd and 8 is Shift.
  Find: { key: 'f', code: 'KeyF', keyCode: 70, modifiers: MOD },
  SwitchView: { key: 'B', code: 'KeyB', keyCode: 66, modifiers: MOD + 8 },
};

async function picture(page, file, clip) {
  const { data: bytes } = await page.send('Page.captureScreenshot', { format: 'png', ...(clip && { clip: { ...clip, scale: 1 } }) });
  if (file) fs.writeFileSync(path.resolve(pictures, file), Buffer.from(bytes, 'base64'));
  return bytes;
}

/** The terminal without its cursor and its scroll bar, once two pictures in a row are the same. */
async function terminalPicture(page, file) {
  // A toast lies over a part of it until its time is up.
  await page.waitFor(() => !document.querySelector('[data-testid="toast"]'), undefined, { timeoutMs: 30_000, what: 'the toasts to go' });
  // It takes the keyboard when it opens, so a blur before that does nothing.
  await page.waitFor(() => document.activeElement?.closest('[data-testid="terminal-session-pane"]'), undefined, { what: 'the terminal to have the keyboard' });
  await page.evaluate(() => document.activeElement.blur());
  await page.mouse('mouseMoved', { x: 2, y: 2 });
  await sleep(1000);
  const { x, y, width, height } = await center(page, '[data-testid="terminal-session-pane"]');
  const clip = { x: x - width / 2, y: y - height / 2, width, height };
  let last = null;
  for (let turn = 0; turn < 40; turn += 1) {
    await sleep(250);
    const next = await picture(page, file, clip);
    if (next === last) return next;
    last = next;
  }
  throw new Error('the terminal never came to rest');
}

/** What the core wrote, read without the app. */
function stored() {
  const index = new DatabaseSync(path.join(data, 'index.db'), { readOnly: true });
  const [project] = index.prepare('SELECT id, name, path FROM projects').all();
  index.close();
  const database = new DatabaseSync(path.join(data, 'projects', `${project.id}.db`), { readOnly: true });
  const tasks = database.prepare(`SELECT tasks.title, tasks.description, swimlanes.name AS "column", tasks.archived_at IS NOT NULL AS finished
    FROM tasks JOIN swimlanes ON swimlanes.id = tasks.swimlane_id ORDER BY swimlanes.position, tasks.position`).all();
  const items = database.prepare('SELECT title FROM backlog_tasks').all();
  database.close();
  return { project, tasks: tasks.map((task) => ({ ...task })), items: items.map((item) => item.title) };
}

const stopCore = () => execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim();

fs.mkdirSync(pictures, { recursive: true });
try {
  let { page } = await open();
  for (let number = 1; number <= 10; number += 1) {
    await press(page, '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
    await page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
    await write(page, `Task ${number}`);
    if (number === 1) await picture(page, 'new-task.png');
    await press(page, '[data-testid="new-task-dialog"] button[type="submit"]');
    await gone(page, '[data-testid="new-task-dialog"]');
  }
  await idOf(page, 'Task 10');
  assert.equal((await board(page))['To Do'].length, 10);
  say('created ten tasks');

  const first = await idOf(page, 'Task 1');
  for (const column of COLUMNS.slice(1)) await dragTo(page, first, column);
  say('moved Task 1 by mouse through every column to Done');
  await dragTo(page, first, 'Merge');
  await dragTo(page, first, 'Done');
  say('moved Task 1 out of Done and back');

  const second = await idOf(page, 'Task 2');
  await dragByKeyboard(page, second, KEYS.ArrowRight);
  await settled(page, second, 'Planning');
  say('moved Task 2 by keyboard to Planning');

  const third = await idOf(page, 'Task 3');
  await dragTo(page, third, 'Executing');
  await press(page, `[data-task-id="${third}"]`);
  await replace(page, '[data-testid="task-title"]', 'Task 3, with an accent: é');
  await replace(page, '[data-testid="task-description"]', 'Two lines\nof text');
  await press(page, '[data-testid="save-task"]');
  await idOf(page, 'Task 3, with an accent: é');
  say('edited Task 3');

  await press(page, '[data-testid="terminal-session-pane"] canvas');
  await sleep(1500);
  await page.type('hello');
  await page.press(KEYS.Backspace);
  await page.type('p');
  await page.press(KEYS.Enter);
  await page.type('second');
  const before = await terminalPicture(page, 'terminal.png');
  await picture(page, 'task.png');
  await press(page, '[data-testid="close-window"]');
  await gone(page, '[data-testid="task-window"]');

  const tenth = await idOf(page, 'Task 10');
  await press(page, `[data-task-id="${tenth}"]`);
  await press(page, '[data-testid="delete-task"]');
  await gone(page, `[data-task-id="${tenth}"]`);
  await gone(page, '[data-testid="task-window"]');
  say('deleted Task 10');

  const [fourth, seventh] = [await idOf(page, 'Task 4'), await idOf(page, 'Task 7')];
  await drag(page, seventh, `[data-task-id="${fourth}"]`);
  await expectOrder(page, [7, 4, 5, 6, 8, 9]);
  await dragByKeyboard(page, fourth, KEYS.ArrowDown);
  await expectOrder(page, [7, 5, 4, 6, 8, 9]);
  say('changed the order in To Do by mouse and by keyboard');

  await page.press(KEYS.Find);
  await page.waitFor(() => document.activeElement?.matches('[data-testid="board-search"], [data-testid="board-search"] *'), undefined, { what: 'the search to have the keyboard' });
  await page.press(KEYS.SwitchView);
  await page.waitFor(() => document.querySelector('[data-testid="backlog-view"]'), undefined, { what: 'the backlog' });
  await page.press(KEYS.SwitchView);
  await page.waitFor(() => document.querySelector('[data-board-lanes]'), undefined, { what: 'the board again' });
  say('found the search and the backlog by keyboard');

  await showView(page, 'backlog');
  for (const title of ['Kept for later', 'Wanted now']) {
    await press(page, '[data-testid="new-backlog-task-btn"]');
    await page.waitFor(() => document.activeElement?.dataset.testid === 'backlog-task-title', undefined, { what: 'the title to have the keyboard' });
    await write(page, title);
    await press(page, '[data-testid="create-backlog-task-btn"]');
    await gone(page, '[data-testid="backlog-task-title"]');
    await page.waitFor((wanted) => document.querySelector('[data-testid="backlog-view"]').innerText.includes(wanted), title, { what: `the item ${title}` });
  }
  await picture(page, 'backlog.png');
  await page.evaluate(() => {
    const row = [...document.querySelectorAll('[data-testid="backlog-view"] tbody tr')].find((one) => one.innerText.includes('Wanted now'));
    row.querySelector('[data-testid="backlog-row-menu-btn"]').dataset.wanted = '';
  });
  await press(page, '[data-wanted]');
  await press(page, '[data-testid="context-move-to-board"]');
  await page.waitFor(() => !document.querySelector('[data-testid="backlog-view"]').innerText.includes('Wanted now'), undefined, { what: 'the item to go' });
  assert.equal((await backlog(page)).length, 1);
  await showView(page, 'board');
  const wanted = await idOf(page, 'Wanted now');
  assert.equal(await columnOf(page, wanted), 'To Do');
  say('made two backlog items and moved one to the board');

  const shown = await board(page);
  say(JSON.stringify(shown, null, 2));
  await picture(page, 'board-dark.png');
  await page.evaluate(() => document.documentElement.classList.add('theme-light'));
  await sleep(500);
  await picture(page, 'board-light.png');

  await close(app);
  ({ page } = await open());
  assert.deepEqual(await board(page), shown, 'the board after the window was closed');
  await press(page, `[data-task-id="${third}"]`);
  assert.ok(await terminalPicture(page, 'terminal-again.png') === before, 'the terminal after the window was closed');
  say('closed the window and opened it: the same board and the same terminal');

  await close(app);
  say(stopCore());
  const onDisk = stored();
  assert.equal(onDisk.tasks.length, 10);
  assert.deepEqual(onDisk.items, ['Kept for later']);
  assert.deepEqual(onDisk.tasks.filter((task) => task.finished).map((task) => task.title), ['Task 1']);
  assert.ok(onDisk.tasks.some((task) => task.title === 'Task 3, with an accent: é' && task.description === 'Two lines\nof text' && task.column === 'Executing'));
  await open();
  assert.deepEqual(await board(app.page), shown, 'the board after the core was stopped');
  say('stopped the core as well: the same board from the disk');
  assert.equal(await columnOf(app.page, first), 'Done');
  await close(app);
} catch (error) {
  if (app) {
    // Beside the data, where the next run does not write over it.
    await picture(app.page, path.join(home, 'failed.png')).catch(() => {});
    const seen = await app.page.evaluate(() => ({
      size: [innerWidth, innerHeight],
      keyboard: document.activeElement?.outerHTML.slice(0, 200),
      text: document.body.innerText.slice(0, 1000),
      presses: window.pressLog,
    })).catch(() => 'the page is gone');
    say(`the page when it failed: ${JSON.stringify(seen)}`);
    await close(app).catch(() => app.window.kill());
  }
  throw error;
} finally {
  say(stopCore());
  say(`data and pictures: ${home}${pictures === home ? '' : `, ${pictures}`}`);
}
