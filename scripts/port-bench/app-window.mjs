/**
 * The app's real window for a script that uses it as a person does: it opens, is pressed and typed into, and closes. On
 * Windows and in the test container of Linux its page is reached with the browser's debugging protocol (cdp.mjs).
 * `drive-installed.mjs`, `drive-places.mjs` and `drive-starts.mjs` of `crates/app` use it.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { attachToPage, freePort, sleep } from './cdp.mjs';
import { openLinuxWindow } from './linux-window.mjs';
import { DRAWS_COVERED, DRIVEN_PORT } from './programs.mjs';
import { commandLineOf, endProcesses, executableOf, identify, programProcesses, readProcesses } from './system.mjs';
import { firstProject } from './test-project.mjs';

const LONGEST_START_MS = 60_000;
const LONGEST_END_MS = 15_000;
/** The program gives its core 15 s to end, and says so when it did not. */
const LONGEST_STOP_MS = 30_000;

export const KEYS = {
  Enter: { key: 'Enter', code: 'Enter', keyCode: 13, text: '\r' },
  Escape: { key: 'Escape', code: 'Escape', keyCode: 27 },
};

/** What a program gets to run with data of its own, with a project that says whose window it is, and to reach no server. */
export const environmentOf = (data) => ({
  ...process.env, ...firstProject(), KANGENTIC_DATA_DIR: data, KANGENTIC_TELEMETRY: '0', KANGENTIC_ERROR_REPORTING: '0', KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
});

/**
 * The environment of a program on Windows whose page answers on this port. It draws under other windows too, unless `env` has
 * something else for that.
 */
export const withDebugging = (env, port) => ({ [DRAWS_COVERED]: '1', ...env, [DRIVEN_PORT]: String(port) });

/** For `withDebugging`: the page rests where nobody sees it, as in a build for users. */
export const RESTS_UNSEEN = { [DRAWS_COVERED]: '0' };

/** What the script has opened and not ended yet, by its data folder. */
const opened = new Map();
let endsWithTheScript = false;

/** The script can also end by an error in its own last steps, or by a signal. What it opened ends then too. A process that Windows ends by force hears nothing. */
function rememberToEnd(program, env) {
  if (!endsWithTheScript) {
    endsWithTheScript = true;
    process.once('exit', () => {
      for (const one of [...opened.values()]) {
        for (const kill of one.kills) quietly(kill);
        console.log(stopAtTheEnd(one.program, one.env));
      }
    });
    for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGBREAK']) process.once(signal, () => process.exit(1));
  }
  const data = env.KANGENTIC_DATA_DIR;
  if (!opened.has(data)) opened.set(data, { program, env, windows: [], kills: [] });
  return opened.get(data);
}

function quietly(kill) {
  try { kill(); } catch { /* It ended by itself in between. */ }
}

/**
 * The processes that belong to one data folder, with all they started. A build for developers runs its core from a copy inside
 * the folder. Any other core is known by the window that started it, one of `windows`. No other program of the computer is among them.
 */
export function programsOfFolder(processes, { program, data, windows }, { pathOf = executableOf, commandOf = commandLineOf } = {}) {
  const copies = path.join(data, 'core').toLowerCase() + path.sep;
  const name = path.basename(program, '.exe').toLowerCase();
  const isOurs = (entry) => entry.name.toLowerCase().startsWith(name) && (
    pathOf(entry.pid)?.toLowerCase().startsWith(copies)
    || (windows.some((window) => entry.parentPid === window.pid && entry.startedAt >= window.startedAt) && / core [\da-f]+-/.test(commandOf(entry.pid)))
  );
  const found = new Map();
  for (const root of processes.filter(isOurs)) {
    for (const entry of programProcesses(processes, root, { agentHosts: [] }).program) found.set(entry.pid, entry);
  }
  return [...found.values()];
}

/** Gives what is left of a data folder at each call, also of what was there at an earlier one and has lost its core since. */
function watchLeft(program, env) {
  const seen = new Map();
  const key = ({ pid, startedAt }) => `${pid}:${startedAt}`;
  const windows = opened.get(env.KANGENTIC_DATA_DIR)?.windows ?? [];
  return () => {
    const { KANGENTIC_DATA_DIR: folder } = env;
    const processes = readProcesses();
    const data = fs.existsSync(folder) ? fs.realpathSync.native(folder) : folder;
    for (const entry of programsOfFolder(processes, { program, data, windows })) seen.set(key(entry), entry);
    const now = new Set(processes.map(key));
    return [...seen.values()].filter((entry) => now.has(key(entry)));
  };
}

