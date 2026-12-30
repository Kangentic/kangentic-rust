/**
 * What board-both.mjs --look opens in both windows and compares: every box, line of text and computed style, by
 * `scripts/port-trials/board-layout.js`, and a picture.
 *
 * Both apps start on one home with the same cards, whose times are long ago, so nothing on the screen moves with the clock.
 * A step finds its place by test id and never by its text, so it works in each language.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { sleep } from '../../port-bench/cdp.mjs';

const LAYOUT = fs.readFileSync(new URL('../board-layout.js', import.meta.url), 'utf8');
const NEW = '[data-testid="new-task-dialog"]';
const TASK = '[data-testid="task-detail-dialog"]';
const FINISHED = '[data-testid="completed-tasks-dialog"]';
const lane = (name) => `[data-swimlane-name="${name}"]`;

/** Theme, language and size of each pass. The theme `dark` is the one called night. */
export const PASSES = {
  night: { theme: 'dark', language: 'en', size: { width: 1600, height: 1000 } },
  light: { theme: 'light', language: 'en', size: { width: 1600, height: 1000 } },
  'night-small': { theme: 'dark', language: 'en', size: { width: 964, height: 600 } },
  'light-small': { theme: 'light', language: 'en', size: { width: 964, height: 600 } },
  german: { theme: 'dark', language: 'de', size: { width: 964, height: 600 } },
  japanese: { theme: 'dark', language: 'ja', size: { width: 964, height: 600 } },
};

/** Makes the cards, through the bridge of the original. */
export async function fillBoard(page) {
  await page.evaluate(async () => {
    const bridge = window.electronAPI;
    const lanes = Object.fromEntries((await bridge.swimlanes.list()).map((one) => [one.name, one.id]));
    const make = (title, more = {}) => bridge.tasks.create({ title, description: '', swimlane_id: lanes['To Do'], useWorktree: false, ...more });
    await make('Plain');
    await make('With a description, a priority and labels', { description: 'A first line of a description.\n\n- and a list\n- of two', priority: 3, labels: ['bug', 'two words'] });
    await make('A title that is so long that it has to go over more than one line of a card, and then some more of it', { priority: 1 });
    for (const [title, column] of [['In Executing', 'Executing'], ['In Code Review', 'Code Review'], ['Finished 1', 'Done'], ['Finished 2', 'Done'], ['Finished 3', 'Done']]) {
      const task = await make(title, { labels: column === 'Done' ? ['bug'] : [] });
      await bridge.tasks.move({ taskId: task.id, targetSwimlaneId: lanes[column] });
    }
    await bridge.backlog.create({ title: 'An item', description: 'Its description', priority: 4, labels: ['bug'] });
    await bridge.backlog.create({ title: 'Another item' });
  });
}

/** Sets the times of the cards to January 2026, a minute apart. */
export function ageCards(data) {
  for (const name of fs.readdirSync(path.join(data, 'projects')).filter((one) => one.endsWith('.db'))) {
    const database = new DatabaseSync(path.join(data, 'projects', name));
    try {
      for (const { name: table } of database.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('tasks', 'backlog_tasks', 'task_moves')").all()) {
        for (const { name: column } of database.prepare(`PRAGMA table_info("${table}")`).all()) {
          if (!column.endsWith('_at')) continue;
          database.exec(`UPDATE "${table}" SET "${column}" = strftime('2026-01-05T10:%M:00.000Z', rowid * 60, 'unixepoch') WHERE "${column}" IS NOT NULL`);
        }
      }
    } finally {
      database.close();
    }
  }
}

const hover = (selector) => async (hand) => { await hand.pointAt(selector); await sleep(900); };
const away = async (hand) => { await hand.page.mouse('mouseMoved', { x: 3, y: 3 }); await sleep(300); };
const open = (selector, wait = 500) => async (hand) => { await hand.press(selector); await sleep(wait); };
/** Whether the page shows it decides, since Escape closes some of them and others not. */
const make = async (hand, selector, button, isThere) => { if (await hand.has(selector) !== isThere) await open(button)(hand); };
const LABEL = '[data-testid="filter-label"]';
const FILTER = '[data-testid="board-filter-btn"]';
const escape = async (hand) => { await hand.key('Escape'); await sleep(350); };
const ENGLISH = true;

