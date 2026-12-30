// Gets the Chromium that draws the app and its browser panes: the archives that the framework's project (CEF) builds itself.
//
//   node scripts/port-chromium.mjs newest [--at-most <days>]
//                                                  the versions there are, beside the one we use. With days it fails when a newer
//                                                  one has been out for longer. The nightly run asks it with 7
//   node scripts/port-chromium.mjs pin <version>   takes another one, such as 156.0.35
//   node scripts/port-chromium.mjs get [systems] [--to <folder>] [--from <folder>]
//                                                  gets the one we use, checks it and unpacks it
//   node scripts/port-chromium.mjs ready [--profile <name>]
//                                                  Windows: gets it, builds this checkout's browser and lays both together, for the
//                                                  programs of that profile (dev). See port-chromium/ready.mjs
//
// crates/main/browser/chromium/chromium.json has the version and the checksums, and is the only place that does. `pin` writes it.
// The build of the crate stops when the files it is given are others.
//
// `get` takes this computer's system when none is named, else linux_x86_64, linux_aarch64, macos_aarch64, macos_x86_64 or
// windows_x86_64.
// It unpacks into the folder CEF_PATH names, or into the port's folder for tools, and prints what CEF_PATH has to be.
// Archives stay in `archives` in there, or in the folder of --from.
//
// The checks of the pane with these files: scripts/port-box/chromium.mjs. To take a new version: `newest`,
// then `pin`, commit, play those checks, and build the packages with `node scripts/port-box.mjs package`. The package takes
// the same archive and asks for no check, so never skip them. Look once a week and before each release: the pane opens any page, and
// a stable version came about every four days in late 2026, and any of them can fix a hole.
//
// A version of another line needs another `cef` crate first: change its number in crates/main/browser/chromium/Cargo.toml and
// run `cargo update -p cef`.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath } from 'node:url';
import { ready } from './port-chromium/ready.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PIN = path.join(ROOT, 'crates', 'main', 'browser', 'chromium', 'chromium.json');
const SOURCE = 'https://cef-builds.spotifycdn.com';

/** The systems a package is made for, as the crate names them, and as the project does. */
export const SYSTEMS = { linux_x86_64: 'linux64', linux_aarch64: 'linuxarm64', macos_aarch64: 'macosarm64', macos_x86_64: 'macosx64', windows_x86_64: 'windows64' };

const USAGE = `port-chromium: use newest [--at-most <days>], pin <version>, ready [--profile <name>], or get [${Object.keys(SYSTEMS).join(', ')}] [--to <folder>] [--from <folder>]`;

export const readPin = () => JSON.parse(fs.readFileSync(PIN, 'utf8'));

