/**
 * The frame that a poster lifts onto is the one the poster shows.
 */
import { expect, chromium } from '@playwright/test';
import path from 'node:path';
import { readFileSync } from 'node:fs';
import { measureFrame, type MeasuredTerminal } from '../captures/helpers/frame-measure';
import { SESSION_MIDDLEWARE, TASK_MIDDLEWARE } from '../captures/helpers/demo-dataset';
import { test, demoUrl, waitForDemoReady, gotoScene, SCENE_MARKERS, floatingWindowState, encodeState, replayState } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

// ---------------------------------------------------------------- posters and the live frame
// kangentic.com shows a poster of a scene until the frame posts ready, then lifts it, and the bar
// (kangentic.com #137) is that nothing about the text moves at the lift. Three things the frame
// does for that are only provable in the built bundle: it waits for the faces it ships before it
// reports ready, it holds every terminal on the grid a whole display ratio gives, and a looping
// frame reports ready on the still's moment. The poster gate (demo-poster-gate.yml) compares every
// scene to its poster on three OSes at release; these hold the mechanisms on every pull request.
interface DemoSessionClockGlobal {
  __demoSessionClock(sessionId: string): { elapsedMs: number; openingMs: number; held: boolean } | null;
}

test.describe('the frame a poster lifts onto', () => {
  test('ready waits for the shipped faces, and a face that does not load is the error card', async ({ page, browser }) => {
    // A delayed face holds ready back: nothing is measured or revealed before it is in.
    let released = false;
    await page.route('**/fonts/roboto-latin-500-*.woff2', async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 1_500));
      released = true;
      await route.continue();
    });
    await page.goto(demoUrl({ view: 'board', embed: '1', still: '1' }));
    await waitForDemoReady(page);
    expect(released).toBe(true);
    const loaded = await page.evaluate(() => {
      const families = new Set<string>();
      document.fonts.forEach((face) => { if (face.status === 'loaded') families.add(face.family.replace(/"/g, '')); });
      return [...families].sort();
    });
    expect(loaded).toEqual(['Kangentic Demo Mono', 'Kangentic Demo Sans', 'Kangentic Demo Symbols']);
    expect(await page.evaluate(() => getComputedStyle(document.body).fontFamily)).toMatch(/^"?Kangentic Demo Sans/);

    // A face that never arrives is the error card, never a frame in the visitor's own face.
    const context = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
    const broken = await context.newPage();
    await broken.route('**/fonts/inconsolata-latin-400-*.woff2', (route) => route.fulfill({ status: 404, body: '' }));
    await broken.goto(demoUrl({ view: 'board', embed: '1', still: '1' }));
    await expect(broken.getByTestId('demo-error')).toContainText('Kangentic Demo Mono 400');
    await expect(broken.locator('html')).not.toHaveAttribute('data-demo-ready', '1');
    await context.close();
  });

  test('every terminal keeps the grid and rect a whole ratio gives, at fractional ratios too', async () => {
    // xterm floors its cell to device pixels: at 125 and 175 percent Inconsolata's 12px cell is
    // 5.6 and 5.71 px wide, and the bottom panel fitted 232 columns where the poster showed 216.
    // With its scrollbars, as the poster rig launches: the 8px gutter is in the poster's grid.
    // The grid is 206 wide since the 64px app rail took its width from the panel.
    const browser = await chromium.launch({ headless: true, ignoreDefaultArgs: ['--hide-scrollbars'] });
    const terminalsAt = async (deviceScaleFactor: number): Promise<MeasuredTerminal[]> => {
      const context = await browser.newContext({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor });
      const page = await context.newPage();
      await gotoScene(page, { view: 'board', embed: '1', still: '1' });
      await SCENE_MARKERS.board(page);
      await expect.poll(async () => (await measureFrame(page)).terminals.length).toBeGreaterThan(0);
      const { terminals } = await measureFrame(page);
      await context.close();
      return terminals;
    };
    try {
      const whole = await terminalsAt(1);
      expect(whole.map((terminal) => [terminal.cols, terminal.rows])).toEqual([[206, 14]]);
      for (const deviceScaleFactor of [1.25, 1.5, 1.75, 2]) {
        const terminals = await terminalsAt(deviceScaleFactor);
        expect(terminals.map((terminal) => [terminal.cols, terminal.rows]), `at ${deviceScaleFactor}x`).toEqual([[206, 14]]);
        for (const key of ['x', 'y', 'width', 'height'] as const) {
          expect(Math.abs(terminals[0].rect[key] - whole[0].rect[key]), `${key} at ${deviceScaleFactor}x`).toBeLessThanOrEqual(1);
        }
      }
    } finally {
      await browser.close();
    }
  });

  test('a looping frame reports ready on the moment the still paints, and runs from there', async ({ page }) => {
    // The hero boots loop=1 and lifts its poster, a still, at ready. Run from page open, the
    // session's clock had already passed the still's moment by the boot's few seconds there.
    const readClock = (): Promise<{ elapsedMs: number; openingMs: number; held: boolean } | null> =>
      page.evaluate((sessionId) => (window as unknown as DemoSessionClockGlobal).__demoSessionClock(sessionId), SESSION_MIDDLEWARE);
    await page.goto(demoUrl({ view: 'board', embed: '1', loop: '1' }));
    await waitForDemoReady(page);
    const atReady = await readClock();
    expect(atReady?.held).toBe(false);
    expect((atReady?.elapsedMs ?? Infinity) - (atReady?.openingMs ?? 0)).toBeLessThan(1_000);
    await expect.poll(async () => {
      const clock = await readClock();
      return clock ? clock.elapsedMs - clock.openingMs : 0;
    }).toBeGreaterThan(1_500);
  });

  test('the recording between the held opening and the release reaches the terminal, though the release lands late', async ({ page }) => {
    // A terminal mounted while the clock is held paints the recording up to the opening moment and
    // queues nothing. At ready the seed anchors the clock and queues what is still ahead. The cutoff
    // used to be "now on the session's clock", which is the opening plus however long the release
    // callback took to run, so every chunk in that gap was never written and the terminal drifted
    // from its recording. Here the release is made late on purpose: the init script wraps the
    // seed's onReady listener so that it runs once the terminal has mounted, with a ready moment 300
    // ms in the past. The chunks in (opening, opening + 300 ms] must still arrive, first and in order.
    // The grid is exact: a window 4 rows shorter than the fitted one, so its terminal is 154 by 37.
    const LATE_MS = 300;
    const { stream } = JSON.parse(readFileSync(path.resolve(__dirname, '..', 'captures', 'fixtures', 'demo', 'contoso-web-claude-middleware.json'), 'utf8')) as { stream: Array<{ t: number; data: string }> };
    await page.addInitScript(({ sessionId, lateMs }) => {
      const probe = { received: '' };
      (window as unknown as { __lateReleaseProbe: typeof probe }).__lateReleaseProbe = probe;
      let boot: { onReady: (callback: (readyAt: number) => void) => void } | undefined;
      let listening = false;
      Object.defineProperty(window, '__demoBoot', {
        configurable: true,
        get: () => boot,
        set: (value) => {
          boot = value;
          const original = value.onReady;
          value.onReady = function onReady(callback: (readyAt: number) => void) {
            return original.call(value, () => {
              // The release waits for the session's terminal to have mounted (and so painted the
              // held opening), then runs with a ready moment lateMs in the past: the same state as
              // a release callback that took lateMs to get going.
              const release = () => {
                const modes = (window as unknown as { __demoReplayMode?: Record<string, string> }).__demoReplayMode;
                if (modes?.[sessionId] !== 'bytes') { setTimeout(release, 20); return; }
                if (!listening) {
                  listening = true;
                  (window as unknown as { electronAPI: { sessions: { onData: (listener: (id: string, data: string) => void) => void } } })
                    .electronAPI.sessions.onData((id, data) => { if (id === sessionId) probe.received += data; });
                }
                callback(Date.now() - lateMs);
              };
              release();
            });
          };
        },
      });
    }, { sessionId: SESSION_MIDDLEWARE, lateMs: LATE_MS });
    const exactGridState = floatingWindowState(TASK_MIDDLEWARE, 'Extract auth middleware', { x: 0.18, y: 0.13, w: 0.64, h: 0.684 });
    (exactGridState.config.workspaceByProject['proj-contoso-web'].windows[0] as Record<string, unknown>).fitToRecording = SESSION_MIDDLEWARE;
    await page.goto(demoUrl({ view: 'task', embed: '1', loop: '1', state: encodeState(exactGridState) }));
    await waitForDemoReady(page);
    const readClock = () => page.evaluate((sessionId) => (window as unknown as DemoSessionClockGlobal).__demoSessionClock(sessionId), SESSION_MIDDLEWARE);
    const openingMs = (await readClock())?.openingMs ?? 0;
    // The window is sized to the recording's own grid, so the terminal is handed bytes (the
    // emulator path takes the same cutoff, but only this one is readable as raw bytes). The
    // release then runs once that terminal has mounted.
    await expect.poll(async () => (await readClock())?.held, { timeout: 15_000, message: 'the clock is released' }).toBe(false);
    expect((await replayState(page, SESSION_MIDDLEWARE)).mode).toBe('bytes');
    const lateChunks = stream.filter((chunk) => chunk.t > openingMs && chunk.t <= openingMs + LATE_MS);
    expect(lateChunks.length, 'the recording has chunks inside the late window').toBeGreaterThan(0);
    const expected = lateChunks.map((chunk) => chunk.data).join('');
    await expect.poll(
      () => page.evaluate(() => (window as unknown as { __lateReleaseProbe: { received: string } }).__lateReleaseProbe.received.length),
      { timeout: 10_000, message: 'the bytes after the opening arrive' },
    ).toBeGreaterThanOrEqual(expected.length);
    const received = await page.evaluate(() => (window as unknown as { __lateReleaseProbe: { received: string } }).__lateReleaseProbe.received);
    expect(received.slice(0, expected.length)).toBe(expected);
  });
});
