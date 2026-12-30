// Tests of the parts in crates/libraries that need a real browser page, and the lines of Rust that those tests run.
//
//   node scripts/port-page-tests.mjs [parts]               plays them, and keeps the lines for port-lines.mjs
//   node scripts/port-page-tests.mjs --record [parts]      plays the same tests on the library's page and keeps its answers
//   node scripts/port-page-tests.mjs [parts] --only <text> plays the tests with this text in their name, and keeps no lines
//
// A part has its tests in tests/page/*.spec.ts, our page in examples/pages (or examples/page.rs) and the library's page in
// examples/original. `same(name, value)` of scripts/port-page/test.ts compares with what the library answered. Its answers are in
// tests/page/recorded/, and nobody edits them by hand. All of it runs in the headless Chromium of Playwright, at most six at a time.
//
// port-lines.mjs sees nothing that runs in a page, because the compiler's counters need its runtime there. The crate `minicov` brings
// that runtime. It is C, so this needs a clang that compiles for wasm: the one PORT_CLANG names, else `clang` in the port's folder for
// tools, else the one on the path. The one of LLVM 21.1.8 for Windows (clang+llvm-21.1.8-x86_64-pc-windows-msvc.tar.xz of its releases,
// sha256 749d22f565fcd5718dbed06512572d0e5353b502c03fe1f7f17ee8b8aca21a47) needs only bin/clang.exe, bin/llvm-ar.exe and lib/clang.
// RUSTC_BOOTSTRAP is set for this build alone: leaving the runtime out and flags for one crate are unstable options, and with the
// nightly one the lines would not be the ones that port-lines.mjs counts.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { toolsFolder } from './port-chromium.mjs';
import { toKeep } from './port-lines.mjs';
import { memoryGate } from './port-memory.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BUILD = path.join(ROOT, 'target', 'page-lines');
const LIBRARIES = path.join(ROOT, 'crates', 'libraries');
const KEPT = path.join(ROOT, 'dist', 'port-lines');
// Counters are on the part alone (`counted` below). On all libraries they made a page of 36 MB, and each test loads it anew.
const FLAGS = '-Zno-profiler-runtime -Clink-args=--no-gc-sections --cfg=wasm_bindgen_unstable_test_coverage';
/** Cargo's settings that put counters into one crate and leave them out of all it uses. */
const counted = (crate) => ['-Zprofile-rustflags', '--config', `profile.dev.package.${crate}.rustflags=["-Cinstrument-coverage"]`];
const executable = (name) => (process.platform === 'win32' ? `${name}.exe` : name);

/** The parts that have such tests, by the names of their folders. */
export function partsWithPages(libraries = LIBRARIES) {
  return fs.readdirSync(libraries).filter((part) => {
    const folder = path.join(libraries, part, 'tests', 'page');
    return fs.existsSync(folder) && fs.readdirSync(folder).some((file) => file.endsWith('.spec.ts'));
  });
}

export function readArguments(words) {
  const wishes = { parts: [], records: false, only: undefined };
  for (let at = 0; at < words.length; at += 1) {
    if (words[at] === '--record') wishes.records = true;
    else if (words[at] === '--only' && words[at + 1]) wishes.only = words[at += 1];
    else if (words[at].startsWith('--')) throw new Error(`port-page-tests: it does not know ${words[at]}`);
    else wishes.parts.push(words[at].replace(/^crates[\\/]libraries[\\/]/, '').replace(/[\\/]$/, ''));
  }
  return wishes;
}

