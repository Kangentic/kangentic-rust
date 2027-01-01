// What the system does with the port's window on Linux: its title bar, its edges, its menu, files from other programs, a
// picture of the page, the microphone, and movement. The debugging protocol only speaks to the page, so the hand here is xdotool's,
// which the window cannot tell from a person's.
//
//   node scripts/port-box/window-system.mjs <the program> <a folder for pictures>
//
// window.mjs starts it, in the container only. It plays every check, and ends with the ones that failed.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { sleep } from '../port-bench/cdp.mjs';
import { KEYS } from '../port-bench/app-window.mjs';
import { openLinuxWindow, processesOf } from '../port-bench/linux-window.mjs';

const [program, pictures] = process.argv.slice(2).map((place) => path.resolve(place));
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'window-system-'));
const data = path.join(home, 'data');
const settings = path.join(home, 'settings');
fs.mkdirSync(data);
// A form shows the effort only for an agent that is there. The mock says its version and its help, and nothing starts it here.
// The first start of a version opens the page of what is new, some moments later and over whatever is played then.
fs.writeFileSync(path.join(data, 'config.json'), JSON.stringify({
  agent: { cliPaths: { claude: path.resolve('tests/fixtures/mock-claude.js') } },
  lastWhatsNewShownVersion: JSON.parse(fs.readFileSync('package.json', 'utf8')).version,
}));
fs.mkdirSync(path.join(settings, 'gtk-3.0'), { recursive: true });
fs.mkdirSync(pictures, { recursive: true });
// A desktop that asks for less movement, which 0.74.0 does not follow.
fs.writeFileSync(path.join(settings, 'gtk-3.0', 'settings.ini'), '[Settings]\ngtk-enable-animations=0\n');

const x = (...words) => execFileSync('xdotool', words.map(String), { encoding: 'utf8' }).trim();
const placeOf = (window) => Object.fromEntries(x('getwindowgeometry', '--shell', window).split('\n')
  .map((line) => line.split('=')).map(([name, value]) => [name.toLowerCase(), Number(value)]));
/** Asks again until it is true, because the window manager answers in its own time. */
async function until(what, isTrue) {
  for (let turn = 0; turn < 100; turn += 1) {
    if (await isTrue()) return;
    await sleep(50);
  }
  throw new Error(`waited 5 s for ${what}`);
}
async function pull(from, to, rest = 0) {
  x('mousemove', from.x, from.y);
  await sleep(50);
  sent.push([Date.now(), 'press', from.x]);
  x('mousedown', 1);
  for (let step = 1; step <= 10; step += 1) {
    x('mousemove', Math.round(from.x + (to.x - from.x) * step / 10), Math.round(from.y + (to.y - from.y) * step / 10));
    await sleep(30);
  }
  // What is dragged from another program is asked about first, and the page hears of it at the next movement. A hand never
  // holds quite still.
  if (rest > 0) {
    await sleep(rest);
    for (const step of [1, 2, 0]) {
      x('mousemove', to.x + step, to.y);
      await sleep(100);
    }
  }
  sent.push([Date.now(), 'release', to.x]);
  x('mouseup', 1);
}
/** What the hand did, for `heardOf`. */
const sent = [];

/**
 * A sound server with one microphone, which plays a tone. The container has no sound of its own. As on every desktop it
 * has an output too, and be it one that nobody hears: an `AudioContext` plays into one.
 * The tone goes through an output, whose sound the microphone takes. `module-sine-source` is no stand-in for a real one: it gives
 * two seconds at once, whatever a program asks for, and a program has room for 0.4 s.
 */
const TONE = 440;
const soundServer = path.join(home, 'sound');
fs.writeFileSync(path.join(home, 'sound.pa'), [
  `load-module module-native-protocol-unix auth-anonymous=1 socket=${soundServer}`,
  'load-module module-null-sink sink_name=quiet', 'set-default-sink quiet',
  'load-module module-null-sink sink_name=voice', `load-module module-sine sink=voice frequency=${TONE}`,
  'load-module module-remap-source source_name=microphone master=voice.monitor', 'set-default-source microphone', '',
].join('\n'));
const sound = spawn('pulseaudio', ['-n', '--daemonize=no', '--exit-idle-time=-1', '--disable-shm=yes', '--log-target=stderr',
  `--file=${path.join(home, 'sound.pa')}`],
{ stdio: ['ignore', fs.openSync(path.join(pictures, 'sound.log'), 'w'), fs.openSync(path.join(pictures, 'sound.log'), 'a')] });
process.once('exit', () => sound.kill());
await until('the sound server', () => fs.existsSync(soundServer));
/** A Wayland desktop that counts who comes to it, and shows nobody anything. */
const waylandSocket = path.join(home, 'wayland');
let waylandGuests = 0;
const wayland = net.createServer((guest) => { waylandGuests += 1; guest.on('error', () => {}); guest.destroy(); });
await new Promise((resolve) => { wayland.listen(waylandSocket, resolve); });
wayland.unref();
const env = { ...process.env, WAYLAND_DISPLAY: waylandSocket, XDG_SESSION_TYPE: 'wayland', KANGENTIC_DATA_DIR: data, XDG_CONFIG_HOME: settings, PULSE_SERVER: `unix:${soundServer}` };

const opened = await openLinuxWindow({ executable: program, env });
const { page } = opened;
await page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
/** The app's window, once it is there. xdotool fails when there is none, and when any window goes while it looks at them all. */
async function windowOfTheApp() {
  let found = '';
  await until('the window of X11', () => {
    try { found = x('search', '--name', 'Kangentic Port').split('\n').at(-1); } catch { return false; }
    return found !== '';
  });
  return found;
}
const window = await windowOfTheApp();
/** The middle of an element, or a part of it, on the screen, once it stands still. A panel slides in. */
async function onScreen(selector, share = 0.5) {
  const read = () => page.waitFor(({ wanted, part }) => {
    const box = document.querySelector(wanted)?.getBoundingClientRect();
    return box?.width > 0 && { x: box.x + box.width * part, y: box.y + box.height / 2 };
  }, { wanted: selector, part: share }, { what: selector });
  let at = await read();
  await until(`${selector} to stand still`, async () => {
    const before = at;
    await sleep(50);
    at = await read();
    return at.x === before.x && at.y === before.y;
  });
  const place = placeOf(window);
  return { x: Math.round(place.x + at.x), y: Math.round(place.y + at.y) };
}
/** `work`, and when it fails also what the hand did and what the page heard of it, in ms from the first. */
const withHeard = (work) => async () => {
  sent.length = 0;
  await page.evaluate(() => {
    window.heardPointer = [];
    if (window.hearsPointer) return;
    window.hearsPointer = true;
    for (const name of ['pointerdown', 'pointermove', 'pointerover', 'pointerup', 'pointercancel', 'blur']) {
      window.addEventListener(name, (event) => window.heardPointer.push([Date.now(), name.replace('pointer', ''), event.clientX, event.buttons]), true);
    }
  });
  try {
    return await work();
  } catch (error) {
    const all = [...sent, ...await page.evaluate(() => window.heardPointer)].sort(([one], [other]) => one - other);
    const lines = all.map(([at, ...what]) => `${at - all[0][0]} ${what.join(' ')}`);
    throw new Error(`${error.message}\n  ${lines.join(', ')}`, { cause: error });
  }
};
const TITLE_BAR = '[style*="-webkit-app-region:drag"]';

const failed = [];
async function check(name, work) {
  try {
    const said = await work();
    console.log(`passed  ${name}${said ? `: ${said}` : ''}`);
  } catch (error) {
    failed.push(name);
    console.log(`FAILED  ${name}: ${error.message}`);
  }
}

