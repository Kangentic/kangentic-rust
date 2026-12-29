/**
 * How `demo/weight.mjs` and the budget test (tests/demo/heap-budget.spec.ts) measure what frames of the web demo cost the
 * page that shows them. It lies apart, because the test runner loads no file that uses `import.meta`.
 */
import fs from 'node:fs';
import net from 'node:net';
import { spawnSync } from 'node:child_process';
import { chromium } from '@playwright/test';
import { startDemoServer } from './static-server.mjs';
import { HOST_VIEWPORT, framesPageHtml } from './heap.mjs';

/** A home line that is not fast: the speed a visitor of the docs may well have. */
export const SLOW_LINE = { megabitsPerSecond: 20, latencyMs: 40 };
const READY_TIMEOUT_MS = 60_000;
const AFTER_READY_MS = 5000;
const MB = 1024 * 1024;
/** Two in a row, each 508 pixels with its gap. */
const viewportFor = (count) => ({ ...HOST_VIEWPORT, height: Math.max(HOST_VIEWPORT.height, Math.ceil(count / 2) * 508) });

/**
 * Chromium with the profile it was started with, an empty one. A context that a test makes is a private window: it
 * keeps files in memory only, and none as large as the program. A visitor's browser keeps it, on the disk.
 */
async function launchAsVisitor() {
  const port = await freePort();
  const args = ['--js-flags=--expose-gc', '--site-per-process', `--remote-debugging-port=${port}`];
  const launched = await chromium.launch({ channel: 'chromium', headless: true, args });
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  return { browser, context: browser.contexts()[0], close: () => launched.close() };
}

/**
 * The one of `scripts/port-bench/cdp.mjs` cannot be taken: that file loads one with `import.meta`.
 *
 * @returns {Promise<number>}
 */
function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer().on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close(() => resolve(typeof address === 'object' && address ? address.port : 0));
    });
  });
}

/** Runs in each frame before its scripts: keeps the program's memory where a measurement can find it. */
function noteProgramMemory() {
  const note = (result) => {
    const exports = (result.instance ?? result).exports;
    for (const value of Object.values(exports)) if (value instanceof WebAssembly.Memory) globalThis.__programMemory = value;
    return result;
  };
  for (const name of ['instantiate', 'instantiateStreaming']) {
    const original = WebAssembly[name];
    WebAssembly[name] = (...given) => original(...given).then(note);
  }
}

/** Runs in the page around the frames: the longest time between two of its pictures. */
function noteStutter() {
  if (window !== window.top) return;
  let last = performance.now();
  window.__longestGapMs = 0;
  const draw = () => {
    const now = performance.now();
    window.__longestGapMs = Math.max(window.__longestGapMs, now - last);
    last = now;
    requestAnimationFrame(draw);
  };
  requestAnimationFrame(draw);
}

/** The private memory of a process in bytes, as its system counts it. */
function privateBytes(pid) {
  if (process.platform === 'win32') {
    const { stdout } = spawnSync('powershell', ['-NoProfile', '-Command', `(Get-Process -Id ${pid}).PrivateMemorySize64`], { encoding: 'utf8', windowsHide: true });
    return Number(stdout.trim());
  }
  if (process.platform === 'linux') {
    const anonymous = /RssAnon:\s+(\d+) kB/.exec(fs.readFileSync(`/proc/${pid}/status`, 'utf8'));
    return anonymous ? Number(anonymous[1]) * 1024 : Number.NaN;
  }
  const { stdout } = spawnSync('ps', ['-o', 'rss=', '-p', String(pid)], { encoding: 'utf8' });
  return Number(stdout.trim()) * 1024;
}

async function rendererPids(browser) {
  const session = await browser.newBrowserCDPSession();
  const { processInfo } = await session.send('SystemInfo.getProcessInfo');
  await session.detach();
  return processInfo.filter((entry) => entry.type === 'renderer').map((entry) => entry.id);
}