const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css', '.ttf': 'font/ttf' };
const PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><link rel="icon" href="data:,"></head><body><div id="main"></div>
<script type="module">
import start, * as part from './part.js';
await start();
window.part = part;
document.documentElement.dataset.started = 'yes';
</script></body></html>`;

/** Serves the built pages, and takes the counters a test sends when it is over. */
export function serve(pages, profiles) {
  let count = 0;
  const server = http.createServer((request, response) => {
    const asked = decodeURIComponent(new URL(request.url, 'http://localhost').pathname);
    const answer = (status, type, body) => {
      response.writeHead(status, { 'Content-Type': type, 'Cache-Control': 'no-store' });
      response.end(body);
    };
    if (request.method === 'POST') {
      const pieces = [];
      request.on('data', (piece) => pieces.push(piece));
      request.on('end', () => {
        fs.writeFileSync(path.join(profiles, `${path.basename(asked)}-${count += 1}.profraw`), Buffer.concat(pieces));
        answer(200, 'text/plain', '');
      });
      return;
    }
    const file = path.join(pages, asked);
    if (/^\/[\w-]+\/$/.test(asked)) return answer(200, TYPES['.html'], PAGE);
    if (!file.startsWith(pages + path.sep) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) return answer(404, 'text/plain', '');
    answer(200, TYPES[path.extname(file)] ?? 'application/octet-stream', fs.readFileSync(file));
  });
  return new Promise((done) => {
    server.listen(0, '127.0.0.1', () => done({ address: `http://127.0.0.1:${server.address().port}`, end: () => { server.close(); server.closeAllConnections(); } }));
  });
}

function run(program, args, environment = {}) {
  const { status, error } = spawnSync(program, args, { cwd: ROOT, stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, ...environment }, windowsHide: true });
  if (status !== 0) throw error ?? new Error(`port-page-tests: ${path.basename(program)} ended with ${status}`);
}

