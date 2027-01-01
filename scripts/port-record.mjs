// Records what a TypeScript original returns, so its Rust port can be tested against the same answers.
//
//   node scripts/port-record.mjs crates/<place>/fixtures/record.ts           write the recordings
//   node scripts/port-record.mjs crates/<place>/fixtures/record.ts --check   fail when they are out of date
//   ... --original <folder>   read the original from a clone of the desktop repo, and not from src/ and packages/ here
//
// A recording made from a clone names the commit the clone was at. From then on its recorder needs a clone: by the switch, or by
// the variable PORT_ORIGINAL, which also reaches it through scripts/port-check.mjs. A check without one says that it compared
// nothing, and passes. Recording without one is refused, because it would bring the older answers back.
// All recordings of a folder come from one version. What changed in the desktop repo has a folder and a record.ts of its own,
// fixtures/newer/, which also takes the stand-ins of fixtures/. scripts/port-check.mjs does not play that one.
//
// record.ts imports the original and names one recording per function:
//
//   import { parseBranch } from '../../../src/main/git/base-ref';
//   export default { 'parse-branch': { call: parseBranch, inputs: [['main'], ['']] } };
//
// Each entry of `inputs` is the argument list of one call. `call` can be a wrapper, for example one
// that builds an object, feeds it events and returns its state. The result goes to
// fixtures/parse-branch.json, which crates/port-tools/port-fixtures reads in a Rust test.
//
// A name the original does not export can be imported all the same. A recording may also set:
//
//   files      { '/repo/a.json': '{}' }, or a function of the arguments that returns that. The original
//              then reads and writes these files in memory, and each case records them before and after.
//   now        '2026-01-01T00:00:00.000Z' holds the clock there, and random ids count up from 1.
//   platform   'win32', 'darwin' or 'linux': process.platform and the path module of that system.
//   timeZone   'America/New_York'. It is UTC otherwise.
//
// `drawn(element)` gives a component's markup. Make `import { drawn } from '../../../scripts/port-record-page'` the first
// line. Its texts are compiled as in the app, it reads what a store holds now, and a portal stays in its place.
// For a part another crate has, a file in fixtures/stand-ins/ takes the place of the original at the same path
// below src/: fixtures/stand-ins/renderer/components/Tooltip.tsx.
//
// The original runs cut off from this computer: the modules below are stand-ins that refuse every
// use, and the process cannot write files, start programs or load native code. So a pure function can
// be recorded even when its file also imports `fs`. A recording that touches one of them stops here,
// even when the original swallows the error: test that part of the port against fakes instead.
// better-sqlite3 is the exception. `new Database(':memory:')` works, over Node's own SQLite.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import esbuild from 'esbuild';
import { isOriginal, ORIGINAL_BUILD, originalContents } from './port-originals.mjs';
import { standIn } from './port-record-standins.mjs';

const OUTSIDE = new RegExp(`^(${[
  '(node:)?(fs|fs/promises|path|child_process|cluster|worker_threads|net|tls|http|https|http2|dgram|dns|dns/promises|inspector|repl|readline|sqlite)',
  'electron', 'electron/.*', 'original-fs', 'electron-updater', '@sentry/.*',
  'better-sqlite3', 'sqlite-vec', 'node-pty', 'koffi', 'sherpa-onnx-node', '@huggingface/transformers', 'libheif-js', 'simple-git', 'ws',
].join('|')})$`);

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// Drawing to text asks a store for its first state, and refuses a portal. A page does neither.
const AS_ON_A_PAGE = {
  react: 'const { useSyncExternalStore } = module.exports; module.exports.useSyncExternalStore = (subscribe, read) => useSyncExternalStore(subscribe, read, read);',
  'react-dom': 'module.exports.createPortal = (children) => children;',
};

