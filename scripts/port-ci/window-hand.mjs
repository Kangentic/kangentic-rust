// What Windows does with the app's window under a person's hand: its title bar, its edges, its menus, the keyboard, files from
// other programs, dark mode, another scaling, a screen reader and a second start. The debugging protocol only speaks to the
// page, so the mouse and the keys here are those of the computer.
//
//   node scripts/port-ci/window-hand.mjs <the program> <a folder for pictures>
//
// It plays only on a computer of GitHub (`window-hand/input.mjs`), as the part `hand` of `node scripts/port-ci.mjs window`.
// Linux has the same in `scripts/port-box/window-system.mjs`. It plays every check, and ends with the ones that failed.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { environmentOf, openWindow, stopAtTheEnd, until } from '../port-bench/app-window.mjs';
import { sleep } from '../port-bench/cdp.mjs';
import { foregroundPid, insideOf, restoreWithoutFocus, windowStatesOf } from '../port-bench/system.mjs';
import * as hand from './window-hand/input.mjs';

const { KEY } = hand;
const [program, pictures] = process.argv.slice(2).map((place) => path.resolve(place));
const home = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'window-hand-')));
const data = path.join(home, 'data');
fs.mkdirSync(data);
fs.mkdirSync(pictures, { recursive: true });
fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
  restoreWindowPosition: true, windowBounds: { x: 300, y: 150, width: 1100, height: 700 }, windowMaximized: false,
}));
const env = environmentOf(data);
const besides = (name) => fileURLToPath(new URL(`window-hand/${name}`, import.meta.url));
const powershell = (...words) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', ...words], { encoding: 'utf8' }).trim();

console.log(`the screen takes 1920 x 1080: ${hand.resizeScreen(1920, 1080)}`);
await sleep(1_000);
const screen = hand.screenSize();
console.log(`the screen has ${screen.width} x ${screen.height}`);

// Without it a window that a script opens is not the only one, and a second start opens its own.
const LIKE_A_PERSON = '--like-a-person';
const app = await openWindow({ program, env, args: [LIKE_A_PERSON] });
const { page } = app;
const { handle } = windowStatesOf(app.pid).find((one) => one.isVisible && one.hasTitle);
hand.lift(handle);

const TITLE_BAR = '[style*="-webkit-app-region:drag"]';
const SEARCH = 'input[placeholder="Search board..."]';
const control = (number) => `[data-testid="window-controls"] button:nth-of-type(${number})`;
const isInFront = () => foregroundPid() === app.pid;

/** The middle of an element, or a part of it, on the screen, once it stands still. */
async function onScreen(selector, share = 0.5) {
  let before = '';
  return until(selector, async () => {
    const at = await page.evaluate(({ wanted, part }) => {
      const box = document.querySelector(wanted)?.getBoundingClientRect();
      return box?.width > 0 ? { x: (box.x + box.width * part) * devicePixelRatio, y: (box.y + box.height / 2) * devicePixelRatio } : null;
    }, { wanted: selector, part: share });
    if (!at) return null;
    const [left, top] = insideOf({ handle });
    const place = { x: Math.round(left + at.x), y: Math.round(top + at.y) };
    const now = JSON.stringify(place);
    const isStill = now === before;
    before = now;
    return isStill && place;
  });
}
const valueOf = (selector) => page.evaluate((wanted) => document.querySelector(wanted).value, selector);
async function emptySearch() {
  await hand.click(await onScreen(SEARCH));
  await hand.type(KEY.Control, hand.letter('a'));
  await hand.type(KEY.Backspace);
  await until('an empty field', async () => await valueOf(SEARCH) === '');
}