const LONGEST_ANSWER_MS = 5_000;
const pause = (milliseconds) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);

/**
 * Ends the core for a script that is over, and says how that went. It asks first. What is still there after 15 s is ended by its
 * number and the time it started. It throws nothing, which would hide why the script failed, and it waits for nothing that needs
 * the script to go on, so it also works in the last moment of one.
 */
export function stopAtTheEnd(program, env) {
  const said = [];
  try {
    const left = watchLeft(program, env);
    opened.delete(env.KANGENTIC_DATA_DIR);
    try {
      left();
    } catch (error) {
      process.exitCode = 1;
      said.push(`nobody looked for what runs: ${error.message}`);
    }
    try {
      said.push(execFileSync(program, ['stop'], { env, encoding: 'utf8', timeout: LONGEST_STOP_MS }).trim());
    } catch (error) {
      process.exitCode = 1;
      said.push(`the core was not stopped: ${error.message}`);
    }
    const deadline = Date.now() + LONGEST_END_MS;
    while (left().length > 0 && Date.now() < deadline) pause(200);
    // A window that is ended after its core has started another one.
    for (let round = 0; round < 3 && left().length > 0; round += 1) {
      process.exitCode = 1;
      said.push(`ended what was left: ${endProcesses(left()).map(({ name, pid }) => `${name} ${pid}`).join(', ')}`);
      pause(1_000);
    }
  } catch (error) {
    process.exitCode = 1;
    said.push(`nobody looked for what is left: ${error.message}`);
  }
  return said.join('\n');
}

async function openWindowsWindow(program, args, env) {
  const port = await freePort();
  const window = spawn(program, args, { env: withDebugging(env, port), stdio: 'inherit' });
  const ended = new Promise((resolve) => { window.once('exit', resolve); });
  const kill = () => { if (window.exitCode === null) window.kill(); };
  try {
    const page = await attachToPage(port, { timeoutMs: LONGEST_START_MS, isAlive: () => window.exitCode === null });
    return { page, pid: window.pid, port, ended: () => ended, kill };
  } catch (error) {
    kill();
    throw error;
  }
}

/** Whether the core still answers a page that shows no board. */
async function answersOf(window) {
  const said = [];
  for (const name of ['project:getCurrent', 'swimlane:list']) {
    const answer = window.ask(name).then((value) => JSON.stringify(value).slice(0, 200), (error) => `failed, ${error.message}`);
    said.push(`${name}: ${await Promise.race([answer, sleep(LONGEST_ANSWER_MS).then(() => 'no answer')])}`);
  }
  return said.join('; ');
}

/** Opens the window, and waits until its board can be used. It never takes the keyboard from the program in front. */
export async function openWindow({ program, env, args = [] }) {
  const given = ['--unfocused', ...args];
  const own = rememberToEnd(program, env);
  const parts = process.platform === 'linux'
    ? await openLinuxWindow({ executable: program, args: given, env })
    : await openWindowsWindow(program, given, env);
  own.kills.push(parts.kill);
  const root = identify(parts.pid);
  if (root) own.windows.push(root);
  const window = new AppWindow(parts);
  try {
    await window.boardIsThere();
  } catch (error) {
    const shown = await window.page.evaluate(() => ({ address: location.href, state: document.readyState, seen: document.visibilityState, text: document.body?.innerText.slice(0, 400), trouble: document.querySelector('[data-testid="trouble"]')?.innerText }))
      .catch((silent) => silent.message);
    const core = await answersOf(window);
    window.kill();
    throw new Error(`${error.message}. The page: ${JSON.stringify(shown)}. The core: ${core}`, { cause: error });
  }
  return window;
}

/** One window that is open. `page` is the client of its page. */
export class AppWindow {
  constructor({ page, pid, port, ended, kill }) {
    Object.assign(this, { page, pid, port, ended, kill });
  }

