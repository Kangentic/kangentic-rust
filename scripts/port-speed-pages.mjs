// Serves the screens of the original and of the port, each as the build a person gets, to measure them side by side.
//
//   node scripts/port-speed-pages.mjs [--keep-original] [--keep-port] [--only-build] [--names] # --kangentic-no-activity-hold
//
// It prints two addresses. Open one after the other in the Kangentic browser, and in each run
//   await window.measureSpeed(5)
// which answers with the milliseconds of every case (scripts/port-speed/pages/measure.js says what they count).
// `--keep-original` and `--keep-port` serve what an earlier start built. `--names` keeps the names of the port's
// functions, for `await window.profileSpeed('table')`, which answers with where the time goes.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';
import { withoutSecrets } from './lib/build-environment.mjs';
import { memoryGate } from './port-memory.mjs';
import { pageInputs } from './port-speed/pages/inputs.mjs';

const { worktreeViteConfig } = createRequire(import.meta.url)('./worktree-vite-config.js');
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const from = path.join(root, 'scripts/port-speed/pages');
const folder = path.join(root, 'target/port-speed/pages');
const flags = new Set(process.argv.slice(2));

async function buildOriginal(outDir) {
  const { server: _server, ...config } = await worktreeViteConfig(root, 0);
  await build({
    ...config,
    mode: 'production',
    logLevel: 'warn',
    publicDir: false,
    define: { ...config.define, __KANGENTIC_DEV__: 'false' },
    build: { outDir, emptyOutDir: true, target: 'esnext', rollupOptions: { input: path.join(from, 'index.html') } },
  });
  fs.renameSync(path.join(outDir, 'scripts/port-speed/pages/index.html'), path.join(outDir, 'index.html'));
  fs.copyFileSync(path.join(root, 'tests/ui/mock-electron-api.js'), path.join(outDir, 'mock-electron-api.js'));
}

function buildPort(outDir) {
  // Where crates/main/program/src/place.rs keeps them.
  const home = { win32: process.env.LOCALAPPDATA, darwin: path.join(os.homedir(), 'Library/Application Support') }[process.platform] ?? process.env.XDG_DATA_HOME ?? path.join(os.homedir(), '.local/share');
  const tools = path.join(home, 'kangentic-port/tools');
  const run = (program, args, more = {}) => {
    const { status, error } = spawnSync(path.resolve(tools, program), args, { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], env: { ...withoutSecrets(), DX_TELEMETRY_ENABLED: 'false', ...more } });
    if (status !== 0) throw error ?? new Error(`${program} ended with ${status}`);
  };
  memoryGate()();
  run('tailwindcss-4.3.5/tailwindcss', ['-i', 'crates/renderer/kit/styles/app.css', '-o', 'crates/renderer/kit/styles/built.css']);
  run('bin/dx', ['build', '--web', '--package', 'kangentic-speed-pages', '--release', '--profile', 'wasm-release']);
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.cpSync(path.join(root, 'target/dx/kangentic-speed-pages/release/web/public'), outDir, { recursive: true });
  if (!flags.has('--names')) return;
  // dx strips the names whatever it is told, so this program is built without it.
  const { status } = spawnSync('cargo', ['build', '--package', 'kangentic-speed-pages', '--target', 'wasm32-unknown-unknown', '--profile', 'wasm-release'], { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], env: { ...process.env, CARGO_PROFILE_WASM_RELEASE_STRIP: 'none' } });
  if (status !== 0) throw new Error(`cargo ended with ${status}`);
  const version = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(fs.readFileSync(path.join(root, 'Cargo.lock'), 'utf8').replaceAll('\r', ''))[1];
  // dx keeps it here once it has built a page.
  const bindgen = path.join(process.env.DX_HOME ?? path.join(os.homedir(), '.dx'), 'tools', `wasm-bindgen-${version}`, 'wasm-bindgen');
  run(bindgen, ['--target', 'web', '--no-typescript', '--out-dir', path.join(outDir, 'names'), 'target/wasm32-unknown-unknown/wasm-release/kangentic-speed-pages.wasm']);
  const page = path.join(outDir, 'index.html');
  const start = '<script type="module">import start from "./names/kangentic-speed-pages.js"; start();</script>';
  fs.writeFileSync(page, fs.readFileSync(page, 'utf8').replace(/<link rel="preload"[^>]*>/, '').replace(/<script type="module" async src="[^"]*"><\/script>/, start));
}

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };

function serve(name, inputs) {
  const served = path.join(folder, name);
  const server = http.createServer((request, response) => {
    const asked = decodeURIComponent(new URL(request.url, 'http://localhost').pathname);
    const answer = (type, body) => { response.writeHead(200, { 'Content-Type': type, 'Cache-Control': 'no-store', 'Document-Policy': 'js-profiling' }); response.end(body); };
    if (asked.startsWith('/inputs/')) return answer(TYPES['.json'], inputs[path.basename(asked, '.json')]);
    if (asked === '/measure.js') return answer(TYPES['.js'], fs.readFileSync(path.join(from, 'measure.js')));
    const file = path.join(served, asked === '/' ? 'index.html' : asked);
    if (!file.startsWith(served) || !fs.existsSync(file)) { response.writeHead(404); return response.end(); }
    if (path.basename(file) === 'index.html') return answer(TYPES['.html'], fs.readFileSync(file, 'utf8').replace('</head>', '<script src="/measure.js"></script></head>'));
    return answer(TYPES[path.extname(file)] ?? 'application/octet-stream', fs.readFileSync(file));
  });
  server.listen(0, '127.0.0.1', () => console.log(`${name}: http://127.0.0.1:${server.address().port}/`));
}

if (!flags.has('--keep-original')) await buildOriginal(path.join(folder, 'original'));
if (!flags.has('--keep-port')) buildPort(path.join(folder, 'port'));
if (!flags.has('--only-build')) {
  const demo = JSON.parse(fs.readFileSync(path.join(root, 'crates/renderer/components/board/examples/pages/board.json'), 'utf8'));
  const inputs = Object.fromEntries(Object.entries(pageInputs(demo)).map(([name, input]) => [name, JSON.stringify(input)]));
  for (const name of ['original', 'port']) serve(name, inputs);
}