const failed = [];
async function check(name, work) {
  try {
    const said = await work();
    console.log(`ok      ${name}${said ? `: ${said}` : ''}`);
  } catch (error) {
    failed.push(name);
    console.log(`FAILED  ${name}: ${error.message}${error.cause ? ` (${error.cause.message})` : ''}`);
    pictureOfTheScreen(`failed-${failed.length}`);
    // What is still open would fail the next one too, and so would a window that is out of sight.
    hand.release();
    await hand.type(KEY.Escape);
    if (hand.isMinimized(handle)) restoreWithoutFocus({ handle });
  }
}
function pictureOfTheScreen(name) {
  const file = path.join(pictures, `${name}.png`);
  powershell('-Command', `Add-Type -AssemblyName System.Drawing; $picture = New-Object System.Drawing.Bitmap ${screen.width}, ${screen.height}; `
    + `[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size); $picture.Save('${file}')`);
}

/** Another program with a window, from which a file can be dragged. */
async function otherProgram(file, work) {
  const source = spawn('powershell', ['-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', besides('drag-source.ps1'), file], { stdio: 'inherit' });
  try {
    await until('the other window', () => windowStatesOf(source.pid).some((one) => one.isVisible && one.hasTitle));
    await sleep(300);
    return await work({ x: 80, y: 50 });
  } finally {
    source.kill();
  }
}

await check('a click brings the window to the front and the keyboard to the page', async () => {
  assert.equal(isInFront(), false, 'it was opened behind the others');
  await hand.click(await onScreen(SEARCH));
  await until('the window in front', isInFront);
  await hand.type(hand.letter('a'));
  await until('the letter', async () => await valueOf(SEARCH) === 'a');
});

await check('the keyboard comes back to the same field with the window', async () => {
  await emptySearch();
  await hand.type(hand.letter('a'));
  await otherProgram(program, async (place) => {
    const leave = async () => {
      // A press alone starts a drag there, and its release ends it.
      await hand.click(place);
      await until('the other window in front', () => !isInFront());
    };
    await leave();
    await hand.click(await onScreen(TITLE_BAR, 0.3));
    await until('the window in front by its title bar', isInFront);
    await hand.type(hand.letter('b'));
    await until('the second letter', async () => await valueOf(SEARCH) === 'ab');
    await leave();
    hand.bringToFront(handle);
    await until('the window in front by the taskbar', isInFront);
    await hand.type(hand.letter('c'));
    await until('the third letter', async () => await valueOf(SEARCH) === 'abc');
  });
  await emptySearch();
});

await check('the title bar moves the window', async () => {
  const before = hand.placeOf(handle);
  const from = await onScreen(TITLE_BAR, 0.3);
  await hand.pull(from, { x: from.x + 120, y: from.y + 90 });
  await until('the window to move', () => hand.placeOf(handle).x !== before.x);
  await sleep(200);
  const after = hand.placeOf(handle);
  assert.deepEqual([after.width, after.height], [before.width, before.height]);
  // Windows starts the move some pixels after the press.
  assert.ok(Math.abs(after.x - before.x - 120) <= 8 && Math.abs(after.y - before.y - 90) <= 8, JSON.stringify({ before, after }));
  await hand.pull({ x: from.x + 120, y: from.y + 90 }, from);
});

await check('a button in the title bar does not move it', async () => {
  const before = hand.placeOf(handle);
  const from = await onScreen(control(1));
  await hand.pull(from, { x: from.x - 100, y: from.y + 200 });
  await sleep(300);
  assert.deepEqual(hand.placeOf(handle), before);
});

await check('a double click makes it large, and small again', async () => {
  const before = hand.placeOf(handle);
  await hand.click(await onScreen(TITLE_BAR, 0.3), 'left', 2);
  await until('a large window', () => hand.isLarge(handle));
  await sleep(700);
  await hand.click(await onScreen(TITLE_BAR, 0.3), 'left', 2);
  await until('the size from before', () => !hand.isLarge(handle));
  assert.deepEqual(hand.placeOf(handle), before);
});

