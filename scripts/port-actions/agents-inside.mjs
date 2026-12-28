// What port-box-agents.mjs runs in its container: builds both programs there and measures them on a display of its own.
//
//   node scripts/port-actions/agents-inside.mjs <probes of probes.mjs, with commas> <runs> <folder for what it finds> [switches of the probe]
import { execFileSync, spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { isTestBox } from '../port-spec/box.mjs';
import { callOf, PROBE_SWITCHES } from './probes.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-actions/port-box-agents.mjs');
const [asked, runs, output, ...switches] = process.argv.slice(2);
const probes = asked.split(',');
const { values: options } = parseArgs({ args: switches, options: PROBE_SWITCHES });

function run(program, args) {
  const { status, error } = spawnSync(program, args, { cwd: ROOT, stdio: 'inherit' });
  if (status !== 0) throw new Error(`${program} ${args[0]} ended with ${error?.message ?? status}`);
}

/** The crate, and what its program is called. */
const PROGRAMS = { 'kangentic-app': 'kangentic-app', 'kangentic-box-window': 'kangentic-box-window', 'kangentic-agent-core': 'agent-hook' };
const PAGE = '/box/in/screens';

/** A name for what the programs are built from: the sources of this commit, and the page. */
function nameOfBuild() {
  const hash = crypto.createHash('sha256');
  hash.update(execFileSync('git', ['ls-tree', 'HEAD', 'crates', 'src', 'resources', 'packages', 'Cargo.toml', 'Cargo.lock', '.cargo', 'rust-toolchain.toml'], { cwd: ROOT }));
  for (const name of fs.readdirSync(PAGE, { recursive: true }).sort()) {
    const file = path.join(PAGE, name);
    if (fs.statSync(file).isFile()) hash.update(name).update(fs.readFileSync(file));
  }
  return hash.digest('hex').slice(0, 12);
}

const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
const target = JSON.parse(metadata).target_directory;
// Kept, because each run gets its sources anew and cargo would build all of them again. An earlier one can also be
// measured beside this one: --against <its name>.
const name = nameOfBuild();
const kept = path.join(target, `measured-${name}`);
if (fs.existsSync(kept)) {
  console.log(`The port's programs are there from an earlier run: ${name}`);
} else {
  // The page was built outside, and the program takes it in when it is compiled.
  const screens = path.join(ROOT, 'crates', 'app', 'screens');
  fs.rmSync(screens, { recursive: true, force: true });
  fs.cpSync(PAGE, screens, { recursive: true });
  run('cargo', ['build', '--release', '--offline', '--locked', ...Object.keys(PROGRAMS).flatMap((name) => ['-p', name])]);
  const unfinished = `${kept}.new`;
  fs.rmSync(unfinished, { recursive: true, force: true });
  fs.cpSync(PAGE, path.join(unfinished, 'screens'), { recursive: true });
  for (const program of Object.values(PROGRAMS)) fs.copyFileSync(path.join(target, 'release', program), path.join(unfinished, program));
  fs.renameSync(unfinished, kept);
  console.log(`The port's programs are built: ${name}`);
}
fs.rmSync(path.join(ROOT, 'crates', 'app', 'screens'), { recursive: true, force: true });
fs.cpSync(PAGE, path.join(ROOT, 'crates', 'app', 'screens'), { recursive: true });
run(process.execPath, [path.join('scripts', 'build.js')]);

const executable = path.join(kept, 'kangentic-app');
const failed = [];
for (const probe of probes) {
  const folder = path.join(output, probe);
  fs.mkdirSync(folder, { recursive: true });
  try {
    run('xvfb-run', [
      '-a', '-s', '-screen 0 1920x1200x24', process.execPath, ...callOf(probe, { executable, runs, folder, options }),
    ]);
  } catch (error) {
    // The other one still plays, because a turn in the container is waited for.
    failed.push(`${probe}: ${error.message}`);
  }
}
if (failed.length > 0) throw new Error(failed.join('\n'));
