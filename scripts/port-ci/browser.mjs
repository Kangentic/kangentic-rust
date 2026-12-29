// Installs the browser of the screen tests, with the Linux packages it needs. `beside.mjs` starts it and tries it again.
//
// It fetches Playwright by itself, in the version of the lockfile. So it does not wait for the npm packages of the repo.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from '../lib/is-entrypoint.mjs';
import { finishInstalls, leaveOutManuals } from './packages.mjs';

const LOCKFILE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../package-lock.json');
/** It takes half a minute, but for a day on which the server is slow. */
const SECONDS = 120;

export function browserCommand(lockfile) {
  const version = JSON.parse(lockfile).packages['node_modules/playwright']?.version;
  if (!version) throw new Error('package-lock.json has no playwright');
  return ['timeout', '-k', '5', String(SECONDS), 'npx', '--yes', `playwright@${version}`, 'install', '--with-deps', 'chromium'];
}

if (isEntrypoint(import.meta.url)) {
  finishInstalls();
  leaveOutManuals();
  const [program, ...words] = browserCommand(fs.readFileSync(LOCKFILE, 'utf8'));
  // In another folder, because npx would take the Playwright of the repo while that is still being unpacked.
  const { status } = spawnSync(program, words, { cwd: os.tmpdir(), stdio: 'inherit', env: { ...process.env, npm_config_ignore_scripts: 'true' } });
  process.exitCode = status ?? 1;
}