await check('it fills a half of the screen at the side, and the whole at the top', async () => {
  const before = hand.placeOf(handle);
  const from = await onScreen(TITLE_BAR, 0.3);
  await hand.pull(from, { x: 0, y: 500 }, 600);
  await until('the left half', () => {
    const { x, width } = hand.placeOf(handle);
    return Math.abs(x) <= 10 && Math.abs(width - screen.width / 2) <= 30;
  });
  // Windows may offer the other windows for the other half.
  await sleep(500);
  if (!isInFront()) await hand.type(KEY.Escape);
  const again = await onScreen(TITLE_BAR, 0.3);
  await hand.pull(again, { x: 900, y: 300 });
  await until('its size from before', () => Math.abs(hand.placeOf(handle).width - before.width) <= 2);
  await sleep(300);
  await hand.pull(await onScreen(TITLE_BAR, 0.3), { x: 900, y: 0 }, 600);
  await until('the whole screen', () => hand.isLarge(handle));
  await sleep(700);
  await hand.click(await onScreen(control(2)));
  await until('a small window', () => !hand.isLarge(handle));
});

await check('its buttons make it large, small, and minimize it', async () => {
  const before = hand.placeOf(handle);
  await hand.click(await onScreen(control(2)));
  await until('a large window', () => hand.isLarge(handle));
  await sleep(700);
  await hand.click(await onScreen(control(2)));
  await until('a small window', () => !hand.isLarge(handle));
  await sleep(700);
  const size = () => page.evaluate(() => [innerWidth, innerHeight]);
  const shown = await size();
  await hand.click(await onScreen(control(1)));
  await until('a minimized window', () => hand.isMinimized(handle));
  await sleep(700);
  assert.deepEqual(await size(), shown, 'its page keeps its size');
});

await check('a second start brings the minimized window back, and opens no other', async () => {
  const second = spawn(program, [LIKE_A_PERSON], { env, stdio: 'inherit' });
  const code = await Promise.race([new Promise((resolve) => { second.once('exit', resolve); }), sleep(20_000).then(() => 'still there')]);
  if (second.exitCode === null) second.kill();
  assert.equal(code, 0);
  await until('the window to come back', () => !hand.isMinimized(handle));
  await until('the window in front', isInFront);
});

await check('the right button on the title bar opens the menu of Windows', async () => {
  await hand.click(await onScreen(TITLE_BAR, 0.3), 'right');
  await until('the menu', hand.hasMenu);
  await hand.type(KEY.Escape);
  await until('no menu', () => !hand.hasMenu());
});

await check('its edges make it wider and higher', async () => {
  const before = hand.placeOf(handle);
  const [left, top] = insideOf({ handle });
  const inside = hand.insideSizeOf(handle);
  const right = { x: left + inside.width + 3, y: top + 300 };
  await hand.pull(right, { x: right.x + 60, y: right.y });
  await until('a wider window', () => hand.placeOf(handle).width >= before.width + 50);
  const above = { x: left + 300, y: top + 1 };
  await hand.pull(above, { x: above.x, y: above.y - 60 });
  await until('a higher window', () => hand.placeOf(handle).height >= before.height + 50);
  const below = { x: left + 300, y: hand.placeOf(handle).y + hand.placeOf(handle).height - 4 };
  await hand.pull(below, { x: below.x, y: below.y - 50 });
  await until('a lower edge that follows', () => hand.placeOf(handle).height <= before.height + 25);
  const uncornered = hand.placeOf(handle);
  const [cornerLeft, cornerTop] = insideOf({ handle });
  const corner = { x: cornerLeft + 4, y: cornerTop + 1 };
  await hand.pull(corner, { x: corner.x - 50, y: corner.y - 40 });
  await until('the upper corner to pull two edges', () => {
    const { width, height } = hand.placeOf(handle);
    return width >= uncornered.width + 40 && height >= uncornered.height + 30;
  });
  const now = hand.insideSizeOf(handle);
  await until('the page to fill it', () => page.evaluate((size) => innerWidth === size.width && innerHeight === size.height, now));
});

