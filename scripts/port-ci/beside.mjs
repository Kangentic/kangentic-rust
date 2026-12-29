// Fetches things of a job's setup while its caches come down, because each of them alone waits for the network.
//
//   node scripts/port-ci/beside.mjs begin npm rust    starts both, and goes on at once
//   node scripts/port-ci/beside.mjs end npm           waits for one, prints what it said, and fails when it failed
//   node scripts/port-ci/beside.mjs run npm           does one right here, with the same three tries
//
// The next steps of the job run meanwhile, so none of them may need what is still on its way.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from '../lib/is-entrypoint.mjs';

const SELF = fileURLToPath(import.meta.url);
const ROOT = path.resolve(path.dirname(SELF), '../..');

/** As setup.sh sets them in the container. */
const boxFolders = 'npm_config_cache=/box/work/npm PLAYWRIGHT_BROWSERS_PATH=/box/work/browsers';
/** Each is one line for a shell, because npm is a script on Windows. */
export const PARTS = {
  // No install script runs: they fetch Electron and compile what only Electron loads, and no job here starts it.
  npm: 'npm ci --ignore-scripts --no-audit --no-fund',
  rust: 'node scripts/port-ci.mjs rust',
  packages: 'node scripts/port-ci.mjs install-packages',
  browser: 'node scripts/port-ci/browser.mjs',
  // Those of the test container, by its own command and into its own folders. It has the same system as this computer and stands in
  // the same folder. So it finds them there, and fetches none.
  container: `${boxFolders} node scripts/port-box/inside.mjs packages npm`,
  played: `${boxFolders} node scripts/port-box/inside.mjs packages played`,
};
const TRIES = 3;
/** Far above the minute that one takes, and below the time of a job. */
const LONGEST_WAIT = 10 * 60_000;

const placeOf = (folder, part, ending) => path.join(folder, `beside-${part}.${ending}`);
const defaultFolder = () => process.env.RUNNER_TEMP || os.tmpdir();

function known(part, parts) {
  if (!Object.hasOwn(parts, part)) throw new Error(`Nobody knows ${JSON.stringify(part)}. There are: ${Object.keys(parts).join(', ')}`);
  return parts[part];
}

/** Starts this file once more for each part, on its own, so that the step of the job can end. */
export function begin(names, { folder = defaultFolder(), parts = PARTS, start = spawn } = {}) {
  for (const name of names) known(name, parts);
  for (const name of names) {
    fs.rmSync(placeOf(folder, name, 'status'), { force: true });
    const log = fs.openSync(placeOf(folder, name, 'log'), 'w');
    start(process.execPath, [SELF, 'run', name], { cwd: ROOT, detached: true, windowsHide: true, stdio: ['ignore', log, log] }).unref();
    fs.closeSync(log);
  }
}

/** It fetches from outside, and once ended after a second without a word. So it gets three tries. */
export function runPart(name, { folder = defaultFolder(), parts = PARTS, runLine = (line) => spawnSync(line, { cwd: ROOT, shell: true, stdio: 'inherit' }).status } = {}) {
  const line = known(name, parts);
  let status = 1;
  for (let count = 1; count <= TRIES && status !== 0; count += 1) {
    status = runLine(line) ?? 1;
    if (status !== 0) console.log(`${line} failed, try ${count} of ${TRIES}`);
  }
  // Under its final name only when it is whole, because the other side reads it at any time.
  fs.writeFileSync(placeOf(folder, name, 'part'), String(status));
  fs.renameSync(placeOf(folder, name, 'part'), placeOf(folder, name, 'status'));
  return status;
}

/** Waits for one, and gives back its status. One that never began or never ends counts as failed. */
export async function end(name, { folder = defaultFolder(), parts = PARTS, longest = LONGEST_WAIT, every = 200, say = (text) => process.stdout.write(text) } = {}) {
  known(name, parts);
  const status = placeOf(folder, name, 'status');
  const log = placeOf(folder, name, 'log');
  const began = Date.now();
  if (!fs.existsSync(log)) throw new Error(`${name} never began. Run: node scripts/port-ci/beside.mjs begin ${name}`);
  while (!fs.existsSync(status) && Date.now() - began < longest) await new Promise((resolve) => { setTimeout(resolve, every); });
  say(fs.readFileSync(log, 'utf8'));
  if (!fs.existsSync(status)) {
    say(`== ${name} did not end within ${Math.round(longest / 60_000)} minutes\n`);
    return 1;
  }
  say(`== ${name}: this step waited ${Math.round((Date.now() - began) / 1000)} s for it\n`);
  return Number(fs.readFileSync(status, 'utf8'));
}

if (isEntrypoint(import.meta.url)) {
  try {
    const [what, ...names] = process.argv.slice(2);
    if (!['begin', 'end', 'run'].includes(what) || names.length === 0) throw new Error('beside: use begin <parts>, or end <part>');
    if (what === 'begin') begin(names);
    else process.exitCode = what === 'end' ? await end(names[0]) : runPart(names[0]);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
