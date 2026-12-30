// Installs the browser of the screen tests. `beside.mjs` starts it and tries it again.
//
// It fetches Playwright by itself, in the version of the lockfile. So it does not wait for the npm packages of the repo.
// `--with-deps` is left out: GitHub's computers have every library that Chromium needs. It only brought more fonts and newer versions
// of the same libraries, from a server that once took longer than all the time a try has. A missing library fails each test at once.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

const LOCKFILE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../package-lock.json');
/** It takes ten. */
const SECONDS = 60;

export function browserCommand(lockfile, platform = process.platform) {
  const version = JSON.parse(lockfile).packages['node_modules/playwright']?.version;
  if (!version) throw new Error('package-lock.json has no playwright');
  const install = ['npx', '--yes', `playwright@${version}`, 'install', 'chromium'];
  // The `timeout` of Windows only waits. There the job's own limit has to do.
  return platform === 'win32' ? install : ['timeout', '-k', '5', String(SECONDS), ...install];
}

if (isEntrypoint(import.meta.url)) {
  const [program, ...words] = browserCommand(fs.readFileSync(LOCKFILE, 'utf8'));
  // In another folder, because npx would take the Playwright of the repo while that is still being unpacked.
  // On Windows npx is a script, which only a shell starts.
  const { status } = spawnSync(program, words, { shell: process.platform === 'win32', cwd: os.tmpdir(), stdio: 'inherit', env: { ...process.env, npm_config_ignore_scripts: 'true' } });
  process.exitCode = status ?? 1;
}