await check('the page hears the next press after the window was moved', async () => {
  const from = await onScreen(TITLE_BAR, 0.3);
  await hand.pull(from, { x: from.x - 40, y: from.y + 30 });
  await sleep(300);
  await page.evaluate(() => {
    window.pressed = [];
    for (const name of ['pointerdown', 'pointerup']) document.addEventListener(name, (event) => window.pressed.push(event.type), { once: true });
  });
  await hand.click(await onScreen('[data-swimlane-name="To Do"]'));
  await until('the press', () => page.evaluate(() => window.pressed.join() === 'pointerdown,pointerup'));
});

await check('Shift+F10 opens the menu of what has the focus', async () => {
  await page.evaluate(() => {
    window.menus = [];
    document.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      window.menus.push(event.target.dataset?.testid);
    }, { capture: true, once: true });
    document.querySelector('[data-testid="view-toggle-backlog"]').focus();
  });
  await hand.type(KEY.Shift, KEY.F10);
  await until('the menu', () => page.evaluate(() => window.menus.length > 0));
  assert.deepEqual(await page.evaluate(() => window.menus), ['view-toggle-backlog']);
});

await check('Paste of the menu puts the text in', async () => {
  powershell('-Command', "Set-Clipboard -Value 'from another program'");
  await hand.click(await onScreen(SEARCH), 'right');
  await until('the menu', hand.hasMenu);
  pictureOfTheScreen('menu');
  // Copy, Paste, a line, Select All.
  for (const code of [KEY.Down, KEY.Down, KEY.Enter]) await hand.type(code);
  await until('the text', async () => await valueOf(SEARCH) === 'from another program');
  await emptySearch();
});

await check('letters of another keyboard arrive, those of AltGr and of a dead key too', async () => {
  await emptySearch();
  hand.chooseKeyboard('00000407');
  try {
    await sleep(500);
    await hand.type(KEY.UDiaeresis);
    await hand.type(KEY.AltRight, hand.letter('q'));
    await hand.type(KEY.AltRight, hand.letter('e'));
    await hand.type(KEY.DeadAcute);
    await hand.type(hand.letter('e'));
    await until('the letters', async () => {
      const value = await valueOf(SEARCH);
      if (value !== '\u00fc@\u20ac\u00e9') throw new Error(`it has ${JSON.stringify(value)}`);
      return true;
    });
  } finally {
    hand.chooseKeyboard('00000409');
    await sleep(300);
    await emptySearch();
  }
});

await check('the buttons at the side of the mouse leave the page of the app alone', async () => {
  await page.evaluate(() => {
    window.sides = [];
    window.steps = 0;
    history.pushState(null, '');
    window.addEventListener('popstate', () => { window.steps += 1; });
    for (const name of ['pointerdown', 'pointerup']) window.addEventListener(name, (event) => window.sides.push(`${name.replace('pointer', '')} ${event.button}`), true);
  });
  const at = await onScreen('[data-swimlane-name="To Do"]');
  await hand.click(at, 'back');
  await hand.click(at, 'forward');
  await until('both buttons', () => page.evaluate(() => window.sides.length >= 4));
  await sleep(500);
  assert.deepEqual(await page.evaluate(() => [window.sides.join(), window.steps]), ['down 3,up 3,down 4,up 4', 0]);
});

/** Opens a Browser pane over the board, with some pages behind it. */
async function withPane(work) {
  const site = http.createServer((request, response) => {
    response.setHeader('content-type', 'text/html');
    response.end(`<title>${request.url}</title><body style="margin:0;background:#1a7f37;height:3000px">`);
  });
  await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
  const address = (name) => `http://127.0.0.1:${site.address().port}/${name}`;
  const pane = 7;
  const title = () => app.ask('pane.run', { key: pane, script: 'document.title' });
  try {
    const opened = await app.ask('pane.open', { key: pane, src: address('first'), partition: 'persist:kng-hand', allowsPopups: true, hearsFrames: false });
    await until('the first page', async () => await title() === '/first');
    for (const name of ['second', 'third']) await app.ask('pane.load', { key: pane, url: address(name) });
    const bounds = { x: 200, y: 160, width: 500, height: 300 };
    await page.evaluate(([number, place]) => window.__TAURI__.core.invoke('pane_place', { pane: number, place }), [
      opened.pane, { bounds, cuts: [], isShown: true, takesInput: true },
    ]);
    await sleep(1_000);
    const [left, top] = insideOf({ handle });
    const middle = { x: left + bounds.x + bounds.width / 2, y: top + bounds.y + bounds.height / 2 };
    await work({ middle, title, run: (script) => app.ask('pane.run', { key: pane, script }) });
  } finally {
    await app.ask('pane.act', { key: pane, act: 'close' });
    site.close();
  }
}

