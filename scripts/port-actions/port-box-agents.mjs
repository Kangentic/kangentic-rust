// The rows of scripts/port-actions.mjs that start agents, in the test container and nowhere else.
//
//   cargo run -p kangentic-app -- screens --small
//   node scripts/port-actions/port-box-agents.mjs [--probe <name>] [--runs <n>] [--only <parts>] [--program <p>] [--hold <ms>] [--against <build>] [--profile]
//                                                 [--slow-origin <ms>] [--steps <list>] [--minutes <n>] [--screens <folder>] [--wait-minutes <n>]
//
//   --probe <name>      agents (the default): what agents cost while they work. launch: how long each start takes.
//                       ladder: what more and more busy agents do to a key and a drag (scripts/port-bench/ladder.mjs).
//                       soak: hours with everything on, and what only grows (scripts/port-actions/soak.mjs).
//                       With commas it plays several in one turn. `probes.mjs` says which takes which switch
//   --only <parts>      only these parts of the probe, with commas
//   --program <p>       only electron or only port
//   --hold <ms>         hold the page at each press, which every number has to show
//   --against <build>   measure an earlier build of the port too. A run prints the name of its build
//   --slow-origin <ms>  measure only the start of a card that was carried for a second while origin answers this late
//   --profile           also write what the page's thread did. For leads
//   --steps <list>      how many busy agents at each step of the ladder
//   --minutes <n>       how long the soak runs (default 120)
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
import { checkSwitches, PROBE_SWITCHES } from './probes.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const FOUND = '/box/out/agents';
/** The Linux side of the bench. agents.mjs cannot start without it. */
const LINUX_SIDE = ['box-window.mjs', 'system-linux.mjs', 'gestures.mjs'];

const { values: options } = parseArgs({
  options: {
    probe: { type: 'string', default: 'agents' },
    ...PROBE_SWITCHES,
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
  const passed = checkSwitches(probes, options);
  const waitMinutes = Number(options['wait-minutes']);
  if (!(waitMinutes > 0)) throw new Error('--wait-minutes has to be a number above 0');
  const missing = LINUX_SIDE.filter((name) => !fs.existsSync(path.join(ROOT, 'scripts', 'port-bench', name)));
  if (missing.length > 0) throw new Error(`scripts/port-bench has no ${missing.join(', ')} yet`);
  if (!fs.existsSync(path.join(options.screens, 'index.html'))) throw new Error(`${options.screens} holds no page. Build it first: cargo run -p kangentic-app -- screens --small`);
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