/**
 * Opens a page with `count` frames of a scene in a browser of its own, which has nothing kept from before.
 *
 * @param {{ distDir: string; scene?: string; mode?: 'still' | 'loop'; count: number; line?: { megabitsPerSecond: number; latencyMs: number }; isSecondPage?: boolean }} what
 * @returns {Promise<{ downloadBytes: number; files: Array<{ file: string; bytes: number }>; readyMs: number; memoryMb: number; jsHeapMb: number; programMb: number; longestGapMs: number }>}
 */
export async function measureWeight({ distDir, scene = 'board', mode = 'still', count, line, isSecondPage = false }) {
  const server = await startDemoServer({ distDir, port: 0, asHost: line ?? {} });
  // The frames' files are asked for once ahead, so that packing them is not in the time.
  const { browser, context, close } = await launchAsVisitor();
  try {
    const packing = await browser.newContext();
    const packingPage = await packing.newPage();
    await packingPage.goto(`${server.url}?view=${scene}&embed=1&${mode}=1`);
    await packingPage.waitForSelector('html[data-demo-ready="1"]', { state: 'attached', timeout: READY_TIMEOUT_MS });
    await packing.close();
    const pidsBefore = new Set(await rendererPids(browser));
    server.sent.length = 0;

    // All frames are in view. The browser draws no frame of another site that is not, so that one is never ready.
    await context.addInitScript(noteProgramMemory);
    await context.addInitScript(noteStutter);
    const page = await context.newPage();
    await page.setViewportSize(viewportFor(count));
    // `localhost` and `127.0.0.1` are two sites to a browser.
    server.routes['/around.html'] = { body: framesPageHtml(server.url, { scene, mode, count }) };
    const open = async () => {
      const started = performance.now();
      await page.goto(`http://localhost:${server.port}/around.html`, { waitUntil: 'commit' });
      await page.waitForFunction((wanted) => window.__ready >= wanted || window.__errors.length > 0, count, { timeout: READY_TIMEOUT_MS, polling: 50 });
      return Math.round(performance.now() - started);
    };
    if (isSecondPage) {
      await open();
      await new Promise((resolve) => setTimeout(resolve, AFTER_READY_MS));
      await page.goto('about:blank');
      server.sent.length = 0;
    }
    const readyMs = await open();
    const errors = await page.evaluate(() => window.__errors);
    if (errors.length > 0) throw new Error(`a ${scene} frame did not open: ${errors.join('; ')}`);
    const files = server.sent.map((entry) => ({ ...entry }));

    await new Promise((resolve) => setTimeout(resolve, AFTER_READY_MS));
    const longestGapMs = Math.round(await page.evaluate(() => window.__longestGapMs));
    const frames = page.frames().filter((frame) => frame.parentFrame() === page.mainFrame());
    // One collection is for all frames, as they share a process.
    await frames[0].evaluate(() => { globalThis.gc(); globalThis.gc(); });
    const programBytes = await Promise.all(frames.map((frame) => frame.evaluate(() => globalThis.__programMemory?.buffer.byteLength ?? 0)));
    const jsHeap = await frames[0].evaluate(() => performance.memory.usedJSHeapSize);
    await new Promise((resolve) => setTimeout(resolve, 800));
    const opened = (await rendererPids(browser)).filter((pid) => !pidsBefore.has(pid));
    // The frames' process is the one that holds more than the empty page around them.
    const memoryMb = Math.max(...opened.map(privateBytes)) / MB;
    return {
      downloadBytes: files.reduce((sum, entry) => sum + entry.bytes, 0),
      files,
      readyMs,
      memoryMb,
      jsHeapMb: jsHeap / MB,
      programMb: programBytes.reduce((sum, bytes) => sum + bytes, 0) / MB,
      longestGapMs,
    };
  } finally {
    await close();
    await server.close();
  }
}