await check('the window is one of X11, also beside a Wayland that is named', () => {
  assert.match(execFileSync('xprop', ['-id', window, 'WM_CLASS'], { encoding: 'utf8' }), /kangentic/i);
  assert.equal(waylandGuests, 0, 'nobody asked the Wayland desktop');
});

await check('movement does not follow the system', async () => {
  assert.equal(await page.evaluate(() => matchMedia('(prefers-reduced-motion: reduce)').matches), false);
});

await check('nothing of the window goes to what it starts', () => {
  // It runs from a copy in the data folder, so that a build can replace the program.
  const copies = fs.readdirSync(path.join(data, 'core'), { recursive: true }).map((name) => path.join(data, 'core', name));
  const [core] = copies.flatMap((copy) => processesOf(fs.realpathSync(copy), ([word]) => word === 'core'));
  assert.ok(core, 'there is a core');
  const names = fs.readFileSync(`/proc/${core.pid}/environ`, 'utf8').split('\0').map((entry) => entry.split('=')[0]);
  assert.deepEqual(names.filter((name) => /^(GDK_|GTK_|WEBKIT_)/.test(name)), []);
});

/** The processes of its Chromium, with their words. */
const browserProcesses = () => fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((pid) => {
  try {
    // By the program and not by the first word, which is `/proc/self/exe` for some.
    if (path.basename(fs.readlinkSync(`/proc/${pid}/exe`)) !== 'kangentic-chromium') return [];
    // Those that draw a page have their words written down anew, with a space between them.
    return [{ pid: Number(pid), words: fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').split(/[\0 ]/) }];
  } catch {
    return [];
  }
});

await check('the ready-made Chromium draws the page, and no other browser is there', () => {
  assert.ok(browserProcesses().some(({ words }) => words.includes('--type=renderer')), 'the page has a process');
  const names = fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).map((pid) => {
    try { return fs.readFileSync(`/proc/${pid}/comm`, 'utf8').trim(); } catch { return ''; }
  });
  assert.deepEqual(names.filter((name) => name.startsWith('WebKit')), []);
});

const onlyOwnPort = () => {
  // Another program could reach whatever does, and type into a terminal through it.
  const listening = new Map(['tcp', 'tcp6'].flatMap((kind) => fs.readFileSync(`/proc/net/${kind}`, 'utf8').trim().split('\n').slice(1))
    .map((line) => line.trim().split(/\s+/)).filter(([, , , state]) => state === '0A')
    .map(([, local, , , , , , , , inode]) => [`socket:[${inode}]`, Number.parseInt(local.split(':').at(-1), 16)]));
  const portsOf = (pid) => fs.readdirSync(`/proc/${pid}/fd`).flatMap((name) => {
    try { return listening.get(fs.readlinkSync(`/proc/${pid}/fd/${name}`)) ?? []; } catch { return []; }
  });
  const ports = new Set([opened.pid, ...browserProcesses().map(({ pid }) => pid)].flatMap(portsOf));
  assert.deepEqual([...ports], [opened.port]);
};
await check('nothing listens for the page but the port of this check', onlyOwnPort);

await check('a frame in the page cannot ask the app anything', async () => {
  // One that is shut in belongs to no site and says itself what it has. One of the app's own address holds a style sheet, and
  // the page looks into it.
  const names = ['__TAURI__', '__TAURI_INTERNALS__', '__KANGENTIC_CALL__'];
  const found = await page.evaluate(async (wanted) => {
    const open = (what, fill, listen) => new Promise((resolve, reject) => {
      const frame = document.createElement('iframe');
      const late = setTimeout(() => reject(new Error(`${what} did not answer in 10 s`)), 10_000);
      listen(frame, (answer) => { clearTimeout(late); frame.remove(); resolve(answer); });
      fill(frame);
      document.body.append(frame);
    });
    const other = await open('the frame that is shut in', (frame) => {
      frame.sandbox = 'allow-scripts';
      frame.srcdoc = `<script>parent.postMessage({ origin, has: ${JSON.stringify(wanted)}.filter((name) => name in window) }, '*')</script>`;
    }, (frame, answer) => window.addEventListener('message', ({ source, data }) => { if (source === frame.contentWindow) answer(data); }));
    const sheet = document.querySelector('link[rel="stylesheet"]').href;
    const own = await open('the frame of the app', (frame) => { frame.src = sheet; }, (frame, answer) => frame.addEventListener('load', () => {
      const inside = frame.contentWindow;
      answer({ at: inside.location.href === sheet, has: wanted.filter((name) => name in inside) });
    }));
    return { page: '__TAURI__' in window, other, own };
  }, names);
  assert.deepEqual(found, { page: true, other: { origin: 'null', has: [] }, own: { at: true, has: [] } });
});

await check('without a graphics card the page gets no WebGL, as in 0.74.0', async () => {
  assert.ok(!fs.existsSync('/dev/dri'), 'there is no card');
  assert.equal(await page.evaluate(() => document.createElement('canvas').getContext('webgl2')), null);
});

await check('the title bar moves the window', async () => {
  const before = placeOf(window);
  const from = await onScreen(TITLE_BAR, 0.3);
  await pull(from, { x: from.x + 120, y: from.y + 90 });
  await until('the window to move', () => placeOf(window).x !== before.x);
  await sleep(200);
  const after = placeOf(window);
  assert.deepEqual([after.width, after.height], [before.width, before.height]);
  assert.ok(Math.abs(after.x - before.x - 120) <= 2 && Math.abs(after.y - before.y - 90) <= 2, JSON.stringify({ before, after }));
  return `${after.x - before.x}, ${after.y - before.y}`;
});

await check('a button in the title bar does not move it', async () => {
  const before = placeOf(window);
  const from = await onScreen('[data-testid="window-controls"] button');
  await pull(from, { x: from.x - 100, y: from.y + 200 });
  await sleep(300);
  assert.deepEqual(placeOf(window), before);
});

await check('a double click makes it large, and small again', async () => {
  const before = placeOf(window);
  const press = async () => {
    const at = await onScreen(TITLE_BAR, 0.3);
    x('mousemove', at.x, at.y, 'click', '--repeat', 2, '--delay', 60, 1);
  };
  await press();
  await until('a large window', () => placeOf(window).width === 1920);
  await sleep(600);
  await press();
  await until('the size from before', () => placeOf(window).width === before.width);
});

/** Presses one of the three buttons at the end of a title bar: 1 is minimize and 2 is maximize. */
const pressControl = async (number) => {
  const at = await onScreen(`[data-testid="window-controls"] button:nth-of-type(${number})`);
  x('mousemove', at.x, at.y, 'click', 1);
};
const isMinimized = () => /Iconic|HIDDEN/.test(execFileSync('xprop', ['-id', window, 'WM_STATE', '_NET_WM_STATE'], { encoding: 'utf8' }));

await check('its button makes it large, and small again', async () => {
  const before = placeOf(window);
  await pressControl(2);
  await until('a large window', () => placeOf(window).width === 1920);
  await sleep(600);
  await pressControl(2);
  await until('the size from before', () => placeOf(window).width === before.width);
});

await check('its button minimizes it, and it comes back', async () => {
  const before = placeOf(window);
  await pressControl(1);
  await until('a minimized window', isMinimized);
  x('windowmap', window, 'windowactivate', window);
  await until('the window to come back', () => !isMinimized());
  await until('its place from before', () => placeOf(window).width === before.width);
});

await check('the page hears the next press after the window was moved', async () => {
  const from = await onScreen(TITLE_BAR, 0.3);
  await pull(from, { x: from.x - 40, y: from.y - 20 });
  await sleep(300);
  await page.evaluate(() => {
    window.pressed = [];
    for (const name of ['pointerdown', 'pointerup']) document.addEventListener(name, (event) => window.pressed.push(event.type), { once: true });
  });
  const at = await onScreen('[data-swimlane-name="To Do"]');
  x('mousemove', at.x, at.y, 'click', 1);
  await until('the press', () => page.evaluate(() => window.pressed.join() === 'pointerdown,pointerup'));
});

await check('a key presses a button after a click on the title bar', async () => {
  const at = await onScreen(TITLE_BAR, 0.3);
  x('mousemove', at.x, at.y, 'click', 1);
  await sleep(500);
  for (const [view, key] of [['backlog', 'Return'], ['board', 'space']]) {
    await page.evaluate((id) => {
      const button = document.querySelector(`[data-testid="${id}"]`);
      window.clicks = 0;
      button.addEventListener('click', () => { window.clicks += 1; }, { once: true });
      button.focus();
    }, `view-toggle-${view}`);
    x('key', key);
    await until(`${view} by ${key}`, () => page.evaluate(() => window.clicks === 1));
  }
});

await check('its edge makes it wider', async () => {
  const before = placeOf(window);
  const from = { x: before.x + before.width - 2, y: before.y + 400 };
  await pull(from, { x: from.x + 100, y: from.y });
  await until('a wider window', () => placeOf(window).width > before.width + 60);
  return `${before.width} to ${placeOf(window).width}`;
});

await check('Shift+F10 opens the menu of what has the focus', async () => {
  await page.evaluate(() => {
    window.menus = [];
    document.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      const { x, y, width, height } = event.target.getBoundingClientRect();
      window.menus.push(event.target.dataset?.testid, Math.abs(event.clientX - x - width / 2) < 2 && Math.abs(event.clientY - y - height / 2) < 2);
    }, { capture: true, once: true });
    document.querySelector('[data-testid="view-toggle-backlog"]').focus();
  });
  x('key', 'shift+F10');
  await until('the menu', () => page.evaluate(() => window.menus.length > 0));
  assert.deepEqual(await page.evaluate(() => window.menus), ['view-toggle-backlog', true]);
});

