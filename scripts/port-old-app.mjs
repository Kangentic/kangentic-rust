/**
 * Builds installers of the Electron app 0.74.0 under the port's own names, for the check of how people move over:
 *
 *   npm ci --ignore-scripts
 *   node scripts/port-old-app.mjs
 *
 * They lie in `dist/port-old-app/packages` then. The app asks a feed on this computer for its updates, at `FEED_PORT`, and
 * nobody else. Its settings are those of `electron-builder.yml` with other names, so the file itself stays as it is.
 *
 * Only a computer of GitHub builds one. It would install next to nothing else there, and a person would have a second app.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUTPUT = path.join('dist', 'port-old-app');
export const PACKAGES = path.join(OUTPUT, 'packages');
/** Where the trial serves the files of a newer version. The app has the address in it, so it is the same each time. */
export const FEED_PORT = 45_871;
const PACKAGE_KINDS = /\.(?:deb|rpm|exe|dmg|zip|yml)$/;

/** What a build left for the trial, out of all the names in its folder. A feed alone installs nothing. */
export function packagesIn(names) {
  const found = names.filter((name) => PACKAGE_KINDS.test(name) && !name.startsWith('builder-'));
  if (found.every((name) => name.endsWith('.yml'))) throw new Error('port-old-app: electron-builder left no installer');
  return found;
}

export function namesOfThePort(read = () => fs.readFileSync(path.join(ROOT, 'crates', 'main', 'program', 'identity.json'), 'utf8')) {
  return JSON.parse(read()).port;
}

/** The settings of the released app with the port's names. */
export function settingsOf(released, { product, app_id: appId, command }) {
  const settings = {
    ...released,
    appId,
    productName: product,
    extraMetadata: { ...released.extraMetadata, name: command, productName: product, desktopName: `${command}.desktop`, description: product },
    directories: { ...released.directories, output: `${OUTPUT.replaceAll('\\', '/')}/out` },
    publish: { provider: 'generic', url: `http://127.0.0.1:${FEED_PORT}/` },
  };
  const left = Object.entries({ appId: released.appId, productName: released.productName }).filter(([name, value]) => settings[name] === value);
  if (left.length > 0) throw new Error(`port-old-app: ${left.map(([name]) => name).join(' and ')} would be the one of the released app`);
  return settings;
}

/** Nothing that signs or uploads finds what it needs. */
const WITHOUT = /^(?:CSC_|WIN_CSC_|APPLE_|AZURE_|GH_TOKEN$|GITHUB_TOKEN$|.*SENTRY)/;
export const environmentOf = (environment) => ({
  ...Object.fromEntries(Object.entries(environment).filter(([name]) => !WITHOUT.test(name))),
  CSC_IDENTITY_AUTO_DISCOVERY: 'false',
});

function run(words) {
  const { status, error } = spawnSync(process.execPath, words, { cwd: ROOT, env: environmentOf(process.env), stdio: 'inherit' });
  if (status !== 0) throw new Error(`port-old-app: ${words[0]} ended with ${error?.message ?? status}`);
}

function main() {
  if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('port-old-app: this runs on a computer of GitHub only');
  const require = createRequire(path.join(ROOT, 'package.json'));
  const released = require('js-yaml').load(fs.readFileSync(path.join(ROOT, 'electron-builder.yml'), 'utf8'));
  const settings = settingsOf(released, namesOfThePort());
  const [output, packages] = [OUTPUT, PACKAGES].map((folder) => path.join(ROOT, folder));
  fs.rmSync(output, { recursive: true, force: true });
  fs.mkdirSync(packages, { recursive: true });
  const config = path.join(output, 'config.json');
  fs.writeFileSync(config, JSON.stringify(settings, null, 2));
  run([path.join('scripts', 'build.js')]);
  run([path.join(path.dirname(require.resolve('electron-builder/package.json')), 'cli.js'), '--config', config, '--publish', 'never']);
  const built = path.join(ROOT, settings.directories.output);
  const found = packagesIn(fs.readdirSync(built));
  for (const name of found) fs.copyFileSync(path.join(built, name), path.join(packages, name));
  console.log(`port-old-app: ${found.join(', ')}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
