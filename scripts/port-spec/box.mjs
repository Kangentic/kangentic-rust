/**
 * The test container of `scripts/port-box.mjs`, for the end to end files: whether this is it, and what a program
 * finds in its environment there.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { homeFolders } from '../port-bench/programs.mjs';

/** Docker puts the first in every container. `scripts/port-box/setup.sh` puts the second in its image, as root. */
const DOCKER = '/.dockerenv';
const MARK = '/etc/kangentic-port-box';

const lookAt = (file) => fs.lstatSync(file, { throwIfNoEntry: false });

/**
 * True only in that container, by what it is. There is no flag and no variable for it, because an agent could set one.
 * `TestBox` in `crates/run-guard` asks the same for Rust.
 */
export function isTestBox({ platform = process.platform, about = lookAt } = {}) {
  if (platform !== 'linux' || !about(DOCKER)) return false;
  const mark = about(MARK);
  return Boolean(mark?.isFile()) && mark.uid === 0;
}

/** `buildEnvironment` of `scripts/port-bench/programs.mjs` for Linux: a short list made from nothing. */
export function boxEnvironment(home, extra = {}, source = process.env) {
  const folders = homeFolders(home);
  const kept = {};
  // The display is the one of `xvfb-run`. `CI` is what the specs ask before they start Electron with no sandbox.
  for (const name of ['DISPLAY', 'XAUTHORITY', 'LANG', 'CI']) {
    if (source[name] !== undefined) kept[name] = source[name];
  }
  return {
    ...kept,
    PATH: [path.dirname(process.execPath), '/usr/local/bin', '/usr/bin', '/bin'].join(':'),
    SHELL: '/bin/bash',
    USER: 'dev',
    HOME: folders.user,
    TMPDIR: folders.temporary,
    KANGENTIC_DATA_DIR: folders.data,
    KANGENTIC_TELEMETRY: '0',
    KANGENTIC_ERROR_REPORTING: '0',
    KANGENTIC_ANNOUNCEMENTS_URL: 'http://127.0.0.1:9/',
    CLAUDE_CONFIG_DIR: path.join(folders.user, '.claude'),
    CODEX_HOME: path.join(folders.user, '.codex'),
    KIMI_CODE_HOME: path.join(folders.user, '.kimi-code'),
    ...extra,
  };
}

/**
 * Starts the port's core behind `crates/box-window`, which is built beside the program. Gives back the process and
 * the port of its WebSocket. It ends when its input closes, and the core goes on after it, as after a window.
 */
export async function startBoxWindow(executable, environment) {
  const child = spawn(path.join(path.dirname(executable), 'kangentic-box-window'), [executable], {
    cwd: path.dirname(executable), env: environment, stdio: ['pipe', 'pipe', 'pipe'],
  });
  let said = '';
  child.stderr.setEncoding('utf8').on('data', (text) => { said = (said + text).slice(-4000); });
  const port = await new Promise((resolve, reject) => {
    let line = '';
    child.once('error', reject);
    child.once('exit', (code) => reject(new Error(`box-window ended with ${code}: ${said}`)));
    child.stdout.setEncoding('utf8').on('data', (text) => {
      line += text;
      if (line.includes('\n')) resolve(JSON.parse(line).port);
    });
  });
  return { child, port, end: () => { child.stdin.end(); } };
}