await check('a button that is disabled says why under the mouse', async () => {
  const add = '[data-testid="add-priority"]';
  const press = async (selector) => {
    await onScreen(selector);
    await page.evaluate((wanted) => document.querySelector(wanted).click(), selector);
    await sleep(300);
  };
  await press('[data-testid="view-toggle-backlog"]');
  await press('[data-testid="manage-priorities-btn"]');
  for (let more = 0; more < 7 && !await page.evaluate((wanted) => document.querySelector(wanted)?.disabled, add); more += 1) await press(add);
  await page.evaluate((wanted) => {
    window.heard = [];
    const button = document.querySelector(wanted);
    for (const name of ['pointerenter', 'pointermove', 'mouseenter', 'mousemove']) button.addEventListener(name, () => window.heard.push(name), { once: true });
  }, add);
  const at = await onScreen(add);
  for (const away of [80, 40, 4, 0]) {
    x('mousemove', at.x, at.y + away);
    await sleep(60);
  }
  const tip = () => page.evaluate(() => document.querySelector('[data-tooltip]')?.textContent ?? '');
  try {
    await until('the tip', async () => await tip() === 'Up to 7 levels');
  } catch (error) {
    const state = await page.evaluate((wanted) => ({ disabled: document.querySelector(wanted)?.disabled, heard: window.heard }), add);
    throw new Error(`${error.message}: ${JSON.stringify({ ...state, tip: await tip() })}`, { cause: error });
  } finally {
    x('mousemove', at.x, at.y + 200);
    await page.press(KEYS.Escape);
    await sleep(300);
    await press('[data-testid="view-toggle-board"]');
  }
});
/** Closes the settings also when a check failed, so the next one starts from the board. */
const inSettings = (tab, work) => async () => {
  await openSettings(tab);
  try {
    return await work();
  } finally {
    await closeSettings();
  }
};
const openSettings = async (tab) => {
  await onScreen('[data-testid="settings-button"]');
  await page.evaluate(() => document.querySelector('[data-testid="settings-button"]').click());
  const press = (name) => page.evaluate((wanted) => {
    const button = [...document.querySelectorAll('[data-testid="settings-panel"] button')].find((one) => one.textContent.trim() === wanted);
    button?.click();
    return Boolean(button);
  }, name);
  await until(`the tab ${tab}`, () => press(tab));
};
const closeSettings = async () => {
  for (let more = 0; more < 3 && await page.evaluate(() => Boolean(document.querySelector('[data-testid="settings-panel"]'))); more += 1) {
    await page.press(KEYS.Escape);
    await sleep(400);
  }
};

await check('the font of the terminal is one of this computer', inSettings('Terminal', async () => {
  const fonts = (...pattern) => new Set(execFileSync('fc-list', [...pattern, 'family'], { encoding: 'utf8' })
    .split('\n').map((line) => line.split(',')[0].trim()).filter(Boolean));
  // The arrow beside the field comes with the fonts. Before that a click on the field opens nothing, as in the original.
  await until('the arrow of the fonts', () => page.evaluate(() => Boolean(document.querySelector('[data-testid="terminal-font-family"] ~ * button, [data-testid="terminal-font-family"] ~ button'))));
  const field = await onScreen('[data-testid="terminal-font-family"]');
  x('mousemove', field.x, field.y, 'click', 1);
  const shown = () => page.evaluate(() => [...document.querySelectorAll('[data-testid^="terminal-font-family-option-"]')]
    .map((one) => one.dataset.testid.replace('terminal-font-family-option-', '')));
  await until('the fonts', async () => (await shown()).length > 1);
  const names = await shown();
  const [all, fixed] = [fonts(':'), fonts(':spacing=100')];
  console.log(`  ${names.length} fonts to choose, of ${all.size} here: ${names.slice(0, 6).join(', ')}`);
  assert.ok([...fixed].some((name) => names.includes(name)), `none of ${[...fixed].join(', ')}`);
  assert.deepEqual(names.filter((name) => ['Monospace', 'Sans', 'Serif'].includes(name)), []);
  const uneven = [...all].filter((name) => /\b(Sans|Serif)\b/.test(name) && !/Mono/.test(name) && !fixed.has(name));
  assert.ok(uneven.length > 0, 'this computer has a font whose letters differ in width');
  assert.deepEqual(uneven.filter((name) => names.includes(name)), []);
}));

await check('a number field shows its arrows only under the mouse', inSettings('Terminal', async () => {
  const field = '[data-testid="settings-panel"] input[type="number"]';
  const brightest = async (name) => {
    const said = await page.evaluate((wanted) => {
      const { x: left, y: top, width, height } = document.querySelector(wanted).getBoundingClientRect();
      const params = JSON.stringify({ rect: { x: left + width / 2, y: top + 4, width: width / 2 - 4, height: height - 8 } });
      return window.__TAURI__.core.invoke('core_request', { name: 'window:captureRegion', params });
    }, field);
    const file = path.join(pictures, `number-${name}.jpg`);
    fs.writeFileSync(file, Buffer.from(/base64,([\w+/=]+)/.exec(said)[1], 'base64'));
    return Number(execFileSync('identify', ['-format', '%[fx:maxima]', file], { encoding: 'utf8' }));
  };
  const at = await onScreen(field);
  x('mousemove', at.x, at.y - 200);
  await sleep(300);
  const away = await brightest('away');
  x('mousemove', at.x, at.y);
  await sleep(300);
  const under = await brightest('under');
  assert.ok(away < 0.5 && under > 0.7, JSON.stringify({ away, under }));
}));