const RUNNER = `
if (process.env.PORT_RECORD_PLATFORM) Object.defineProperty(process, 'platform', { value: process.env.PORT_RECORD_PLATFORM });
const crypto = require('node:crypto');
const { mock } = require('node:test');
// Installed before the original loads, because a library may keep a reference to these.
let nextId = 0;
const counted = (length) => { const bytes = Buffer.alloc(length); bytes.writeUIntBE(++nextId, Math.max(0, length - 6), Math.min(6, length)); return bytes; };
const real = { randomUUID: crypto.randomUUID, randomBytes: crypto.randomBytes, randomFillSync: crypto.randomFillSync, random: Math.random };
let held = false;
crypto.randomUUID = (...values) => held ? '00000000-0000-4000-8000-' + String(++nextId).padStart(12, '0') : real.randomUUID(...values);
crypto.randomBytes = (length, ...rest) => held ? counted(length) : real.randomBytes(length, ...rest);
crypto.randomFillSync = (bytes, ...rest) => { if (!held) return real.randomFillSync(bytes, ...rest); bytes.set(counted(bytes.length)); return bytes; };
Math.random = () => held ? (++nextId % 1000) / 1000 : real.random();
globalThis.crypto.randomUUID = crypto.randomUUID;
const filesNow = () => Object.fromEntries([...globalThis.portRecordFiles.files].sort(([left], [right]) => (left < right ? -1 : 1)).map(([file, bytes]) => [file, encode(bytes.toString('utf8'))]));
// A plain function, because calling new on an arrow function throws before the refusal is noted.
const refuseGlobal = (name) => function () {
  globalThis.portRecordRefused ??= name;
  throw new Error('port-record: the original used ' + name);
};
for (const method of ['log', 'info', 'warn', 'debug']) console[method] = (...values) => console.error(...values);
globalThis.fetch = refuseGlobal('fetch()');
globalThis.WebSocket = refuseGlobal('WebSocket');
process.getBuiltinModule = refuseGlobal('process.getBuiltinModule()');
for (const method of ['kill', 'exit', 'abort', 'chdir']) process[method] = refuseGlobal('process.' + method + '()');
const units = (text) => Array.from({ length: text.length }, (_, index) => text.charCodeAt(index));
const encode = (value) => {
  if (value === undefined) return { $js: 'undefined' };
  if (value === null || typeof value === 'boolean') return value;
  if (typeof value === 'string') return value.isWellFormed() ? value : { $js: 'utf16', value: units(value) };
  if (typeof value === 'number') return Number.isFinite(value) ? value : { $js: 'number', value: String(value) };
  if (typeof value === 'bigint') return { $js: 'bigint', value: String(value) };
  if (typeof value === 'function' || typeof value === 'symbol') throw new Error('a ' + typeof value + ' cannot be recorded, so return plain data from record.ts');
  if (value instanceof Date) return { $js: 'Date', value: Number.isNaN(value.getTime()) ? null : value.toISOString() };
  if (value instanceof RegExp) return { $js: 'RegExp', value: String(value) };
  if (value instanceof Error) return { $js: 'Error', value: value.message };
  if (value instanceof Map) return { $js: 'Map', value: [...value].map(([key, member]) => [encode(key), encode(member)]) };
  if (value instanceof Set) return { $js: 'Set', value: [...value].map(encode) };
  if (ArrayBuffer.isView(value)) return { $js: 'bytes', value: [...new Uint8Array(value.buffer, value.byteOffset, value.byteLength)] };
  if (Array.isArray(value)) return Array.from(value, encode);
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, encode(member)]));
};
// Node ends without an error when all that is left is a promise nobody settles.
let waitsFor = '';
process.on('beforeExit', () => { if (waitsFor) { console.error(waitsFor + ' never ended: its promise stays open'); process.exitCode = 1; } });
(async () => {
  const recordings = require('port-record-entry').default;
  const recorded = {};
  const platforms = [...new Set(Object.values(recordings).map((recording) => recording.platform ?? ''))];
  for (const [name, { call, inputs, files, now, platform = '', timeZone = 'UTC' }] of Object.entries(recordings)) {
    if (platform !== process.env.PORT_RECORD_PLATFORM) continue;
    process.env.TZ = timeZone;
    recorded[name] = [];
    for (const [index, input] of inputs.entries()) {
      const entry = { input: encode(input) };
      if (files) {
        const start = typeof files === 'function' ? files(...input) : files;
        globalThis.portRecordFiles = { files: new Map(Object.entries(start).map(([file, text]) => [file.replaceAll('\\\\', '/'), Buffer.from(text)])), folders: new Set() };
        entry.files = filesNow();
      }
      if (now) { mock.timers.enable({ apis: ['Date'], now: Date.parse(now) }); held = true; nextId = 0; }
      let output;
      waitsFor = name + ' case ' + index;
      try {
        output = await call(...input);
      } catch (error) {
        entry.threw = error instanceof Error ? error.message : String(error);
        if (error?.code === 'ERR_ACCESS_DENIED') globalThis.portRecordRefused ??= error.message;
      } finally {
        waitsFor = '';
        if (now) { mock.timers.reset(); held = false; }
      }
      if (globalThis.portRecordRefused) throw new Error(name + ' case ' + index + ' used ' + globalThis.portRecordRefused);
      if (!('threw' in entry)) entry.output = encode(output);
      if (files) entry.filesAfter = filesNow();
      globalThis.portRecordFiles = undefined;
      recorded[name].push(entry);
    }
  }
  process.stdout.write(JSON.stringify({ platforms, recorded }));
})().catch((error) => { console.error(error?.stack ?? error); process.exitCode = 1; });
`;

function fail(message) {
  console.error(`port-record: ${message}`);
  process.exit(1);
}

