/**
 * The tests of the finished web demo: `npm run test:demo [-- <words>] [-- --rust | --typescript]`.
 *
 *   <words>                plays the files with one of these words in their name
 *   --rust, --typescript   plays one kind alone
 *   --workers=<n>          how many play at once, at most 3. Without it 3 on GitHub and 1 here
 *   --list                 prints the names of the cases and plays none
 *   --fail-on-flaky-tests  goes on to Playwright. A case in Rust is played once, so it cannot pass at the second try
 *   --shard=<n>/<total>    goes on to Playwright, and the first part plays those in Rust
 *
 * Those in Rust are in `crates/port-tools/screen-tests/tests/demo/`. The others are the specs in `tests/demo/` that have not moved yet,
 * and Playwright plays them. Both look at the build that `npm run build:demo` made, or at the folder in `KANGENTIC_DEMO_DIST`.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromiumProgram, rustProgram } from '../scripts/port-spec/rust-screens.mjs';
import { demoDistDir } from './dist-dir.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const RUST_FILES = path.join(ROOT, 'crates', 'port-tools', 'screen-tests', 'tests', 'demo', 'screens');
const TYPESCRIPT_FILES = path.join(ROOT, 'tests', 'demo');

/** The names of the files of each kind, such as `frame_clock.rs`. */
export function demoTests() {
  const inFolder = (folder, ending) => (fs.existsSync(folder) ? fs.readdirSync(folder).filter((name) => name.endsWith(ending)).sort() : []);
  return { rust: inFolder(RUST_FILES, '.rs'), typescript: inFolder(TYPESCRIPT_FILES, '.spec.ts') };
}

/** Writes what the scenes and the sample install are, for the tests in Rust, and gives back the file. */
async function writeData(folder) {
  const { build } = createRequire(import.meta.url)('esbuild');
  // As deep as `tests/captures/helpers/`, whose files look for others from where they lie.
  // Each run has its own, because two can go on at once.
  const bundle = path.join(ROOT, 'dist', 'demo-build', 'tests', `data-${process.pid}.cjs`);
  await build({
    entryPoints: [path.join(TYPESCRIPT_FILES, 'data.ts')],
    outfile: bundle,
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'node24',
    packages: 'external',
    logLevel: 'warning',
  });
  const { DATA } = createRequire(import.meta.url)(bundle);
  fs.rmSync(bundle);
  const file = path.join(folder, 'data.json');
  fs.writeFileSync(file, JSON.stringify(DATA));
  return file;
}

/** The program and what it needs to know. The same for each play, so that a script which plays often builds once. */
export async function prepareRust(name = 'demo-rust') {
  const folder = path.join(ROOT, 'test-results', name);
  fs.mkdirSync(folder, { recursive: true });
  const built = rustProgram(ROOT, 'demo');
  // A copy of its own, because another build, or whoever clears the build folder, can take the first one away in a run of hours.
  const program = path.join(folder, path.basename(built));
  fs.copyFileSync(built, program);
  return { program, data: await writeData(folder), folder };
}

function run(prepared, environment) {
  const ended = spawnSync(prepared.program, [], {
    cwd: ROOT,
    encoding: 'utf8',
    windowsHide: true,
    maxBuffer: 64 * 1024 * 1024,
    stdio: ['ignore', environment.PORT_SPEC_LIST ? 'pipe' : 'inherit', 'inherit'],
    env: {
      ...process.env,
      PORT_SPEC_ROOT: ROOT,
      DEMO_TEST_DATA: prepared.data,
      // The demo sets its own clock.
      PORT_SPEC_DATE_SHIFT: 'none',
      // Our build of the engine has no code that reports its use. These two ask for the same.
      DO_NOT_TRACK: '1',
      DISABLE_TELEMETRY: '1',
      ...environment,
    },
  });
  if (ended.error) throw new Error(`The program of the demo tests did not start: ${ended.error.message}`);
  return ended;
}

/** The names of the cases in Rust, by file. */
export function listRust(prepared) {
  const { status, stdout } = run(prepared, { PORT_SPEC_LIST: '1' });
  if (status !== 0) throw new Error('The program of the demo tests cannot list its cases');
  const names = new Map();
  for (const line of stdout.trim().split('\n')) {
    const { spec, name } = JSON.parse(line);
    names.set(`${spec}.rs`, [...(names.get(`${spec}.rs`) ?? []), name]);
  }
  return names;
}

