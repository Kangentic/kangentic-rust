/**
 * The app's real window for a script that uses it as a person does: it opens, is pressed and typed into, and closes. On
 * Windows its page is reached with the browser's debugging protocol (cdp.mjs), and on Linux, in the test container, with
 * WebKit's driver (webdriver.mjs). `drive-installed.mjs`, `drive-places.mjs` and `drive-starts.mjs` of `crates/app` use it.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import { attachToPage, freePort, sleep } from './cdp.mjs';
import { openWebKitWindow } from './webdriver.mjs';

const LONGEST_START_MS = 60_000;
const LONGEST_END_MS = 15_000;

export const KEYS = {
  Enter: { key: 'Enter', code: 'Enter', keyCode: 13, text: '\r' },
  Escape: { key: 'Escape', code: 'Escape', keyCode: 27 },
};

/** What a program gets to run with data of its own, and to reach no server. */
export const environmentOf = (data) => ({
  ...process.env, KANGENTIC_DATA_DIR: data, KANGENTIC_TELEMETRY: '0', KANGENTIC_ERROR_REPORTING: '0', KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
});

/** The environment of a program on Windows whose page answers on this port. */
export const withDebugging = (env, port) => ({
  ...env,
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
    `--disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --remote-debugging-port=${port}`,
});

/** Ends the core for a script that is over, and says how that went. It throws nothing, which would hide why the script failed. */
export function stopAtTheEnd(program, env) {
  try {
    return execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim();
  } catch (error) {
    process.exitCode = 1;
    return `the core was not stopped: ${error.message}`;
  }
}

async function openWebView2(program, args, env) {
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

/** Opens the window, and waits until its board can be used. It never takes the keyboard from the program in front. */
export async function openWindow({ program, env, args = [] }) {
  const given = ['--unfocused', ...args];
  const opened = process.platform === 'linux'
    ? await openWebKitWindow({ executable: program, args: given, env })
    : await openWebView2(program, given, env);
  const window = new AppWindow(opened);
  try {
    await window.boardIsThere();
  } catch (error) {
    window.kill();
    throw error;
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
    // WebKit closes no window for a script. The cross asks the core, and this is what the core asks.
    await this.page.evaluate(() => { setTimeout(() => (window.chrome?.webview ? window.close() : window.__TAURI__.core.invoke('window_close')), 0); });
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
    return this.page.insertText?.(text) ?? this.page.send('Input.insertText', { text });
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
    const bytes = this.page.screenshot
      ? await this.page.screenshot()
      : (await this.page.send('Page.captureScreenshot', { format: 'png' })).data;
    fs.writeFileSync(file, Buffer.from(bytes, 'base64'));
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
