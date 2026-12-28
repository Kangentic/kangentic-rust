/**
 * A small client for `WebKitWebDriver`, which drives the port's real window on Linux. It answers to the methods of
 * `Page` in cdp.mjs, so a script that drives the window on Windows drives it there too.
 *
 * The driver starts the program itself, and hands it its own environment. The keys and the mouse it sends go through
 * GTK, as a person's do.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { isInstallBox, isTestBox } from '../port-spec/box.mjs';
import { freePort, sleep } from './cdp.mjs';

/** Longer than any step takes, so only a page that hangs reaches it. */
const ANSWER_TIMEOUT_MS = 120_000;
const DRIVER = 'WebKitWebDriver';

/** What the protocol calls the keys that are no letters. */
const KEYS = {
  Enter: '\uE007', Tab: '\uE004', Escape: '\uE00C', Backspace: '\uE003', Delete: '\uE017', ' ': ' ',
  ArrowLeft: '\uE012', ArrowUp: '\uE013', ArrowRight: '\uE014', ArrowDown: '\uE015', Home: '\uE011', End: '\uE010',
};
/** The bits of cdp.mjs: 1 Alt, 2 Ctrl, 4 Meta, 8 Shift. */
const MODIFIERS = [[1, '\uE00A'], [2, '\uE009'], [4, '\uE03D'], [8, '\uE008']];

/** The steps of one key with what is held beside it. */
export function keySteps({ key, modifiers = 0 }) {
  const held = MODIFIERS.filter(([bit]) => modifiers & bit).map(([, value]) => value);
  const value = KEYS[key] ?? key;
  return [
    ...held.map((one) => ({ type: 'keyDown', value: one })),
    { type: 'keyDown', value },
    { type: 'keyUp', value },
    ...held.toReversed().map((one) => ({ type: 'keyUp', value: one })),
  ];
}

/** The steps of one mouse event of cdp.mjs. */
export function mouseSteps(type, { x, y }) {
  const move = { type: 'pointerMove', duration: 0, origin: 'viewport', x: Math.round(x), y: Math.round(y) };
  if (type === 'mousePressed') return [move, { type: 'pointerDown', button: 0 }];
  if (type === 'mouseReleased') return [move, { type: 'pointerUp', button: 0 }];
  return [move];
}

/** Runs in the page. The answer comes as text, because the driver changes a few kinds of values on their way. */
function answerOf(work) {
  return `const done = arguments[arguments.length - 1];
    Promise.resolve().then(() => (${work})).then(
      (value) => done(JSON.stringify({ value })),
      (error) => done(JSON.stringify({ error: [String(error), error?.stack].filter(Boolean).join('\\n') })),
    );`;
}

class Driver {
  constructor(port) {
    this.address = `http://127.0.0.1:${port}`;
  }

  async ask(method, path, body) {
    const response = await fetch(`${this.address}${path}`, {
      method,
      signal: AbortSignal.timeout(ANSWER_TIMEOUT_MS),
      ...(method === 'POST' ? { body: JSON.stringify(body ?? {}), headers: { 'content-type': 'application/json' } } : {}),
    });
    const { value } = await response.json();
    if (!response.ok) throw new Error(`${path.split('/').slice(3).join('/') || 'session'}: ${value?.error}: ${value?.message}`);
    return value;
  }
}

class WebKitPage {
  constructor(driver, session) {
    this.driver = driver;
    this.session = session;
  }

  ask(method, path, body) {
    return this.driver.ask(method, `/session/${this.session}${path}`, body);
  }

  /** Run a self-contained function in the page and return what it returns or resolves to. */
  async evaluate(pageFunction, argument) {
    const input = argument === undefined ? '' : JSON.stringify(argument);
    const said = JSON.parse(await this.ask('POST', '/execute/async', { script: answerOf(`(${pageFunction})(${input})`), args: [] }));
    if (said.error !== undefined) throw new Error(said.error);
    return said.value;
  }