/** Plays files and gives back the cases of each, with what went wrong. */
export function playRust(prepared, files, { build, workers }) {
  const list = path.join(prepared.folder, 'files.json');
  const results = path.join(prepared.folder, 'cases.jsonl');
  fs.writeFileSync(list, JSON.stringify(files.map((spec) => ({ spec, text: null }))));
  fs.rmSync(results, { force: true });
  const { status, signal } = run(prepared, {
    PORT_SPEC_FILES: list,
    PORT_SPEC_OUTPUT: prepared.folder,
    PORT_SPEC_WORKERS: String(workers),
    PORT_SPEC_CHROMIUM: chromiumProgram(ROOT),
    PORT_SPEC_WHOLE_CHROMIUM: chromiumProgram(ROOT, 'chromium'),
    DEMO_TEST_BUILD: build,
  });
  // 1 says that a case failed, which the lines tell.
  if (status !== 0 && status !== 1) throw new Error(`The program of the demo tests ended with ${signal ?? status}`);
  return new Map(fs.readFileSync(results, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).map(({ spec, cases }) => [spec, cases]));
}

const OPTIONS = /^--(?:rust|typescript|list|fail-on-flaky-tests|workers=[123]|shard=\d+\/\d+)$/;

async function main(given) {
  const unknown = given.find((argument) => argument.startsWith('--') && !OPTIONS.test(argument));
  if (unknown) throw new Error(`There is no option ${unknown}. The head of demo/tests.mjs has them all`);
  const shard = given.find((argument) => argument.startsWith('--shard='));
  const words = given.filter((argument) => !argument.startsWith('--'));
  const isChosen = (name) => words.length === 0 || words.some((word) => name.replaceAll('_', '-').includes(word.replaceAll('_', '-')));
  const all = demoTests();
  const rust = given.includes('--typescript') || (shard && !shard.startsWith('--shard=1/')) ? [] : all.rust.filter(isChosen);
  const typescript = given.includes('--rust') ? [] : all.typescript.filter(isChosen);
  if (rust.length + typescript.length === 0) throw new Error(`No file of the demo tests has one of: ${words.join(', ')}`);
  const asked = given.find((argument) => argument.startsWith('--workers='))?.slice('--workers='.length);
  const workers = Number(asked ?? (process.env.CI ? 3 : 1));
  let hasFailed = false;
  if (rust.length > 0) {
    const prepared = await prepareRust();
    if (given.includes('--list')) {
      for (const [file, names] of listRust(prepared)) if (rust.includes(file)) for (const name of names) console.log(`${file} > ${name}`);
    } else {
      const played = playRust(prepared, rust, { build: demoDistDir(ROOT), workers });
      for (const file of rust) {
        const cases = played.get(file) ?? [];
        // A file without a line was never played to its end.
        if (cases.length === 0) {
          hasFailed = true;
          console.log(`\nFAILED ${file}: it was not played to its end`);
        }
        for (const { name, status, errors } of cases) {
          if (status === 'passed') continue;
          hasFailed = true;
          console.log(`\nFAILED ${file} > ${name}\n${errors.join('\n')}`);
        }
      }
      console.log(`Demo tests in Rust: ${hasFailed ? 'failed' : 'passed'}`);
    }
  }
  if (typescript.length > 0) {
    const forwarded = given.filter((argument) => argument === shard || ['--list', '--fail-on-flaky-tests'].includes(argument));
    const { status } = spawnSync(process.execPath, [
      path.join(ROOT, 'node_modules', 'playwright', 'cli.js'), 'test', '--config', path.join('demo', 'playwright.config.ts'), '--project=demo', `--workers=${workers}`, ...forwarded, ...typescript,
    ], { cwd: ROOT, stdio: 'inherit', windowsHide: true });
    if (status !== 0) hasFailed = true;
  }
  return hasFailed ? 1 : 0;
}

// Node takes the real path of this file, and leaves the one it was given as it is. Below a link they differ.
if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
