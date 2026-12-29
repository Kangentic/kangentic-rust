/**
 * Opens real pages in the app's window, as a Browser pane and the Artifacts view do: one loads, tells what it does, goes
 * back, takes a zoom and a script, gives a picture and closes. One goes to a window of its own and back, and is never loaded
 * again. A saved page shows in the viewer, in its place and size,
 * and is away while a dialog covers it. The program in front keeps the keyboard all the time. Last, the browser that
 * draws the window and its panes crashes: the window goes, the core stays, and the next start shows the board again.
 *
 *   cargo run -p kangentic-app -- screens
 *   cargo build -p kangentic-app
 *   node crates/app/drive-panes.mjs [the program] [--without-graphics-card]
 *
 * The last word turns "graphics acceleration" off in the settings first.
 *
 * It runs on a new data folder of its own, and the pages come from this computer. On Linux the pages are our own
 * Chromium's, and `node scripts/port-box.mjs window panes` runs this in the container.
 */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { stopAtTheEnd } from '../../scripts/port-bench/app-window.mjs';
import { attachToPage, freePort, sleep } from '../../scripts/port-bench/cdp.mjs';
import { removeFolder } from '../../scripts/port-bench/folders.mjs';
import { foregroundPid, shownInside } from '../../scripts/port-bench/system.mjs';
import { openWebKitWindow } from '../../scripts/port-bench/webdriver.mjs';
import { shownOfSize } from '../../scripts/port-bench/x11.mjs';
import { isInstallBox } from '../../scripts/port-spec/box.mjs';

const isLinux = process.platform === 'linux';
const words = process.argv.slice(2);
const withoutCard = words.includes('--without-graphics-card');
const program = path.resolve(words.find((word) => !word.startsWith('--')) ?? fileURLToPath(new URL(`../../target/debug/kangentic-app${isLinux ? '' : '.exe'}`, import.meta.url)));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'drive-panes-'));
const env = { ...process.env, KANGENTIC_DATA_DIR: path.join(home, 'data') };
fs.mkdirSync(env.KANGENTIC_DATA_DIR);
if (withoutCard) fs.writeFileSync(path.join(env.KANGENTIC_DATA_DIR, 'config.json'), JSON.stringify({ graphicsAccelerationEnabled: false }));
let passed = false;
const say = (text) => console.log(text);

const site = http.createServer((request, response) => {
  response.setHeader('content-type', 'text/html');
  response.end(`<title>${request.url}</title><body style="margin:0;background:#1a7f37;height:3000px"><h1>${request.url}</h1>`);
});
await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
const address = (name) => `http://127.0.0.1:${site.address().port}/${name}`;

async function openWebView2() {
  const port = await freePort();
  const app = spawn(program, ['--unfocused'], {
    env: {
      ...env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
        `--disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --remote-debugging-port=${port}`,
    },
    stdio: 'inherit',
  });
  const watching = setInterval(() => { tookKeyboard ||= foregroundPid() === app.pid; }, 20);
  const ended = new Promise((resolve) => { app.once('exit', (code) => { clearInterval(watching); resolve(code); }); });
  const kill = () => {
    clearInterval(watching);
    if (app.exitCode === null) app.kill();
  };
  try {
    const page = await attachToPage(port, { timeoutMs: 60_000, isAlive: () => app.exitCode === null });
    page.socket.on('message', (text) => {
      const message = JSON.parse(text.toString());
      if (message.method === 'Runtime.exceptionThrown') say(`page error: ${message.params.exceptionDetails.exception?.description}`);
    });
    await page.send('Runtime.enable');
    const besideIt = () => attachToPage(port, {
      timeoutMs: 30_000,
      isAlive: () => app.exitCode === null,
      choose: (targets) => targets.find(({ type, url, id }) => type === 'page' && url.startsWith('http://tauri.localhost/') && !known.has(id)) ?? null,
    });
    const known = new Set((await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).map(({ id }) => id));
    return { pid: app.pid, page, besideIt, ended: () => ended, kill };
  } catch (error) {
    kill();
    throw error;
  }
}

const open = () => (isLinux ? openWebKitWindow({ executable: program, args: ['--unfocused'], env }) : openWebView2());
/** The page of the window, once its board is there. */
const boardOf = async ({ page }) => {
  await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
  return page;
};
const endOf = (started) => Promise.race([started.ended(), sleep(15_000).then(() => 'still there')]);
/** WebKit closes no window for a script. The cross asks the core, and this is what the core asks. */
const close = (page) => page.evaluate(() => { setTimeout(() => (window.chrome?.webview ? window.close() : window.__TAURI__.core.invoke('window_close')), 0); });

/** Only on Windows, where the window is opened behind the others. The driver of Linux needs the keyboard. */
let tookKeyboard = false;
let app = null;
// A page is never told that it is hidden, so only its window says it.
const shownPages = (size) => (isLinux ? shownOfSize(size) : shownInside(app.pid, 'AppBrowserPane'));

