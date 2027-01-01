/**
 * What the workflow of a release (.github/workflows/rust-release.yml) asks before it builds, and what it does with the packages:
 *
 *   node scripts/port-release.mjs ready <version>          whether this checkout can become that version
 *   node scripts/port-release.mjs accounts                 whether every secret and setting of a release is there
 *   node scripts/port-release.mjs pack <folder> <output>   names the packages, writes the feeds, and fails unless every file is there
 *   node scripts/port-release.mjs draft <version> <folder> makes one draft of these files, and looks at what GitHub has of them
 *
 * Each fails when it cannot do its work, and says all that is wrong at once. No one of them publishes: a person does, on the page of
 * the draft. docs/releases/releasing.md has the way there.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { annotate } from './port-ci/annotate.mjs';
import { makeReleaseFiles } from './port-release-files.mjs';

const { expectedReleaseAssets } = createRequire(import.meta.url)('./release-assets.js');
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const VERSION = /^\d+\.\d+\.\d+$/;
const NOTES = path.join(ROOT, 'RELEASE_NOTES.md');
/** The two limits of the port: only its test projects, and never the folder of the installed app. Either one stops a released app. */
const LIMITS = /\b(?:check_project|live_data_dirs|LiveDataDir)\b/;

/** What a release is built with, and which part of it fails without. Names only: the values are in the settings of the desktop repo. */
export const ACCOUNTS = {
  APPLE_CERTIFICATE_BASE64: 'the certificate that signs on macOS',
  APPLE_CERTIFICATE_PASSWORD: 'the password of that certificate',
  APPLE_ID: 'the account that shows the app to Apple',
  APPLE_APP_SPECIFIC_PASSWORD: 'the password of that account',
  APPLE_TEAM_ID: 'the team of that account',
  AZURE_TENANT_ID: 'where the account that signs on Windows is',
  AZURE_CLIENT_ID: 'the app that signs on Windows',
  KANGENTIC_SENTRY_TOKEN: 'what may upload the names for error reports',
  KANGENTIC_SENTRY_ORG: 'the organization of the error reports',
  KANGENTIC_SENTRY_PROJECT: 'the project for the error reports of the app',
  KANGENTIC_ERROR_REPORT_ADDRESS: 'the address that the app sends its error reports to',
};

const numbersOf = (version) => version.split('.').map(Number);

export function isHigher(version, than) {
  const [one, other] = [numbersOf(version), numbersOf(than)];
  const at = one.findIndex((number, index) => number !== other[index]);
  return at >= 0 && one[at] > other[at];
}

/**
 * Why this checkout cannot become that version. `guard` is the source of the crate that keeps the port away from the data of the
 * installed app, `newest` the version that people have.
 */
export function whyNotReady({ version, manifest, guard, newest, notes }) {
  if (!VERSION.test(version ?? '')) return [`${version || 'nothing'} is not a version such as 0.75.0`];
  const reasons = [];
  const here = /\[workspace\.package\]\r?\nversion = "([^"]+)"/.exec(manifest)?.[1];
  if (here !== version) reasons.push(`Cargo.toml has the version ${here}, and not ${version}. node scripts/port-version.mjs ${version} changes it`);
  if (guard === undefined || LIMITS.test(guard)) {
    reasons.push('crates/shared/run-guard still keeps the app away from the data and the projects of its users, so a released app would refuse to start. A maintainer takes these limits out first');
  }
  if (!VERSION.test(newest ?? '')) reasons.push('nobody says which version people have');
  else if (!isHigher(version, newest)) reasons.push(`people have ${newest}, and no app updates itself to ${version}`);
  if (!notes?.trim()) reasons.push('RELEASE_NOTES.md is empty');
  return reasons;
}

export const missingAccounts = (environment) => Object.entries(ACCOUNTS).filter(([name]) => !environment[name]?.trim()).map(([name, what]) => `${name} is not set: ${what}`);

/**
 * The files of a release: those that a release of 0.74.0 has, but for two kinds. Without a blockmap an app loads the whole file. The
 * programs for an SSH host are not made here yet.
 */
export const filesOf = (version) => expectedReleaseAssets(version).filter((name) => !name.endsWith('.blockmap') && !/-host-/.test(name)).sort();