/** The framework the `cef` crate was made for. The crate looks for a folder of this name and refuses files newer than it. */
export function crateVersion(lock) {
  const version = lock.replaceAll('\r', '').match(/^name = "cef"\nversion = "[^"+]+\+([^"]+)"$/m)?.[1];
  if (!version) throw new Error('port-chromium: Cargo.lock names no version of the framework');
  return version;
}

const numbers = (version) => version.split(/[.+]/, 3).map(Number);

/** Whether files of this version may stand under that crate: the same line, and not older. */
export function fitsCrate(version, crate) {
  const [found, wanted] = [numbers(version), numbers(crate)];
  return found[0] === wanted[0] && (found[1] - wanted[1] || found[2] - wanted[2]) >= 0;
}

/** What chromium.json has to say for a version of the project's index. */
export function pinOf(index, wanted, crate) {
  if (!fitsCrate(wanted, crate)) throw new Error(`port-chromium: ${wanted} does not fit the crate, which was made for ${crate}. Move the crate first: its number in crates/main/browser/chromium/Cargo.toml, then cargo update -p cef`);
  const archives = {};
  let whole;
  for (const [system, theirs] of Object.entries(SYSTEMS)) {
    const version = index[theirs]?.versions.find((one) => one.channel === 'stable' && (one.cef_version === wanted || one.cef_version.startsWith(`${wanted}+`)));
    const file = version?.files.find(({ type }) => type === 'minimal');
    if (!file) throw new Error(`port-chromium: the project has no stable ${wanted} for ${theirs}`);
    if (whole && whole !== version.cef_version) throw new Error(`port-chromium: ${wanted} is ${whole} for one system and ${version.cef_version} for ${theirs}`);
    whole = version.cef_version;
    archives[system] = { name: file.name, sha1: file.sha1 };
  }
  return { version: whole, archives };
}

/** The newest stable version of each line for all systems, newest first. */
export function newestOf(index) {
  const [first, ...others] = Object.values(SYSTEMS).map((system) => (index[system]?.versions ?? []).filter(({ channel }) => channel === 'stable').map((one) => one.cef_version));
  const everywhere = first.filter((version) => others.every((list) => list.includes(version)));
  const order = (one, other) => numbers(other).map((number, at) => number - numbers(one)[at]).find((difference) => difference !== 0) ?? 0;
  const lines = new Map();
  for (const version of everywhere.sort(order)) if (!lines.has(numbers(version)[0])) lines.set(numbers(version)[0], version);
  return [...lines.values()];
}

/**
 * The version we should have taken first, with the days since it came out: of our line or a later one, and newer than ours by its day.
 * A line that gets no more fixes shows the same way, because the next one gets them.
 */
export function missed(index, pinned, now = Date.now()) {
  const versions = (index[SYSTEMS.windows_x86_64]?.versions ?? []).filter(({ channel }) => channel === 'stable').map(({ cef_version: version, files }) => {
    const day = Date.parse(files.find(({ type }) => type === 'minimal')?.last_modified);
    if (Number.isNaN(day)) throw new Error(`port-chromium: the project does not say when ${version} came out`);
    return { version, day };
  });
  const ours = versions.find(({ version }) => version === pinned);
  if (!ours) throw new Error(`port-chromium: the project has no ${pinned} any more`);
  const [first] = versions.filter(({ version, day }) => numbers(version)[0] >= numbers(pinned)[0] && day > ours.day).sort((one, other) => one.day - other.day);
  return first && { version: first.version, days: (now - first.day) / (24 * 60 * 60 * 1000) };
}

export function readArguments(words) {
  const [command, ...rest] = words;
  if (command === 'newest' && rest.length === 2 && rest[0] === '--at-most' && /^\d+$/.test(rest[1])) return { command, atMost: Number(rest[1]) };
  if (command === 'newest' && rest.length === 0) return { command };
  if (command === 'pin' && rest.length === 1 && /^\d+\.\d+\.\d+$/.test(rest[0])) return { command, version: rest[0] };
  if (command === 'ready' && rest.length === 0) return { command, profile: 'dev' };
  if (command === 'ready' && rest.length === 2 && rest[0] === '--profile' && /^[a-z][a-z-]*$/.test(rest[1])) return { command, profile: rest[1] };
  if (command !== 'get') throw new Error(USAGE);
  const wishes = { command, systems: [], to: undefined, from: undefined };
  for (let at = 0; at < rest.length; at += 1) {
    const word = rest[at];
    if (word === '--to' || word === '--from') {
      at += 1;
      if (!rest[at] || rest[at].startsWith('--')) throw new Error(USAGE);
      wishes[word.slice(2)] = rest[at];
    } else if (Object.hasOwn(SYSTEMS, word)) {
      wishes.systems.push(word);
    } else {
      throw new Error(USAGE);
    }
  }
  return wishes;
}

async function fetched(address) {
  const answer = await fetch(address);
  if (!answer.ok || !answer.body) throw new Error(`port-chromium: ${address} answered ${answer.status}`);
  return answer;
}

const downloadTo = async (name, file) => pipeline(Readable.fromWeb((await fetched(`${SOURCE}/${encodeURIComponent(name)}`)).body), fs.createWriteStream(file));

async function sha1Of(file) {
  const hash = createHash('sha1');
  await pipeline(fs.createReadStream(file), hash);
  return hash.digest('hex');
}

/** The archive with the right checksum, from the folder or from the project. A wrong one is never left under its name. */
export async function archiveIn(folder, { name, sha1 }, download = downloadTo) {
  const file = path.join(folder, name);
  if (fs.existsSync(file)) {
    if (await sha1Of(file) === sha1) return file;
    throw new Error(`port-chromium: ${file} has another checksum than chromium.json. Delete it to get it again`);
  }
  fs.mkdirSync(folder, { recursive: true });
  // Of this run alone, because checkouts share the folder.
  const part = `${file}.${process.pid}.part`;
  try {
    await download(name, part);
    const found = await sha1Of(part);
    if (found !== sha1) throw new Error(`port-chromium: the download of ${name} has the checksum ${found}, and chromium.json says ${sha1}`);
    fs.renameSync(part, file);
  } finally {
    fs.rmSync(part, { force: true });
  }
  return file;
}

const recordIn = (folder) => {
  const record = path.join(folder, 'archive.json');
  return fs.existsSync(record) ? JSON.parse(fs.readFileSync(record, 'utf8')) : undefined;
};

/**
 * Unpacks as the crate wants it: what is in `Release` and `Resources` lies beside the rest. macOS has no `Resources`. The
 * record it reads begins with the crate's own version, because it refuses newer files, and says after it what they are.
 */
export function unpack(archive, { sha1 }, target, crate) {
  const { name } = path.parse(target);
  const above = path.dirname(target);
  const fresh = path.join(above, `${name}.${process.pid}.new`);
  fs.rmSync(fresh, { recursive: true, force: true });
  fs.mkdirSync(fresh, { recursive: true });
  // From its own folder, because one kind of tar takes the C of `C:\` for the name of a computer.
  const { status, stderr, error } = spawnSync('tar', ['-xf', path.basename(archive), '-C', path.relative(path.dirname(archive), fresh).replaceAll('\\', '/'), '--strip-components=1'], { cwd: path.dirname(archive), encoding: 'utf8', windowsHide: true });
  if (status !== 0) {
    fs.rmSync(fresh, { recursive: true, force: true });
    throw new Error(`port-chromium: tar could not unpack ${archive}: ${(stderr || error?.message || '').trim()}`);
  }
  for (const part of ['Release', 'Resources'].map((folder) => path.join(fresh, folder)).filter((folder) => fs.existsSync(folder))) {
    for (const file of fs.readdirSync(part)) fs.renameSync(path.join(part, file), path.join(fresh, file));
    fs.rmdirSync(part);
  }
  const [, version, rest] = path.basename(archive).match(/^cef_binary_([^+]+)\+[^+]+(\+.+)$/);
  fs.writeFileSync(path.join(fresh, 'archive.json'), JSON.stringify({ type: 'minimal', name: `cef_binary_${crate}+files-of-${version}${rest}`, sha1 }));
  fs.rmSync(target, { recursive: true, force: true });
  fs.renameSync(fresh, target);
}

/** The port's folder for tools, where `Place` of crates/app looks. */
export function toolsFolder() {
  const above = {
    win32: process.env.LOCALAPPDATA,
    darwin: path.join(os.homedir(), 'Library', 'Application Support'),
  }[process.platform] ?? (process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share'));
  return path.join(above, 'kangentic-port', 'tools');
}

function systemHere() {
  const system = `${{ darwin: 'macos', win32: 'windows' }[process.platform] ?? process.platform}_${{ x64: 'x86_64', arm64: 'aarch64' }[process.arch]}`;
  if (!(system in SYSTEMS)) throw new Error(`port-chromium: there are no files for ${system}. For another system name it`);
  return system;
}

/** Answers what CEF_PATH has to be, and the folder of the files for the last of the systems. */
async function get({ systems = [], to, from }) {
  const crate = crateVersion(fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8'));
  const { version, archives } = readPin();
  const folder = path.resolve(to ?? (process.env.CEF_PATH || path.join(toolsFolder(), 'cef')));
  let target;
  for (const system of systems.length > 0 ? systems : [systemHere()]) {
    const started = Date.now();
    target = path.join(folder, crate, `cef_${system}`);
    if (recordIn(target)?.sha1 === archives[system].sha1) {
      console.log(`${target} has ${version} already`);
      continue;
    }
    const archive = await archiveIn(from ? path.resolve(from) : path.join(folder, 'archives'), archives[system]);
    unpack(archive, archives[system], target, crate);
    console.log(`${target} has ${version}, after ${Math.round((Date.now() - started) / 1000)} s`);
  }
  return { cef: folder, files: target };
}

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  if (wishes.command === 'get') {
    const { cef } = await get(wishes);
    return console.log(`CEF_PATH=${cef}`);
  }
  if (wishes.command === 'ready') {
    if (process.platform !== 'win32') throw new Error('port-chromium: ready is for Windows. docs/contributing/developer-guide.md has the commands for Linux');
    const folder = ready({ root: ROOT, profile: wishes.profile, ...await get({}) });
    return console.log(`The browser is in ${folder}`);
  }
  const index = await (await fetched(`${SOURCE}/index.json`)).json();
  if (wishes.command === 'newest') {
    console.log(`we use          ${readPin().version}`);
    newestOf(index).slice(0, 4).forEach((version) => console.log(`newest of ${numbers(version)[0]}   ${version}`));
    const first = missed(index, readPin().version);
    console.log(first ? `${first.version} came out after ours, ${Math.floor(first.days)} days ago` : 'nothing newer came out since ours');
    if (first && first.days > wishes.atMost) throw new Error(`port-chromium: ours is more than ${wishes.atMost} days behind. The head of scripts/port-chromium.mjs says how to take a new version`);
    return undefined;
  }
  const pin = pinOf(index, wishes.version, crateVersion(fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8')));
  fs.writeFileSync(PIN, `${JSON.stringify(pin, null, 2)}\n`);
  console.log(`chromium.json has ${pin.version} now. Play the checks: node scripts/port-box/chromium.mjs`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