/** The environment in which `minicov` finds a clang for wasm. */
function withClang() {
  const own = path.join(toolsFolder(), 'clang', 'bin');
  const folder = process.env.PORT_CLANG ?? (fs.existsSync(own) ? own : '');
  const clang = path.join(folder, executable('clang'));
  const { stdout } = spawnSync(clang, ['--print-targets'], { encoding: 'utf8', windowsHide: true });
  if (!stdout?.includes('wasm32')) throw new Error(`port-page-tests: no clang for wasm. The head of scripts/port-page-tests.mjs says which one belongs into ${path.dirname(own)}`);
  if (!folder) return {};
  // Under the name this system gives the path: Windows has `Path`, and a second one beside it would win or lose by chance.
  const name = Object.keys(process.env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
  const archiver = path.join(folder, executable('llvm-ar'));
  return { [name]: `${folder}${path.delimiter}${process.env[name]}`, ...(fs.existsSync(archiver) ? { AR_wasm32_unknown_unknown: archiver } : {}) };
}

/** Where the program that makes a page has to be, in the version of the library in Cargo.lock. */
export function bindgenPlace() {
  const version = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8').replaceAll('\r', ''))[1];
  return path.join(process.env.DX_HOME ?? path.join(os.homedir(), '.dx'), 'tools', `wasm-bindgen-${version}`, executable('wasm-bindgen'));
}

function bindgenTool() {
  const tool = bindgenPlace();
  if (!fs.existsSync(tool)) throw new Error(`port-page-tests: ${tool} is not there. A preview gets it: cargo run -p kangentic-app -- live`);
  return tool;
}

const exampleOf = (part) => (fs.existsSync(path.join(LIBRARIES, part, 'examples', 'pages')) ? 'pages' : 'page');

/**
 * Runs one thing at a time in this checkout, because two parts write files of one name. A lock whose process is gone does not count.
 */
export async function alone(name, work, { folder = path.join(ROOT, 'target'), pause = 500 } = {}) {
  const lock = path.join(folder, `${name}.lock`);
  fs.mkdirSync(folder, { recursive: true });
  for (;;) {
    try {
      fs.writeFileSync(lock, `${process.pid}`, { flag: 'wx' });
      break;
    } catch (error) {
      if (error.code !== 'EEXIST') throw error;
    }
    let holder = 0;
    try {
      holder = Number(fs.readFileSync(lock, 'utf8'));
      if (holder > 0) process.kill(holder, 0);
    } catch (error) {
      if (error.code === 'ESRCH') fs.rmSync(lock, { force: true });
    }
    await new Promise((done) => { setTimeout(done, pause); });
  }
  try {
    return await work();
  } finally {
    fs.rmSync(lock, { force: true });
  }
}

/**
 * Takes the recorded answers of the parts away, so that none of a test that is gone or has another name stays. What it gives puts back
 * those that were not recorded again, for a run in which a test failed.
 */
export function withoutAnswers(parts, libraries = LIBRARIES) {
  const folders = parts.map((part) => path.join(libraries, part, 'tests', 'page', 'recorded')).filter((folder) => fs.existsSync(folder));
  const files = folders.flatMap((folder) => fs.readdirSync(folder).filter((name) => name.endsWith('.json')).map((name) => path.join(folder, name)));
  const read = (file) => (fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {});
  const known = files.map((file) => [file, read(file)]);
  for (const file of files) fs.rmSync(file);
  return () => {
    for (const [file, answers] of known) {
      const all = Object.entries({ ...answers, ...read(file) }).sort(([one], [other]) => (one < other ? -1 : 1));
      fs.writeFileSync(file, `${JSON.stringify(Object.fromEntries(all), null, 1)}\n`);
    }
  };
}

/** Builds the page of a part with counters in it, and gives the program that llvm-cov reads. */
function build(part, clang) {
  const example = exampleOf(part);
  run('cargo', ['build', ...counted(`kangentic-${part}`), '-p', `kangentic-${part}`, '--example', example, '--features', 'kangentic-page-counters/counters', '--target', 'wasm32-unknown-unknown', '--target-dir', BUILD], {
    RUSTC_BOOTSTRAP: '1', CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS: FLAGS, ...clang,
  });
  // Two parts call their example the same, so each program is kept under the name of its part.
  const program = path.join(BUILD, 'programs', `${part}.wasm`);
  fs.mkdirSync(path.dirname(program), { recursive: true });
  fs.copyFileSync(path.join(BUILD, 'wasm32-unknown-unknown', 'debug', 'examples', `${example}.wasm`), program);
  const pages = path.join(BUILD, 'pages', part);
  fs.rmSync(pages, { recursive: true, force: true });
  run(bindgenTool(), ['--target', 'web', '--no-typescript', '--remove-name-section', '--out-name', 'part', '--out-dir', pages, program]);
  return program;
}

/** Without blocking this process, which serves the pages meanwhile. */
function play(parts, { address, records, only, output }) {
  const child = spawn(process.execPath, [path.join(ROOT, 'node_modules', 'playwright', 'cli.js'), 'test', '--config', path.join(ROOT, 'scripts', 'port-page', 'playwright.config.ts'), ...(only ? ['--grep', only] : [])], {
    cwd: ROOT, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true,
    env: { ...process.env, PORT_PAGE_PARTS: JSON.stringify(parts), PORT_PAGE_ADDRESS: address, PORT_PAGE_RECORDS: records ? 'yes' : '', PORT_PAGE_OUTPUT: output },
  });
  return new Promise((done, failed) => {
    child.on('error', failed);
    child.on('exit', (status) => done(status === 0));
  });
}

/** Writes down which lines of the part's own files the counters name. What it uses of other parts is theirs to test. */
function keep(part, program, profiles) {
  const library = execFileSync('rustc', ['--print', 'target-libdir'], { cwd: ROOT, encoding: 'utf8' }).trim();
  const tool = (name) => path.join(library, '..', 'bin', executable(name));
  const raw = fs.readdirSync(profiles).filter((file) => file.startsWith(`${part}-`)).map((file) => path.join(profiles, file));
  if (raw.length === 0) throw new Error(`port-page-tests: no test of ${part} sent its counters`);
  const list = path.join(BUILD, `${part}.txt`);
  const merged = path.join(BUILD, `${part}.profdata`);
  fs.writeFileSync(list, raw.join('\n'));
  run(tool('llvm-profdata'), ['merge', '--sparse', '--failure-mode=all', `--input-files=${list}`, '-o', merged]);
  const text = execFileSync(tool('llvm-cov'), ['export', '--format=lcov', `--instr-profile=${merged}`, '--ignore-filename-regex=[/\\\\](registry|rustc|toolchains)[/\\\\]', program], { encoding: 'utf8', maxBuffer: 512 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
  const seen = toKeep(text, ROOT, (file) => fs.readFileSync(path.join(ROOT, file), 'utf8'));
  const files = Object.fromEntries(Object.entries(seen).filter(([file]) => file.startsWith(`crates/libraries/${part}/`)));
  const commit = execFileSync('git', ['-C', ROOT, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
  fs.mkdirSync(KEPT, { recursive: true });
  const file = path.join(KEPT, `page-${part}.json`);
  fs.writeFileSync(file, `${JSON.stringify({ name: `page-${part}`, commit, at: new Date().toISOString(), files })}\n`);
  console.log(`== kept in ${path.relative(ROOT, file)}: ${Object.keys(files).length} files, from ${raw.length} tests`);
}

/** Starts the page server of the originals on a port nobody uses. */
async function serveOriginals() {
  const probe = http.createServer();
  const port = await new Promise((done) => { probe.listen(0, '127.0.0.1', () => done(probe.address().port)); });
  await new Promise((done) => { probe.close(done); });
  const child = spawn(process.execPath, [path.join(ROOT, 'scripts', 'port-walk-serve.mjs'), `${port}`], { cwd: ROOT, stdio: ['ignore', 'pipe', 'inherit'], windowsHide: true });
  await new Promise((done, failed) => {
    child.stdout.on('data', (text) => { if (`${text}`.includes('serving ')) done(); });
    child.on('exit', (status) => failed(new Error(`port-page-tests: the server of the originals ended with ${status}`)));
  });
  return { address: `http://localhost:${port}`, end: () => { child.removeAllListeners('exit'); child.kill(); } };
}

/** Whether all tests of the parts passed. */
export async function pageTests({ parts: asked = [], records = false, only } = {}) {
  const all = partsWithPages();
  const unknown = asked.filter((part) => !all.includes(part));
  if (unknown.length > 0) throw new Error(`port-page-tests: these have no tests/page/*.spec.ts: ${unknown.join(' ')}`);
  const parts = asked.length > 0 ? asked : all;
  if (parts.length === 0) return true;
  // Until the last page is played, because another run would build other pages over these.
  return alone(records ? 'page-records' : 'page-lines', () => playAll(parts, records, only));
}

async function playAll(parts, records, only) {
  const started = Date.now();
  const own = path.join(BUILD, 'runs', `${process.pid}`);
  const profiles = path.join(own, 'profiles');
  fs.mkdirSync(profiles, { recursive: true });
  const programs = new Map();
  if (!records) {
    memoryGate()();
    const clang = withClang();
    for (const part of parts) programs.set(part, build(part, clang));
  }
  const built = Date.now();
  const server = records ? await serveOriginals() : await serve(path.join(BUILD, 'pages'), profiles);
  const putBack = records && !only ? withoutAnswers(parts) : undefined;
  let hasPassed = false;
  try {
    hasPassed = await play(parts, { address: server.address, records, only, output: path.join(own, 'output') });
  } finally {
    server.end();
    if (!hasPassed) putBack?.();
  }
  if (!records && !only) for (const [part, program] of programs) keep(part, program, profiles);
  if (hasPassed) fs.rmSync(own, { recursive: true, force: true });
  const seconds = (from, to) => Math.round((to - from) / 1000);
  console.log(`port-page-tests: ${hasPassed ? 'passed' : 'FAILED'}, ${seconds(started, built)} s to build and ${seconds(built, Date.now())} s to play`);
  return hasPassed;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await pageTests(readArguments(process.argv.slice(2))) ? 0 : 1;
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
