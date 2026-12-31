/**
 * Makes the files of a release out of the packages that were built: each under the name that the update of 0.74.0 and the
 * `kangentic` launcher ask for, and the feeds that say which version is the newest.
 *
 *   node scripts/port-release-files.mjs <folder with packages> <output folder> [--notes=<file>]
 *
 * One set of files serves both apps. 0.74.0 reads a feed with electron-updater, and the Rust app reads the same one. There is
 * no blockmap, so the old app loads each file whole.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const IDENTITIES = path.join(ROOT, 'crates', 'main', 'program', 'identity.json');
/** The number that the system itself gives for macOS 13, the oldest one the app runs on. 0.74.0 compares with that one. */
export const OLDEST_MACOS = '22.0.0';
const VERSION = '(?<version>\\d+\\.\\d+\\.\\d+)';

/** Each kind of package: how the build names it, how a release does, and the feed that lists it. */
function kindsOf({ product, command }) {
  const [app, name] = [product, command].map((text) => text.replaceAll('.', '\\.'));
  return [
    { from: `^${app}_${VERSION}_x64-setup\\.exe$`, to: ({ version }) => `${product}-Setup-${version}.exe`, feed: () => 'latest.yml' },
    { from: `^${app}_${VERSION}_(?<arch>amd64|arm64)\\.deb$`, to: ({ version, arch }) => `${command}_${version}_${arch}.deb`, feed: ({ arch }) => (arch === 'arm64' ? 'latest-linux-arm64.yml' : 'latest-linux.yml') },
    { from: `^${app}-${VERSION}-1\\.(?<arch>x86_64|aarch64)\\.rpm$`, to: ({ version, arch }) => `${command}-${version}-1.${arch}.rpm`, feed: ({ arch }) => (arch === 'aarch64' ? 'latest-linux-arm64.yml' : 'latest-linux.yml') },
    { from: `^${app}_${VERSION}_(?<arch>aarch64|x64)\\.zip$`, to: ({ version, arch }) => `${product}-${version}-${arch === 'x64' ? 'x64' : 'arm64'}-mac.zip`, feed: () => 'latest-mac.yml' },
    { from: `^${app}_${VERSION}_(?<arch>aarch64|x64)\\.dmg$`, to: ({ version, arch }) => `${product}-${version}-${arch === 'x64' ? 'x64' : 'arm64'}.dmg`, feed: () => undefined },
    { from: `^(?<rest>${name}-host-${VERSION}-linux-(?:x64|arm64)\\.tar\\.gz)$`, to: ({ rest }) => rest, feed: () => undefined },
  ];
}

/** The file of a release that a built package becomes, with its feed. Nothing for a file that no release has. */
export function releaseFile(name, identity) {
  for (const { from, to, feed } of kindsOf(identity)) {
    const found = new RegExp(from).exec(name)?.groups;
    if (found) return { version: found.version, name: to(found), feed: feed(found) };
  }
  return undefined;
}

/** A text of a feed. In JSON it is also one in YAML, whatever is in it. */
const text = (value) => JSON.stringify(value);

/** One feed. `files` are `{ name, sha512, size }`. The last two lines are for a reader from before there was a list. */
export function feedText({ version, files, notes, date, forMac = false }) {
  const [first] = files;
  return [
    `version: ${version}`,
    'files:',
    ...files.flatMap(({ name, sha512, size }) => [`  - url: ${text(name)}`, `    sha512: ${text(sha512)}`, `    size: ${size}`]),
    `path: ${text(first.name)}`,
    `sha512: ${text(first.sha512)}`,
    ...(forMac ? [`minimumSystemVersion: ${text(OLDEST_MACOS)}`] : []),
    ...(notes ? [`releaseNotes: ${text(notes)}`] : []),
    `releaseDate: ${text(date)}`,
    '',
  ].join('\n');
}

function identityIn(names) {
  const identities = Object.values(JSON.parse(fs.readFileSync(IDENTITIES, 'utf8')));
  const known = identities.filter((identity) => names.some((name) => releaseFile(name, identity)));
  if (known.length !== 1) throw new Error(`port-release-files: the packages have the names of ${known.length} apps, and not of one`);
  return known[0];
}

/** Copies the packages in `from` under their names of a release to `to`, and writes the feeds beside them. */
export function makeReleaseFiles({ from, to, notes, date = new Date().toISOString() }) {
  const names = fs.readdirSync(from).sort();
  const identity = identityIn(names);
  fs.mkdirSync(to, { recursive: true });
  const [feeds, written, versions] = [new Map(), [], new Set()];
  for (const built of names) {
    const file = releaseFile(built, identity);
    if (!file) continue;
    fs.copyFileSync(path.join(from, built), path.join(to, file.name));
    written.push(file.name);
    versions.add(file.version);
    if (!file.feed) continue;
    const bytes = fs.readFileSync(path.join(to, file.name));
    const entry = { name: file.name, sha512: createHash('sha512').update(bytes).digest('base64'), size: bytes.length };
    feeds.set(file.feed, [...(feeds.get(file.feed) ?? []), entry]);
  }
  if (versions.size !== 1) throw new Error(`port-release-files: the packages have ${versions.size} versions: ${[...versions].join(', ')}`);
  const [version] = versions;
  for (const [name, files] of feeds) {
    fs.writeFileSync(path.join(to, name), feedText({ version, files, notes, date, forMac: name === 'latest-mac.yml' }));
    written.push(name);
  }
  return { version, files: written.sort() };
}

function main() {
  const words = process.argv.slice(2);
  const notesFile = words.find((word) => word.startsWith('--notes='))?.slice('--notes='.length);
  const folders = words.filter((word) => !word.startsWith('--'));
  if (folders.length !== 2 || words.length !== folders.length + (notesFile ? 1 : 0)) {
    throw new Error('port-release-files: use <folder with packages> <output folder> [--notes=<file>]');
  }
  const [from, to] = folders.map((folder) => path.resolve(folder));
  const notes = notesFile ? fs.readFileSync(notesFile, 'utf8').trim() : undefined;
  const { version, files } = makeReleaseFiles({ from, to, notes });
  console.log(`port-release-files: version ${version}\n${files.map((name) => `  ${name}`).join('\n')}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
