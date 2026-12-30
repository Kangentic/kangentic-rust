/**
 * The port's page in the test container without its window: the real core behind `crates/port-tools/box-window`, and the page in a
 * Chromium beside it. `linux-window.mjs` has the real window. No Playwright drives this browser, so both programs are driven alike.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { boxPageScript } from '../port-spec/box-page.mjs';
import { startBoxWindow } from '../port-spec/box.mjs';
import { startServer } from '../port-spec/serve.mjs';
import { BOX_BROWSER, KEEP_DRAWING, repositoryRoot } from './programs.mjs';

/** The page is as large as in the window of `seed.mjs`. The rest is the bar of the browser. */
const WINDOW = ['--window-position=60,30', '--window-size=1600,1113'];

/** `port` is where the page can be driven. `log` is an open file for what the browser prints. */
export async function startPortInBox(program, environment, port, log) {
  const { chromium } = createRequire(import.meta.url)('playwright');
  const window = await startBoxWindow(program.executable, environment);
  let server = null;
  let browser = null;
  const close = async () => {
    browser?.kill();
    window.end();
    await server?.close();
  };
  try {
    const folder = path.join(environment.TMPDIR, 'port-page');
    fs.mkdirSync(folder, { recursive: true });
    const script = path.join(folder, 'window.js');
    fs.writeFileSync(script, boxPageScript(window.port));
    server = await startServer({ folder: program.page ?? path.join(repositoryRoot, 'crates', 'app', 'screens'), before: [script] });
    browser = spawn(chromium.executablePath(), [
      ...KEEP_DRAWING, ...BOX_BROWSER, ...WINDOW,
      '--no-first-run', '--no-default-browser-check', '--disable-component-update', '--password-store=basic',
      // Else this one stores the page's compiled program again and again. The app's page comes from no address on the network, and nothing of it
      // is stored, so the writes counted here would not be the app's.
      '--js-flags=--wasm-caching-threshold=500000',
      `--remote-debugging-port=${port}`,
      `--user-data-dir=${path.join(folder, 'browser')}`,
      `--app=http://localhost:${server.port}/`,
    ], { env: environment, stdio: ['ignore', log, log] });
    await new Promise((resolve, reject) => {
      browser.once('spawn', resolve);
      browser.once('error', reject);
    });
  } catch (error) {
    await close();
    throw error;
  }
  return { child: window.child, browserPid: browser.pid, close };
}