const { values: { check, original: cloneArgument }, positionals: [recordArgument] } = parseArgs({
  allowPositionals: true,
  options: { check: { type: 'boolean', default: false }, original: { type: 'string' } },
});
if (!recordArgument) fail('name a record.ts file');
if (cloneArgument === '') fail('--original names no folder');
const recordFile = path.resolve(recordArgument);
if (!fs.existsSync(recordFile)) fail(`${recordArgument} does not exist`);

/** The commit that the recordings beside record.ts name, or nothing when they were made from src/ here. */
function recordedCommit() {
  const folder = path.dirname(recordFile);
  return fs.readdirSync(folder).filter((name) => name.endsWith('.json'))
    .map((name) => /^\{\n {2}"commit": "([0-9a-f]+)"/.exec(fs.readFileSync(path.join(folder, name), 'utf8'))?.[1])
    .find(Boolean);
}

/** The commit a clone is at. Its files have to be the ones of that commit, or a recording would name the wrong one. */
function commitOf(folder) {
  if (!fs.existsSync(path.join(folder, 'src'))) fail(`${folder} has no src/, so it is no clone of the desktop repo`);
  const git = (...args) => execFileSync('git', ['-C', folder, ...args], { encoding: 'utf8' }).trim();
  if (git('status', '--porcelain', '--', 'src', 'packages', 'tsconfig.json')) fail(`${folder} has changes that are in no commit`);
  return git('rev-parse', 'HEAD');
}

const recordedFrom = recordedCommit();
const clone = cloneArgument ?? (recordedFrom && process.env.PORT_ORIGINAL);
if (recordedFrom && !clone) {
  const how = 'Give a clone of the desktop repo at that commit, by --original <folder> or PORT_ORIGINAL.';
  if (!check) fail(`these were recorded from commit ${recordedFrom} of the desktop repo. ${how}`);
  console.log(`not compared: recorded from commit ${recordedFrom} of the desktop repo. ${how}`);
  process.exit(0);
}
const commit = clone && commitOf(clone);
if (check && recordedFrom && commit !== recordedFrom) fail(`recorded from commit ${recordedFrom}, and ${clone} is at ${commit}`);
// Where the original's src/ and packages/ are. All else comes from this repo, the libraries too.
const original = clone ? fs.realpathSync.native(clone) : root;

const workFolder = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'port-record-')));
process.on('exit', () => fs.rmSync(workFolder, { recursive: true, force: true }));
const bundle = path.join(workFolder, 'bundle.cjs');

/** The file of the clone that an import means. The bundler's own `resolve` takes two seconds for each. */
function fileOf(place) {
  const [, name, suffix] = /^(.*?)(\?.*)?$/.exec(place);
  const file = ['', '.tsx', '.ts', '.js', '.json', '/index.tsx', '/index.ts', '/index.js'].map((end) => path.join(original, name + end))
    .find((one) => fs.statSync(one, { throwIfNoEntry: false })?.isFile());
  return file ? { path: file, suffix } : { errors: [{ text: `${clone} has no ${name.replaceAll('\\', '/')}` }] };
}