  async boardIsThere() {
    const { page } = this;
    await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: LONGEST_START_MS, what: 'the board' });
    // The browser can drop a press that comes before it has drawn the page once.
    await page.waitFor(() => performance.getEntriesByName('first-contentful-paint').length, undefined, { timeoutMs: LONGEST_START_MS, what: 'the first paint' });
    // The first start of a version shows what is new in it, over the board.
    if (await page.evaluate(() => !!document.querySelector('[data-testid="updates-page"]'))) {
      await this.press('[data-testid="app-rail-projects"]');
      await this.gone('[data-testid="updates-page"]');
    }
  }

  /** Closes it as its cross does, and waits until its program has ended. The core stays. */
  async close() {
    // The cross asks the core, and this is what the core asks.
    await this.page.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
    const code = await Promise.race([this.ended(), sleep(LONGEST_END_MS).then(() => 'still there')]);
    this.page.close();
    assert.equal(code, 0, 'the program ends with its window');
  }

  /** Asks the core as the page's own program does. */
  async ask(name, params = {}) {
    return JSON.parse(await this.page.evaluate(
      ([asked, values]) => window.__TAURI__.core.invoke('core_request', { name: asked, params: JSON.stringify(values) }),
      [name, params],
    ));
  }

  /** The middle of an element, once it stands still and nothing lies over it. */
  async placeOf(selector) {
    let before = '';
    return until(selector, async () => {
      const place = await this.page.evaluate((wanted) => {
        const element = document.querySelector(wanted);
        const box = element?.getBoundingClientRect();
        if (!box?.width) return null;
        const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
        const hit = document.elementFromPoint(middle.x, middle.y);
        return hit && (element.contains(hit) || hit.contains(element)) ? middle : null;
      }, selector);
      const now = JSON.stringify(place);
      const isStill = place && now === before;
      before = now;
      return isStill && place;
    }, 40_000);
  }

  async press(selector) {
    await this.page.click(await this.placeOf(selector));
  }

  /** Presses the button with this text inside `selector`. */
  async pressNamed(selector, text) {
    await this.page.waitFor(({ around, name }) => {
      document.querySelector('[data-drive]')?.removeAttribute('data-drive');
      const button = [...document.querySelectorAll(`${around} button`)].find((one) => one.innerText.trim() === name);
      button?.scrollIntoView({ block: 'nearest' });
      button?.setAttribute('data-drive', '');
      return !!button;
    }, { around: selector, name: text }, { what: `the button ${text}` });
    await this.press('[data-drive]');
  }

  write(text) {
    return this.page.send('Input.insertText', { text });
  }

  there(selector) {
    return this.page.waitFor((wanted) => !!document.querySelector(wanted), selector, { what: selector });
  }

  gone(selector) {
    return this.page.waitFor((wanted) => !document.querySelector(wanted), selector, { what: `${selector} to go` });
  }

  /** Opens "New task" in To Do and writes its title. */
  async beginTask(title) {
    await this.press('[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
    await this.page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
    await this.write(title);
  }

  /** Presses Create in it, and gives the id of the new card. */
  async createTask(title) {
    await this.press('[data-testid="new-task-dialog"] button[type="submit"]');
    await this.gone('[data-testid="new-task-dialog"]');
    return this.cardOf(title);
  }

  cardOf(title) {
    return this.page.waitFor(
      (wanted) => [...document.querySelectorAll('[data-task-id]')].find((card) => card.innerText.includes(wanted))?.dataset.taskId,
      title, { what: `the card ${title}` },
    );
  }

  columnOf(taskId) {
    return this.page.evaluate((id) => document.querySelector(`[data-task-id="${id}"]`)?.closest('[data-swimlane-name]')?.dataset.swimlaneName, taskId);
  }

  async dragTo(taskId, column) {
    const from = await this.placeOf(`[data-task-id="${taskId}"]`);
    const to = await this.placeOf(`[data-swimlane-name="${column}"] [data-swimlane-task-list]`);
    await this.page.mouse('mouseMoved', from);
    await this.page.mouse('mousePressed', from, 1);
    for (let step = 1; step <= 12; step += 1) {
      await this.page.mouse('mouseMoved', { x: from.x + ((to.x - from.x) * step) / 12, y: from.y + ((to.y - from.y) * step) / 12 }, 1);
      await sleep(16);
    }
    await this.page.mouse('mouseReleased', to);
    await until(`the card in ${column}`, async () => await this.columnOf(taskId) === column
      && this.page.evaluate(() => !document.querySelector('.drag-overlay')));
  }

  async picture(file) {
    const { data } = await this.page.send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(file, Buffer.from(data, 'base64'));
  }
}

/** Asks again until there is an answer. What the last question threw is named when none comes. */
export async function until(what, find, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      const found = await find();
      if (found) return found;
      last = undefined;
    } catch (error) {
      last = error;
    }
    await sleep(50);
  }
  throw new Error(`waited for ${what}`, { cause: last });
}