// The step back is the screen's to take, and this pane has no screen.
await check('a Browser pane hears the buttons at the side, and leaves its page by none', () => withPane(async ({ middle, title, run }) => {
  await run("window.sides = []; addEventListener('auxclick', (event) => window.sides.push(event.button))");
  await hand.click(middle, 'back');
  await sleep(1_000);
  await hand.click(middle, 'forward');
  await sleep(1_000);
  assert.equal(await title(), '/third');
  assert.equal(await run('window.sides.join()'), '3,4');
}));

/** Three turns in and three out, with Ctrl held. A scale that is counted wrong adds up, and shows at the third turn at the latest. */
async function zoomByTurns(scale, first) {
  const near = (wanted) => async () => {
    const has = await scale();
    if (Math.abs(has - wanted) < 0.01) return true;
    throw new Error(`the page is drawn at ${has}, not at ${wanted}, and was at ${first} before`);
  };
  for (const [turn, times] of [[1, 1.1], [1, 1.21], [1, 1.331], [-1, 1.21], [-1, 1.1], [-1, 1]]) {
    hand.turnWheel(turn);
    await until(`${times} times the first size`, near(first * times));
    // Chromium zooms by itself before the app does, and a turn that counts twice only shows after the first zoom.
    await sleep(500);
    await near(first * times)();
  }
}

await check('the wheel zooms a Browser pane while Ctrl is held, unless its page takes the wheel', () => withPane(async ({ middle, run }) => {
  const scale = async () => Number(await run('devicePixelRatio'));
  await hand.click(middle);
  const first = await scale();
  hand.turnWheel(-1);
  await until('the page to scroll', async () => Number(await run('scrollY')) > 0);
  assert.equal(await scale(), first, 'the wheel alone zooms nothing');
  await hand.whileHeld(KEY.Control, async () => {
    await zoomByTurns(scale, first);
    await run("window.turns = []; addEventListener('wheel', (event) => { event.preventDefault(); window.turns.push(event.cancelable); }, { passive: false }); 1");
    // Of turns that follow each other closely Chromium lets a page take only the first, and this one is a new turn.
    await sleep(1_500);
    hand.turnWheel(1);
    await until('the page to hear the wheel', async () => Number(await run('window.turns.length')) > 0);
    await sleep(500);
  });
  assert.equal(await run('window.turns.join()'), 'true', 'the page can take the wheel');
  assert.equal(await scale(), first);
}));

await check('Ctrl+V puts a text of another program into a password field of a Browser pane', () => withPane(async ({ middle, run }) => {
  await run(`document.body.innerHTML = '<input type="password" autocomplete="current-password" style="position:fixed;inset:0;width:100%">';
    window.heard = []; for (const kind of ['paste', 'input']) document.querySelector('input').addEventListener(kind, () => window.heard.push(kind)); 1`);
  powershell('-Command', "Set-Clipboard -Value 'a made-up one'");
  await hand.click(middle);
  await until('the keyboard in the field', async () => await run('document.activeElement.type') === 'password');
  await hand.type(KEY.Control, hand.letter('v'));
  await until('the text', async () => {
    const value = await run("document.querySelector('input').value");
    if (value !== 'a made-up one') throw new Error(`the field has ${JSON.stringify(value)}`);
    return true;
  });
  assert.equal(await run('window.heard.join()'), 'paste,input', 'the page hears of it as of any paste');
}));

