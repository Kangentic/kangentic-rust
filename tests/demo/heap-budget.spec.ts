/**
 * What one frame of the web demo costs a visitor stays inside a budget: what it downloads, and what it holds in memory.
 *
 * kangentic.com budgets every figure and landing stage by the JS heap a page holds after a forced
 * GC (`performance.memory.usedJSHeapSize`), and caps figures per page by it. Nothing in this repo
 * watched that number, so a change could double it with every test green. This spec boots one board
 * frame on a host page, the way the site embeds it, reads the heap through demo/heap.mjs (the same
 * read `node demo/measure.mjs --heap` reports), and fails past a stated budget. The program's own memory lies outside
 * of that heap, so `demo/weight-read.mjs` reads it, together with every byte sent before the frame is ready.
 *
 * Playwright's headless Chromium has WebGL, as a visitor's browser does, so the frame's terminal
 * draws through the terminal's WebGL renderer and the read counts its buffers. Each test asserts that after
 * the read: a runner without WebGL would fall back to the DOM renderer and measure a frame no
 * visitor's tab runs.
 *
 * Recalibrating: run `npm run build:demo` and then this spec. Each test logs what it read on every
 * run, CI's included (the `demo` job's log), so take the ubuntu-24.04 runner's value, add 15
 * percent, and round up. Change the README's sentence that states the two budgets
 * (demo/README.md, "What the page ships, and what it costs") with them. Raise a budget only with the cause named
 * there; a budget raised to fit whatever the build now reads guards nothing. The floor fails a read
 * that came back empty or from a frame that never booted.
 */
import { test, expect } from '@playwright/test';
import path from 'node:path';
import { demoDistDir } from '../../demo/dist-dir.mjs';
import { startDemoServer } from '../../demo/static-server.mjs';
import { HEAP_LAUNCH_ARGS, HOST_VIEWPORT, measureFramesHeap } from '../../demo/heap.mjs';
import { measureWeight } from '../../demo/weight-read.mjs';

const DIST_DIR = demoDistDir(path.resolve(__dirname, '..', '..'));

/**
 * MB after a forced GC, V8 heap plus array buffers, about 15 percent over what the build read on Windows on 2026-12-29:
 * 9.5 MB still and 15.1 MB looping. Repeated reads agree to 0.1 MB still and 0.6 MB looping, so the headroom is for
 * creep, not noise. The Electron app's page read 25.5 and 30 MB with the same Chromium. The program's own memory lies beside
 * this heap, and has a budget of its own below.
 */
const BOARD_STILL_BUDGET_MB = 11;
const BOARD_LOOP_BUDGET_MB = 17.4;
/** Every byte sent before the frame is ready, packed with gzip: 10,936 KB on 2026-12-29, of which the program is 10,394. */
const DOWNLOAD_BUDGET_KB = 11_300;
/** What the program holds beside that heap: 11.4 MB. */
const PROGRAM_BUDGET_MB = 13.1;
/** Below this the read is broken, not light: a blank page reads about 0.5 MB. */
const FLOOR_MB = 5;

type DemoServer = Awaited<ReturnType<typeof startDemoServer>>;

let server: DemoServer;

// `--expose-gc` puts the forced GC on the page as the site's harness calls it (demo/heap.mjs). The
// host page lays the frame out at the site's 1600 by 1000 inside an 800 by 500 cell.
test.use({ launchOptions: { args: HEAP_LAUNCH_ARGS }, viewport: HOST_VIEWPORT });

test.beforeAll(async () => {
  server = await startDemoServer({ distDir: DIST_DIR, port: 0 });
});

test.afterAll(async () => {
  if (server) await server.close();
});

test.describe('a frame as a visitor gets it, packed as the site\'s host packs it', () => {
  test('downloads and holds no more than its budget', async () => {
    test.setTimeout(120_000);
    const read = await measureWeight({ distDir: DIST_DIR, count: 1 });
    const downloadKb = Math.round(read.downloadBytes / 1024);
    const largest = [...read.files].sort((first, second) => second.bytes - first.bytes).slice(0, 5);
    const line = `${downloadKb} KB before the frame is ready, of a budget of ${DOWNLOAD_BUDGET_KB}; the program holds ${read.programMb.toFixed(1)} MB, of ${PROGRAM_BUDGET_MB}`;
    console.log(line);
    expect(downloadKb, line).toBeGreaterThan(DOWNLOAD_BUDGET_KB / 2);
    expect(downloadKb, `${line}. The largest files: ${largest.map((entry) => `${entry.file} ${Math.round(entry.bytes / 1024)} KB`).join(', ')}`).toBeLessThan(DOWNLOAD_BUDGET_KB);
    expect(read.programMb, line).toBeGreaterThan(1);
    expect(read.programMb, line).toBeLessThan(PROGRAM_BUDGET_MB);
  });

  test('eight frames on one page open, and download the program once', async () => {
    test.setTimeout(180_000);
    const read = await measureWeight({ distDir: DIST_DIR, count: 8 });
    expect(read.files.filter((entry) => entry.file.endsWith('.wasm'))).toHaveLength(1);
  });
});

for (const { mode, budgetMb } of [
  { mode: 'still' as const, budgetMb: BOARD_STILL_BUDGET_MB },
  { mode: 'loop' as const, budgetMb: BOARD_LOOP_BUDGET_MB },
]) {
  test(`one board frame (${mode}) holds under ${budgetMb} MB after a forced GC`, async ({ page }, testInfo) => {
    // A looping frame is read after LOOP_DWELL_MS, the site's own dwell, on top of the boot.
    test.setTimeout(60_000);
    const cdp = await page.context().newCDPSession(page);
    const read = await measureFramesHeap(page, cdp, server, { scene: 'board', mode, count: 1 });
    const line = `board ${mode}: ${read.heapMb} MB (${read.usedMb} V8 heap + ${read.backingMb} array buffers), budget ${budgetMb} MB`;
    console.log(line);
    testInfo.annotations.push({ type: 'heap', description: line });
    expect(read.heapMb, line).toBeGreaterThan(FLOOR_MB);
    expect(read.heapMb, line).toBeLessThan(budgetMb);

    // Checked after the read, since evaluating in the frame adds Playwright's own script to it.
    const frame = page.frames().find((candidate) => candidate !== page.mainFrame());
    if (!frame) throw new Error('the host page holds no demo frame');
    const renderer = await frame.evaluate(() => ({
      canvases: document.querySelectorAll('.xterm canvas').length,
      domRows: document.querySelectorAll('.xterm-rows').length,
    }));
    const webglMessage = 'the board panel\'s terminal draws through WebGL, as in a visitor\'s browser';
    expect(renderer.domRows, webglMessage).toBe(0);
    expect(renderer.canvases, webglMessage).toBeGreaterThan(0);
  });
}