await check('the buttons at the side of the mouse reach the page as in Chromium', inSettings('Hotkeys', async () => {
  const at = await onScreen('[data-testid="settings-panel"] h2');
  x('mousemove', at.x, at.y);
  await sleep(100);
  await page.evaluate(() => {
    window.sides = [];
    for (const name of ['pointerdown', 'pointermove', 'pointerup']) {
      window.addEventListener(name, (event) => window.sides.push(`${name.replace('pointer', '')} ${event.button} ${event.buttons}`), true);
    }
  });
  const heard = () => page.evaluate(() => window.sides);
  for (const [button, own, held] of [[8, 3, 8], [9, 4, 16]]) {
    await page.evaluate(() => { window.sides.length = 0; });
    x('mousedown', button);
    await sleep(100);
    x('mousemove', at.x + 5, at.y);
    await sleep(100);
    x('mousemove', at.x, at.y);
    await sleep(100);
    x('mouseup', button);
    await until(`the end of button ${button}`, async () => (await heard()).some((one) => one.startsWith('up')));
    const all = await heard();
    assert.deepEqual([all[0], all.at(-1)], [`down ${own} ${held}`, `up ${own} 0`], all.join(', '));
    const moves = all.slice(1, -1);
    assert.ok(moves.length > 0 && moves.every((one) => one.startsWith('move ') && one.endsWith(` ${held}`)), all.join(', '));
    await page.evaluate(() => { window.sides.length = 0; });
    x('click', '--repeat', 2, '--delay', 80, button);
    await sleep(500);
    const twice = (await heard()).filter((one) => !one.startsWith('move')).map((one) => one.split(' ')[0]);
    assert.deepEqual(twice, ['down', 'up', 'down', 'up'], `button ${button} twice`);
  }
  // The field for a new shortcut takes one, and shows its name.
  const row = '[data-testid="settings-panel"] [data-testid="key-capture-input"]';
  await onScreen(row);
  const count = () => page.evaluate(() => (document.querySelector('[data-testid="settings-panel"]').textContent.match(/Back Click/g) ?? []).length);
  const before = await count();
  await page.evaluate((wanted) => document.querySelector(wanted).click(), row);
  await sleep(200);
  x('click', 8);
  await until('the button as a shortcut', async () => await count() > before);
}));
await check('a menu under a field is as wide as the field', inSettings('Git', async () => {
  const field = await onScreen('[data-testid="branch-picker-input"]');
  x('mousemove', field.x, field.y, 'click', 1);
  await onScreen('[data-testid="branch-picker-dropdown"]');
  await sleep(400);
  const [wide, menu] = await page.evaluate(() => ['branch-picker-input', 'branch-picker-dropdown']
    .map((id) => { const { x: left, width } = document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect(); return { left, width }; }));
  assert.ok(Math.abs(wide.width - menu.width) <= 2 && Math.abs(wide.left - menu.left) <= 2, JSON.stringify({ wide, menu }));
}));

await check('the arrow down opens the prompts and stands on the first one', async () => {
  const picker = '[data-testid="board-prompts-picker"]';
  const focused = () => page.evaluate(() => document.activeElement?.dataset.testid ?? document.activeElement?.tagName);
  await onScreen(picker);
  await page.evaluate((wanted) => document.querySelector(wanted).focus(), picker);
  x('key', 'Down');
  await until('the first prompt', async () => /^board-prompt-option-/.test(await focused())).catch(async (error) => {
    throw new Error(`${error.message}, but ${await focused()}`, { cause: error });
  });
  x('key', 'Escape');
  await until('the button again', async () => await focused() === 'board-prompts-picker');
});
await check('the arrow keys mark the row they reach, also after the mouse', withHeard(async () => {
  // The button still has the mark of the keys from before, and Chromium hands it on. So the mouse takes the focus first.
  const elsewhere = await onScreen('input[placeholder="Search board..."]');
  x('mousemove', elsewhere.x, elsewhere.y, 'click', 1);
  const picker = await onScreen('[data-testid="board-prompts-picker"]');
  x('mousemove', picker.x, picker.y, 'click', 1);
  const row = () => page.evaluate(() => ({ name: document.activeElement?.dataset.testid ?? '', isMarked: document.activeElement?.matches(':focus-visible') }));
  await until('the menu', async () => /^board-prompt-option-/.test((await row()).name)).catch(async (error) => {
    const seen = await page.evaluate((wanted) => {
      const { x: left, y: top, width } = document.querySelector(wanted).getBoundingClientRect();
      return { left, top, width, isOpen: document.querySelector(wanted).ariaExpanded, menus: document.querySelectorAll('[data-testid="board-prompts-menu"]').length };
    }, '[data-testid="board-prompts-picker"]');
    throw new Error(`${error.message}: ${JSON.stringify({ clicked: picker, at: placeOf(window), ...seen, ...await row() })}`, { cause: error });
  });
  const first = await row();
  x('key', 'Down');
  await until('the next row', async () => (await row()).name !== first.name);
  const next = await row();
  x('key', 'Escape');
  assert.deepEqual([first.isMarked, next.isMarked], [false, true]);
}));
await check('a new task made with Enter while a menu is open leaves the page alive', async () => {
  // The mock agent names its levels of effort, and no models.
  const effort = '[data-testid="task-effort-override"]';
  const press = async (selector) => {
    await onScreen(selector);
    await page.evaluate((wanted) => document.querySelector(wanted).click(), selector);
  };
  await until('the button for a task', () => page.evaluate(() => {
    const button = [...document.querySelectorAll('[data-swimlane-name="To Do"] button')].find((one) => one.textContent.includes('Add task'));
    button?.click();
    return Boolean(button);
  }));
  const title = await onScreen('input[placeholder="Task title"]');
  x('mousemove', title.x, title.y, 'click', 1);
  x('type', '--delay', '30', 'Made with Enter');
  await press('[data-testid="task-advanced-toggle"]');
  const field = await onScreen(effort);
  x('mousemove', field.x, field.y, 'click', 1);
  x('type', '--delay', '30', 'hi');
  await onScreen('[data-testid="task-effort-override-menu"]');
  x('key', 'Return');
  await until('the card on the board', () => page.evaluate(() => !document.querySelector('[data-testid="new-task-dialog"]')
    && !document.querySelector('[data-testid="task-effort-override-menu"]')
    && document.querySelector('[data-swimlane-name="To Do"]').textContent.includes('Made with Enter')));
});
await check('a pull on an edge selects no text, and neither does a button', withHeard(async () => {
  const handle = '[data-testid="sidebar-resize-handle"]';
  await onScreen(handle);
  await page.evaluate((wanted) => {
    window.during = [];
    document.addEventListener('mousemove', () => window.during.push(document.body.style.webkitUserSelect));
    window.sidebar = () => document.querySelector(wanted).getBoundingClientRect().x;
  }, handle);
  const before = await page.evaluate(() => window.sidebar());
  const from = await onScreen(handle);
  // It begins at its largest width.
  await pull(from, { x: from.x - 80, y: from.y + 60 });
  await until('a narrower sidebar', () => page.evaluate((was) => window.sidebar() < was - 60, before));
  const back = await onScreen(handle);
  await pull(back, { x: back.x + 80, y: back.y });
  await until('the width from before', () => page.evaluate((was) => Math.abs(window.sidebar() - was) <= 2, before));
  const { during, ...after } = await page.evaluate(() => ({
    during: window.during.includes('none'),
    body: document.body.style.webkitUserSelect,
    selected: getSelection().toString(),
    button: getComputedStyle(document.querySelector('[data-testid="view-toggle-backlog"]')).webkitUserSelect,
  }));
  assert.ok(during, 'the page keeps its text from being selected during the pull');
  assert.deepEqual(after, { body: '', selected: '', button: 'none' });
}));
await check('a press takes the keyboard from no page that has it', async () => {
  const at = await onScreen('input[placeholder="Search board..."]');
  x('mousemove', at.x, at.y, 'click', 1);
  await sleep(500);
  assert.ok(await page.evaluate(() => document.hasFocus() && document.activeElement?.placeholder === 'Search board...'), 'the field has the keyboard');
  // A field that saves when it is left, and a drag that ends then, both hear this.
  await page.evaluate(() => {
    window.timesLeft = 0;
    window.addEventListener('blur', () => { window.timesLeft += 1; }, true);
  });
  for (let press = 0; press < 10; press += 1) {
    x('click', 1);
    await sleep(100);
  }
  assert.equal(await page.evaluate(() => window.timesLeft), 0);
});
await check('the Command Terminal follows each pull on its edge', withHeard(async () => {
  const width = () => page.evaluate(() => document.querySelector('[data-testid="command-terminal-panel"]')?.getBoundingClientRect().width ?? 0);
  const edge = () => onScreen('[data-testid="command-terminal-panel-resize-e"]');
  x('key', 'ctrl+shift+p');
  await until('the panel', async () => await width() > 0);
  await sleep(400);
  const widths = [await width()];
  // The first pull may stop at the least width. The others have room.
  const ways = [-150, 100, -60, 90];
  try {
    for (const way of ways) {
      const from = await edge();
      await pull(from, { x: from.x + way, y: from.y + 20 });
      await sleep(300);
      widths.push(await width());
    }
    const steps = widths.slice(1).map((one, index) => Math.round(one - widths[index]));
    assert.ok(steps[0] < 0 && steps[0] >= ways[0] - 3, JSON.stringify(widths));
    assert.ok(steps.slice(1).every((step, index) => Math.abs(step - ways[index + 1]) <= 3), JSON.stringify(widths));
    assert.equal(await page.evaluate(() => getSelection().toString()), '');
    return widths.map(Math.round).join(', ');
  } finally {
    x('key', 'ctrl+shift+p');
    await until('no panel', async () => await width() === 0).catch(() => undefined);
  }
}));
await check('Paste of the menu puts the text in', async () => {
  const clipboard = spawn('xclip', ['-selection', 'clipboard', '-loops', '0'], { stdio: ['pipe', 'ignore', 'ignore'] });
  clipboard.stdin.end('from another program');
  await sleep(300);
  const field = 'input[placeholder="Search board..."]';
  const at = await onScreen(field);
  x('mousemove', at.x, at.y, 'click', 3);
  await sleep(500);
  execFileSync('import', ['-window', 'root', path.join(pictures, 'menu.png')]);
  // Copy, Paste, a line, Select All.
  x('key', 'Down');
  x('key', 'Down');
  x('key', 'Return');
  await until('the text', () => page.evaluate((wanted) => document.querySelector(wanted).value === 'from another program', field));
  await page.evaluate((wanted) => document.querySelector(wanted).select(), field);
  await page.press({ key: 'Backspace', code: 'Backspace', keyCode: 8 });
});

