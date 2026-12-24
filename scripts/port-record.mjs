// Records what a TypeScript original returns, so its Rust port can be tested against the same answers.
//
//   node scripts/port-record.mjs crates/<name>/fixtures/record.ts           write the recordings
//   node scripts/port-record.mjs crates/<name>/fixtures/record.ts --check   fail when they are out of date
//
// record.ts imports the original and names one recording per function:
//
//   import { parseBranch } from '../../../src/main/git/base-ref';
//   export default { 'parse-branch': { call: parseBranch, inputs: [['main'], ['']] } };
//
// Each entry of `inputs` is the argument list of one call. `call` can be a wrapper, for example one
// that builds an object, feeds it events and returns its state. The result goes to
// fixtures/parse-branch.json, which crates/port-fixtures reads in a Rust test.
//
// The original runs cut off from this computer: the modules below are stand-ins that refuse every
// use, and the process cannot write files, start programs or load native code. So a pure function can
// be recorded even when its file also imports `fs`. A recording that touches one of them stops here,
// even when the original swallows the error: test that part of the port against fakes instead.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';

const OUTSIDE = new RegExp(`^(${[
  '(node:)?(fs|fs/promises|child_process|cluster|worker_threads|net|tls|http|https|http2|dgram|dns|dns/promises|inspector|repl|readline|sqlite)',
  'electron', 'electron/.*', 'original-fs', 'electron-updater', '@sentry/.*',
  'better-sqlite3', 'sqlite-vec', 'node-pty', 'koffi', 'sherpa-onnx-node', '@huggingface/transformers', 'libheif-js', 'simple-git', 'ws',
].join('|')})$`);

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// The bundler resolves `import { readFile } from 'fs'` through an object made from the module's prototype,
// so getPrototypeOf has to answer with the stand-in as well.
const standIn = (name) => `
const refuse = (what) => {
  globalThis.portRecordRefused ??= what;
  throw new Error('port-record: the original used ' + what);
};
const known = (key) => typeof key === 'symbol' || ['prototype', 'name', 'length', 'then', '__esModule'].includes(key);
const member = (path) => new Proxy(function () {}, {
  get: (target, key) => known(key) ? Reflect.get(target, key) : refuse(path + '.' + key),
  set: (_, key) => refuse(path + '.' + String(key)),
  apply: () => refuse(path + '()'),
  construct: () => refuse('new ' + path + '()'),
});
const stand = new Proxy(function () {}, {
  getPrototypeOf: () => stand,
  get: (target, key) => key === 'default' ? stand : known(key) ? Reflect.get(target, key) : member(${JSON.stringify(name)} + '.' + key),
  apply: () => refuse(${JSON.stringify(name)} + '()'),
  construct: () => refuse('new ' + ${JSON.stringify(name)} + '()'),
});
module.exports = stand;
`;

const RUNNER = `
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
(async () => {
  const recordings = require('port-record-entry').default;
  const recorded = {};
  for (const [name, { call, inputs }] of Object.entries(recordings)) {
    recorded[name] = [];
    for (const [index, input] of inputs.entries()) {
      const entry = { input: encode(input) };
      let output;
      try {
        output = await call(...input);
      } catch (error) {
        entry.threw = error instanceof Error ? error.message : String(error);
        if (error?.code === 'ERR_ACCESS_DENIED') globalThis.portRecordRefused ??= error.message;
      }
      if (globalThis.portRecordRefused) throw new Error(name + ' case ' + index + ' used ' + globalThis.portRecordRefused);
      if (!('threw' in entry)) entry.output = encode(output);
      recorded[name].push(entry);
    }
  }
  process.stdout.write(JSON.stringify(recorded));
})().catch((error) => { console.error(error?.stack ?? error); process.exitCode = 1; });
`;

function fail(message) {
  console.error(`port-record: ${message}`);
  process.exit(1);
}

const [recordArgument, ...flags] = process.argv.slice(2);
if (!recordArgument) fail('name a record.ts file');
const check = flags.includes('--check');
const recordFile = path.resolve(recordArgument);
if (!fs.existsSync(recordFile)) fail(`${recordArgument} does not exist`);

const workFolder = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'port-record-')));
process.on('exit', () => fs.rmSync(workFolder, { recursive: true, force: true }));
const bundle = path.join(workFolder, 'bundle.cjs');

const build = await esbuild.build({
  stdin: { contents: RUNNER, resolveDir: root, loader: 'js' },
  alias: { 'port-record-entry': recordFile },
  absWorkingDir: root,
  tsconfig: path.join(root, 'tsconfig.json'),
  bundle: true,
  platform: 'node',
  format: 'cjs',
  outfile: bundle,
  metafile: true,
  logLevel: 'error',
  define: { __KANGENTIC_DEV__: 'false', 'import.meta.env': '{}' },
  loader: { '.css': 'empty', '.wav': 'empty', '.svg': 'empty', '.png': 'empty' },
  plugins: [{
    name: 'port-record-outside',
    setup(builder) {
      builder.onResolve({ filter: OUTSIDE }, ({ path: name }) => ({ path: name, namespace: 'outside' }));
      builder.onLoad({ filter: /.*/, namespace: 'outside' }, ({ path: name }) => ({ contents: standIn(name.replace(/^node:/, '')), loader: 'js' }));
    },
  }],
}).catch((error) => fail(`cannot bundle ${recordArgument}: ${error.message}`));
const sources = Object.keys(build.metafile.inputs).map((file) => file.replaceAll('\\', '/')).filter((file) => /^(src|packages)\//.test(file)).sort();

function run() {
  const result = spawnSync(process.execPath, ['--permission', `--allow-fs-read=${workFolder}${path.sep}*`, bundle], {
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
    timeout: 120_000,
    env: { SystemRoot: process.env.SystemRoot, TZ: 'UTC', LANG: 'en_US.UTF-8' },
  });
  if (result.status !== 0) fail(`nothing was recorded (exit ${result.status}):\n${result.stderr || result.error}`);
  return result.stdout;
}

const first = run();
if (first !== run()) fail('two runs gave different answers, so the original reads the clock or a random number. Pass those in from record.ts.');
const home = os.homedir();
if ([home, home.replaceAll('\\', '/'), JSON.stringify(home).slice(1, -1)].some((text) => first.includes(text))) {
  fail('a recording holds this computer\'s home folder. Pass a made-up one in from record.ts.');
}

const stale = [];
for (const [name, cases] of Object.entries(JSON.parse(first))) {
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name)) fail(`name the recording in kebab-case: ${name}`);
  if (cases.length === 0) fail(`${name} has no inputs`);
  const text = `{\n  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${cases.map((entry) => `    ${JSON.stringify(entry)}`).join(',\n')}\n  ]\n}\n`;
  const file = path.join(path.dirname(recordFile), `${name}.json`);
  if (!check) fs.writeFileSync(file, text);
  else if (!fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== text) stale.push(path.relative(root, file));
  console.log(`${name}: ${cases.length} cases, ${cases.filter((entry) => 'threw' in entry).length} of them throw`);
}
if (stale.length > 0) fail(`out of date, record again:\n  ${stale.join('\n  ')}`);
