// The rows of scripts/port-actions.mjs that start agents, in the test container and nowhere else.
//
//   cargo run -p kangentic-app -- screens --small
//   node scripts/port-actions/port-box-agents.mjs [--probe <name>] [--runs <n>] [--only <parts>] [--program <p>] [--hold <ms>] [--against <build>] [--profile]
//                                                 [--screens <folder>] [--wait-minutes <n>]
//
//   --probe <name>      agents (the default): what agents cost while they work. launch: how long each start takes.
//                       With a comma it plays both in one turn, and the switches below then are the launch probe's
//   --only <parts>      only these parts of the probe, with commas
//   --program <p>       only electron or only port. For the launch probe
//   --hold <ms>         hold the page at each press, which every number has to show. For the launch probe
//   --against <build>   measure an earlier build of the port too. A run prints the name of its build. For the launch probe
//   --profile           also write what the page's thread did. For leads, and for the launch probe
//   --runs <n>          measured starts per program (default 3)
//   --screens <folder>  the port's built page (default crates/app/screens)
//   --wait-minutes <n>  how long it waits for its turn before it gives up (default 60)
//
// It plays the last commit, as scripts/port-box.mjs does, in one of the same containers, with no other run beside it. What it
// found is in dist/port-actions/<probe>, a folder for each. It needs the Linux side of scripts/port-bench (`box-window.mjs`,
// `system-linux.mjs`, `gestures.mjs`).
//
// The name of this file has to hold "port-box", because another run asks for the command line of the process that made a
// container, and takes the container away when it does not find that word (`isAlive` in scripts/port-box/docker.mjs).
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { containers, takeSources } from '../port-box.mjs';
import { BASE, NAME, openDocker } from '../port-box/docker.mjs';
import { openMachine } from '../port-box/machine.mjs';
import { memoryGate } from '../port-memory.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const FOUND = '/box/out/agents';
/** The Linux side of the bench. agents.mjs cannot start without it. */
const LINUX_SIDE = ['box-window.mjs', 'system-linux.mjs', 'gestures.mjs'];

const { values: options } = parseArgs({
  options: {
    probe: { type: 'string', default: 'agents' },
    only: { type: 'string' },
    program: { type: 'string' },
    hold: { type: 'string' },
    against: { type: 'string' },
    profile: { type: 'boolean' },
    runs: { type: 'string', default: '3' },
    screens: { type: 'string', default: path.join(ROOT, 'crates', 'app', 'screens') },
    'wait-minutes': { type: 'string', default: '60' },
  },
});

const git = (...args) => execFileSync('git', ['-C', ROOT, ...args], { encoding: 'utf8' }).trim();

async function main() {
  const runs = Number(options.runs);
  if (!Number.isInteger(runs) || runs < 1) throw new Error('--runs has to be a whole number above 0');
  const probes = options.probe.split(',');
  if (probes.some((probe) => !['agents', 'launch'].includes(probe))) throw new Error('--probe is agents, launch or both with a comma');
  const ofLaunch = ['program', 'hold', 'against', 'profile'].filter((name) => options[name] !== undefined);
  if (ofLaunch.length > 0 && !probes.includes('launch')) throw new Error(`--${ofLaunch[0]} is for the launch probe: --probe launch`);
  const passed = ['only', 'program', 'hold', 'against'].flatMap((name) => (options[name] === undefined ? [] : [`--${name}`, options[name]]));
  if (options.profile) passed.push('--profile');
  if (passed.some((word) => !/^[\w,-]+$/.test(word))) throw new Error('--only, --program, --hold and --against take letters, digits and commas');
  const waitMinutes = Number(options['wait-minutes']);
  if (!(waitMinutes > 0)) throw new Error('--wait-minutes has to be a number above 0');
  const missing = LINUX_SIDE.filter((name) => !fs.existsSync(path.join(ROOT, 'scripts', 'port-bench', name)));
  if (missing.length > 0) throw new Error(`scripts/port-bench has no ${missing.join(', ')} yet`);
  if (!fs.existsSync(path.join(options.screens, 'index.html'))) throw new Error(`${options.screens} holds no page. Build it first: cargo run -p kangentic-app -- screens`);
  if (git('status', '--porcelain', '--untracked-files=no') !== '') throw new Error('Commit first. The container gets the last commit');

  const givesUpAt = Date.now() + waitMinutes * 60_000;
  const pause = (milliseconds) => {
    if (Date.now() > givesUpAt) throw new Error(`Its turn did not come within ${waitMinutes} minutes`);
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);
  };
  const machine = openMachine();
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), `${NAME}-`));
  const removeFolder = () => fs.rmSync(folder, { recursive: true, force: true });
  const docker = openDocker({
    pause,
    isAlone: true,
    waitForMemory: memoryGate({ needed: 12 * 1024 ** 3, longest: Infinity, pause }),
    stopped: () => {
      removeFolder();
      machine.giveBack();
      process.exit(130);
    },
  });
  const stopWatching = machine.watch();
  try {
    const whyNot = docker.whyNot();
    if (whyNot) throw new Error(whyNot);
    const commit = git('rev-parse', 'HEAD');
    const setup = fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', 'setup.sh'), 'utf8').replaceAll('\r\n', '\n');
    const image = `${NAME}:${createHash('sha256').update(BASE).update(setup).digest('hex').slice(0, 12)}`;
    if (!docker.hasImage(image)) throw new Error('The image is not there yet. Any run of scripts/port-box.mjs makes it');

    const files = { bundle: path.join(folder, 'source.bundle'), screens: path.resolve(options.screens) };
    git('bundle', 'create', '--quiet', files.bundle, 'HEAD');
    const { packages, play } = containers({ image, commit, wishes: { what: 'agents', inside: [] }, files });
    if (await docker.inContainer(packages) !== 0) throw new Error('The packages could not be fetched. The reason is above');
    const output = path.join(ROOT, 'dist', 'port-actions');
    for (const probe of probes) fs.rmSync(path.join(output, probe), { recursive: true, force: true });
    fs.mkdirSync(output, { recursive: true });
    const status = await docker.inContainer({
      ...play,
      command: ['bash', '-lc', `${takeSources(commit)}\nexec node scripts/port-actions/agents-inside.mjs ${options.probe} ${runs} ${FOUND} ${passed.join(' ')}`],
      takes: play.takes.filter(([from]) => from),
      gives: probes.map((probe) => [`${FOUND}/${probe}`, path.join(output, probe)]),
    });
    console.log(`Results: ${path.relative(ROOT, output)}`);
    return status ?? 2;
  } finally {
    stopWatching();
    const memory = machine.end();
    if (memory) console.log(memory);
    removeFolder();
  }
}

try {
  process.exitCode = await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 2;
}