await check('letters of another keyboard arrive, those of AltGr and of a dead key too', async () => {
  const field = 'input[placeholder="Search board..."]';
  const value = () => page.evaluate((wanted) => document.querySelector(wanted).value, field);
  // Changed while the app runs, as a person does it.
  execFileSync('setxkbmap', ['de']);
  try {
    const at = await onScreen(field);
    x('mousemove', at.x, at.y, 'click', 1);
    await sleep(300);
    x('key', '--delay', '60', 'udiaeresis', 'at', 'EuroSign', 'dead_acute', 'e');
    await until('the letters', async () => await value() === 'ü@€é').catch(async (error) => {
      throw new Error(`${error.message}, but ${JSON.stringify(await value())}`, { cause: error });
    });
  } finally {
    execFileSync('setxkbmap', ['us']);
    await page.evaluate((wanted) => document.querySelector(wanted).select(), field);
    await page.press({ key: 'Backspace', code: 'Backspace', keyCode: 8 });
  }
});

await check('a large photo that is pasted into a new task is made smaller', async () => {
  const photo = path.join(home, 'photo.jpeg');
  execFileSync('convert', ['-size', '4000x2000', 'plasma:fractal', '-attenuate', '0.4', '+noise', 'Gaussian', '-quality', '92', photo]);
  const given = fs.statSync(photo).size;
  assert.ok(given > 600 * 1024, `the photo has only ${given} bytes`);
  const clipboard = spawn('xclip', ['-selection', 'clipboard', '-t', 'text/uri-list', '-loops', '0'], { stdio: ['pipe', 'ignore', 'ignore'] });
  clipboard.stdin.end(`file://${encodeURI(photo)}\r\n`);
  await until('the button for a task', () => page.evaluate(() => {
    const button = [...document.querySelectorAll('[data-swimlane-name="To Do"] button')].find((one) => one.textContent.includes('Add task'));
    button?.click();
    return Boolean(button);
  }));
  try {
    const field = await onScreen('[data-testid="new-task-dialog"] textarea');
    x('mousemove', field.x, field.y, 'click', 1);
    x('key', 'ctrl+v');
    const seen = await page.waitFor(async () => {
      const picture = document.querySelector('[data-testid="new-task-dialog"] img[alt]');
      if (!picture?.naturalWidth) return null;
      const { type, size } = await (await fetch(picture.src)).blob();
      return { name: picture.alt, width: picture.naturalWidth, type, size };
    }, undefined, { timeoutMs: 20_000, what: 'the picture in the dialog' });
    assert.ok(seen.width < 4000 && seen.size < given, JSON.stringify({ given, ...seen }));
    assert.ok(seen.type === 'image/webp' || seen.type === 'image/jpeg', seen.type);
    return `${given} bytes to ${seen.size}, ${seen.type}, ${seen.name}`;
  } finally {
    await page.press(KEYS.Escape);
    await sleep(500);
    // A dialog with something in it asks first.
    await page.evaluate(() => [...document.querySelectorAll('button')].find((one) => one.textContent.trim() === 'Discard')?.click());
    await until('no dialog', () => page.evaluate(() => !document.querySelector('[data-testid="new-task-dialog"]')));
  }
});

const dropped = path.join(home, 'dropped file é.txt');
fs.writeFileSync(dropped, 'twelve bytes');
/** What a screen gets of the file: its name and its bytes, and where it is, as `screen/desktop/file_paths.rs` asks. */
const listen = () => page.evaluate(() => {
  window.given = [];
  window.hovered = null;
  for (const kind of ['drop', 'paste']) {
    document.addEventListener(kind, (event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      const [file] = (event.dataTransfer ?? event.clipboardData).files;
      if (!file) {
        window.given.push({ kind });
        return;
      }
      const asked = { name: file.name, size: file.size, modified: file.lastModified, isPasted: kind === 'paste' };
      Promise.all([file.text(), file.kangenticPath ?? window.__TAURI__.core.invoke('file_path', asked)])
        .then(([text, where]) => window.given.push({ kind, name: file.name, type: file.type, text, where }));
      // The screens read a file this way.
      window.read = file.arrayBuffer().then((bytes) => `${bytes.byteLength} bytes`, () => 'cannot be read');
    }, true);
  }
  document.addEventListener('dragover', (event) => {
    event.preventDefault();
    window.hovered = [...event.dataTransfer.types];
  }, true);
});
const GIVEN = { name: path.basename(dropped), type: 'text/plain', text: 'twelve bytes', where: dropped };

