// The parts of `node scripts/port-box.mjs window`. Each drives the port's real window in WebKitGTK, on a screen that is
// not there, with a window manager and a message bus of its own.
//
//   drive   crates/app/drive.mjs: the board, the backlog, seven pages of the rail, and two restarts
//
// Pictures and logs go to /box/out/window, which port-box.mjs copies to dist/port-box/window.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isTestBox } from '../port-spec/box.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const OUT = '/box/out/window';

export const WINDOW_PARTS = ['drive'];
/** These measure, so they take a build that a person would get. */
export const OPTIMIZED_PARTS = [];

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
};

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (!isTestBox()) throw new Error('This runs in the test container only: node scripts/port-box.mjs window');
  fs.mkdirSync(OUT, { recursive: true });
  const log = fs.openSync(path.join(OUT, 'desktop.log'), 'a');
  const desktop = ['openbox', 'dunst'].map((program) => spawn(program, [], { stdio: ['ignore', log, log] }));
  try {
    process.exitCode = await parts[process.argv[2]]();
  } finally {
    for (const program of desktop) program.kill();
  }
}
