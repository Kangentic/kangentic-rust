#!/usr/bin/env node
/**
 * Opens a preview of the Rust app from this worktree, asks one how far it is, or stops it. The options are those of the program:
 *
 *   node scripts/port-preview.mjs [--fresh] [--real-agents] [--as-live] [--no-watch] [--env KEY=VALUE]...
 *   node scripts/port-preview.mjs --status [--wait [--within=<seconds>]]
 *   node scripts/port-preview.mjs --restart
 *   node scripts/port-preview.mjs --stop [--port=<port>]
 *
 * The window is called after the task of the worktree, `#<number> - <title>`. `/preview` writes both into `.kangentic/task-of-preview.json`, and
 * the window reads them there (crates/app/src/tooling/preview/window.rs), so no title goes through a shell. Without the file it shows
 * `#<number>`, or the folder's name when that is no number.
 *
 * With `--live` it starts the app that somebody works in, in any checkout, on that checkout's lasting data, and stays with it until
 * the window is closed or Ctrl+C is pressed: what `npm start` is to the original (docs/contributing/rust-app.md).
 *
 *   node scripts/port-preview.mjs --live [--unfocused] [--env KEY=VALUE]...
 *
 * It starts a program that an earlier preview kept, of any worktree. That one finds the right program and page for this
 * worktree, and has built behind the window what has changed (crates/app/src/tooling/preview/kept_program.rs). Cargo takes 5 s to
 * find that nothing has changed, and minutes in a new worktree. It is what this falls back to when no program was kept.
 *
 * In a new worktree the window waits some 15 s, once: 12 s for `cargo tools` to be compiled, and the copy of the finished libraries.
 *
 * It is a script because in a new worktree there is no program of ours yet that could do it.
 */
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { keepLibraries, takeLibraries } from './port-libraries.mjs';

const checkout = path.resolve(import.meta.dirname, '..');
const program = process.platform === 'win32' ? 'kangentic-app.exe' : 'kangentic-app';
/** The one that stays in this terminal. */
const isLive = process.argv.includes('--live');

/** `data_home` of crates/main/program/src/place.rs. */
function dataHome() {
  if (process.platform === 'win32') return process.env.LOCALAPPDATA;
  if (process.platform === 'darwin') return path.join(os.homedir(), 'Library', 'Application Support');
  return process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share');
}

/**
 * The program that was kept last. `shelf.rs` writes the list last, so one without it is not whole. One whose list has no code of its
 * sources is from before there was `--live`, and does not know that word (`knows_code` of crates/app/src/tooling/preview/kept_page.rs).
 */
function keptProgram() {
  const home = dataHome();
  if (!home) return null;
  const shelf = path.join(home, 'kangentic-port', 'ready', 'programs');
  const found = [];
  let entries = [];
  try { entries = fs.readdirSync(shelf); } catch { /* none was kept yet */ }
  for (const name of entries.filter((entry) => !entry.startsWith('part-'))) {
    try {
      const list = path.join(shelf, name, 'made-from.json');
      const written = fs.statSync(list).mtimeMs;
      const file = path.join(shelf, name, 'files', program);
      const knowsItsKind = () => !isLive || Object.keys(JSON.parse(fs.readFileSync(list, 'utf8')).made_from.code ?? {}).length > 0;
      if (fs.existsSync(file) && knowsItsKind()) found.push({ file, written });
    } catch { /* it is on its way out */ }
  }
  return found.sort((one, other) => other.written - one.written)[0]?.file ?? null;
}

/** What was started last. */
let running = null;

/**
 * Runs our program with the words of this command, and answers its exit code. Null when it does not start.
 *
 * On Windows Node ends with itself all that it has started, and a preview goes on after this. A detached program stays out of
 * that. It has no console then, so what it says comes through here.
 *
 * The app that somebody works in is started by a program that stays in this terminal and hears Ctrl+C itself.
 */
function run(file, env) {
  return new Promise((resolve) => {
    const started = spawn(file, ['preview', ...process.argv.slice(2)], {
      cwd: checkout,
      env: { ...process.env, KANGENTIC_NO_CONSOLE: '1', ...env },
      stdio: isLive ? ['ignore', 'inherit', 'inherit'] : ['ignore', 'pipe', 'pipe'],
      detached: !isLive && process.platform === 'win32',
    });
    running = started;
    started.stdout?.pipe(process.stdout);
    started.stderr?.pipe(process.stderr);
    started.once('error', (error) => {
      console.error(`[preview] ${file} did not start: ${error.message}`);
      resolve(null);
    });
    started.once('close', (code) => resolve(code ?? 1));
  });
}

// It ends once that program has, which closes the app first. A terminal tells both of the first two. The third comes to this one alone.
if (isLive) {
  for (const signal of ['SIGINT', 'SIGHUP']) process.on(signal, () => {});
  process.on('SIGTERM', () => running?.kill('SIGTERM'));
}

/** From a copy where it stays in the terminal, because Windows lets Cargo write no program that runs. */
async function runBuilt() {
  if (!isLive) return run(built, {});
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'kangentic-port-'));
  const copy = path.join(folder, program);
  fs.copyFileSync(built, copy);
  const ended = await run(copy, { KANGENTIC_COPIED_FROM: built });
  fs.rmSync(folder, { recursive: true, force: true });
  return ended;
}

const built = path.join(checkout, 'target', 'debug', program);
const kept = keptProgram();
const asks = ['--status', '--restart', '--stop'].some((word) => process.argv.includes(word));
// The program builds behind its window what has changed, and in a new worktree that would be every library. So the copy comes
// first: once that build runs, it has the lock.
if (!asks) takeLibraries(checkout);
// The kept program is in no checkout. It takes this one for its own by the name of the program that Cargo would write here.
let code = kept ? await run(kept, { KANGENTIC_COPIED_FROM: built }) : null;
if (code === null) {
  console.log(`[preview] ${kept ? 'The program that was kept did not start' : 'No program was kept yet'}, so Cargo builds one${asks ? ', because only the program can answer this' : ''}.`);
  const build = spawnSync('cargo', ['build', '-p', 'kangentic-app', '--features', 'devtools'], { cwd: checkout, stdio: 'inherit' });
  if (build.error) console.error(`[preview] ${build.error.message}`);
  code = build.status === 0 ? await runBuilt() : build.status;
}
// Only now has the preview ended that built them.
if (code === 0 && process.argv.includes('--stop')) keepLibraries(checkout);
process.exitCode = code ?? 1;