await check('a dropped file has its bytes and its path', async () => {
  await listen();
  const source = spawn('python3', [path.join('scripts', 'port-box', 'drag-source.py'), dropped], { stdio: 'inherit' });
  try {
    await until('the other window', () => {
      try { return x('search', '--name', 'drag source') !== ''; } catch { return false; }
    });
    await sleep(300);
    const other = placeOf(x('search', '--name', 'drag source'));
    for (const time of ['first', 'second', 'third']) {
      await page.evaluate(() => { window.hovered = null; });
      await pull({ x: other.x + 60, y: other.y + 60 }, await onScreen('[data-board-lanes]', 0.4), 600);
      await until(`the ${time} drop`, () => page.evaluate(() => window.given.length > 0)).catch(async (error) => {
        execFileSync('import', ['-window', 'root', path.join(pictures, 'drop.png')]);
        throw new Error(`${error.message}, and over the page it saw ${JSON.stringify(await page.evaluate(() => window.hovered))}`, { cause: error });
      });
      assert.deepEqual(await page.evaluate(() => window.given.splice(0)), [{ kind: 'drop', ...GIVEN }]);
      assert.ok((await page.evaluate(() => window.hovered)).includes('Files'), 'the page knows that files are over it');
    }
  } finally {
    source.kill();
  }
});

await check('a dropped folder is no empty file', async () => {
  const folder = path.join(home, 'a folder');
  fs.mkdirSync(folder);
  const source = spawn('python3', [path.join('scripts', 'port-box', 'drag-source.py'), folder], { stdio: 'inherit' });
  try {
    await until('the other window', () => {
      try { return x('search', '--name', 'drag source') !== ''; } catch { return false; }
    });
    await sleep(300);
    const other = placeOf(x('search', '--name', 'drag source'));
    await page.evaluate(() => { window.read = null; });
    await pull({ x: other.x + 60, y: other.y + 60 }, await onScreen('[data-board-lanes]', 0.4), 600);
    await until('the folder', () => page.evaluate(() => window.read !== null));
    assert.equal(await page.evaluate(() => window.read), 'cannot be read');
  } finally {
    source.kill();
    await page.evaluate(() => { window.given.length = 0; });
  }
});

await check('a pasted file has its bytes and its path', async () => {
  const clipboard = spawn('xclip', ['-selection', 'clipboard', '-t', 'text/uri-list', '-loops', '0'], { stdio: ['pipe', 'ignore', 'ignore'] });
  clipboard.stdin.end(`file://${encodeURI(dropped)}\r\n`);
  await sleep(300);
  const at = await onScreen('input[placeholder="Search board..."]');
  x('mousemove', at.x, at.y, 'click', 1);
  x('key', 'ctrl+v');
  await until('the paste', () => page.evaluate(() => window.given.length > 0));
  assert.deepEqual(await page.evaluate(() => window.given.splice(0)), [{ kind: 'paste', ...GIVEN }]);
});

await check('the page reads and writes the clipboard by itself', async () => {
  await page.evaluate(() => navigator.clipboard.writeText('from the page é'));
  assert.equal(execFileSync('xclip', ['-selection', 'clipboard', '-o'], { encoding: 'utf8' }), 'from the page é');
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'from the page é');
});

await check('the page makes a picture smaller, and says what kind it wrote', async () => {
  // A pasted picture that is too large goes this way, and so do two pictures that are compared. A .bmp that is dropped on a
  // terminal is copied as PNG, because the agents do not read it. This one is a single red pixel.
  const bmp = [0x42, 0x4d, 58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0, 0, 0, 0, 0, 4, 0, 0, 0,
    0x13, 0x0b, 0, 0, 0x13, 0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0xff, 0x00];
  const wrote = await page.evaluate(async (bytes) => {
    const canvas = new OffscreenCanvas(64, 48);
    const context = canvas.getContext('2d');
    context.fillStyle = '#1a7f37';
    context.fillRect(0, 0, 64, 48);
    const small = new OffscreenCanvas(32, 24);
    const drawn = small.getContext('2d');
    drawn.drawImage(await createImageBitmap(await canvas.convertToBlob({ type: 'image/png' })), 0, 0, 32, 24);
    const blobs = [await small.convertToBlob({ type: 'image/webp', quality: 0.85 }), await small.convertToBlob({ type: 'image/png' })];
    const pixel = [...drawn.getImageData(16, 12, 1, 1).data];
    drawn.drawImage(await createImageBitmap(new Blob([new Uint8Array(bytes)], { type: 'image/bmp' })), 0, 0);
    return { pixel, red: [...drawn.getImageData(0, 0, 1, 1).data], types: blobs.map((blob) => blob.type) };
  }, bmp);
  assert.deepEqual(wrote.red, [255, 0, 0, 255], 'a .bmp is read');
  assert.deepEqual(wrote.pixel, [26, 127, 55, 255]);
  assert.equal(wrote.types[1], 'image/png');
  return `asked for a WebP it wrote ${wrote.types[0]}`;
});

await check('the page plays a video', async () => {
  const [, clip] = fs.readFileSync(path.join('tests', 'app', 'screens', 'artifact-viewer-page.spec.ts'), 'utf8').match(/^const WEBM_CLIP = '(.+)';$/m);
  // The clip of that test has three zero bytes too many in an empty part, so all after it is out of place. Chromium finds its way.
  const [broken, whole] = ['AQAAAAAAAFkAAAAA', 'AQAAAAAAAFkA'].map((text) => Buffer.from(text, 'base64'));
  const bytesOf = Buffer.from(clip, 'base64');
  const place = bytesOf.indexOf(broken);
  assert.ok(place > 0, 'the clip is the one this check knows');
  const mended = Buffer.concat([bytesOf.subarray(0, place), whole, bytesOf.subarray(place + broken.length)]).toString('base64');
  const seen = await page.evaluate(async (bytes) => {
    const video = Object.assign(document.createElement('video'), { muted: true, loop: true, src: `data:video/webm;base64,${bytes}` });
    document.body.append(video);
    await video.play().catch(() => {});
    await new Promise((resolve) => setTimeout(resolve, 1000));
    const said = { at: video.currentTime, error: video.error?.code ?? 0, mp4: video.canPlayType('video/mp4; codecs="avc1.42E01E"') };
    video.remove();
    return said;
  }, mended);
  assert.ok(seen.at > 0 && seen.error === 0, JSON.stringify(seen));
  return `and H.264, by its own word: ${seen.mp4 || 'no'}`;
});

await check('a picture of a part of the page', async () => {
  const taken = await page.evaluate(() => {
    const { x: left, y: top, width, height } = document.querySelector('[data-swimlane-name="To Do"]').getBoundingClientRect();
    const params = JSON.stringify({ rect: { x: left, y: top, width, height } });
    return window.__TAURI__.core.invoke('core_request', { name: 'window:captureRegion', params }).then((said) => ({ said, width, height, left, top }));
  });
  const screen = path.join(pictures, 'part-on-screen.png');
  execFileSync('import', ['-window', 'root', screen]);
  const given = JSON.parse(taken.said);
  const [, jpeg] = String(typeof given === 'string' ? given : Object.values(given ?? {}).find((one) => typeof one === 'string') ?? '').split(',');
  assert.ok(jpeg, `it gave ${taken.said.slice(0, 200)}`);
  const file = path.join(pictures, 'part.jpg');
  fs.writeFileSync(file, Buffer.from(jpeg, 'base64'));
  const [width, height, colors] = execFileSync('identify', ['-format', '%w %h %k', file], { encoding: 'utf8' }).split(' ').map(Number);
  assert.ok(Math.abs(width - taken.width) <= 1 && Math.abs(height - taken.height) <= 1, `${width} x ${height}`);
  assert.ok(colors > 10, 'it is not empty');
  // The same place on the screen, and one beside it. A picture of another part of the page is no nearer to the first.
  const at = placeOf(window);
  const [wide, high] = [width - 4, height - 4];
  const differs = (aside) => Number(execFileSync('convert', ['(', file, '-crop', `${wide}x${high}+0+0`, '+repage', ')',
    '(', screen, '-crop', `${wide}x${high}+${Math.round(at.x + taken.left) + aside}+${Math.round(at.y + taken.top)}`, '+repage', ')',
    '-metric', 'RMSE', '-compare', '-format', '%[distortion]', 'info:'], { encoding: 'utf8' }));
  const [here, beside] = [differs(0), differs(60)];
  assert.ok(here < beside / 2, `it is not the part that was asked for: ${here} here, ${beside} beside it`);
  return `${width} x ${height}, ${colors} colors`;
});

