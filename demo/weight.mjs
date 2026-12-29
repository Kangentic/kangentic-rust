/**
 * What the web demo costs the page that shows it, for one build or several side by side:
 *
 *   node demo/weight.mjs --dist=electron=dist/demo-original,rust=dist/demo [--runs=3]
 *
 * The files are sent as the site's host sends them (`demo/static-server.mjs`, `asHost`), and the page around the frames
 * lies on another site than they do, as kangentic.com does. So the browser gives the frames a process of their own.
 *
 *   download        every byte sent before the frame says that it is ready, packed as the host packs it
 *   first frame     from opening the page until the frame is ready, on this computer and over a line of 20 Mbit/s
 *   eight frames    until the last of eight is ready
 *   memory          what the frames' process holds after a collection: its own private memory, and in it the JavaScript
 *                   heap and the program's memory
 *   stutter         the longest time the page around the frames went without drawing, from opening until 5 s after ready
 *
 * `demo/heap.mjs` reads the JavaScript heap alone, the number the site's figures were budgeted by before.
 */
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { startDemoServer } from './static-server.mjs';
import { HOST_VIEWPORT, framesPageHtml } from './heap.mjs';
import { argValue, numberArg, parseBuildEntries } from './measure-args.mjs';
import { isEntrypoint } from '../scripts/lib/is-entrypoint.mjs';

const require = createRequire(import.meta.url);
const { chromium } = require('@playwright/test');
const demoDir = path.dirname(fileURLToPath(import.meta.url));

/** A home line that is not fast: the speed a visitor of the docs may well have. */
export const SLOW_LINE = { megabitsPerSecond: 20, latencyMs: 40 };
const READY_TIMEOUT_MS = 180_000;
const AFTER_READY_MS = 5000;
const MB = 1024 * 1024;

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
 * @param {{ distDir: string; scene?: string; mode?: 'still' | 'loop'; count: number; line?: { megabitsPerSecond: number; latencyMs: number } }} what
 * @returns {Promise<{ downloadBytes: number; files: Array<{ file: string; bytes: number }>; readyMs: number; memoryMb: number; jsHeapMb: number; programMb: number; longestGapMs: number }>}
 */
export async function measureWeight({ distDir, scene = 'board', mode = 'still', count, line }) {
  const server = await startDemoServer({ distDir, port: 0, asHost: line ?? {} });
  // The frames' files are asked for once ahead, so that packing them is not in the time.
  const browser = await chromium.launch({ headless: true, args: ['--js-flags=--expose-gc', '--site-per-process'] });
  try {
    const packing = await browser.newContext();
    const packingPage = await packing.newPage();
    if (!line) {
      await packingPage.goto(`${server.url}?view=${scene}&embed=1&${mode}=1`);
      await packingPage.waitForSelector('html[data-demo-ready="1"]', { state: 'attached', timeout: READY_TIMEOUT_MS });
    }
    await packing.close();
    const pidsBefore = new Set(await rendererPids(browser));
    server.sent.length = 0;

    const context = await browser.newContext({ viewport: HOST_VIEWPORT });
    await context.addInitScript(noteProgramMemory);
    await context.addInitScript(noteStutter);
    const page = await context.newPage();
    // `localhost` and `127.0.0.1` are two sites to a browser.
    server.routes['/around.html'] = { body: framesPageHtml(server.url, { scene, mode, count }) };
    const started = performance.now();
    await page.goto(`http://localhost:${server.port}/around.html`, { waitUntil: 'commit' });
    await page.waitForFunction((wanted) => window.__ready >= wanted || window.__errors.length > 0, count, { timeout: READY_TIMEOUT_MS, polling: 50 });
    const readyMs = Math.round(performance.now() - started);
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
    await context.close();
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
    await browser.close();
    await server.close();
  }
}

function median(values) {
  const sorted = [...values].sort((first, second) => first - second);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

async function main() {
  const builds = parseBuildEntries(argValue(process.argv, 'dist'), path.resolve(demoDir, '..', 'dist', 'demo'), (dir) => path.basename(dir));
  const runs = numberArg(process.argv, 'runs', { fallback: 3, min: 1, integer: true });
  const cases = [
    { name: 'one', count: 1 },
    { name: 'slow', count: 1, line: SLOW_LINE },
    { name: 'eight', count: 8 },
    { name: 'loop', count: 1, mode: /** @type {const} */ ('loop') },
  ];
  /** @type {Map<string, Awaited<ReturnType<typeof measureWeight>>[]>} */
  const reads = new Map();
  for (let run = 1; run <= runs; run++) {
    for (const { name, ...what } of cases) {
      for (const build of builds) {
        const read = await measureWeight({ distDir: build.dir, ...what });
        const key = `${build.label}/${name}`;
        reads.set(key, [...(reads.get(key) ?? []), read]);
        console.error(`run ${run}/${runs} ${key.padEnd(24)} ready ${read.readyMs} ms, ${(read.downloadBytes / 1024).toFixed(0)} KB, ${read.memoryMb.toFixed(0)} MB (${read.jsHeapMb.toFixed(1)} JavaScript, ${read.programMb.toFixed(1)} program), gap ${read.longestGapMs} ms`);
      }
    }
  }
  const of = (build, name, field) => median(reads.get(`${build.label}/${name}`).map((read) => read[field]));
  const rows = [
    ['Download before the first picture, gzip', (build) => `${(of(build, 'one', 'downloadBytes') / 1024).toFixed(0)} KB`],
    ['First frame ready', (build) => `${of(build, 'one', 'readyMs')} ms`],
    [`First frame ready over ${SLOW_LINE.megabitsPerSecond} Mbit/s`, (build) => `${of(build, 'slow', 'readyMs')} ms`],
    ['Eight frames ready', (build) => `${of(build, 'eight', 'readyMs')} ms`],
    ['Memory of the first frame', (build) => `${of(build, 'one', 'memoryMb').toFixed(0)} MB`],
    ['Memory of each further frame', (build) => `${((of(build, 'eight', 'memoryMb') - of(build, 'one', 'memoryMb')) / 7).toFixed(0)} MB`],
    ['of the first frame: JavaScript heap + program', (build) => `${of(build, 'one', 'jsHeapMb').toFixed(1)} + ${of(build, 'one', 'programMb').toFixed(1)} MB`],
    ['Longest gap of the page around one frame', (build) => `${of(build, 'one', 'longestGapMs')} ms`],
    ['Longest gap of the page around eight frames', (build) => `${of(build, 'eight', 'longestGapMs')} ms`],
    ['Longest gap of the page around a moving frame', (build) => `${of(build, 'loop', 'longestGapMs')} ms`],
  ];
  console.log(`| Board scene, median of ${runs} | ${builds.map((build) => build.label).join(' | ')} |`);
  console.log(`|---|${builds.map(() => '---').join('|')}|`);
  for (const [name, cell] of rows) console.log(`| ${name} | ${builds.map(cell).join(' | ')} |`);
}

if (isEntrypoint(import.meta.url)) {
  main().catch((error) => {
    console.error(error);
    process.exit(1);
  });
}