/** The name, what is done, and whether only English can find it. */
export const LOOKS = [
  ['board', away],
  ['tip of a priority', hover(`${lane('To Do')} [data-testid="priority-meter"]`)],
  ['tip of the Column Manager', hover('[data-testid="column-manager-button"]')],
  ['a card with the keyboard', async (hand) => { await away(hand); await hand.tabTo('Plain'); await sleep(300); }, ENGLISH],
  ["a card's menu", async (hand) => { await hand.menuOf('Plain'); await sleep(300); }],
  ['the first entry by key', async (hand) => { await hand.key('ArrowDown'); await sleep(200); }],
  ['a notice', async (hand) => { await hand.press('[data-testid="context-copy-task-id"]'); await hand.there('[data-testid="toast"]'); await sleep(500); }],
  ["a finished card's menu", async (hand) => { await hand.gone('[data-testid="toast"]', 15_000); await hand.pressRight(`${lane('Done')} [data-task-id]`); await sleep(400); }],
  ["a column's menu", async (hand) => { await escape(hand); await open(`${lane('Merge')} [data-testid="column-menu-btn"]`)(hand); }],
  ['a collapsed column', open('[data-testid="column-menu-collapse"]', 800)],
  ['the filter', open('[data-testid="board-filter-btn"]')],
  ['a filter set', async (hand) => { await open(LABEL)(hand); await make(hand, LABEL, FILTER, false); }],
  ['a search that finds nothing', async (hand) => {
    await make(hand, LABEL, FILTER, true);
    await open(LABEL)(hand);
    await make(hand, LABEL, FILTER, false);
    await hand.press('[data-testid="board-search"]'); await hand.write('zebra'); await sleep(500); }],
  ['the priorities', async (hand) => { await hand.press('[data-testid="board-search-clear"]'); await hand.press('[data-testid="manage-priorities-btn"]'); await sleep(500); }],
  ['the labels', async (hand) => { await escape(hand); await hand.press('[data-testid="manage-labels-btn"]'); await sleep(500); }],
  ['a card held', async (hand) => {
    await escape(hand);
    if ((await hand.page.evaluate(() => document.querySelector('[data-testid="board-search"]').value)) !== '') await hand.press('[data-testid="board-search-clear"]');
    await hand.drag('In Executing', `${lane('Code Review')} [data-swimlane-task-list]`, { letGo: false });
    await sleep(600);
  }],
  ['New Task', async (hand) => {
    await hand.key('Escape');
    await sleep(500);
    await hand.page.mouse('mouseReleased', { x: 3, y: 3 });
    await hand.press(`${lane('To Do')} [data-testid="swimlane-add-task"]`);
    await hand.there(NEW);
    await sleep(700);
  }],
  ['its priorities', open('[data-testid="task-priority"]')],
  ['its branches', async (hand) => { await escape(hand); await open(`${NEW} [data-testid="branch-picker-chip"]`, 900)(hand); }],
  ['a name for the branch that Git refuses', async (hand) => { await escape(hand); await hand.replace('[data-testid="custom-branch-name-input"]', 'bad..name'); await sleep(600); }],
  ['a description over its limit', async (hand) => { await hand.press(`${NEW} [data-testid="task-description"]`); await hand.write('x'.repeat(40_000)); await sleep(700); }],
  ['the question before it is thrown away', async (hand) => { await hand.key('Escape'); await sleep(600); }],
  ["a task's window", async (hand) => {
    await hand.page.evaluate(() => [...[...document.querySelectorAll('[data-base-dialog]')].at(-1).querySelectorAll('button')].at(-1).click());
    await hand.gone(NEW);
    await hand.openTask('With a description, a priority and labels');
    await sleep(700);
  }],
  ['the finished tasks', async (hand) => { await hand.closeTask(); await hand.press('[data-testid="expand-completed-btn"]'); await hand.there(FINISHED); await sleep(700); }],
  ['where to restore one', async (hand) => { await hand.press(`${FINISHED} [data-testid="restore-task-btn"]`); await sleep(500); }],
  ['the question before one is deleted', async (hand) => { await escape(hand); if (!(await hand.has(FINISHED))) await hand.press('[data-testid="expand-completed-btn"]'); await hand.press(`${FINISHED} [data-testid="delete-task-btn"]`); await sleep(600); }],
  ['some chosen', async (hand) => { await escape(hand); await make(hand, FINISHED, '[data-testid="expand-completed-btn"]', true); await hand.press('[data-testid="select-all-checkbox"]'); await sleep(400); }],
  ['no finished task found', async (hand) => { await hand.press('[data-testid="completed-tasks-search"]'); await hand.write('zebra'); await sleep(500); }],
  ['the backlog', async (hand) => {
    for (let turn = 0; turn < 4 && await hand.has(FINISHED); turn += 1) await escape(hand);
    await open('[data-testid="view-toggle-backlog"]', 900)(hand);
  }],
  ['an empty project', async (hand) => {
    await open('[data-testid="view-toggle-board"]')(hand);
    await hand.key('Ctrl+Backquote');
    await sleep(2000);
    await away(hand);
  }],
  ['an empty backlog', async (hand) => { await open('[data-testid="view-toggle-backlog"]', 900)(hand); await away(hand); }],
];

