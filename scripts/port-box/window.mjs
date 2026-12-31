// The parts of `node scripts/port-box.mjs window`. Each drives the port's real window, on a screen that is not there, with a
// window manager and a message bus of its own.
//
//   drive   crates/app/drive/drive.mjs: the board, the backlog, seven pages of the rail, and two restarts
//   panes   crates/app/drive/drive-panes.mjs: a Browser pane and the viewer of saved pages, which are Chromium's. Then once more with
//           "graphics acceleration" off in the settings
//   starts  crates/app/drive/drive-starts.mjs: a second start, a core that is killed under an open window, what the page keeps by itself, a
//           broken database and a data folder that cannot be used
//   installed  crates/app/drive/drive-installed.mjs: the program of the deb that `port-box.mjs package` made of this commit, with an agent
//   agent   crates/app/drive/drive-agent-page.mjs: a mock agent that runs beside a real page, and what is sent to it from there
//   system  window-system.mjs: the title bar, the edges, the menu, files, the microphone, a picture of the page, and movement
//   secrets window-secrets.mjs: saved sign-ins that Electron and the port read from each other. It opens no window of the port
//   speed   window-speed.mjs: the start, a key, a drag and busy terminals, beside Electron 0.74.0
//   look    window-look.mjs: a picture of each screen beside the one of Electron 0.74.0
//   covered window-covered.mjs: what a window draws while others lie over it, beside Electron 0.74.0
//
// Pictures and logs go to /box/out/window, which port-box.mjs copies to dist/port-box/window.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isTestBox } from '../port-spec/box.mjs';
import { openKeyring } from './keyring.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const OUT = '/box/out/window';

export const WINDOW_PARTS = ['drive', 'panes', 'starts', 'installed', 'agent', 'system', 'secrets', 'speed', 'look', 'covered'];
/** These measure, so they take the compiler's work for speed. What people get, `ship`, is one piece on top of it. */
export const OPTIMIZED_PARTS = ['speed'];

/** Says which commit the packages in `target` are of. `inside.mjs` writes it. */
export const PACKAGED_COMMIT = path.join('target', 'ship', 'bundle', 'commit.txt');

/**
 * The program of the deb, unpacked and not installed. No agent may start where a package is installed
 * (`port-box.mjs install`), so what people get is walked through with one in here.
 */
function unpackedProgram() {
  const mark = path.join(ROOT, PACKAGED_COMMIT);
  const now = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: ROOT, encoding: 'utf8' }).trim();
  if (!fs.existsSync(mark) || fs.readFileSync(mark, 'utf8') !== now) throw new Error('There is no package of this commit. Run node scripts/port-box.mjs package first');
  const folder = path.join(ROOT, 'target', 'ship', 'bundle', 'deb');
  const [deb] = fs.readdirSync(folder).filter((name) => name.endsWith('.deb'));
  const place = path.join(ROOT, 'target', 'ship', 'unpacked');
  fs.rmSync(place, { recursive: true, force: true });
  execFileSync('dpkg-deb', ['--extract', path.join(folder, deb), place]);
  const programs = path.join(place, 'usr', 'bin');
  const [command, ...others] = fs.readdirSync(programs);
  if (!command || others.length > 0) throw new Error(`The package has not one command: ${[command, ...others]}`);
  return path.join(programs, command);
}

/** `--rounds=5` as the script takes it. */
const rounds = () => process.argv.filter((word) => word.startsWith('--rounds=')).map((word) => word.slice('--rounds='.length));

const programIn = (profile) => path.join(ROOT, 'target', profile, 'kangentic-app');

function run(program, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { cwd: ROOT, stdio: 'inherit' });
    child.once('error', reject);
    child.once('exit', (code) => resolve(code ?? 1));
  });
}

const parts = {
  drive: () => run(process.execPath, ['crates/app/drive/drive.mjs', programIn('debug'), path.join(OUT, 'drive')]),
  panes: async () => {
    const play = (...words) => run(process.execPath, ['crates/app/drive/drive-panes.mjs', programIn('debug'), ...words]);
    return await play() || play('--without-graphics-card');
  },
  starts: () => run(process.execPath, ['crates/app/drive/drive-starts.mjs', programIn('debug'), path.join(OUT, 'starts')]),
  installed: () => run(process.execPath, ['crates/app/drive/drive-installed.mjs', unpackedProgram(), path.join(OUT, 'installed'), '--with-agent']),
  agent: () => run(process.execPath, ['crates/app/drive/drive-agent-page.mjs', programIn('debug'), path.join(OUT, 'agent')]),
  system: () => run(process.execPath, ['scripts/port-box/window-system.mjs', programIn('debug'), path.join(OUT, 'system')]),
  secrets: () => run(process.execPath, ['scripts/port-box/window-secrets.mjs', path.join(ROOT, 'target', 'debug', 'examples', 'secret_round_trip')]),
  speed: () => run(process.execPath, ['scripts/port-box/window-speed.mjs', programIn('release'), path.join(OUT, 'speed'), ...rounds()]),
  look: () => run(process.execPath, ['scripts/port-box/window-look.mjs', programIn('debug'), path.join(OUT, 'look')]),
  covered: () => run(process.execPath, ['scripts/port-box/window-covered.mjs', programIn('debug'), path.join(OUT, 'covered')]),
};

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
