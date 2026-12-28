/**
 * The test container of `scripts/port-box.mjs`, for the end to end files: whether this is it, and what a program
 * finds in its environment there.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import readline from 'node:readline';

/** Docker puts the first in every container. `scripts/port-box/setup.sh` puts the second in its image, as root. */
const DOCKER = '/.dockerenv';
const MARK = '/etc/kangentic-port-box';
/** `scripts/port-box/install.sh` puts it where a package is tried. No agent starts there. */
const INSTALL_MARK = `${MARK}-install`;

const lookAt = (file) => fs.lstatSync(file, { throwIfNoEntry: false });

/**
 * True only in that container, by what it is. There is no flag and no variable for it, because an agent could set one.
 * `TestBox` in `crates/main/run-guard` asks the same for Rust.
 */
export function isTestBox(system) {
  return hasMark(MARK, system);
}

/** The same for the container of `port-box.mjs install`. */
export function isInstallBox(system) {
  return hasMark(INSTALL_MARK, system);
}

function hasMark(name, { platform = process.platform, about = lookAt } = {}) {
  if (platform !== 'linux' || !about(DOCKER)) return false;
  const mark = about(name);
  return Boolean(mark?.isFile()) && mark.uid === 0;
}

/**
 * What a program gets there: all the spec gives it, as in the original's own CI. The container has no login and
 * nothing of the session that started it, so nothing is left out.
 */
export function boxEnvironment(given = {}) {
  return {
    ...Object.fromEntries(Object.entries(given).filter(([, value]) => value !== undefined)),
    KANGENTIC_TELEMETRY: '0',
    KANGENTIC_ERROR_REPORTING: '0',
    KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
  };
}

/**
 * Starts the port's core behind `crates/port-tools/box-window`, which is built beside the program. Gives back the process and
 * the port of its WebSocket. It ends when its input closes, and the core goes on after it, as after a window.
 * `onAsk` gets each window the core opens or closes, and `closed` says that the page of one is gone.
 * `tools` names the DevTools of the main page, for a build with the tools for developers.
 */
export async function startBoxWindow(executable, environment) {
  const child = spawn(path.join(path.dirname(executable), 'kangentic-box-window'), [executable], {
    cwd: path.dirname(executable), env: environment, stdio: ['pipe', 'pipe', 'pipe'],
  });
  let said = '';
  child.stderr.setEncoding('utf8').on('data', (text) => { said = (said + text).slice(-4000); });
  let hear;
  const early = [];
  const port = await new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('exit', (code) => reject(new Error(`box-window ended with ${code}: ${said}`)));
    readline.createInterface({ input: child.stdout }).on('line', (line) => {
      const told = JSON.parse(line);
      if (told.port) resolve(told.port);
      else if (hear) hear(told);
      else early.push(told);
    });
  });
  return {
    child,
    port,
    onAsk(listener) {
      hear = listener;
      for (const told of early.splice(0)) listener(told);
    },
    closed(page) {
      if (child.stdin.writable) child.stdin.write(`${page}\n`);
    },
    tools(address) {
      if (child.stdin.writable) child.stdin.write(`${JSON.stringify({ tools: address })}\n`);
    },
    end: () => { child.stdin.end(); },
  };
}