/** Writes down the look of the page, one file for each part that stands in the body. The inside of `without` is left out, also in the picture. */
export async function takeLook(page, file, without = null) {
  const count = await page.evaluate(async () => {
    // Endless ones, as a spinner's, never end.
    const moving = () => document.getAnimations().some((one) => one.playState === 'running' && one.effect?.getComputedTiming().iterations !== Infinity);
    for (let turn = 0; turn < 40 && moving(); turn += 1) await new Promise((done) => { setTimeout(done, 50); });
    // The original started from its build says Electron's version as its own.
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) if (/^v\d+\.\d+\.\d+$/.test(walker.currentNode.data)) walker.currentNode.data = 'v0.0.0';
    // How long ago an artifact was saved, which moves with the clock.
    for (const place of document.querySelectorAll(['card', 'version'].map((one) => `[data-testid="artifact-${one}-age"]`).concat('[data-testid="artifact-timeline-card"]').join())) {
      const words = document.createTreeWalker(place, NodeFilter.SHOW_TEXT);
      while (words.nextNode()) if (!/^v\d+$/.test(words.currentNode.data)) words.currentNode.data = 'some time ago';
    }
    // Monaco keeps an empty place for a screen reader in the body, and the port has no Monaco.
    const parts = [...document.body.children].filter((one) => !/^(SCRIPT|STYLE|TEMPLATE)$/.test(one.tagName) && one.querySelectorAll('*').length > 0 && !one.matches('.monaco-aria-container'));
    parts.forEach((one, at) => { one.dataset.look = String(at); });
    return parts.length;
  });
  for (let part = 0; part < count; part += 1) {
    await page.send('Runtime.evaluate', { expression: `window.layoutRoot = '[data-look="${part}"]'; window.layoutWithout = ${JSON.stringify(without)};` });
    const { result, exceptionDetails } = await page.send('Runtime.evaluate', { expression: LAYOUT, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    fs.writeFileSync(`${file}.${part}.json`, result.value);
  }
  if (without) {
    await page.evaluate((selector) => {
      const style = document.head.appendChild(document.createElement('style'));
      style.id = 'look-without';
      style.textContent = `${selector} * { visibility: hidden !important; }`;
    }, without);
  }
  const { data } = await page.send('Page.captureScreenshot', { format: 'png' });
  fs.writeFileSync(`${file}.png`, Buffer.from(data, 'base64'));
  await page.evaluate(() => {
    document.getElementById('look-without')?.remove();
    for (const one of document.querySelectorAll('[data-look]')) delete one.dataset.look;
  });
}

/** What only one of the two browsers' versions has. The port's is the newer one, and Electron adds the first. */
const ONE_BROWSERS = ['-electron-corner-smoothing', 'position-visibility', 'text-decoration-inset'];
/** The line that counts a notice down stands where its clock is. */
const COUNTDOWN = 'h-full w-full origin-left bg-accent';

/** A layout without what the browsers name differently and what moves with the clock. */
function comparable(from, to) {
  const layout = JSON.parse(fs.readFileSync(from, 'utf8'));
  for (const { style, ...element } of [{ style: layout.body }, ...layout.elements]) {
    if (!style) continue;
    for (const name of ONE_BROWSERS) delete style[name];
    for (const [name, value] of Object.entries(style)) if (/^flow-(start|end)$/.test(value)) style[name] = value.replace('flow', 'flex');
    if (element.class === COUNTDOWN) { delete style.transform; element.box.fill(0); }
  }
  fs.writeFileSync(to, JSON.stringify(layout));
  return to;
}

/** Names what differs in one pass. `look` is the program of `crates/renderer/kit/examples/look.rs`. */
export function compareLooks(look, folder) {
  const lines = [];
  let equal = 0;
  const files = fs.readdirSync(folder);
  const steps = [...new Set(files.map((file) => file.split('.')[0]))].sort();
  const ask = (...names) => {
    try {
      execFileSync(look, names.map((name) => path.join(folder, name)), { encoding: 'utf8' });
      return [];
    } catch (error) {
      return (error.stdout || error.message).trim().split('\n').filter((line) => !line.startsWith('elements:')).map((line) => line.slice(0, 400));
    }
  };
  for (const step of steps) {
    const parts = (app) => files.filter((file) => file.startsWith(`${step}.${app}.`) && file.endsWith('.json')).sort();
    const [original, port] = [parts('original'), parts('port')];
    const found = original.length === port.length ? [] : [`${original.length} and ${port.length} parts in the body`];
    const plain = (file) => path.relative(folder, comparable(path.join(folder, file), path.join(folder, '..', `${file.split('.')[1]}.json`)));
    original.slice(0, port.length).forEach((file, at) => found.push(...ask(plain(file), plain(port[at]))));
    const pictures = [`${step}.original.png`, `${step}.port.png`];
    const seen = pictures.every((file) => files.includes(file)) ? ask(...pictures, `${step}.apart.png`) : ['one of the two has no picture'];
    if (found.length === 0 && seen.length === 0) equal += 1;
    else lines.push(`== ${path.basename(folder)}, ${step}`, ...[...found, ...seen].map((line) => `   ${line}`));
  }
  lines.push(`${path.basename(folder)}: ${equal} of ${steps.length} looks are equal`);
  return lines;
}
