/**
 * Drives the app's real window: ten tasks, one through every column, the backlog, seven pages of the rail, a change
 * of project, two restarts, and a board of 300 tasks before all of its cards are drawn. It does not open Find and Terminal. A terminal needs a session, and those run only in
 * the test container: `node scripts/port-box.mjs specs check-agents` draws one there and types into it.
 * On Linux the window is WebKitGTK, and `node scripts/port-box.mjs window` runs this in the container.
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
import { randomUUID } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { stopAtTheEnd } from '../../scripts/port-bench/app-window.mjs';
import { attachToPage, freePort, sleep } from '../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../scripts/port-bench/folders.mjs';
import { openWebKitWindow } from '../../scripts/port-bench/webdriver.mjs';

const checkout = fileURLToPath(new URL('../..', import.meta.url));
const name = process.platform === 'win32' ? 'kangentic-app.exe' : 'kangentic-app';
const program = path.resolve(process.argv[2] ?? path.join(checkout, 'target', 'debug', name));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'join-board-'));
const pictures = path.resolve(process.argv[3] ?? home);
const data = path.join(home, 'data');
fs.mkdirSync(data);
const env = { ...process.env, KANGENTIC_DATA_DIR: data };
let passed = false;
/** The buttons of the rail that show a page, and a text of each. The settings lie over the page before them. */
const RAIL = {
  'agent-monitor-button': 'Agent Monitor',
  'knowledge-graph-button': 'Knowledge Graph',
  'usage-stats-button': 'About these numbers',
  'app-rail-workflows': 'Create your first workflow',
  'update-available-button': 'Older releases on GitHub',
  'announcements-button': 'Product news shows up here',
  'settings-button': 'Project location',
};
const COLUMNS = ['To Do', 'Planning', 'Executing', 'Code Review', 'Testing', 'Merge', 'Done'];

const say = (text) => console.log(text);

/** The window that is open. */
let app = null;

/**
 * Runs in the page from its first moment, and writes down where each press lands, what each toast says and when
 * "Add task" is another element. The first press after a first start was lost three times, before the script waited for the first paint.
 */
function watchPresses() {
  if (window.pressLog) return;
  const log = window.pressLog = [];
  const note = (text) => {
    log.push(`${Math.round(performance.now())} ms ${text}`);
    if (log.length > 40) log.shift();
  };
  for (const type of ['pointerdown', 'pointerup', 'click']) {
    document.addEventListener(type, ({ target }) => note(`${type} on ${target.nodeName} "${target.closest?.('button')?.innerText ?? ''}" of ${target.closest?.('[data-testid]')?.dataset.testid}`), true);
  }
  let button = null;
  let toasts = '';
  new MutationObserver(() => {
    const shown = [...document.querySelectorAll('[data-testid="toast"]')].map((toast) => toast.innerText.replaceAll('\n', ' | ')).join(' + ');
    if (shown !== toasts) note(`toasts: ${shown || 'none'}`);
    toasts = shown;
    const now = document.querySelector('[data-testid="swimlane-add-task"]');
    if (now !== button) note(`"Add task" is ${!now ? 'gone' : button ? 'another element' : 'there'}`);
    button = now;
  }).observe(document, { subtree: true, childList: true });
}

/** On Linux. What the page throws is written down by the page itself, because its driver passes none of it on. */
async function openWebKit() {
  const opened = await openWebKitWindow({ executable: program, env });
  const page = opened.page;
  await page.evaluate(() => {
    window.thrownLog = [];
    window.addEventListener('error', ({ error, message }) => window.thrownLog.push(String(error?.stack ?? message)));
    window.addEventListener('unhandledrejection', ({ reason }) => window.thrownLog.push(String(reason?.stack ?? reason)));
  });
  return { window: { ended: opened.ended, kill: opened.kill }, page, thrown: [] };
}

/**
 * Runs in the page from its first moment. A large board draws the cards that fit first, and a press outside of a column
 * is answered before the others follow (`first_cards.rs` of `ui-board`). So a press in every frame keeps it half drawn.
 * A timer would not do: on a busy computer it rings later than the pause after a press.
 */
function holdTheRest() {
  if (window.holding !== undefined) return;
  window.holding = true;
  const pressAgain = () => {
    if (!window.holding) return;
    document.body?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    requestAnimationFrame(pressAgain);
  };
  pressAgain();
}