const dropped = path.join(home, 'dropped file \u00e9.txt');
fs.writeFileSync(dropped, 'twelve bytes');
const GIVEN = { name: path.basename(dropped), type: 'text/plain', text: 'twelve bytes', where: dropped };
/** What a screen gets of a file: its name and its bytes, and where it is, as `screen/desktop/file_paths.rs` asks. */
await page.evaluate(() => {
  window.given = [];
  for (const kind of ['drop', 'paste']) {
    document.addEventListener(kind, (event) => {
      if (!window.takesFiles) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const [file] = (event.dataTransfer ?? event.clipboardData).files;
      if (!file) {
        window.given.push({ kind });
        return;
      }
      const asked = { name: file.name, size: file.size, modified: file.lastModified, isPasted: kind === 'paste' };
      Promise.all([file.text().catch(() => 'cannot be read'), window.__TAURI__.core.invoke('file_path', asked)])
        .then(([text, where]) => window.given.push({ kind, name: file.name, type: file.type, text, where }));
    }, true);
  }
  document.addEventListener('dragover', (event) => { if (window.takesFiles) event.preventDefault(); }, true);
});
const withFiles = async (work) => {
  await page.evaluate(() => { window.takesFiles = true; });
  try {
    return await work();
  } finally {
    await page.evaluate(() => { window.takesFiles = false; window.given.length = 0; });
  }
};
const nextGiven = async (what) => {
  await until(what, () => page.evaluate(() => window.given.length > 0));
  return page.evaluate(() => window.given.splice(0));
};

await check('a dropped file has its bytes and its path', () => withFiles(() => otherProgram(dropped, async (place) => {
  for (const time of ['first', 'second']) {
    await hand.pull(place, await onScreen('[data-board-lanes]', 0.4), 600);
    assert.deepEqual(await nextGiven(`the ${time} drop`), [{ kind: 'drop', ...GIVEN }]);
  }
})));

await check('a dropped folder is no empty file', () => withFiles(async () => {
  const folder = path.join(home, 'a folder');
  fs.mkdirSync(folder);
  await otherProgram(folder, async (place) => {
    await hand.pull(place, await onScreen('[data-board-lanes]', 0.4), 600);
    const [given] = await nextGiven('the folder');
    assert.deepEqual([given.name, given.text], ['a folder', 'cannot be read']);
  });
}));

await check('a pasted file has its bytes and its path', () => withFiles(async () => {
  powershell('-Command', `Set-Clipboard -LiteralPath '${dropped}'`);
  await hand.click(await onScreen(SEARCH));
  await hand.type(KEY.Control, hand.letter('v'));
  assert.deepEqual(await nextGiven('the paste'), [{ kind: 'paste', ...GIVEN }]);
}));

await check('a copied picture goes into a new task', async () => {
  powershell('-STA', '-Command', 'Add-Type -AssemblyName System.Windows.Forms, System.Drawing; $picture = New-Object System.Drawing.Bitmap 300, 200; '
    + '[System.Drawing.Graphics]::FromImage($picture).Clear([System.Drawing.Color]::Teal); [System.Windows.Forms.Clipboard]::SetDataObject($picture, $true)');
  await app.press('[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]');
  await hand.click(await onScreen('[data-testid="new-task-dialog"] textarea'));
  await hand.type(KEY.Control, hand.letter('v'));
  const size = await page.waitFor(() => {
    const picture = document.querySelector('[data-testid="new-task-dialog"] img[alt]');
    return picture?.naturalWidth ? [picture.naturalWidth, picture.naturalHeight] : null;
  }, undefined, { timeoutMs: 20_000, what: 'the picture in the dialog' });
  assert.deepEqual(size, [300, 200]);
  await hand.type(KEY.Escape);
  // A dialog with something in it asks first.
  await until('no dialog', () => page.evaluate(() => {
    [...document.querySelectorAll('button')].find((one) => one.textContent.trim() === 'Discard')?.click();
    return !document.querySelector('[data-testid="new-task-dialog"]');
  }));
});

