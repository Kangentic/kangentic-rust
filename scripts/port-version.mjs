/**
 * Gives the Rust app another version, in `Cargo.toml` and in `Cargo.lock`:
 *
 *   node scripts/port-version.mjs <0.77.1, or next> [--commit]
 *
 * `next` is newer than this version and than the Electron app that people have, because the trial updates both to it.
 *
 * With `--commit` the change is a commit of its own, on a computer of GitHub only. The test container is given commits and
 * nothing else, so a build of a newer version for a trial of an update needs one.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { OLD_VERSION } from './port-old-app.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const VERSION = /^\d+\.\d+\.\d+$/;
const OF_THE_WORKSPACE = /(\[workspace\.package\]\r?\nversion = ")([^"]+)(")/;

/** `next`: the version after the one that is there, or after that of the Electron app when that one is newer. */
export function versionAfter(manifest, old = OLD_VERSION) {
  const numbers = (version) => version.split('.').map(Number);
  const [ours, theirs] = [numbers(OF_THE_WORKSPACE.exec(manifest)?.[2] ?? ''), numbers(old)];
  const differs = theirs.findIndex((number, at) => number !== ours[at]);
  const [major, minor, patch] = differs >= 0 && theirs[differs] > ours[differs] ? theirs : ours;
  return `${major}.${minor}.${patch + 1}`;
}

/** The two files with `version` in them. Of the lock file only our own packages change: one from outside names its source. */
export function withVersion({ manifest, lock }, version) {
  if (!VERSION.test(version)) throw new Error(`port-version: ${version} is not a version such as 0.77.1`);
  const before = OF_THE_WORKSPACE.exec(manifest)?.[2];
  if (!before) throw new Error('port-version: Cargo.toml has no version of the workspace');
  let count = 0;
  const parts = lock.split(/(?=^\[\[package\]\]\r?$)/m).map((part) => {
    const line = `version = "${before}"`;
    if (!part.startsWith('[[package]]') || /^source = /m.test(part) || !part.includes(line)) return part;
    count += 1;
    return part.replace(line, `version = "${version}"`);
  });
  if (count === 0) throw new Error(`port-version: no package of ours in Cargo.lock has the version ${before}`);
  return { before, count, manifest: manifest.replace(OF_THE_WORKSPACE, `$1${version}$3`), lock: parts.join('') };
}

function main() {
  const [asked, ...rest] = process.argv.slice(2);
  const commits = rest.includes('--commit');
  if (!asked || rest.some((word) => word !== '--commit')) throw new Error('port-version: use <version> [--commit]');
  if (commits && process.env.GITHUB_ACTIONS !== 'true') throw new Error('port-version: --commit is for a computer of GitHub');
  const [manifest, lock] = ['Cargo.toml', 'Cargo.lock'].map((name) => path.join(ROOT, name));
  const before = { manifest: fs.readFileSync(manifest, 'utf8'), lock: fs.readFileSync(lock, 'utf8') };
  const version = asked === 'next' ? versionAfter(before.manifest) : asked;
  const changed = withVersion(before, version);
  fs.writeFileSync(manifest, changed.manifest);
  fs.writeFileSync(lock, changed.lock);
  if (commits) {
    const who = ['-c', 'user.name=trial', '-c', 'user.email=trial@example.invalid'];
    execFileSync('git', ['-C', ROOT, ...who, 'commit', '--quiet', '--no-verify', '-m', `trial: version ${version}`, '--', 'Cargo.toml', 'Cargo.lock'], { stdio: 'inherit' });
  }
  console.log(`port-version: ${changed.before} is ${version} now, in ${changed.count} packages`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