const standInFolders = [path.dirname(recordFile), path.dirname(path.dirname(recordFile))].map((folder) => path.join(folder, 'stand-ins'));
const replaced = new Set();
const build = await esbuild.build({
  ...ORIGINAL_BUILD,
  stdin: { contents: RUNNER, resolveDir: root, loader: 'js' },
  alias: { 'port-record-entry': recordFile },
  absWorkingDir: root,
  tsconfig: path.join(original, 'tsconfig.json'),
  nodePaths: [path.join(root, 'node_modules')],
  outfile: bundle,
  metafile: true,
  plugins: [{
    name: 'port-record-outside',
    setup(builder) {
      // record.ts and its stand-ins name the original by its place in this repo, also when it is not in it any more.
      if (original !== root) {
        builder.onResolve({ filter: /^(\.\.?[\\/]|\/|[A-Za-z]:[\\/])/ }, ({ path: name, resolveDir }) => {
          const place = path.relative(root, path.resolve(resolveDir, name));
          return isOriginal(place) ? fileOf(place) : undefined;
        });
      }
      // Vite reads `x.svg?raw` as the text of the file, and `x?worker` as a class that starts it.
      builder.onLoad({ filter: /.*/ }, ({ path: file, suffix }) => {
        if (suffix === '?raw') return { contents: fs.readFileSync(file, 'utf8'), loader: 'text' };
        if (suffix === '?worker') return { contents: 'export default class { constructor() { throw new Error("a recording starts no worker"); } }', loader: 'js' };
        return undefined;
      });
      // A stand-in reaches the real module it wraps. Nothing else does.
      builder.onResolve({ filter: OUTSIDE }, ({ path: name, namespace }) => (namespace === 'outside' ? { path: name, external: true } : { path: name, namespace: 'outside' }));
      builder.onLoad({ filter: /.*/, namespace: 'outside' }, ({ path: name }) => ({ contents: standIn(name.replace(/^node:/, '')), loader: 'js' }));
      builder.onLoad({ filter: /[\\/]node_modules[\\/]react(-dom)?[\\/]index\.js$/ }, ({ path: file }) => (
        { contents: `${fs.readFileSync(file, 'utf8')}\n${AS_ON_A_PAGE[path.basename(path.dirname(file))]}\n`, loader: 'js', resolveDir: path.dirname(file) }
      ));
      builder.onLoad({ filter: /\.(ts|tsx|js|mjs|cjs)$/ }, async ({ path: file }) => {
        const name = path.relative(original, file);
        if (!isOriginal(name)) return undefined;
        const standInFile = standInFolders.map((folder) => path.join(folder, path.relative('src', name))).find((one) => fs.existsSync(one));
        if (name.startsWith('src') && standInFile) {
          replaced.add(name.replaceAll('\\', '/'));
          return { contents: fs.readFileSync(standInFile, 'utf8'), loader: path.extname(file).slice(1), resolveDir: path.dirname(standInFile) };
        }
        return originalContents(file);
      });
    },
  }],
}).catch((error) => fail(`cannot bundle ${recordArgument}: ${error.message}`));
const inputs = Object.keys(build.metafile.inputs).map((file) => path.resolve(root, file));
// A clone that somebody works in has libraries too, maybe in other versions, and the bundler looks there first.
const libraries = clone && fs.realpathSync.native(path.join(root, 'node_modules')) + path.sep;
const foreign = clone && inputs.find((file) => /[\\/]node_modules[\\/]/.test(file) && !file.startsWith(libraries));
if (foreign) fail(`${foreign} is no library of this repo. Take a clone with no node_modules in it or above it`);
const sources = inputs.map((file) => path.relative(original, file).replaceAll('\\', '/')).filter((file) => /^(src|packages)\//.test(file) && !replaced.has(file)).sort();

// Windows works out a path like `/Users/dev` or `C:` from the current folder. So that is one folder for every checkout, also for one
// on another drive. It is the folder of Windows, because the recordings need one on C: that is not its root.
const SAME_FOLDER = process.platform === 'win32' ? process.env.SystemRoot : undefined;

function run(platform) {
  const result = spawnSync(process.execPath, ['--permission', `--allow-fs-read=${workFolder}${path.sep}*`, bundle], {
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
    // A computer of GitHub plays four at once and needs over two minutes for the longest.
    timeout: 600_000,
    cwd: SAME_FOLDER,
    // PORT_SAMPLES: how much random input a recorder makes, for a long run that is not committed.
    env: { SystemRoot: process.env.SystemRoot, TZ: 'UTC', LANG: 'en_US.UTF-8', PORT_RECORD_PLATFORM: platform, ...(process.env.PORT_SAMPLES && { PORT_SAMPLES: process.env.PORT_SAMPLES }) },
  });
  if (result.status !== 0) fail(`nothing was recorded (exit ${result.status}):\n${result.stderr || result.error}`);
  return result.stdout;
}

// A constant such as `isWindows` is worked out while the original loads, so each platform is a run of its own.
function twice(platform) {
  const text = run(platform);
  if (text !== run(platform)) fail('two runs gave different answers, so the original reads the clock or a random number. Pass those in from record.ts, or give the recording a `now`.');
  return JSON.parse(text);
}
const { platforms, recorded } = twice('');
for (const platform of platforms.filter(Boolean)) Object.assign(recorded, twice(platform).recorded);
const first = JSON.stringify(recorded);
const home = os.homedir();
if ([home, home.replaceAll('\\', '/'), JSON.stringify(home).slice(1, -1)].some((text) => first.includes(text))) {
  fail('a recording holds this computer\'s home folder. Pass a made-up one in from record.ts.');
}

const stale = [];
for (const [name, cases] of Object.entries(recorded)) {
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name)) fail(`name the recording in kebab-case: ${name}`);
  if (cases.length === 0) fail(`${name} has no inputs`);
  const text = `{\n${commit ? `  "commit": "${commit}",\n` : ''}  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${cases.map((entry) => `    ${JSON.stringify(entry)}`).join(',\n')}\n  ]\n}\n`;
  const file = path.join(path.dirname(recordFile), `${name}.json`);
  if (!check) fs.writeFileSync(file, text);
  else if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== text) stale.push(path.relative(root, file));
  console.log(`${name}: ${cases.length} cases, ${cases.filter((entry) => 'threw' in entry).length} of them throw`);
}
if (stale.length > 0) fail(`out of date, record again:\n  ${stale.join('\n  ')}`);
