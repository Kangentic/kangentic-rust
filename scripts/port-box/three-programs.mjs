// The programs that the gate for the app's screens on Linux compares, each on a home of its own with the same board:
//
//   electron   Electron 0.74.0
//   webkit     the port as a person gets it, in WebKitGTK
//   chromium   the port's page and core in Playwright's Chromium (crates/port-tools/box-window). It tells a slow WebKit from a slow port
//
// For window-speed.mjs and window-look.mjs, in the container only.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { chromium } from 'playwright';
import { attachToPage, freePort, sleep } from '../port-bench/cdp.mjs';
import { waitForBoard } from '../port-bench/page-probes.mjs';
import { buildEnvironment, homeFolders, SCREEN, withoutNews } from '../port-bench/programs.mjs';
import { copyHome, fillBoard, makeHome } from '../port-bench/seed.mjs';
import { openWebKitWindow } from '../port-bench/webdriver.mjs';
import { boxPageScript } from '../port-spec/box-page.mjs';
import { isTestBox, startBoxWindow } from '../port-spec/box.mjs';
import { buildOriginalProgram } from '../port-spec/programs.mjs';
import { startServer } from '../port-spec/serve.mjs';

/** The window of every home (settings of seed.mjs). */
const PORT = { width: 1600, height: 1000 };

/** The hand outside of the page: X11 gives its keys and its mouse to every program alike. */
export const x = (...words) => execFileSync('xdotool', words.map(String), { encoding: 'utf8' }).trim();

/** Where the page begins on the screen. */
export async function originOf(page) {
  await page.evaluate(() => { window.addEventListener('mousemove', (event) => { window.lastMouse = { x: event.clientX, y: event.clientY }; }, true); });
  x('mousemove', 700, 500);
  await sleep(100);
  x('mousemove', 760, 560);
  await page.waitFor(() => window.lastMouse, undefined, { what: 'the mouse' });
  await sleep(200);
  const last = await page.evaluate(() => window.lastMouse);
  return { x: 760 - last.x, y: 560 - last.y };
}

/** Waits until the board has all its cards, and says when that was. */
export async function boardOf({ page, spawnedAt }, count) {
  let board = null;
  while (!board) {
    if (Date.now() - spawnedAt > 60_000) throw new Error('the board did not show');
    // The first page is replaced while the program starts.
    board = await page.evaluate(waitForBoard, { card: SCREEN.card, count, timeoutMs: 20_000 }).catch(() => sleep(20));
  }
  return board;
}

/** Any page as the helpers want it. */
const pageOf = (evaluate) => ({
  evaluate,
  async waitFor(work, argument, { timeoutMs = 15_000, what = 'the page', everyMs = 50 } = {}) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const value = await evaluate(work, argument);
      if (value) return value;
      await sleep(everyMs);
    }
    throw new Error(`waited ${timeoutMs} ms for ${what}`);
  },
});

/** Fills the board with Electron, and gives the three programs and what a home for one takes. */
export async function openPrograms({ root: ROOT, executable, output, cards: CARDS }) {
  if (!isTestBox()) throw new Error('These programs start in the test container only: node scripts/port-box.mjs window');
  const packageVersion = (file) => JSON.parse(fs.readFileSync(path.join(ROOT, file), 'utf8')).version;
  /** Started from a bare entry file, the original takes Electron's version for its own. */
  const VERSIONS = { electron: packageVersion('node_modules/electron/package.json'), webkit: packageVersion('package.json'), chromium: packageVersion('package.json') };

  const stopCore = (env) => execFileSync(executable, ['stop'], { env, stdio: 'ignore', timeout: 20_000 });

  const programs = {
    async electron(home, env, log) {
      const port = await freePort();
      const spawnedAt = Date.now();
      const child = spawn(createRequire(import.meta.url)('electron'), [
        // Without it Chromium gives no WebGL where there is no graphics card, and the terminals would be drawn another way.
        '--no-sandbox', '--enable-unsafe-swiftshader', `--remote-debugging-port=${port}`, buildOriginalProgram(ROOT), `--user-data-dir=${path.join(home, 'user-data')}`,
      ], { cwd: homeFolders(home).project, env, stdio: ['ignore', log, log] });
      const ended = new Promise((resolve) => { child.once('exit', resolve); });
      const page = await attachToPage(port, { timeoutMs: 60_000, isAlive: () => child.exitCode === null });
      return {
        page,
        spawnedAt,
        async close() {
          page.evaluate(() => { window.close(); }).catch(() => undefined);
          if (await Promise.race([ended, sleep(25_000).then(() => 'late')]) === 'late') child.kill('SIGKILL');
        },
      };
    },

    async webkit(home, env, log) {
      const opened = await openWebKitWindow({ executable, env, cwd: homeFolders(home).project, log });
      return {
        page: opened.page,
        spawnedAt: opened.spawnedAt,
        async close() {
          const ended = opened.ended();
          await opened.page.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); });
          if (await Promise.race([ended, sleep(15_000).then(() => 'late')]) === 'late') opened.kill();
          stopCore(env);
        },
      };
    },

    async chromium(home, env) {
      const spawnedAt = Date.now();
      const window = await startBoxWindow(executable, env);
      const server = await startServer({ folder: path.join(ROOT, 'crates', 'app', 'screens') });
      const browser = await chromium.launch({
        headless: false, args: ['--no-sandbox', `--window-size=${PORT.width},${PORT.height + 90}`, '--window-position=60,20'],
      });
      const context = await browser.newContext({ viewport: null });
      await context.exposeBinding('__portBoxClose', () => undefined);
      await context.addInitScript(boxPageScript(window.port));
      const page = await context.newPage();
      await page.goto(`http://localhost:${server.port}/`);
      return {
        page: pageOf((work, argument) => page.evaluate(work, argument)),
        spawnedAt,
        async close() {
          await browser.close();
          await server.close();
          window.end();
          stopCore(env);
        },
      };
    },
  };

  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'window-speed-'));
  // The app takes the agent by one path. It is the same for every home, and stands outside of them.
  const agent = path.join(work, 'claude');
  fs.writeFileSync(agent, `#!/bin/sh\nexec '${process.execPath}' '${path.join(ROOT, 'scripts', 'port-bench', 'mock-terminal-agent.js')}' "$@"\n`, { mode: 0o755 });

  const template = path.join(work, 'template');
  makeHome(template, { agent });
  withoutNews(template, VERSIONS.electron);
  const log = fs.openSync(path.join(output, 'seed.log'), 'a');
  const seeding = await programs.electron(template, buildEnvironment(template), log);
  await seeding.page.waitFor(() => typeof window.electronAPI?.projects?.openByPath === 'function', undefined, { what: 'the app' }).catch((error) => {
    console.log(fs.readFileSync(path.join(output, 'seed.log'), 'utf8').slice(-3000));
    throw error;
  });
  await sleep(3000);
  const seeded = await fillBoard(seeding.page, template, CARDS);
  await seeding.close();

  return {
    work,
    seeded,
    programs,
    /** A copy of the seeded home, so no program sees what another did. */
    freshHome(name, round) {
      const home = path.join(work, `${name}-${round}`);
      copyHome(template, home);
      withoutNews(home, VERSIONS[name]);
      return home;
    },
  };
}