await check('a click on a notice brings the window back', async () => {
  const dunst = (...words) => execFileSync('dunstctl', words, { encoding: 'utf8' }).trim();
  // Another task's notice, so that the page has nowhere to go.
  const input = { title: 'A notice é', body: 'of the test', projectId: 'none', taskId: 'none' };
  await page.evaluate((params) => { window.__TAURI__.core.invoke('core_request', { name: 'notification:show', params }); }, JSON.stringify({ input }));
  await until('the notice', () => dunst('count', 'displayed') === '1');
  execFileSync('import', ['-window', 'root', path.join(pictures, 'notice.png')]);
  x('windowminimize', window);
  const isIconic = () => /Iconic/.test(execFileSync('xprop', ['-id', window, 'WM_STATE'], { encoding: 'utf8' }));
  await until('a small window', isIconic);
  dunst('action', '0');
  await until('the window again', () => !isIconic() && x('getactivewindow') === window);
  dunst('close-all');
});

await check('the keyboard goes to the page that was pressed last, a Browser pane too', async () => {
  const site = http.createServer((request, response) => {
    response.setHeader('content-type', 'text/html');
    response.end('<title>typed</title><body style="margin:0"><textarea style="width:100%;height:200px"></textarea>');
  });
  await new Promise((resolve) => { site.listen(0, '127.0.0.1', resolve); });
  const ask = async (name, params) => JSON.parse(await page.evaluate(
    ([asked, given]) => window.__TAURI__.core.invoke('core_request', { name: asked, params: JSON.stringify(given) }), [name, params],
  ) ?? 'null');
  const key = 11;
  const run = (script) => ask('pane.run', { key, script });
  const inPane = () => run('document.querySelector("textarea")?.value');
  const search = 'input[placeholder="Search board..."]';
  const inPage = () => page.evaluate((field) => document.querySelector(field).value, search);
  try {
    const src = `http://127.0.0.1:${site.address().port}/`;
    const { pane } = await ask('pane.open', { key, src, partition: 'persist:kng-keys', allowsPopups: false, hearsFrames: false });
    await until('the page of the pane', async () => await run('document.title') === 'typed');
    const bounds = { x: 300, y: 300, width: 500, height: 300 };
    await page.evaluate((params) => window.__TAURI__.core.invoke('pane_place', params), { pane, place: { bounds, cuts: [], isShown: true, takesInput: true } });
    await sleep(500);
    const typeIn = async (at, letters) => {
      x('mousemove', at.x, at.y, 'click', 1);
      await sleep(300);
      x('type', '--delay', '30', letters);
    };
    const place = placeOf(window);
    const ofPane = { x: place.x + bounds.x + 100, y: place.y + bounds.y + 60 };
    await typeIn(ofPane, 'one');
    await until('the letters in the pane', async () => await inPane() === 'one').catch(async (error) => {
      throw new Error(`${error.message}: ${JSON.stringify({ pane: await inPane(), page: await inPage() })}`, { cause: error });
    });
    await typeIn(await onScreen(search), 'two');
    await until('the letters in the search', async () => await inPage() === 'two');
    // Back from another program, the page that had the keyboard last has it again.
    await typeIn(ofPane, 'x');
    await until('the letter in the pane', async () => (await inPane()).length === 4);
    x('windowminimize', window);
    await until('a minimized window', isMinimized);
    x('windowmap', window, 'windowactivate', window);
    await until('the window to come back', () => !isMinimized());
    await sleep(500);
    x('type', '--delay', '30', 'yz');
    await until('the next letters in the pane', async () => (await inPane()).length === 6).catch(async (error) => {
      throw new Error(`${error.message}: ${JSON.stringify({ pane: await inPane(), page: await inPage() })}`, { cause: error });
    });
    assert.equal(await inPage(), 'two');
  } finally {
    await ask('pane.act', { key, act: 'close' }).catch(() => {});
    site.close();
    const field = await onScreen(search);
    x('mousemove', field.x, field.y, 'click', 1);
    x('key', 'ctrl+a');
    x('key', 'BackSpace');
    await until('an empty search', async () => await inPage() === '').catch(() => {});
  }
});

await check('a Browser pane opened no port either', onlyOwnPort);

// Last, because a sound that never starts can hold the whole page.
await check('the page hears the microphone', async () => {
  /** One step in the page, which keeps what it made in `window.hearing`. */
  const step = async (name, work, argument) => {
    const said = await Promise.race([page.evaluate(work, argument), sleep(20_000).then(() => 'late')]);
    if (said === 'late') throw new Error(`no answer within 20 s: ${name}`);
    return said;
  };
  // As `crates/renderer/hooks/src/dictation/audio_capture.rs` does it, with the same script on the thread of the sound.
  assert.ok(await step('is there one', () => Boolean(navigator.mediaDevices)), 'the page has no navigator.mediaDevices');
  const label = await step('getUserMedia', async () => {
    const audio = { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true };
    window.hearing = { stream: await navigator.mediaDevices.getUserMedia({ audio }), frames: [] };
    return window.hearing.stream.getAudioTracks()[0].label;
  });
  await step('new AudioContext', () => { window.hearing.context = new AudioContext({ sampleRate: 16_000 }); });
  await step('addModule', (script) => {
    const address = URL.createObjectURL(new Blob([script], { type: 'application/javascript' }));
    return window.hearing.context.audioWorklet.addModule(address);
  }, fs.readFileSync('crates/renderer/hooks/src/dictation/pcm-worklet.js', 'utf8'));
  await step('connect', () => {
    const { context, stream, frames } = window.hearing;
    const listens = new AudioWorkletNode(context, 'pcm-downsampler');
    listens.port.onmessage = ({ data: frame }) => { frames.push(new Int16Array(frame)); };
    context.createMediaStreamSource(stream).connect(listens);
    listens.connect(context.destination);
  });
  const heard = await step('two seconds of sound', async () => {
    const { context, frames } = window.hearing;
    const isLoud = (frame) => frame.some((sample) => Math.abs(sample) > 1000);
    // Silence comes first, until the sound server has the first piece ready.
    const isWhole = () => frames.some(isLoud) && frames.length >= frames.findIndex(isLoud) + 101;
    for (let turn = 0; turn < 150 && !isWhole(); turn += 1) await new Promise((resolve) => { setTimeout(resolve, 100); });
    const silent = frames.findIndex(isLoud);
    const sound = silent < 0 ? [] : frames.slice(silent + 1, silent + 101);
    const samples = sound.flatMap((frame) => [...frame]);
    const rises = samples.filter((sample, index) => index > 0 && samples[index - 1] < 0 && sample >= 0).length;
    return { state: context.state, silentBefore: silent, frames: sound.length, tone: Math.round(rises / (samples.length / 16_000)),
      gaps: sound.map((frame, index) => (isLoud(frame) ? -1 : index)).filter((index) => index >= 0) };
  });
  await step('stop', () => {
    window.hearing.stream.getTracks().forEach((track) => track.stop());
    return window.hearing.context.close();
  });
  // The made-up sound has a clock of its own, which was 3.2% fast on a busy computer. A wrong sample rate is 8% off at least.
  assert.ok(heard.frames === 100 && heard.gaps.length === 0 && Math.abs(heard.tone - TONE) <= TONE * 0.05, JSON.stringify(heard));
  return `${heard.tone} Hz from "${label}"`;
});

