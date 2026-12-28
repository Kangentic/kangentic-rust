// The parts of `node scripts/port-box.mjs window`. Each drives the port's real window in WebKitGTK, on a screen that is
// not there, with a window manager and a message bus of its own.
//
//   drive   crates/app/drive.mjs: the board, the backlog, seven pages of the rail, and two restarts
//   panes   crates/app/drive-panes.mjs: a Browser pane and the viewer of saved pages, which are Chromium's. Then once more with
//           "graphics acceleration" off in the settings
//   agent   crates/app/drive-agent-page.mjs: a mock agent that runs beside a real page, and what is sent to it from there
//   system  window-system.mjs: the title bar, the edges, the menu, files, the microphone, a picture of the page, and movement
//   secrets window-secrets.mjs: saved sign-ins that Electron and the port read from each other. It opens no window of the port
//   speed   window-speed.mjs: a key, a drag and 8 busy terminals, beside Electron 0.74.0 and beside the port's page in Chromium
//   look    window-look.mjs: a picture of each screen beside the one of Electron 0.74.0
//
// Pictures and logs go to /box/out/window, which port-box.mjs copies to dist/port-box/window.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { isTestBox } from '../port-spec/box.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const OUT = '/box/out/window';

export const WINDOW_PARTS = ['drive', 'panes', 'agent', 'system', 'secrets', 'speed', 'look'];
/** These measure, so they take the compiler's work for speed. What people get, `ship`, is one piece on top of it. */
export const OPTIMIZED_PARTS = ['speed'];

const programIn = (profile) => path.join(ROOT, 'target', profile, 'kangentic-app');

function run(program, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { cwd: ROOT, stdio: 'inherit' });
    child.once('error', reject);
    child.once('exit', (code) => resolve(code ?? 1));
  });
}

const parts = {
  drive: () => run(process.execPath, ['crates/app/drive.mjs', programIn('debug'), path.join(OUT, 'drive')]),
  panes: async () => {
    const play = (...words) => run(process.execPath, ['crates/app/drive-panes.mjs', programIn('debug'), ...words]);
    return await play() || play('--without-graphics-card');
  },
  agent: () => run(process.execPath, ['crates/app/drive-agent-page.mjs', programIn('debug'), path.join(OUT, 'agent')]),
  system: () => run(process.execPath, ['scripts/port-box/window-system.mjs', programIn('debug'), path.join(OUT, 'system')]),
  secrets: () => run(process.execPath, ['scripts/port-box/window-secrets.mjs', path.join(ROOT, 'target', 'debug', 'examples', 'secret_round_trip')]),
  speed: () => run(process.execPath, ['scripts/port-box/window-speed.mjs', programIn('release'), path.join(OUT, 'speed')]),
  look: () => run(process.execPath, ['scripts/port-box/window-look.mjs', programIn('debug'), path.join(OUT, 'look')]),
};

/** The keyring of a person who is signed in. Without one the first Chromium asks for a password, over everything. */
export async function openKeyring(log, env = process.env) {
  const keyring = spawn('gnome-keyring-daemon', ['--foreground', '--unlock', '--components=secrets'], { env, stdio: ['pipe', log, log] });
  keyring.stdin.end('test');
  for (let turn = 0; turn < 100; turn += 1) {
    await sleep(100);
    const names = execFileSync('dbus-send', ['--session', '--print-reply', '--dest=org.freedesktop.DBus', '/', 'org.freedesktop.DBus.ListNames'], { env, encoding: 'utf8' });
    if (names.includes('org.freedesktop.secrets')) return keyring;
  }
  keyring.kill();
  throw new Error('the keyring does not open');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (!isTestBox()) throw new Error('This runs in the test container only: node scripts/port-box.mjs window');
  fs.mkdirSync(OUT, { recursive: true });
  const log = fs.openSync(path.join(OUT, 'desktop.log'), 'a');
  const desktop = ['openbox', 'dunst'].map((program) => spawn(program, [], { stdio: ['ignore', log, log] }));
  // That part opens one with a home of its own.
  if (process.argv[2] !== 'secrets') desktop.push(await openKeyring(log));
  try {
    process.exitCode = await parts[process.argv[2]]();
  } finally {
    for (const program of desktop) program.kill();
  }
}