/** What is wrong with the files of a release. `found` is every name that is there. */
export function whyNotWhole(version, found) {
  const wanted = filesOf(version);
  return [...wanted.filter((name) => !found.includes(name)).map((name) => `${name} is missing`), ...found.filter((name) => !wanted.includes(name)).map((name) => `${name} is no file of a release`)];
}

/** What is wrong with what GitHub has. `files` maps each name to its size. */
export function whyNotDrafted(releases, tag, files) {
  const ours = releases.filter((release) => release.tag_name === tag);
  if (ours.length !== 1) return [`GitHub has ${ours.length} releases for ${tag}, and not one`];
  const [{ draft, assets }] = ours;
  const there = new Map(assets.map((asset) => [asset.name, asset]));
  const wrong = Object.entries(files).filter(([name, size]) => there.get(name)?.state !== 'uploaded' || there.get(name).size !== size);
  return [...(draft ? [] : [`${tag} is published already`]), ...wrong.map(([name]) => `GitHub has ${name} not, or not whole`), ...(there.size === Object.keys(files).length ? [] : [`the draft has ${there.size} files, and not ${Object.keys(files).length}`])];
}

/** Fails with all that is wrong. */
function stopFor(reasons, title) {
  if (reasons.length === 0) return;
  annotate(title, reasons.join('\n'), {});
  throw new Error(`port-release: ${title}:\n${reasons.join('\n')}`);
}

const repository = () => {
  const name = process.env.GITHUB_REPOSITORY;
  if (name !== 'Kangentic/kangentic') throw new Error('port-release: releases are made in Kangentic/kangentic only');
  return name;
};
const github = (...words) => execFileSync('gh', words, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
const releasesThere = () => JSON.parse(github('api', `repos/${repository()}/releases?per_page=100`));
const readOr = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : undefined);

function ready([version]) {
  const newest = JSON.parse(github('api', `repos/${repository()}/releases/latest`)).tag_name?.replace(/^v/, '');
  const reasons = whyNotReady({
    version, newest, notes: readOr(NOTES),
    manifest: fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8'),
    guard: readOr(path.join(ROOT, 'crates', 'shared', 'run-guard', 'src', 'lib.rs')),
  });
  stopFor(reasons, `This cannot become ${version}`);
  console.log(`port-release: ${version} can follow ${newest}`);
}

function accounts() {
  stopFor(missingAccounts(process.env), 'Something of a release is not set');
  console.log(`port-release: all ${Object.keys(ACCOUNTS).length} are set`);
}

function pack([from, to]) {
  const { version, files } = makeReleaseFiles({ from, to, notes: fs.readFileSync(NOTES, 'utf8').trim() });
  stopFor(whyNotWhole(version, files), 'The release is not whole');
  console.log(`port-release: version ${version} is whole:\n${files.join('\n')}`);
}

function draft([version, folder]) {
  const tag = `v${version}`;
  const names = fs.readdirSync(folder).sort();
  stopFor(whyNotWhole(version, names), 'The release is not whole');
  const before = releasesThere().filter((release) => release.tag_name === tag);
  stopFor(before.map(({ id, draft: isDraft }) => `${tag} is there as a ${isDraft ? 'draft' : 'published release'} (${id}). ${isDraft ? 'Delete that draft and run this job again' : 'Take a higher version'}`), 'There is such a release already');
  const places = names.map((name) => path.join(folder, name));
  // No tag is made now. GitHub makes it from this commit when a person publishes the draft.
  github('release', 'create', tag, '--repo', repository(), '--draft', '--target', process.env.GITHUB_SHA, '--title', version, '--notes-file', NOTES, ...places);
  stopFor(whyNotDrafted(releasesThere(), tag, Object.fromEntries(names.map((name, at) => [name, fs.statSync(places[at]).size]))), 'The draft is not whole');
  console.log(`port-release: the draft of ${tag} has all ${names.length} files. Nobody gets it before a person publishes it`);
}

function main() {
  const [command, ...words] = process.argv.slice(2);
  const [work, count] = { ready: [ready, 1], accounts: [accounts, 0], pack: [pack, 2], draft: [draft, 2] }[command] ?? [];
  if (!work || words.length !== count) throw new Error('port-release: use ready <version>, accounts, pack <folder> <output> or draft <version> <folder>');
  work(words);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
