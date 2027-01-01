/**
 * The app that an installer of Windows put on a computer of GitHub, for `windows.mjs` and `starts.mjs`: where it lies, which of its
 * programs run, and how it is installed and ended.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { until } from '../port-bench/app-window.mjs';
import { executableOf, hasShownWindow, readProcesses, sendToWindow, windowStatesOf } from '../port-bench/system.mjs';
import { namesOfThePort } from '../port-old-app.mjs';
import { releaseFile } from '../port-release-files.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const WM_CLOSE = 0x0010;
export const LONGEST_INSTALL_MS = 180_000;

export function onWindowsOfGitHubOnly() {
  if (process.env.GITHUB_ACTIONS !== 'true' || process.platform !== 'win32') throw new Error('port-moves: this installs programs, so it runs on a Windows computer of GitHub only');
}

/** The one file with this ending in a folder. */
export function only(folder, ending) {
  const found = fs.readdirSync(folder, { recursive: true }).filter((name) => name.endsWith(ending));
  assert.equal(found.length, 1, `one ${ending} in ${folder}: ${found.join(', ')}`);
  return path.join(folder, found[0]);
}

/** `doing` hears what comes next. */
export function installedApp({ doing = () => {} } = {}) {
  onWindowsOfGitHubOnly();
  const names = namesOfThePort();
  const place = path.join(process.env.LOCALAPPDATA, 'Programs', names.command);
  const program = path.join(place, `${names.product}.exe`);

  /** Every process that runs a file of the installed app. */
  const running = () => readProcesses().filter(({ pid }) => pid !== 0 && executableOf(pid)?.toLowerCase().startsWith(place.toLowerCase() + path.sep));
  /** The app keeps a window ready for its next start, which nobody sees. */
  const shown = () => running().filter(({ pid, name }) => name === path.basename(program).toLowerCase() && hasShownWindow(pid));
  const handleOf = (pid) => windowStatesOf(pid).find((one) => one.isVisible && one.hasTitle)?.handle;
  const close = ({ handle }) => sendToWindow(handle, WM_CLOSE, 0);

  /** The windows first, because one whose core has gone starts another. The app of Electron has no core, and ends with its window. `env` names the data. */
  async function stop({ hasCore = true, env = process.env } = {}) {
    doing('stops the app');
    for (const { pid } of shown()) close({ handle: handleOf(pid) });
    await until('the window to close', () => shown().length === 0, 60_000);
    if (hasCore) execFileSync(program, ['stop'], { env, encoding: 'utf8', timeout: 60_000 });
    await until('the app to end', () => running().length === 0, 60_000);
  }

  function runInstaller(file, ...words) {
    doing(`runs ${path.basename(file)}`);
    const { status, error } = spawnSync(file, ['/S', ...words], { timeout: LONGEST_INSTALL_MS });
    assert.equal(status, 0, `${path.basename(file)} ended with ${error?.message ?? status}`);
  }

  /** Chromium starts no file whose signer this computer does not trust, and nobody trusts the certificate of a trial. */
  function trust(...folders) {
    execFileSync('node', ['scripts/port-sign-windows.mjs', 'trust', ...folders.map((folder) => only(folder, '.cer'))], { cwd: ROOT, stdio: 'inherit', timeout: LONGEST_INSTALL_MS });
  }

  const versionIn = (file) => releaseFile(path.basename(file), names).version;
  return { names, place, program, running, shown, handleOf, close, stop, runInstaller, trust, versionIn };
}