/** Opens the window. One that shows no page is ended here, because nothing else knows of it. */
async function open({ early = watchPresses } = {}) {
  const started = performance.now();
  if (process.platform === 'linux') {
    app = await openWebKit();
    await app.page.evaluate(early);
  } else {
    await openWebView2(early);
  }
  const { page } = app;
  await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
  // The browser can drop a press that comes before it has drawn the page once, and the elements are there earlier.
  await page.waitFor(() => performance.getEntriesByName('first-contentful-paint').length, undefined, { timeoutMs: 60_000, what: 'the first paint' });
  say(`the board is there ${Math.round(performance.now() - started)} ms after the start`);
  // The first start of a version shows what is new in it, over the board.
  if (await page.evaluate(() => !!document.querySelector('[data-testid="updates-page"]'))) await showBoard(page);
  return app;
}

async function openWebView2(early) {
  const port = await freePort();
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
  app = { window, page, thrown: [] };
  page.socket.on('message', (text) => {
    const message = JSON.parse(text.toString());
    if (message.method === 'Runtime.exceptionThrown') {
      const { exception, text: words } = message.params.exceptionDetails;
      const thrown = exception?.description ?? words;
      say(`page error: ${thrown}`);
      app.thrown.push(thrown);
    }
    if (message.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(message.params.type)) {
      say(`page ${message.params.type}: ${message.params.args.map((argument) => argument.value ?? argument.description).join(' ')}`);
    }
  });
  await page.send('Runtime.enable');
  // The page that is there now can still be the empty one before the app's.
  await page.send('Page.enable');
  await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${early})()` });
  await page.evaluate(early);
}

/** Closes the window as its cross does, and waits until its process has ended. */
async function close({ window, page, thrown }) {
  if (window.ended) thrown.push(...await page.evaluate(() => window.thrownLog));
  const ended = window.ended?.() ?? window.exitCode ?? new Promise((resolve) => window.once('exit', resolve));
  const asked = performance.now();
  // The cross asks the core, and this is what the core asks. WebKit closes no window for a script.
  await page.evaluate(() => { setTimeout(() => (window.chrome?.webview ? window.close() : window.__TAURI__.core.invoke('window_close')), 0); });
  const code = await Promise.race([ended, sleep(15_000).then(() => 'still there')]);
  page.close();
  assert.equal(code, 0, 'the window closes by itself');
  // A page whose last word never arrives costs the whole second of `PATIENCE` in `last_word.rs`.
  say(`the window was gone ${Math.round(performance.now() - asked)} ms after it was asked to close`);
  // A panic is one, and after it nothing that the page shows is to be trusted.
  assert.deepEqual(thrown, [], 'nothing threw in the page');
  app = null;
}

const board = (page) => page.evaluate(() => Object.fromEntries(
  [...document.querySelectorAll('[data-swimlane-name]')].map((column) => [
    column.dataset.swimlaneName,
    [...column.querySelectorAll('[data-task-id]')].map((card) => card.innerText.trim().replaceAll('\n', ' | ').replace(/ [|] (now|[^|]* ago)$/, '')),
  ]),
));

/** Where to press. A toast that lies over it goes by itself, and a person waits for that too. */
const center = (page, selector) => page.waitFor((wanted) => {
  const element = document.querySelector(wanted);
  if (!element) return null;
  const { x, y, width, height } = element.getBoundingClientRect();
  const middle = { x: x + width / 2, y: y + height / 2 };
  if (document.elementFromPoint(middle.x, middle.y)?.closest('[data-testid="toast"]')) return null;
  return width > 0 && { ...middle, width, height };
}, selector, { timeoutMs: 40_000, what: selector });

const press = async (page, selector) => page.click(await center(page, selector));
/** Scrolls until this is in view, as the Done column is not after a start. */
const bringIn = (page, selector) => page.evaluate((wanted) => document.querySelector(wanted).scrollIntoView({ behavior: 'instant', inline: 'center' }), selector);
const gone = (page, selector) => page.waitFor((wanted) => !document.querySelector(wanted), selector, { what: `${selector} to go` });
const write = (page, text) => page.insertText?.(text) ?? page.send('Input.insertText', { text });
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

/** Presses the button with this text inside `selector`. */
async function pressNamed(page, selector, text) {
  await page.waitFor(({ selector: wanted, text: name }) => {
    const button = [...document.querySelectorAll(`${wanted} button, ${wanted} [role="menuitem"]`)].find((one) => one.innerText.trim() === name);
    document.querySelector('[data-drive]')?.removeAttribute('data-drive');
    button?.setAttribute('data-drive', '');
    return !!button;
  }, { selector, text }, { what: `the button ${text}` });
  await press(page, '[data-drive]');
}

const WINDOW = '[data-testid="task-detail-dialog"]';

/** Opens a task's window. A task with no agent shows its form at once. */
async function openTask(page, id) {
  await press(page, `[data-task-id="${id}"]`);
  await page.waitFor((wanted) => document.querySelector(`${wanted} [data-testid="task-detail-edit-scroll"]`), WINDOW, { what: "the task's form" });
}

async function showBoard(page) {
  await press(page, '[data-testid="app-rail-projects"]');
  await page.waitFor(() => {
    const board = document.querySelector('[data-board-lanes]')?.getBoundingClientRect();
    return board?.width > 0 && !document.querySelector('[data-testid="updates-page"]');
  }, undefined, { what: 'the board in front' });
}

const showView = (page, view) => press(page, `[data-testid="view-toggle-${view}"]`);
const backlog = (page) => page.evaluate(() => [...document.querySelectorAll('[data-testid="backlog-view"] [data-testid="backlog-row-menu-btn"]')].map((button) => button.closest('tr').innerText.trim()));

async function replace(page, selector, text) {
  await press(page, selector);
  await page.evaluate((wanted) => document.querySelector(wanted).select(), selector);
  await write(page, text);
}

async function drag(page, id, target) {
  // A card held near the edge of the board scrolls it, so both ends go in the middle first.
  await page.evaluate((selectors) => {
    const [from, to] = selectors.map((selector) => document.querySelector(selector).getBoundingClientRect());
    const middle = (from.left + from.right + to.left + to.right) / 4;
    const board = document.querySelector('[data-board-lanes]').parentElement;
    const { left, width } = board.getBoundingClientRect();
    board.scrollBy({ left: middle - (left + width / 2), behavior: 'instant' });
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
  await press(page, 'input[placeholder="Search board..."]');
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
  const bytes = page.screenshot
    ? await page.screenshot()
    : (await page.send('Page.captureScreenshot', { format: 'png', ...(clip && { clip: { ...clip, scale: 1 } }) })).data;
  if (file) fs.writeFileSync(path.resolve(pictures, file), Buffer.from(bytes, 'base64'));
  return bytes;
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

/** Adds a second project beside the first. The dialog that picks its folder is not connected yet. The core has to be stopped. */
function addProject(name) {
  const index = new DatabaseSync(path.join(data, 'index.db'));
  const [first] = index.prepare('SELECT * FROM projects').all();
  const folder = path.join(path.dirname(first.path), 'second-project');
  fs.cpSync(first.path, folder, { recursive: true, filter: (from) => path.basename(from) !== '.kangentic' });
  const project = { ...first, id: randomUUID(), name, path: folder, position: first.position + 1 };
  const columns = Object.keys(project);
  index.prepare(`INSERT INTO projects (${columns}) VALUES (${columns.map(() => '?')})`).run(...Object.values(project));
  index.close();
  return { first: first.id, second: project.id };
}

/** Writes tasks into a project, as copies of its one task, and tells their ids for each column. The core has to be stopped. */
function fillProject(id, counts) {
  const database = new DatabaseSync(path.join(data, 'projects', `${id}.db`));
  const [first] = database.prepare('SELECT * FROM tasks').all();
  const lanes = Object.fromEntries(database.prepare('SELECT id, name FROM swimlanes').all().map((lane) => [lane.name, lane.id]));
  const columns = Object.keys(first);
  const insert = database.prepare(`INSERT INTO tasks (${columns}) VALUES (${columns.map(() => '?')})`);
  let number = first.display_id;
  database.exec('BEGIN');
  database.prepare('DELETE FROM tasks').run();
  const ids = Object.fromEntries(Object.entries(counts).map(([column, count]) => [column, Array.from({ length: count }, (_, position) => {
    const task = { ...first, id: randomUUID(), title: `${column} card ${position + 1}`, swimlane_id: lanes[column], position, display_id: number };
    number += 1;
    insert.run(...Object.values(task));
    return task.id;
  })]));
  database.exec('COMMIT');
  database.close();
  return ids;
}

/** The ids of the cards of each column that has some, in their order. */
const cardIds = (page) => page.evaluate(() => Object.fromEntries(
  [...document.querySelectorAll('[data-swimlane-name]')]
    .map((column) => [column.dataset.swimlaneName, [...column.querySelectorAll('[data-task-id]')].map((card) => card.dataset.taskId)])
    .filter(([, ids]) => ids.length > 0),
));
const allCards = (page, count) => page.waitFor((wanted) => document.querySelectorAll('[data-task-id]').length === wanted, count, { what: `${count} cards` });
/** The columns as they are drawn, without the numbers that count up in each drawing. */
const markup = (page) => page.evaluate(() => document.querySelector('[data-board-lanes]').outerHTML.replace(/(id|describedby|controls)="[^"]*"/g, '$1=""'));

/** The driver of WebKit runs nothing in a page before it is there, so on Linux the large board fills while it is used. */
const CAN_HOLD = process.platform !== 'linux';

/** Opens the large board, and keeps it half drawn where that can be done. */
async function openHalfDrawn(expected) {
  const { page } = await open(CAN_HOLD ? { early: holdTheRest } : {});
  if (!CAN_HOLD) return page;
  // The first cards after the first drawing can come before the first press that is heard.
  await sleep(500);
  const shown = await cardIds(page);
  await sleep(500);
  assert.deepEqual(await cardIds(page), shown, 'no card follows while presses go on');
  for (const [column, ids] of Object.entries(expected)) {
    assert.ok(shown[column].length < ids.length, `${column} is not whole yet`);
    assert.deepEqual(shown[column], ids.slice(0, shown[column].length), `the first cards of ${column}`);
    const says = await page.evaluate((name) => {
      const list = document.querySelector(`[data-swimlane-name="${name}"] [data-swimlane-task-list]`);
      return { header: list.parentElement.querySelector('[data-testid="swimlane-header"]').innerText, isFull: list.scrollHeight > list.clientHeight };
    }, column);
    assert.match(says.header, new RegExp(`\\b${ids.length}\\b`), `${column} says how many it has`);
    assert.ok(says.isFull, `no empty place shows in ${column}`);
  }
  return page;
}

async function openProject(page, id) {
  await press(page, `[data-testid="project-row-${id}"]`);
  await page.waitFor((wanted) => document.querySelector(`[data-testid="project-row-${wanted}"]`)?.dataset.active === 'true', id, { what: 'the other project' });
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
  await openTask(page, third);
  await picture(page, 'task.png');
  await replace(page, `${WINDOW} [data-testid="task-detail-edit-scroll"] input`, 'Task 3, with an accent: é');
  const DESCRIPTION = `${WINDOW} [data-testid="task-description"]`;
  await replace(page, DESCRIPTION, 'See @read');
  await page.waitFor(() => document.querySelector('[data-testid="description-mention-menu"]'), undefined, { what: 'the list of files' });
  await page.press(KEYS.Enter);
  assert.equal(await page.evaluate((wanted) => document.querySelector(wanted).value, DESCRIPTION), 'See @read', 'Enter belongs to the list while it is open');
  await replace(page, DESCRIPTION, 'Two lines\nof text');
  await pressNamed(page, WINDOW, 'Save');
  await idOf(page, 'Task 3, with an accent: é');
  say('edited Task 3');

  // Save closes the window. A press on its cross would find nothing, or half of it.
  await gone(page, WINDOW);

  const tenth = await idOf(page, 'Task 10');
  await openTask(page, tenth);
  await pressNamed(page, WINDOW, 'Delete');
  await pressNamed(page, '[data-base-dialog]', 'Delete');
  await gone(page, `[data-task-id="${tenth}"]`);
  await gone(page, WINDOW);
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

  for (const [button, there] of Object.entries(RAIL)) {
    await press(page, `[data-testid="${button}"]`);
    await page.waitFor((text) => document.body.innerText.includes(text), there, { what: `"${there}" after ${button}` });
    await sleep(300);
    await picture(page, `${button}.png`);
  }
  await page.press(KEYS.Escape);
  await showBoard(page);
  say('opened seven pages of the rail');

  const shown = await board(page);
  say(JSON.stringify(shown, null, 2));
  await picture(page, 'board-dark.png');
  await page.evaluate(() => document.documentElement.classList.add('theme-light'));
  await sleep(500);
  await picture(page, 'board-light.png');

  await close(app);
  ({ page } = await open());
  assert.deepEqual(await board(page), shown, 'the board after the window was closed');
  say('closed the window and opened it: the same board');

  await close(app);
  say(stopCore());
  const onDisk = stored();
  assert.equal(onDisk.tasks.length, 10);
  assert.deepEqual(onDisk.items, ['Kept for later']);
  assert.deepEqual(onDisk.tasks.filter((task) => task.finished).map((task) => task.title), ['Task 1']);
  assert.ok(onDisk.tasks.some((task) => task.title === 'Task 3, with an accent: é' && task.description === 'Two lines\nof text' && task.column === 'Executing'));
  const projects = addProject('Second project');
  ({ page } = await open());
  assert.deepEqual(await board(page), shown, 'the board after the core was stopped');
  say('stopped the core as well: the same board from the disk');
  assert.equal(await columnOf(page, first), 'Done');

  const FINISHED = '[data-testid="completed-tasks-dialog"]';
  await bringIn(page, '[data-testid="expand-completed-btn"]');
  await press(page, '[data-testid="expand-completed-btn"]');
  await page.waitFor((wanted) => document.querySelector(wanted)?.innerText.includes('Task 1'), FINISHED, { what: 'the finished tasks' });
  await sleep(500);
  await picture(page, 'finished-tasks.png');
  await page.press(KEYS.Escape);
  await gone(page, FINISHED);
  await bringIn(page, '[data-swimlane-name="To Do"]');

  await openProject(page, projects.second);
  await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7 && !document.querySelector('[data-task-id]'), undefined, { what: 'the empty board of the second project' });
  await press(page, '[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
  await page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
  await write(page, 'Task of the second project');
  await press(page, '[data-testid="new-task-dialog"] button[type="submit"]');
  await idOf(page, 'Task of the second project');
  await picture(page, 'second-project.png');
  await openProject(page, projects.first);
  await idOf(page, 'Task 2');
  assert.deepEqual(await board(page), shown, 'the board after the change of project');
  await openProject(page, projects.second);
  await idOf(page, 'Task of the second project');
  say('changed to another project and back: each has its own board');
  await close(app);
  stopCore();

  const large = fillProject(projects.second, { 'To Do': 200, Merge: 100 });
  const LIST = '[data-swimlane-name="To Do"] [data-swimlane-task-list]';
  page = await openHalfDrawn(large);
  const { x, y } = await center(page, LIST);
  if (CAN_HOLD) await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY: 300 });
  await allCards(page, 300);
  assert.deepEqual(await cardIds(page), large, 'every card in its order');
  const last = await page.evaluate((selector) => {
    const list = document.querySelector(selector);
    list.scrollTo({ top: list.scrollHeight, behavior: 'instant' });
    const card = [...list.querySelectorAll('[data-task-id]')].at(-1);
    return { id: card.dataset.taskId, isInView: card.getBoundingClientRect().bottom <= list.getBoundingClientRect().bottom };
  }, LIST);
  assert.deepEqual(last, { id: large['To Do'].at(-1), isInView: true }, 'the end of the column');
  await close(app);
  say(`scrolled a ${CAN_HOLD ? 'half drawn ' : ''}board of 300 tasks: every card was there at once`);

  page = await openHalfDrawn(large);
  await press(page, 'input[placeholder="Search board..."]');
  await write(page, 'To Do card 200');
  await page.waitFor((wanted) => document.querySelector(`[data-task-id="${wanted}"]`)?.getBoundingClientRect().height > 0, large['To Do'].at(-1), { what: 'the last card to be found' });
  assert.deepEqual(await cardIds(page), { 'To Do': [large['To Do'].at(-1)] }, 'the one card that was searched for');
  await page.evaluate(() => document.activeElement.select());
  await page.press(KEYS.Backspace);
  await page.evaluate(() => { window.holding = false; });
  await allCards(page, 300);
  assert.deepEqual(await cardIds(page), large, 'every card in its order');
  await sleep(500);
  const filled = await markup(page);
  await showView(page, 'backlog');
  await gone(page, '[data-task-id]');
  await showView(page, 'board');
  await allCards(page, 300);
  await sleep(500);
  assert.equal(await markup(page), filled, 'a board that filled is the same as one drawn whole');
  await close(app);
  say('found its last card, and let the board fill: the same as a board drawn whole');

  page = await openHalfDrawn(large);
  const [moved, ...left] = large['To Do'];
  // Merge is too far away to be in the window with To Do.
  await dragTo(page, moved, 'Planning');
  await allCards(page, 300);
  assert.deepEqual(await cardIds(page), { ...large, 'To Do': left, Planning: [moved] }, 'every card in its order after the drop');
  await close(app);
  say('dragged a card on it to another column');
  passed = true;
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
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  const used = passed && pictures !== home ? home : passed ? data : path.join(data, 'core');
  // What Windows still holds must not hide why the drive failed.
  try { removeFolder(used); } catch (error) { say(`${used} stays: ${error.message}`); }
  say(`${passed ? 'pictures' : `data: ${data}, pictures`}: ${pictures}`);
}