try {
  app = await open();
  const page = await boardOf(app);
  const askFrom = (asking) => async (name, params = {}) => JSON.parse(await asking.evaluate(
    ([asked, given]) => window.__TAURI__.core.invoke('core_request', { name: asked, params: JSON.stringify(given) }),
    [name, params],
  ) ?? 'null');
  const ask = askFrom(page);
  const until = async (what, find) => {
    const deadline = Date.now() + 15_000;
    let last;
    while (Date.now() < deadline) {
      try {
        const found = await find();
        if (found) return found;
      } catch (error) {
        last = error;
      }
      await sleep(50);
    }
    throw new Error(`waited for ${what}`, { cause: last });
  };

  const key = 7;
  const run = (script) => ask('pane.run', { key, script });
  const opened = await ask('pane.open', {
    key, src: address('first'), partition: 'persist:kng-drive', allowsPopups: true, hearsFrames: false,
  });
  assert.ok(opened.guest > 0 && opened.pane !== null, 'it has a number in the core and one in the window');
  await until('the first page', async () => await run('document.title') === '/first');
  say(`opened a page: guest ${opened.guest}, pane ${opened.pane}`);

  const bounds = { x: 100, y: 120, width: 640, height: 400 };
  await page.evaluate(([pane, place]) => window.__TAURI__.core.invoke('pane_place', { pane, place }), [
    opened.pane, { bounds, cuts: [{ x: 0, y: 0, width: 50, height: 50 }], isShown: true, takesInput: true },
  ]);
  const scale = await page.evaluate(() => devicePixelRatio);
  await until('its size', async () => {
    const [width, height, dpr] = await run('[innerWidth, innerHeight, devicePixelRatio]');
    return Math.abs(width * dpr - bounds.width) <= 20 * scale && Math.abs(height * dpr - bounds.height) <= 2;
  });
  await until('it to show', () => shownPages(bounds) === 1);
  say('it stands where it was put');
  if (withoutCard && isLinux) {
    const browser = fs.readdirSync('/proc').filter((pid) => /^\d+$/.test(pid)).map((pid) => {
      try {
        return fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').split('\0');
      } catch {
        return [];
      }
    }).filter(([name]) => name?.includes('kangentic-chromium'));
    assert.ok(browser.some((given) => given.includes('--in-process-gpu')), 'the browser leaves the graphics card alone');
    assert.ok(!browser.some((given) => given.includes('--type=gpu-process')), 'it has no process for graphics');
    say('it draws without a process for graphics');
  }
  if (isInstallBox()) {
    // Chromium shuts a page in twice: its processes are numbered on their own, and the kernel filters what they may ask of
    // it. The usual container has no sandbox. What starts the pages is shut in with them, and can still have its old name.
    const about = (pid) => {
      const status = fs.readFileSync(`/proc/${pid}/status`, 'utf8');
      const given = fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').replaceAll('\0', ' ');
      return {
        pid,
        isBrowser: given.includes('kangentic-chromium'),
        type: /--type=([\w-]+)/.exec(given)?.[1] ?? 'browser',
        numbers: /^NSpid:(.*)/m.exec(status)[1].trim().split(/\s+/).length,
        filters: Number(/^Seccomp_filters:\s*(\d+)/m.exec(status)?.[1] ?? 0),
      };
    };
    const own = about('self');
    let browser = [];
    const isShutIn = ({ numbers, filters }) => numbers > own.numbers && filters > own.filters;
    try {
      await until('a page that is shut in', () => {
        browser = fs.readdirSync('/proc').filter((pid) => /^\d+$/.test(pid)).flatMap((pid) => {
          try {
            return [about(pid)];
          } catch {
            return [];
          }
        }).filter(({ isBrowser }) => isBrowser);
        return browser.some(isShutIn);
      });
    } catch (error) {
      console.table([{ ...own, type: 'this script' }, ...browser]);
      throw error;
    }
    const outside = browser.filter((one) => one.type === 'renderer' && !isShutIn(one));
    assert.deepEqual(outside, [], 'no page is outside the sandbox');
    say(`the sandbox shuts in ${browser.filter(isShutIn).map(({ type }) => type).join(', ')}`);
  }

  const picture = await ask('pane.capture', { key });
  assert.ok(picture.dataUrl.startsWith('data:image/png;base64,') && picture.width > 0, 'a picture of it');
  assert.match(await ask('pane.still', { key }), /^data:image\/png;base64,/);
  say(`took a picture of ${picture.width} by ${picture.height}`);

  await ask('pane.load', { key, url: address('second') });
  assert.equal(await run('document.title'), '/second');
  await ask('pane.act', { key, act: 'back' });
  await until('the first page again', async () => await run('document.title') === '/first');
  await ask('pane.act', { key, act: { zoom: 2 } });
  await until('the zoom', async () => await run('devicePixelRatio') === scale * 2);
  await ask('pane.act', { key, act: { wheel: { x: 100, y: 100, deltaX: 0, deltaY: 200, shift: false } } });
  await until('the page to scroll', async () => await run('scrollY') > 0);
  await assert.rejects(ask('pane.load', { key, url: 'http://127.0.0.1:1/' }), 'a page that is not there fails the call');
  say('went on, back, larger and down');

  await ask('pane.act', { key, act: 'close' });
  await until('it to be gone', () => run('1').then(() => false, () => true));
  say('closed it');

  // The driver of Linux reaches one window only.
  if (!isLinux) {
    const owner = { projectId: (await ask('project:getCurrent')).id, key: 'drive-task' };
    const opens = async (asking, ownKey) => {
      const given = await asking('pane.open', {
        key: ownKey, src: address('kept'), partition: 'persist:kng-drive', allowsPopups: true, hearsFrames: false, owner,
      });
      await asking('browser:paneRegister', { input: {
        sessionId: '0b8f5f0e-6d0c-4f0f-9d5c-2f1f6f3f7a11', taskId: owner.key, projectId: owner.projectId, webContentsId: given.guest,
        url: address('kept'), visibility: 'showing',
      } });
      return given;
    };
    const put = (asking, given, place) => asking.evaluate(([pane, wanted]) => window.__TAURI__.core.invoke('pane_place', { pane, place: wanted }), [
      given.pane, { bounds: place, cuts: [], isShown: true, takesInput: true },
    ]);
    const first = await opens(ask, 9);
    await until('the page', async () => await ask('pane.run', { key: 9, script: 'document.title' }) === '/kept');
    await put(page, first, bounds);
    await ask('pane.run', { key: 9, script: 'document.body.append(Object.assign(document.createElement("input"), { value: "half a sentence" })); scrollTo(0, 300)' });
    const kept = '[document.querySelector("input")?.value, scrollY].join()';

    assert.equal(await ask('popOut:open', { descriptor: { kind: 'browser', params: { taskId: owner.key, projectId: owner.projectId } }, seed: null }), true);
    await ask('browser:paneUnregister', { webContentsId: first.guest });
    await ask('pane.act', { key: 9, act: 'close' });
    const beside = await app.besideIt();
    // Before that the browser takes away the window by itself, and says so to nobody.
    await beside.waitFor(() => !String(window.close).includes('[native code]'), undefined, { what: 'the page of the other window' });
    const askBeside = askFrom(beside);
    const there = await until('the other window to have it', () => opens(askBeside, 9));
    assert.deepEqual([there.guest, there.pane], [first.guest, first.pane], 'the same page');
    const other = { x: 40, y: 60, width: 500, height: 300 };
    await put(beside, there, other);
    await until('it to show there', () => shownPages(other) === 1);
    assert.equal(await askBeside('pane.run', { key: 9, script: kept }), 'half a sentence,300');
    say('a page went to a window of its own as it was');

    await close(beside);
    const back = await until('the window to be gone', async () => {
      const open = await ask('popOut:listOpen');
      return open.length === 0 && await opens(ask, 10);
    });
    assert.equal(back.guest, first.guest, 'the same page again');
    await put(page, back, bounds);
    await until('it to show again', () => shownPages(bounds) === 1);
    assert.equal(await ask('pane.run', { key: 10, script: kept }), 'half a sentence,300');
    await ask('browser:paneUnregister', { webContentsId: back.guest });
    await ask('pane.act', { key: 10, act: 'close' });
    say('and it came back when that window closed');
  }

  // The viewer of saved pages, through the screens.
  const press = async (selector) => page.click(await page.waitFor((wanted) => {
    const box = document.querySelector(wanted)?.getBoundingClientRect();
    return box?.width ? { x: box.x + box.width / 2, y: box.y + box.height / 2 } : null;
  }, selector, { what: selector }));
  if (await page.evaluate(() => !!document.querySelector('[data-testid="updates-page"]'))) await press('[data-testid="app-rail-projects"]');
  await press('[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
  await page.waitFor(() => document.activeElement?.placeholder === 'Task title', undefined, { what: 'the title to have the keyboard' });
  await (page.insertText?.('A page') ?? page.send('Input.insertText', { text: 'A page' }));
  await press('[data-testid="new-task-dialog"] button[type="submit"]');
  await press('[data-task-id]');
  await press('[data-testid="artifacts-view-toggle"]');
  await page.waitFor(() => document.querySelector('[data-testid="artifacts-view-drop-zone"]'), undefined, { what: 'the empty view' });
  await page.evaluate(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File(['<title>Saved</title><body style="background:#8250df"><h1>Saved page</h1>'], 'Saved page.html', { type: 'text/html' }));
    document.querySelector('[data-testid="artifacts-view-drop-zone"]')
      .dispatchEvent(new DragEvent('drop', { dataTransfer: transfer, bubbles: true, cancelable: true }));
  });
  const inViewer = (script) => page.evaluate(
    (given) => document.querySelector('[data-testid="artifact-viewer-webview"]').executeJavaScript(given), script,
  );
  await page.waitFor(() => document.querySelector('[data-testid="artifact-viewer-webview"][data-guest]'), undefined, { timeoutMs: 20_000, what: 'the viewer page' });
  await until('the saved page in the viewer', () => inViewer('document.querySelectorAll("iframe").length > 0'));
  // The view explains itself the first time, over its page.
  await press('[data-testid="artifacts-intro-dismiss"]');
  let box = [];
  let size = [];
  await until('the viewer to fill its box', async () => {
    // The view may still be opening.
    box = await page.evaluate(() => {
      const { width, height } = document.querySelector('[data-testid="artifact-viewer-webview"]').getBoundingClientRect();
      return [width, height];
    });
    size = await inViewer('[innerWidth, innerHeight]');
    if (size.every((length, side) => Math.abs(length - box[side]) <= 1)) return true;
    throw new Error(`it is ${size}, and its box ${box}, under ${await page.evaluate(() => {
      const pane = document.querySelector('[data-testid="artifact-viewer-webview"]');
      const { x, y, width, height } = pane.getBoundingClientRect();
      const around = [];
      for (let next = pane; next; next = next.parentElement) {
        const { opacity, visibility } = getComputedStyle(next);
        if (opacity !== '1' || visibility !== 'visible') around.push(`${next.className} ${opacity} ${visibility}`);
      }
      const over = [0.1, 0.3, 0.5, 0.7, 0.9].map((part) => document.elementFromPoint(x + width / 2, y + height * part));
      return JSON.stringify({ around, over: over.map((hit) => hit === pane ? 'itself' : hit?.outerHTML.slice(0, 200)) });
    })}`);
  });
  const pixels = { width: Math.round(box[0] * scale), height: Math.round(box[1] * scale) };
  await until('the viewer to show', () => shownPages(pixels) === 1);
  say(`the viewer shows a saved page in its box of ${box.map(Math.round)}`);

  // Something of the app over all of it.
  await page.evaluate(() => {
    const dim = document.createElement('div');
    dim.id = 'drive-dim';
    dim.style.cssText = 'position:fixed;inset:0;z-index:99999;background:#0008';
    document.body.append(dim);
  });
  await until('the page to go under a dialog', () => shownPages(pixels) === 0);
  assert.ok(await page.evaluate(() => !!document.querySelector('[data-testid="artifact-viewer-webview"] ~ img[aria-hidden]')), 'a picture stands in for it');
  await page.evaluate(() => document.querySelector('#drive-dim').remove());
  await until('the page to come back', () => shownPages(pixels) === 1);
  say('it went away under a dialog, with a picture in its place, and came back');

  await close(page);
  assert.equal(await endOf(app), 0, 'the program ends with its window');
  assert.equal(tookKeyboard, false, 'no page took the keyboard');
  say('closed the window, and the pages went with it');

  // Elsewhere the panes have a browser of their own, and `window-system.mjs` ends the page of the window.
  if (!isLinux) {
    app = await open();
    const beside = await boardOf(app);
    const other = await beside.evaluate(
      ([name, params]) => window.__TAURI__.core.invoke('core_request', { name, params: JSON.stringify(params) }),
      ['pane.open', { key: 8, src: address('crash'), partition: 'persist:kng-drive', allowsPopups: false, hearsFrames: false }],
    );
    assert.ok(JSON.parse(other).guest > 0, 'a page in the same browser');
    // The connection goes with the browser, so nothing answers.
    beside.send('Browser.crash').catch(() => {});
    assert.equal(await endOf(app), 1, 'no empty window stays behind');
    say('the browser crashed, and the window went with it');
  }

  app = await open();
  const last = await boardOf(app);
  assert.ok(await last.evaluate(() => !!document.querySelector('[data-task-id]')), 'the task is still there');
  await close(last);
  assert.equal(await endOf(app), 0);
  say('the next start shows the board and its task');
  passed = true;
} finally {
  site.close();
  app?.kill();
  say(stopAtTheEnd(program, env));
  // The core runs from a copy of the program, of some 200 MB. The rest is of use only after a failure.
  // What Windows still holds must not hide why the drive failed.
  try { removeFolder(passed ? home : path.join(env.KANGENTIC_DATA_DIR, 'core')); } catch (error) { say(`a part of ${home} stays: ${error.message}`); }
  if (!passed) say(`data: ${home}`);
}
