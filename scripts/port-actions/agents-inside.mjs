// What port-box-agents.mjs runs in its container: builds both programs there and measures them on a display of its own.
//
//   node scripts/port-actions/agents-inside.mjs <agents or launch> <runs> <folder for what it finds> [switches of the probe]
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isTestBox } from '../port-spec/box.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-actions/port-box-agents.mjs');
const [probe, runs, output, ...switches] = process.argv.slice(2);

function run(program, args) {
  const { status, error } = spawnSync(program, args, { cwd: ROOT, stdio: 'inherit' });
  if (status !== 0) throw new Error(`${program} ${args[0]} ended with ${error?.message ?? status}`);
}

// The page was built outside, and the program takes it in when it is compiled.
const screens = path.join(ROOT, 'crates', 'app', 'screens');
fs.rmSync(screens, { recursive: true, force: true });
fs.cpSync('/box/in/screens', screens, { recursive: true });
run('cargo', ['build', '--release', '--offline', '--locked', ...['kangentic-app', 'kangentic-box-window', 'kangentic-agent-core'].flatMap((name) => ['-p', name])]);
run(process.execPath, [path.join('scripts', 'build.js')]);

const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
const executable = path.join(JSON.parse(metadata).target_directory, 'release', 'kangentic-app');
fs.mkdirSync(output, { recursive: true });
run('xvfb-run', [
  '-a', '-s', '-screen 0 1920x1200x24', process.execPath, path.join('scripts', 'port-actions', `${probe}.mjs`), executable, runs, output, ...switches,
]);
