// Measures a part of the port against its original on the same input.
//
//   node scripts/port-speed.mjs                         every part
//   node scripts/port-speed.mjs pty-output              one part, which is a crate
//   node scripts/port-speed.mjs pty-output --only strip   its cases with that word in the name
//   --runs 5       runs of each program after a warm-up (5)
//   --port-only    the port alone, while you work on it
//   --mimalloc     the port with that allocator in place of the system's
//   --save <file>  the numbers as JSON, too
//
// A part is the example speed-<part> of a crate, scripts/port-speed/parts/<part>.ts, and what both of them read, from
// scripts/port-speed/inputs.mjs. Cases pair up by name, and their answers have to be the same.
//
// The original runs in the app's own Electron as a plain Node program, with the real SQLite. It opens no window and
// has an empty folder for its data. The port is a release build. The programs take turns.
//
// Other cards use the computer too, so the table is about processor time: the cycles a whole process ran, garbage
// collection included, for one call. Time on the clock stands beside it. The allocations are the port's, of the first
// call. V8 counts none, and its bytes are what one call left behind, which is less than it asked for.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';
import { runOrder } from './port-bench/numbers.mjs';
import { memoryGate } from './port-memory.mjs';
import { isOriginal, ORIGINAL_BUILD, originalContents } from './port-originals.mjs';
import { makeInput } from './port-speed/inputs.mjs';
import { compare, readCases, table } from './port-speed/numbers.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const partsFolder = path.join(root, 'scripts/port-speed/parts');
// Loaded by the original as they are. Electron itself is a stand-in: nothing here may open a window.
const NATIVE = ['better-sqlite3', 'sqlite-vec', 'koffi', 'node-pty', 'sherpa-onnx-node', '@huggingface/transformers', 'libheif-js', 'electron-updater'];

const words = process.argv.slice(2);
const option = (name, fallback) => { const at = words.indexOf(name); return at < 0 ? fallback : words.splice(at, 2)[1]; };
const flag = (name) => { const at = words.indexOf(name); if (at >= 0) words.splice(at, 1); return at >= 0; };
const runs = Number(option('--runs', '5'));
const only = option('--only', '');
const saveTo = option('--save', '');
const portOnly = flag('--port-only');
const mimalloc = flag('--mimalloc');
const known = fs.readdirSync(partsFolder).filter((file) => file.endsWith('.ts')).map((file) => file.slice(0, -3));
const parts = words.length > 0 ? words : known;
for (const part of parts) if (!known.includes(part)) { console.error(`port-speed: no part ${part}. There are: ${known.join(', ')}`); process.exit(2); }

const workFolder = path.join(root, 'target/port-speed');
fs.mkdirSync(workFolder, { recursive: true });

/** The original's cases as one program. */
async function buildOriginal(part) {
  const outfile = path.join(workFolder, `${part}.cjs`);
  await esbuild.build({
    ...ORIGINAL_BUILD,
    entryPoints: [path.join(partsFolder, `${part}.ts`)],
    define: { ...ORIGINAL_BUILD.define, 'process.env.NODE_ENV': '"production"' },
    absWorkingDir: root,
    tsconfig: path.join(root, 'tsconfig.json'),
    external: NATIVE,
    outfile,
    plugins: [{
      name: 'port-speed-originals',
      setup(builder) {
        builder.onResolve({ filter: /^(electron|@sentry\/.*)$/ }, ({ path: name }) => ({ path: name, namespace: 'nothing' }));
        builder.onLoad({ filter: /.*/, namespace: 'nothing' }, () => ({ contents: `
          const nothing = new Proxy(function () {}, { get: (_target, key) => (key === 'getPath' ? () => process.env.PORT_SPEED_HOME : key === Symbol.toPrimitive ? () => '' : key === 'then' ? undefined : nothing), apply: () => nothing, construct: () => nothing });
          module.exports = nothing;` }));
        builder.onLoad({ filter: /\.(ts|tsx|js|mjs|cjs)$/ }, ({ path: file }) => (isOriginal(path.relative(root, file)) ? originalContents(file) : undefined));
      },
    }],
  });
  return outfile;
}

