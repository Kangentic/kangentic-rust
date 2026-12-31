/**
 * The port's real window on Linux, in the test container. The ready-made Chromium draws it, and lets a script in there through
 * the port that this gives it (`crates/main/browser/chromium/src/helper/driven.rs`). The page answers as the one of Windows does.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { isInstallBox, isTestBox } from '../port-spec/box.mjs';
import { attachToPage, freePort, PORT_PAGE, sleep } from './cdp.mjs';
import { DRAWS_COVERED } from './programs.mjs';

const LONGEST_START_MS = 60_000;

/** Processes that run this very file. Its core is one of them, and has the word behind the name. */
export function processesOf(executable, isWanted = () => true) {
  return fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).map((name) => {
    try {
      const words = fs.readFileSync(`/proc/${name}/cmdline`, 'utf8').split('\0').filter(Boolean);
      return { pid: Number(name), path: fs.readlinkSync(`/proc/${name}/exe`), words: words.slice(1) };
    } catch {
      // It ended in between, or belongs to somebody else.
      return null;
    }
  }).filter((entry) => entry?.path === executable && isWanted(entry.words));
}

/** Waits until no process of its Chromium is left, and gives how long that took. It goes by the file, because each one writes its own name. */
export async function chromiumEnded({ timeoutMs = 20_000 } = {}) {
  const isThere = () => fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).some((pid) => {
    try {
      return fs.readlinkSync(`/proc/${pid}/exe`).endsWith('/kangentic-chromium');
    } catch {
      return false;
    }
  });
  const since = Date.now();
  while (isThere() && Date.now() - since < timeoutMs) await sleep(20);
  return Date.now() - since;
}

/**
 * Starts the program and waits for its page. `ended` gives the code that it ended with. `withWebGL` lets Chromium draw
 * WebGL without a graphics card, which it does for nobody else. The page draws under other windows too, unless `env` has something else
 * for that.
 */
export async function openLinuxWindow({ executable, args = [], env, cwd, log = 'inherit', withWebGL = false }) {
  if (!isTestBox() && !isInstallBox()) throw new Error('The window of Linux is driven in the test container only: node scripts/port-box.mjs window');
  const port = await freePort();
  const spawnedAt = Date.now();
  const child = spawn(fs.realpathSync(executable), args, {
    env: { [DRAWS_COVERED]: '1', ...env, KANGENTIC_BOX_DEBUGGING_PORT: String(port), ...(withWebGL ? { KANGENTIC_BOX_WEBGL: '1' } : {}) },
    cwd,
    stdio: ['ignore', log, log],
  });
  const ended = new Promise((resolve) => { child.once('exit', (code, signal) => resolve(code ?? signal)); });
  const isAlive = () => child.exitCode === null && child.signalCode === null;
  const kill = () => { if (isAlive()) child.kill('SIGKILL'); };
  const isOwn = ({ type, url }) => type === 'page' && url.startsWith(PORT_PAGE);
  const listed = async () => (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter(isOwn);
  try {
    const page = await attachToPage(port, { timeoutMs: LONGEST_START_MS, isAlive, choose: (targets) => targets.find(isOwn) ?? null });
    const known = new Set((await listed()).map(({ id }) => id));
    /** The page of a window that opens from now on. */
    const besideIt = () => attachToPage(port, { timeoutMs: 30_000, isAlive, choose: (targets) => targets.find((one) => isOwn(one) && !known.has(one.id)) ?? null });
    return { page, pid: child.pid, port, spawnedAt, besideIt, ended: () => ended, kill };
  } catch (error) {
    kill();
    throw error;
  }
}
