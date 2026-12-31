/**
 * Builds the pages the screen specs play against: `crates/port-tools/spec-page` for the port, and the original's own bundle.
 * `scripts/build-demo.js` builds the page of the web demo with it too.
 *
 * The tools are the ones of `crates/app/src/tooling/live.rs`, at the same place and in the same versions.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { withoutSecrets } from '../lib/build-environment.mjs';

const TAILWIND = 'tailwindcss-4.3.5';
const PACKAGE = 'kangentic-spec-page';
const APP = 'kangentic-app';

/** The folder of the port's tools: `Place::tools_dir` in `crates/main/program/src/place.rs`. */
function toolsFolder() {
  if (process.platform === 'win32') return path.join(process.env.LOCALAPPDATA, 'kangentic-port', 'tools');
  if (process.platform === 'darwin') return path.join(os.homedir(), 'Library', 'Application Support', 'kangentic-port', 'tools');
  const data = process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share');
  return path.join(data, 'kangentic-port', 'tools');
}

function run(program, args, root) {
  const { status, error } = spawnSync(program, args, {
    cwd: root,
    stdio: ['ignore', 'inherit', 'inherit'],
    env: { ...withoutSecrets(), DX_TELEMETRY_ENABLED: 'false' },
    windowsHide: true,
  });
  if (error) throw new Error(`${path.basename(program)} did not start: ${error.message}`);
  if (status !== 0) throw new Error(`${path.basename(program)} ended with ${status}`);
}

/** What the environment asks of a build: a development page has `CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS=true`. */
export function buildSettings(environment = process.env) {
  return Object.keys(environment).filter((name) => /^(CARGO_PROFILE_|(CARGO_ENCODED_)?RUSTFLAGS$)/.test(name)).sort()
    .map((name) => `${name}=${environment[name]}\n`).join('');
}

export function isDevelopmentPage(environment = process.env) {
  return environment.CARGO_PROFILE_WASM_CHECK_DEBUG_ASSERTIONS === 'true';
}

/** The app's tools for developers are a feature of their own, and a development page has them. */
export function buildFeatures(environment = process.env) {
  return isDevelopmentPage(environment) ? ['--features', 'devtools'] : [];
}

/** True when nothing the page is made of changed after its build began, and it was built with the settings of now. */
export function isFresh(root, page, builtWith, settings) {
  if (!fs.existsSync(page) || !fs.existsSync(builtWith)) return false;
  if (fs.readFileSync(builtWith, 'utf8') !== settings) return false;
  const built = fs.statSync(page).mtimeMs;
  const isOlder = (file) => fs.statSync(file).mtimeMs < built;
  return isOlder(path.join(root, 'Cargo.lock')) && isOlder(path.join(root, 'Cargo.toml'))
    && fs.readdirSync(path.join(root, 'crates'), { withFileTypes: true, recursive: true })
      // Tailwind writes this one at each build.
      .filter((entry) => entry.isFile() && entry.name !== 'built.css')
      .map((entry) => path.join(entry.parentPath, entry.name))
      // The app's own built screens, and the recordings of the tests.
      .filter((file) => !/[\\/](app[\\/]screens|fixtures|tests|examples)[\\/]/.test(file))
      .every(isOlder);
}

/** The specs check behavior and not speed, so their pages take the quick profile. `Dioxus.toml` leaves out `wasm-opt`. */
const QUICK = ['--release', '--profile', 'wasm-check', '--debug-symbols', 'false'];

/** Builds the page of a package with `dx`, and gives back its folder. */
function buildWithDx(root, targetFolder, name, wanted) {
  const built = path.join(targetFolder, 'dx', name, 'release', 'web', 'public');
  const end = process.platform === 'win32' ? '.exe' : '';
  const tools = toolsFolder();
  const dx = path.join(tools, 'bin', `dx${end}`);
  const tailwind = path.join(tools, TAILWIND, `tailwindcss${end}`);
  for (const tool of [dx, tailwind]) {
    if (!fs.existsSync(tool)) throw new Error(`${tool} is missing. \`cargo run -p kangentic-app -- screens\` says how to get it.`);
  }
  const styles = path.join('crates', 'renderer', 'kit', 'styles');
  run(tailwind, ['-i', path.join(styles, 'app.css'), '-o', path.join(styles, 'built.css')], root);
  // `dx` leaves the files of earlier builds there.
  fs.rmSync(built, { recursive: true, force: true });
  run(dx, ['build', '--web', '--package', name, ...wanted], root);
  if (!fs.existsSync(path.join(built, 'index.html'))) throw new Error(`dx left no page in ${built}`);
  return built;
}

/**
 * Builds the page that the program shows, as `kangentic-app screens` does, into `folder`. That command compiles the whole program
 * first, which takes GitHub longer than half of the page.
 */
export function buildAppPage(root, targetFolder, folder) {
  const built = buildWithDx(root, targetFolder, APP, QUICK);
  fs.rmSync(folder, { recursive: true, force: true });
  fs.cpSync(built, folder, { recursive: true });
  fs.writeFileSync(path.join(folder, 'empty.html'), EMPTY_PAGE);
}

/** What `kangentic-app empty` shows, as in `crates/app/src/tooling/live.rs`. */
export const EMPTY_PAGE = '<!doctype html><title>Kangentic Port</title><p>Empty</p>\n';

/** Builds the port's page when it is not up to date, and gives back its folder. */
export function buildPortPage(root, targetFolder) {
  return buildPage(root, targetFolder, { packageName: PACKAGE, profile: 'wasm-check', extra: buildFeatures() });
}

/**
 * Builds the page of one crate when it is not up to date, and gives back its folder.
 *
 * @param {string} root
 * @param {string} targetFolder
 * @param {{ packageName: string; profile: string; extra?: string[] }} page
 * @returns {string}
 */
export function buildPage(root, targetFolder, { packageName, profile, extra = [] }) {
  const made = path.join(targetFolder, 'dx', packageName);
  const built = path.join(made, 'release', 'web', 'public');
  // Beside the page and not in it, because the results of a page are kept by what is in its files.
  const builtWith = path.join(made, 'built-with.txt');
  const wanted = [...extra, '--release', '--profile', profile, '--debug-symbols', 'false'];
  const settings = `${buildSettings()}${wanted.join(' ')}\n`;
  if (isFresh(root, path.join(built, 'index.html'), builtWith, settings)) return built;
  const began = new Date();
  const page = path.join(buildWithDx(root, targetFolder, packageName, wanted), 'index.html');
  // A file saved while the build ran may not be in it, so `isFresh` has to find it younger than the page.
  fs.utimesSync(page, began, began);
  fs.writeFileSync(builtWith, settings);
  return built;
}

/** The files of a built page that hold the stores of the test page. The app's own build must have none. */
export function filesWithTestStores(folder) {
  return fs.readdirSync(folder, { withFileTypes: true, recursive: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
    .filter((file) => fs.readFileSync(file).includes('__zustandStores'));
}

/** Builds the original's page once, because `src/` never changes, and gives back its folder. */
export function buildOriginalPage(root) {
  const built = path.join(root, 'dist', 'ui-bundle');
  if (fs.existsSync(path.join(built, 'index.html'))) return built;
  run(process.execPath, [path.join('scripts', 'build-ui-bundle.mjs')], root);
  return built;
}