/** Every program of the port in one build. */
function buildPort(names) {
  memoryGate()();
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 }));
  const packageOf = (part) => metadata.packages.find(({ targets }) => targets.some(({ name }) => name === `speed-${part}`)).name;
  const packages = names.flatMap((part) => ['-p', packageOf(part), '--example', `speed-${part}`]);
  if (mimalloc) packages.push('-p', 'kangentic-speed-kit', '--features', 'kangentic-speed-kit/mimalloc');
  const { status, stdout, stderr } = spawnSync('cargo', ['build', '--release', ...packages, '--message-format', 'json-render-diagnostics'], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 });
  if (status !== 0) { console.error(stderr); process.exit(1); }
  const built = stdout.split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter((line) => line.executable && line.target?.name.startsWith('speed-'));
  return Object.fromEntries(names.map((part) => {
    const executable = built.find((line) => line.target.name === `speed-${part}`)?.executable;
    // Another build may write it again while this one runs.
    const copy = path.join(workFolder, `${part}${process.platform === 'win32' ? '.exe' : ''}`);
    fs.copyFileSync(executable, copy);
    return [part, copy];
  }));
}

const busy = () => os.cpus().reduce((total, { times }) => ({ used: total.used + times.user + times.sys + times.irq, all: total.all + times.user + times.sys + times.irq + times.idle }), { used: 0, all: 0 });

function runOnce(command, args, home) {
  const { SystemRoot, PATH, Path, TEMP, TMP } = process.env;
  const environment = {
    SystemRoot, PATH: PATH ?? Path, TEMP, TMP, TZ: 'UTC', NODE_ENV: 'production', ELECTRON_RUN_AS_NODE: '1', NODE_PATH: path.join(root, 'node_modules'),
    PORT_SPEED_ROOT: root, PORT_SPEED_HOME: home, PORT_SPEED_CYCLES: String(os.cpus()[0].speed), HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home,
    GIT_CONFIG_GLOBAL: path.join(home, 'gitconfig'), GIT_CONFIG_NOSYSTEM: '1',
  };
  const result = spawnSync(command, args, { cwd: home, env: environment, encoding: 'utf8', maxBuffer: 1 << 28, windowsHide: true, timeout: 240_000 });
  // Thrown, so that the folder of the inputs goes.
  if (result.status !== 0) throw new Error(`${path.basename(command)} ended with ${result.status}\n${result.stderr || result.error}`);
  return readCases(result.stdout);
}

const electron = createRequire(import.meta.url)('electron');
console.log(`building ${parts.join(', ')}`);
const [ports, originals] = [buildPort(parts), portOnly ? {} : Object.fromEntries(await Promise.all(parts.map(async (part) => [part, await buildOriginal(part)])))];
const saved = {};
const temporary = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'port-speed-')));
// The git that makes the inputs reads no settings of this computer, so none of its hooks run, and works in no other repository.
for (const name of Object.keys(process.env)) if (/^GIT_/i.test(name)) delete process.env[name];
Object.assign(process.env, { GIT_CONFIG_GLOBAL: path.join(temporary, 'gitconfig'), GIT_CONFIG_NOSYSTEM: '1' });
try {
  for (const part of parts) {
    const home = path.join(temporary, part, 'home');
    const input = path.join(temporary, part, 'input');
    for (const folder of [home, input]) fs.mkdirSync(folder, { recursive: true });
    makeInput(part, input, { root, git: (folder, ...args) => execFileSync('git', ['-C', folder, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 1 << 28 }) });
    const programs = [[electron, '--expose-gc', originals[part], input, only], [ports[part], input, only]];
    const results = [[], []];
    const before = busy();
    for (const { program, warmUp } of runOrder(2, runs)) {
      if (portOnly && program === 0) continue;
      const [command, ...args] = programs[program];
      const cases = runOnce(command, args, home);
      if (!warmUp) results[program].push(cases);
    }
    const after = busy();
    const load = (100 * (after.used - before.used)) / (after.all - before.all);
    const rows = compare(...results);
    saved[part] = { load, rows };
    console.log(`\n## ${part}\n\n${runs} runs each, ${load.toFixed(0)}% of the computer in use\n\n${table(rows)}`);
    for (const { name, original, port, same } of rows) if (same === false) console.log(`\n${name}: the original says ${original.answers.join(' or ')}, the port ${port.answers.join(' or ')}`);
  }
} finally {
  fs.rmSync(temporary, { recursive: true, force: true, maxRetries: 5 });
}
if (saveTo) fs.writeFileSync(saveTo, `${JSON.stringify(saved, null, 1)}\n`);