await check('a screen reader finds the buttons by their names', async () => {
  const names = JSON.parse(powershell('-File', besides('named-buttons.ps1'), String(handle)));
  const wanted = await page.evaluate(() => [...document.querySelectorAll('button[aria-label]')].map((one) => one.ariaLabel));
  assert.ok(wanted.some((name) => names.includes(name)), `it finds ${JSON.stringify(names)}, and the page has ${JSON.stringify(wanted)}`);
  return `${names.length} buttons`;
});

await check('the page may use the microphone and play a sound without a click', async () => {
  const said = await page.evaluate(async () => {
    const microphone = await navigator.mediaDevices.getUserMedia({ audio: true }).then((stream) => {
      for (const track of stream.getTracks()) track.stop();
      return 'taken';
    }, (error) => error.name);
    const sound = new AudioContext();
    await Promise.race([sound.resume(), new Promise((resolve) => { setTimeout(resolve, 3_000); })]);
    return { microphone, sound: sound.state };
  });
  // These computers have none, and a page that is refused hears `NotAllowedError`.
  assert.ok(['taken', 'NotFoundError'].includes(said.microphone), JSON.stringify(said));
  assert.equal(said.sound, 'running');
  return said.microphone;
});

await check('dark mode of Windows reaches the page', async () => {
  const settings = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize';
  const isDark = () => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches);
  const choose = (light) => {
    execFileSync('reg', ['add', settings, '/v', 'AppsUseLightTheme', '/t', 'REG_DWORD', '/d', light, '/f']);
    hand.tellOfColors();
  };
  const before = await isDark();
  try {
    choose(before ? '1' : '0');
    await until('the other colors', async () => await isDark() !== before);
  } finally {
    choose(before ? '0' : '1');
  }
  await until('the colors from before', async () => await isDark() === before);
});

await check('another scaling of the screen reaches the window, its page and its title bar', async () => {
  const first = hand.scaleOf(handle);
  assert.ok(hand.scaleScreen(1), 'Windows changes the scaling');
  try {
    await until('another scaling', () => hand.scaleOf(handle) !== first);
    const scale = hand.scaleOf(handle);
    await until('the page to follow', () => page.evaluate((wanted) => Math.abs(devicePixelRatio - wanted) < 0.01, scale));
    await until('the page to fill the window', async () => {
      const { width, height } = hand.insideSizeOf(handle);
      const shown = await page.evaluate(() => [innerWidth * devicePixelRatio, innerHeight * devicePixelRatio]);
      return Math.abs(shown[0] - width) <= 2 && Math.abs(shown[1] - height) <= 2;
    });
    const before = hand.placeOf(handle);
    const from = await onScreen(TITLE_BAR, 0.3);
    await hand.pull(from, { x: from.x - 60, y: from.y + 40 });
    await until('the title bar to move it', () => hand.placeOf(handle).x < before.x - 40);
    await hand.click(await onScreen(SEARCH));
    await hand.type(hand.letter('a'));
    await until('a letter where the press was', async () => await valueOf(SEARCH) === 'a');
    await withPane(async ({ middle, run }) => {
      const drawnAt = async () => Number(await run('devicePixelRatio'));
      await hand.click(middle);
      await until('the pane to follow', async () => Math.abs(await drawnAt() - scale) < 0.01);
      await hand.whileHeld(KEY.Control, () => zoomByTurns(drawnAt, scale));
    });
    return `${first} to ${scale}`;
  } finally {
    hand.scaleScreen(0);
    await until('the scaling from before', () => hand.scaleOf(handle) === first);
  }
});

await check('its cross closes it', async () => {
  await hand.click(await onScreen(control(3)));
  const code = await Promise.race([app.ended(), sleep(15_000).then(() => 'still there')]);
  assert.equal(code, 0);
});

app.kill();
console.log(stopAtTheEnd(program, env));
console.log(failed.length === 0 ? 'The hand: passed' : `The hand: ${failed.length} failed: ${failed.join('; ')}`);
process.exit(failed.length === 0 ? process.exitCode ?? 0 : 1);
