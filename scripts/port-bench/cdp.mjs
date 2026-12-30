/**
 * A small client for the browser debugging protocol. Electron, a packaged Electron app and a Tauri
 * window (WebView2) all answer it, so one driver measures them the same way.
 */
import net from 'node:net';
import WebSocket from 'ws';
import { isListening } from './system.mjs';

const POLL_MS = 5;
const CONNECT_TIMEOUT_MS = 10_000;
/** Longer than any step takes, so only a page that hangs reaches it. */
const ANSWER_TIMEOUT_MS = 120_000;

export const sleep = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

/** A port nothing listens on. */
export function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** Where the port has its own page. */
export const PORT_PAGE = 'http://tauri.localhost/';

/** The page of the program's window. In the port a browser pane is a page of the same browser. */
export function pageOfProgram(targets) {
  const pages = targets.filter((target) => target.type === 'page' && !target.url.startsWith('devtools:'));
  return pages.find((target) => target.url.startsWith(PORT_PAGE)) ?? pages[0] ?? null;
}

async function findPage(port, choose) {
  // Node 24.15 can end without a word (0xC0000409, a damaged stack in uv_tcp_connect) when it connects to a port again
  // and again before anybody listens. So Windows is asked first.
  if (process.platform === 'win32' && !isListening(port)) return null;
  try {
    const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(2000) });
    const targets = await response.json();
    return choose(targets);
  } catch {
    // Nothing listens yet.
    return null;
  }
}

/**
 * Wait for the program's page and connect to it. `isAlive` ends the wait when the program is gone. `choose` picks another
 * page from the list.
 */
export async function attachToPage(port, { timeoutMs, isAlive, everyMs = POLL_MS, choose = pageOfProgram }) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (!isAlive()) throw new Error('the program ended before it showed a page');
    const target = await findPage(port, choose);
    if (target) return Page.connect(target.webSocketDebuggerUrl);
    await sleep(everyMs);
  }
  throw new Error(`no page answered on port ${port} within ${timeoutMs} ms`);
}

class Page {
  static async connect(url) {
    const socket = new WebSocket(url, { perMessageDeflate: false, maxPayload: 256 * 1024 * 1024, handshakeTimeout: CONNECT_TIMEOUT_MS });
    await new Promise((resolve, reject) => {
      socket.once('open', resolve);
      socket.once('error', reject);
    });
    return new Page(socket);
  }

  constructor(socket) {
    this.socket = socket;
    this.nextId = 1;
    this.waiting = new Map();
    socket.on('message', (data) => {
      const message = JSON.parse(data.toString());
      const waiter = this.waiting.get(message.id);
      if (!waiter) return;
      this.waiting.delete(message.id);
      if (message.error) waiter.reject(new Error(`${waiter.method}: ${message.error.message}`));
      else waiter.resolve(message.result);
    });
    const dropAll = () => {
      for (const waiter of this.waiting.values()) waiter.reject(new Error(`${waiter.method}: the page is gone`));
      this.waiting.clear();
    };
    socket.on('close', dropAll);
    socket.on('error', dropAll);
  }

  send(method, params = {}) {
    if (this.socket.readyState !== WebSocket.OPEN) return Promise.reject(new Error(`${method}: the page is gone`));
    const id = this.nextId;
    this.nextId += 1;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        reject(new Error(`${method}: no answer within ${ANSWER_TIMEOUT_MS} ms`));
      }, ANSWER_TIMEOUT_MS);
      this.waiting.set(id, {
        method,
        resolve: (value) => { clearTimeout(timer); resolve(value); },
        reject: (error) => { clearTimeout(timer); reject(error); },
      });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }

  /** Run a self-contained function in the page and return what it returns or resolves to. */
  async evaluate(pageFunction, argument) {
    const input = argument === undefined ? '' : JSON.stringify(argument);
    const { result, exceptionDetails } = await this.send('Runtime.evaluate', {
      expression: `(${pageFunction})(${input})`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }

  /** Run a function that waits in the page. It starts over when the page is replaced while the program starts. */
  async evaluateWhenReady(pageFunction, argument, timeoutMs = 60_000) {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      try {
        const value = await this.evaluate(pageFunction, argument);
        if (value) return value;
      } catch (error) {
        if (Date.now() > deadline || this.socket.readyState !== WebSocket.OPEN) throw error;
      }
      if (Date.now() > deadline) throw new Error(`the page was not ready within ${timeoutMs} ms`);
      await sleep(10);
    }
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

  mouse(type, point, buttons = 0) {
    return this.send('Input.dispatchMouseEvent', {
      type,
      x: point.x,
      y: point.y,
      button: type === 'mouseMoved' && buttons === 0 ? 'none' : 'left',
      buttons,
      clickCount: type === 'mouseMoved' ? 0 : 1,
    });
  }

  async click(point) {
    await this.mouse('mouseMoved', point);
    await this.mouse('mousePressed', point, 1);
    await this.mouse('mouseReleased', point);
  }

  /** Press a key. `modifiers` is the protocol's bit field: 1 Alt, 2 Ctrl, 4 Meta, 8 Shift. */
  async press({ key, code, keyCode, text, modifiers = 0 }) {
    const event = { key, code, windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode, modifiers };
    await this.send('Input.dispatchKeyEvent', { ...event, type: text ? 'keyDown' : 'rawKeyDown', text });
    await this.send('Input.dispatchKeyEvent', { ...event, type: 'keyUp' });
  }

  async type(text) {
    for (const letter of text) {
      const upper = letter.toUpperCase();
      await this.press({ key: letter, code: `Key${upper}`, keyCode: upper.charCodeAt(0), text: letter });
    }
  }

  close() {
    this.socket.close();
  }
}