execFileSync('import', ['-window', 'root', path.join(pictures, 'screen.png')]);
const ended = opened.ended();
const lastBrowser = browserProcesses().map(({ pid }) => pid);
// A page that hangs never answers. The check of the end says so.
page.evaluate(() => { setTimeout(() => window.__TAURI__.core.invoke('window_close'), 0); }).catch(() => {});
if (await Promise.race([ended, sleep(15_000).then(() => 'still there')]) !== 0) {
  failed.push('the window closes');
  opened.kill();
}
/** How long the browser of that window stayed. The next window opens meanwhile, on the same data. */
const browserStayed = (async () => {
  const since = Date.now();
  while (Date.now() - since < 15_000 && browserProcesses().some(({ pid }) => lastBrowser.includes(pid))) await sleep(20);
  return Date.now() - since;
})();

await check('a page that crashed comes back', async () => {
  // As a person has it, with nothing that holds on to the page.
  const again = spawn(program, [], { env, stdio: 'inherit' });
  const pagesOf = () => browserProcesses().filter(({ words }) => words.includes('--type=renderer')).map(({ pid }) => pid);
  /** How many colors the window shows. A page that is gone is one gray. */
  const colors = async (name) => {
    const shown = await windowOfTheApp();
    const file = path.join(pictures, name);
    execFileSync('import', ['-window', shown, file]);
    return Number(execFileSync('identify', ['-format', '%k', file], { encoding: 'utf8' }));
  };
  const showsABoard = async (name) => {
    for (let turn = 0; turn < 60; turn += 1) {
      await sleep(500);
      try { if (await colors(name) > 200) return; } catch { /* There is no window yet. */ }
    }
    throw new Error('no board within 30 s');
  };
  try {
    await showsABoard('before-crash.png');
    // One can be a spare that shows nothing yet.
    const before = pagesOf();
    assert.ok(before.length > 0, 'the page has a process');
    // One that somebody ends stays away, as in 0.74.0. This one fails by itself. V8 swallows the first SIGSEGV that comes
    // from outside. The pages have no sandbox here, so the system would first write their memory down for seconds.
    for (const pid of before) {
      fs.writeFileSync(`/proc/${pid}/coredump_filter`, '0');
      process.kill(pid, 'SIGABRT');
    }
    await until('another process for the page', () => pagesOf().some((pid) => !before.includes(pid)));
    await showsABoard('after-crash.png');
    // The picture could be the last one of the page that is gone. Only a page that runs opens the panel.
    x('windowactivate', await windowOfTheApp());
    await sleep(500);
    x('key', 'ctrl+shift+p');
    await until('the Command Terminal', async () => {
      await colors('after-key.png');
      const pictureOf = (name) => path.join(pictures, name);
      const compared = spawnSync('compare', ['-metric', 'AE', pictureOf('after-crash.png'), pictureOf('after-key.png'), 'null:'], { encoding: 'utf8' });
      return Number.parseFloat(compared.stderr) > 20_000;
    });
  } finally {
    again.kill();
  }
});

await check('the browser ends soon after its window', async () => {
  const took = await browserStayed;
  assert.ok(took < 3000, `${took} ms`);
  return `${took} ms`;
});

/** A window on a desktop that wants everything larger, with a home of its own. */
const onDesktop = async (name, wanted) => {
  const own = { ...env, ...wanted, KANGENTIC_DATA_DIR: path.join(home, `data-${name}`) };
  fs.mkdirSync(own.KANGENTIC_DATA_DIR);
  fs.copyFileSync(path.join(data, 'config.json'), path.join(own.KANGENTIC_DATA_DIR, 'config.json'));
  const larger = await openLinuxWindow({ executable: program, env: own });
  try {
    await larger.page.waitFor(() => document.querySelectorAll('[data-swimlane-name]').length === 7, undefined, { timeoutMs: 60_000, what: 'the board' });
    const { width, height } = placeOf(await windowOfTheApp());
    const seen = await larger.page.evaluate(async () => {
      const context = new AudioContext();
      await new Promise((resolve) => { setTimeout(resolve, 500); });
      return { scale: devicePixelRatio, wide: innerWidth, high: innerHeight, sound: context.state };
    });
    return { ...seen, width, height };
  } finally {
    larger.kill();
    execFileSync(program, ['stop'], { env: own });
  }
};
const resources = (text) => execFileSync('xprop', ['-root', '-f', 'RESOURCE_MANAGER', '8s', '-set', 'RESOURCE_MANAGER', text]);

await check('the page is as large as the desktop wants it, and may play a sound without a click', async () => {
  const plain = await onDesktop('plain', {});
  resources('Xft.dpi:\t144\n');
  const text = await onDesktop('text', {});
  resources('Xft.dpi:\t96\n');
  const double = await onDesktop('double', { GDK_SCALE: '2' });
  console.log(`  ${JSON.stringify({ plain, text, double })}`);
  for (const { scale, wide, width, sound } of [plain, text, double]) {
    assert.ok(Math.abs(wide * scale - width) <= 2, 'the page fills the window');
    assert.equal(sound, 'running');
  }
  assert.deepEqual([plain.scale, text.scale, double.scale], [1, 1.5, 2]);
  // The window keeps its place on the screen, and is never smaller than 964 by 600 of the page's own pixels.
  // Chromium rounds a part of a pixel either way.
  for (const [{ wide, high }, [asWide, asHigh]] of [[plain, [1500, 900]], [text, [1000, 600]], [double, [964, 600]]]) {
    assert.ok(Math.abs(wide - asWide) <= 1 && Math.abs(high - asHigh) <= 1, `${wide} by ${high} and not ${asWide} by ${asHigh}`);
  }
});

await check('the board does not wait for the password of a keyring', async () => {
  // Another person's desktop, whose keyring is still closed. The first program that wants a secret has it asked for.
  const own = path.join(home, 'locked');
  fs.mkdirSync(own, { mode: 0o700 });
  const wanted = { HOME: own, XDG_RUNTIME_DIR: own, XDG_DATA_HOME: own, XDG_CACHE_HOME: own };
  const started = execFileSync('dbus-daemon', ['--session', '--fork', '--print-address=1', '--print-pid=1'], { env: { ...env, ...wanted }, encoding: 'utf8' });
  const [address, bus] = started.trim().split('\n');
  try {
    await onDesktop('locked', { ...wanted, DBUS_SESSION_BUS_ADDRESS: address });
    const names = execFileSync('dbus-send', [`--bus=${address}`, '--print-reply', '--dest=org.freedesktop.DBus', '/', 'org.freedesktop.DBus.ListNames'], { encoding: 'utf8' });
    assert.ok(names.includes('org.gnome.keyring.SystemPrompter'), `nobody asks for a password: ${names}`);
  } finally {
    process.kill(Number(bus));
  }
});

console.log(execFileSync(program, ['stop'], { env, encoding: 'utf8' }).trim());
sound.kill();
fs.rmSync(home, { recursive: true, force: true });
if (failed.length > 0) {
  console.log(`${failed.length} failed: ${failed.join('; ')}`);
  process.exitCode = 1;
}