  /** Poll the page until the function returns something truthy, and return that. */
  async waitFor(pageFunction, argument, { timeoutMs = 15_000, what = 'the page', everyMs = 50 } = {}) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const value = await this.evaluate(pageFunction, argument);
      if (value) return value;
      await sleep(everyMs);
    }
    throw new Error(`waited ${timeoutMs} ms for ${what}`);
  }

  act(source) {
    return this.ask('POST', '/actions', { actions: [source] });
  }

  mouse(type, point) {
    return this.act({ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' }, actions: mouseSteps(type, point) });
  }

  async click(point) {
    await this.mouse('mouseMoved', point);
    await this.mouse('mousePressed', point);
    await this.mouse('mouseReleased', point);
  }

  press(key) {
    return this.act({ type: 'key', id: 'keys', actions: keySteps(key) });
  }

  async type(text) {
    for (const key of text) await this.press({ key });
  }

  /** Text as an input method gives it, for letters no key of the virtual keyboard has. */
  insertText(text) {
    return this.evaluate((given) => document.execCommand('insertText', false, given), text);
  }

  /** The page as a PNG in base64. */
  screenshot() {
    return this.ask('GET', '/screenshot');
  }

  close() {}
}

/**
 * WebKit and Mesa start a thread for each processor of the computer, and the container may use only a few of them. With
 * 32 threads on 6 processors the board came after 10 s, and with 6 threads after 2 s.
 */
function threadsOfTheBox() {
  const limit = '/sys/fs/cgroup/cpu.max';
  const [quota, period] = (fs.existsSync(limit) ? fs.readFileSync(limit, 'utf8') : 'max').trim().split(' ').map(Number);
  const processors = String(Math.floor(quota / period));
  return quota > 0 ? { WTF_numberOfProcessorCores: processors, LP_NUM_THREADS: processors } : {};
}

/** Processes that run this very file. Its core is one of them, and has the word behind the name. */
export function processesOf(executable, isWanted = () => true) {
  return fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).map((name) => {
    try {
      const words = fs.readFileSync(`/proc/${name}/cmdline`, 'utf8').split('\0').filter(Boolean);
      return { pid: Number(name), path: fs.readlinkSync(`/proc/${name}/exe`), words: words.slice(1) };
    } catch {
      // It ended in between, or belongs to somebody else.
      return null;
    }
  }).filter((entry) => entry?.path === executable && isWanted(entry.words));
}

/**
 * Starts the program under the driver and waits for its page. `ended` gives how the window's program ended: the
 * driver keeps the number to itself, so 0 only says that it is gone.
 */
export async function openWebKitWindow({ executable, args = [], env, cwd, log = 'inherit' }) {
  if (!isTestBox() && !isInstallBox()) throw new Error('The window of Linux is driven in the test container only: node scripts/port-box.mjs window');
  const program = fs.realpathSync(executable);
  const port = await freePort();
  const driverProcess = spawn(DRIVER, [`--port=${port}`, '--host=127.0.0.1'], {
    // Tauri lets a driver in only with it.
    env: { ...threadsOfTheBox(), ...env, TAURI_WEBVIEW_AUTOMATION: 'true' }, cwd, stdio: ['ignore', log, log],
  });
  const driver = new Driver(port);
  const before = new Set(processesOf(program).map(({ pid }) => pid));
  const isWindow = (entry) => !before.has(entry.pid) && ['core', 'terminals', 'search-worker', 'embed-worker', 'dictation-worker'].every((word) => entry.words[0] !== word);
  const windows = () => processesOf(program).filter(isWindow);
  const kill = () => {
    for (const { pid } of windows()) process.kill(pid, 'SIGKILL');
    driverProcess.kill();
  };
  try {
    const deadline = Date.now() + 10_000;
    for (;;) {
      const isReady = await driver.ask('GET', '/status').then(() => true, () => false);
      if (isReady) break;
      if (Date.now() > deadline || driverProcess.exitCode !== null) throw new Error(`${DRIVER} does not answer`);
      await sleep(20);
    }
    const spawnedAt = Date.now();
    const { sessionId } = await driver.ask('POST', '/session', {
      capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: program, args } } },
    });
    const page = new WebKitPage(driver, sessionId);
    await page.ask('POST', '/timeouts', { script: ANSWER_TIMEOUT_MS });
    const [root] = windows();
    if (!root) throw new Error('the program ended at once');
    const ended = async () => {
      while (windows().length > 0) await sleep(20);
      driverProcess.kill();
      return 0;
    };
    return { page, pid: root.pid, spawnedAt, ended, kill };
  } catch (error) {
    kill();
    throw error;
  }
}
