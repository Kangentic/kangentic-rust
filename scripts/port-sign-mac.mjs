/**
 * Signs the app of macOS and packs it:
 *
 *   node scripts/port-sign-mac.mjs --as=<throwaway|released> <folder>...
 *   node scripts/port-sign-mac.mjs --as=<throwaway|released> app <app>
 *   node scripts/port-sign-mac.mjs --as=<throwaway|released> pack <app> <folder of the bundler>
 *   node scripts/port-sign-mac.mjs make-throwaway
 *   node scripts/port-sign-mac.mjs take-certificate
 *
 * `package --signed` calls the first one for the files that lie beside the program, and the third for the app that Tauri's bundler
 * made. That bundler signs neither the helper apps nor those files with a name, asks for no timestamp and goes on without
 * notarization, so nothing of it is left to the bundler. Its app is signed for that Mac alone, and has the rights that each part needs.
 * Here each part keeps its rights and gets the name, from the inside out, because a signature seals what lies in it.
 *
 * `pack` leaves the dmg that a person opens, and the zip that an installed app updates itself with. Both have the same app in them.
 * It first adds what an installed 0.74.0 looks for once it has put this app in its place.
 *
 * `released` is the certificate that signs 0.74.0. `take-certificate` puts it into a keychain, out of the two variables that the workflow
 * of a release sets. Apple looks at the app and at the dmg and gives each a ticket. `throwaway` is an identity that `make-throwaway`
 * makes. Both change the keychains of the user, so they run on a computer of GitHub only.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { THROWAWAY } from './port-sign-windows.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const RIGHTS = path.join(ROOT, 'crates', 'app', 'installer', 'entitlements.plist');
const ACCOUNT = ['APPLE_ID', 'APPLE_APP_SPECIFIC_PASSWORD', 'APPLE_TEAM_ID'];
/** The first four bytes of a program or library: for one processor, for several, and each in the other order. */
const PROGRAM_STARTS = new Set(['cffaedfe', 'cafebabe', 'feedfacf', 'bebafeca']);
/** The timestamp comes from a server of Apple. */
const TRIES = 4;
const LONGEST_CALL_MS = 120_000;
const LONGEST_PACKING_MS = 10 * 60_000;
/** Apple answers in minutes, and on a bad day in an hour. */
const LONGEST_NOTARIZATION_MS = 90 * 60_000;

const run = (program, words, options = {}) => execFileSync(program, words, { encoding: 'utf8', timeout: LONGEST_CALL_MS, maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'], ...options });

export function isProgram(file) {
  const handle = fs.openSync(file, 'r');
  try {
    const start = Buffer.alloc(4);
    return fs.readSync(handle, start, 0, 4, 0) === 4 && PROGRAM_STARTS.has(start.toString('hex'));
  } finally {
    fs.closeSync(handle);
  }
}

const isBundle = (folder) => /\.(?:app|framework)$/.test(folder);

/** Every program, library, framework and app at a place, each after all that lies in it. A link leads to one that is there anyway. */
function everythingAt(place) {
  const about = fs.lstatSync(place);
  if (about.isSymbolicLink()) return [];
  if (about.isFile()) return isProgram(place) ? [place] : [];
  if (!about.isDirectory()) return [];
  const inside = fs.readdirSync(place).sort().flatMap((name) => everythingAt(path.join(place, name)));
  return isBundle(place) ? [...inside, place] : inside;
}

/** The name of the program that an app or a framework is signed in. */
function mainProgramOf(bundle) {
  if (bundle.endsWith('.framework')) return path.basename(bundle, '.framework');
  const info = fs.readFileSync(path.join(bundle, 'Contents', 'Info.plist'), 'utf8');
  const name = /<key>CFBundleExecutable<\/key>\s*<string>([^<]+)<\/string>/.exec(info)?.[1];
  if (!name) throw new Error(`port-sign-mac: ${bundle} does not say which program it starts`);
  return name;
}

/** Whether signing the bundle around it signs this file. Signed by itself, it would seal a bundle whose parts change afterwards. */
function isSignedWithItsBundle(file) {
  const folder = path.dirname(file);
  const above = path.dirname(folder);
  const bundles = [folder, path.basename(above) === 'Versions' ? path.dirname(above) : undefined, path.basename(folder) === 'MacOS' ? path.dirname(above) : undefined];
  const bundle = bundles.find((one) => one && isBundle(one));
  return bundle !== undefined && mainProgramOf(bundle) === path.basename(file);
}

/** What `codesign` is called for, in this order. */
export const insideOut = (places) => places.flatMap(everythingAt).filter((place) => isBundle(place) || !isSignedWithItsBundle(place));

/** Every program and library, for a look at its signature. */
export const programsOfMac = (places) => places.flatMap(everythingAt).filter((place) => !isBundle(place));

/** The hash of the one certificate that the lines of `security find-identity` have under this name. */
export function identityIn(lines, name) {
  const found = [...lines.matchAll(/^\s*\d+\) ([0-9A-F]{40}) "([^"]+)"/gm)].filter(([, , title]) => (typeof name === 'string' ? title === name : name.test(title)));
  const hashes = new Set(found.map(([, hash]) => hash));
  if (hashes.size !== 1) throw new Error(`port-sign-mac: the keychains have ${hashes.size} certificates for ${name}, and not one`);
  return [...hashes][0];
}

/** The names the account needs and nobody set. */
export const missingOfAccount = (environment) => ACCOUNT.filter((name) => !environment[name]);

export const teamOfTheReleased = () => JSON.parse(fs.readFileSync(path.join(ROOT, 'crates', 'main', 'program', 'identity.json'), 'utf8')).released.apple_team;

function nameOf(who) {
  if (who === 'throwaway') return THROWAWAY;
  if (who !== 'released') throw new Error('port-sign-mac: use --as=<throwaway|released>');
  const missing = missingOfAccount(process.env);
  if (missing.length > 0) throw new Error(`port-sign-mac: nobody set ${missing.join(', ')}, so nothing can be signed`);
  const team = teamOfTheReleased();
  // The app tells its own signature by the team in that file.
  if (process.env.APPLE_TEAM_ID !== team) throw new Error('port-sign-mac: APPLE_TEAM_ID is not the team in crates/main/program/identity.json');
  return new RegExp(`^Developer ID Application: .* \\(${team}\\)$`);
}

export const identityOf = (who) => identityIn(run('security', ['find-identity', '-p', 'codesigning']), nameOf(who));

function again(what, work) {
  for (let time = 1; ; time += 1) {
    try {
      return work();
    } catch (error) {
      if (time === TRIES) throw error;
      console.log(`port-sign-mac: ${what} once more, because ${error.message.split('\n')[0]}`);
    }
  }
}

/** What this very certificate signed stays, because the build has already compared those files. */
const isSignedBy = (identity, place) => spawnSync('codesign', ['--verify', '--strict', `-R=certificate leaf = H"${identity}"`, place], { timeout: LONGEST_CALL_MS }).status === 0;

function sign(identity, places) {
  for (const place of insideOut(places)) {
    if (!isBundle(place) && isSignedBy(identity, place)) continue;
    again(place, () => run('codesign', ['--force', '--sign', identity, '--timestamp', '--options', 'runtime', '--preserve-metadata=entitlements', place]));
    console.log(`port-sign-mac: signed ${place}`);
  }
}

/** The rights that an app has to keep, and that `codesign` does not name. Without them its libraries do not open. */
export function missingRights(wanted, told) {
  const rights = (text) => [...text.matchAll(/<key>([^<]+)<\/key>\s*<true\s*\/>/g)].map(([, name]) => name);
  if (rights(wanted).length === 0) throw new Error('port-sign-mac: the file with the rights of the app names none');
  const kept = rights(told);
  return rights(wanted).filter((name) => !kept.includes(name));
}

/** Signs an app and all in it, and looks at what came out. */
export function signApp(identity, app) {
  sign(identity, [app]);
  const missing = missingRights(fs.readFileSync(RIGHTS, 'utf8'), run('codesign', ['--display', '--entitlements', '-', '--xml', app]));
  if (missing.length > 0) throw new Error(`port-sign-mac: the signed app has lost the rights ${missing.join(', ')}`);
  run('codesign', ['--verify', '--deep', '--strict', '--verbose=2', app]);
  // The hardened runtime is what signing adds, and this helper has to do its work with it.
  const { verifySpawnHelper } = createRequire(import.meta.url)('../build/install-spawn-helper.js');
  verifySpawnHelper({ helperPath: path.join(app, 'Contents', 'Resources', 'spawn-helper') });
}

/**
 * The updater of 0.74.0 puts the new app in its place, and then has a program *inside the new app* open it: its own helper, which this
 * app has not. Without a program there nothing opens, and the person sees an app that is gone. codesign takes a folder of that name only
 * when it is a whole framework, and a link to any folder as it is.
 */
export function addOpener(app) {
  const folder = path.join(app, 'Contents', 'Resources', 'open-after-update');
  const opener = path.join(folder, 'Resources', 'ShipIt');
  fs.mkdirSync(path.dirname(opener), { recursive: true });
  fs.writeFileSync(opener, '#!/bin/sh\n# The updater of 0.74.0 starts this with its word for it and the place of this app.\n[ "$1" = ___launch___ ] && exec /usr/bin/open "$2"\n');
  fs.chmodSync(opener, 0o755);
  fs.symlinkSync('../Resources/open-after-update', path.join(app, 'Contents', 'Frameworks', 'Squirrel.framework'));
}

/** An error of Node names the whole command, and this one has the password in it. */
function askApple(words, timeout) {
  const account = ['--apple-id', process.env.APPLE_ID, '--password', process.env.APPLE_APP_SPECIFIC_PASSWORD, '--team-id', process.env.APPLE_TEAM_ID];
  const { status, stdout, signal } = spawnSync('xcrun', ['notarytool', ...words, ...account], { encoding: 'utf8', timeout, stdio: ['ignore', 'pipe', 'inherit'] });
  if (status !== 0) throw new Error(`port-sign-mac: notarytool ${words[0]} ended with ${status ?? signal}`);
  return stdout;
}

/** Has Apple look at a file, puts the ticket on what is given out, and asks this Mac whether it would open that. */
function notarize(file, givenOut, kind) {
  // It ends well for a file that Apple refused, too.
  const { id, status } = JSON.parse(askApple(['submit', file, '--wait', '--output-format', 'json'], LONGEST_NOTARIZATION_MS));
  if (status !== 'Accepted') {
    console.log(askApple(['log', id], LONGEST_CALL_MS));
    throw new Error(`port-sign-mac: Apple answered ${status} for ${path.basename(givenOut)}`);
  }
  again('stapler', () => run('xcrun', ['stapler', 'staple', givenOut]));
  run('xcrun', ['stapler', 'validate', givenOut]);
  run('spctl', ['--assess', '--verbose=2', ...kind, givenOut]);
  console.log(`port-sign-mac: Apple accepted ${path.basename(givenOut)}, and its ticket is on it`);
}

/** Packs the app, and looks whether the one that comes out is still whole. */
export function zip(app, to) {
  run('ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', app, to], { timeout: LONGEST_PACKING_MS });
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-zip-'));
  try {
    run('ditto', ['-x', '-k', to, folder], { timeout: LONGEST_PACKING_MS });
    run('codesign', ['--verify', '--deep', '--strict', path.join(folder, path.basename(app))]);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

/**
 * The script that Tauri's bundler left beside the dmg makes it again, now with the signed app. A trial goes on when the Finder does not arrange its
 * window. A release does not, because each person who installs the app sees it.
 */
function makeDmg(who, app, dmg) {
  const product = path.basename(app, '.app');
  const folder = path.dirname(app);
  const name = path.basename(dmg);
  const words = [
    '--volname', product, '--icon', `${product}.app`, '180', '170', '--app-drop-link', '480', '170', '--window-size', '660', '400',
    '--hide-extension', `${product}.app`, '--volicon', path.join(app, 'Contents', 'Resources', 'icon.icns'),
  ];
  const make = (more) => {
    fs.rmSync(path.join(folder, name), { force: true });
    for (const left of fs.readdirSync(folder).filter((one) => one.startsWith('rw.'))) fs.rmSync(path.join(folder, left));
    run(path.join(path.dirname(dmg), 'bundle_dmg.sh'), [...words, ...more, name, `${product}.app`], { cwd: folder, timeout: LONGEST_PACKING_MS, stdio: ['ignore', 'inherit', 'inherit'] });
  };
  try {
    if (who === 'released') again('the dmg', () => make([]));
    else make([]);
    console.log('port-sign-mac: the window of the dmg is arranged');
  } catch (error) {
    if (who === 'released') throw error;
    // It asks the Finder, which may have nobody who allows that.
    console.log(`port-sign-mac: the window of the dmg is NOT arranged, because ${error.message.split('\n')[0]}`);
    make(['--skip-jenkins']);
  }
  fs.renameSync(path.join(folder, name), dmg);
}

function pack(who, identity, app, bundles) {
  const made = fs.readdirSync(path.join(bundles, 'dmg')).filter((name) => name.endsWith('.dmg'));
  if (made.length !== 1) throw new Error(`port-sign-mac: the bundler left ${made.length} files of the kind dmg, and not one`);
  const dmg = path.join(bundles, 'dmg', made[0]);
  addOpener(app);
  signApp(identity, app);
  const packed = path.join(bundles, 'zip', made[0].replace(/\.dmg$/, '.zip'));
  fs.mkdirSync(path.dirname(packed), { recursive: true });
  zip(app, packed);
  if (who === 'released') {
    notarize(packed, app, ['--type', 'execute']);
    // The one that Apple saw has no ticket in it.
    fs.rmSync(packed);
    zip(app, packed);
  }
  makeDmg(who, app, dmg);
  again(dmg, () => run('codesign', ['--force', '--sign', identity, '--timestamp', dmg]));
  if (who === 'released') notarize(dmg, dmg, ['--type', 'open', '--context', 'context:primary-signature']);
  else console.log('port-sign-mac: a trial is not shown to Apple, so it has no ticket');
}

function folderOfSigner() {
  if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('port-sign-mac: this changes the keychains of the user, so it runs on a computer of GitHub only');
  return fs.mkdtempSync(path.join(os.tmpdir(), 'port-signer-'));
}

/** Puts a certificate with its key into a keychain of its own, and lets `codesign` use it without asking a person. */
function intoKeychain(folder, both, password) {
  const keychain = path.join(folder, 'signer.keychain-db');
  const lock = randomBytes(16).toString('hex');
  const security = (...words) => {
    const { status, signal, stdout } = spawnSync('security', words, { encoding: 'utf8', timeout: LONGEST_CALL_MS, stdio: ['ignore', 'pipe', 'inherit'] });
    // An error of Node names the whole command, and these have passwords in them.
    if (status !== 0) throw new Error(`port-sign-mac: security ${words[0]} ended with ${status ?? signal}`);
    return stdout;
  };
  security('create-keychain', '-p', lock, keychain);
  security('set-keychain-settings', keychain);
  security('unlock-keychain', '-p', lock, keychain);
  security('import', both, '-k', keychain, '-P', password, '-T', '/usr/bin/codesign');
  // Else a window asks whether codesign may use the key.
  security('set-key-partition-list', '-S', 'apple-tool:,apple:,codesign:', '-s', '-k', lock, keychain);
  const known = [...security('list-keychains', '-d', 'user').matchAll(/"([^"]+)"/g)].map(([, place]) => place);
  security('list-keychains', '-d', 'user', '-s', keychain, ...known);
}

/** Before a build of an hour, and not after it. */
function tryIdentity(who, folder) {
  const identity = identityOf(who);
  const trial = path.join(folder, 'trial');
  fs.copyFileSync('/usr/bin/true', trial);
  sign(identity, [trial]);
  if (!isSignedBy(identity, trial)) throw new Error('port-sign-mac: this computer does not sign with its new identity');
  console.log(`port-sign-mac: this computer has the identity ${identity}, and signs with it`);
}

function takeCertificate() {
  const folder = folderOfSigner();
  const { APPLE_CERTIFICATE_BASE64: text, APPLE_CERTIFICATE_PASSWORD: password } = process.env;
  if (!text || !password) throw new Error('port-sign-mac: nobody set APPLE_CERTIFICATE_BASE64 and APPLE_CERTIFICATE_PASSWORD, so nothing can be signed');
  const both = path.join(folder, 'both.p12');
  try {
    fs.writeFileSync(both, Buffer.from(text, 'base64'), { mode: 0o600 });
    intoKeychain(folder, both, password);
  } finally {
    fs.rmSync(both, { force: true });
  }
  tryIdentity('released', folder);
}

function makeThrowaway() {
  const folder = folderOfSigner();
  const [settings, key, certificate, both] = ['settings.txt', 'key.pem', 'certificate.pem', 'both.p12'].map((name) => path.join(folder, name));
  const password = randomBytes(16).toString('hex');
  try {
    fs.writeFileSync(settings, `[req]\ndistinguished_name = name\nx509_extensions = signer\nprompt = no\n[name]\nCN = ${THROWAWAY}\n[signer]\nbasicConstraints = critical, CA:false\nkeyUsage = critical, digitalSignature\nextendedKeyUsage = critical, codeSigning\n`);
    const openssl = (...words) => run('/usr/bin/openssl', words);
    openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '8', '-config', settings, '-keyout', key, '-out', certificate);
    openssl('pkcs12', '-export', '-name', THROWAWAY, '-inkey', key, '-in', certificate, '-out', both, '-passout', `pass:${password}`);
    intoKeychain(folder, both, password);
  } finally {
    for (const file of [key, both]) fs.rmSync(file, { force: true });
  }
  tryIdentity('throwaway', folder);
}

function main() {
  const [first = '', ...rest] = process.argv.slice(2);
  if (first === 'make-throwaway') return makeThrowaway();
  if (first === 'take-certificate') return takeCertificate();
  const who = first.startsWith('--as=') ? first.slice('--as='.length) : '';
  const identity = identityOf(who);
  const [what, app, bundles] = rest;
  if (what === 'pack' && bundles) return pack(who, identity, path.resolve(app), path.resolve(bundles));
  if (what === 'app' && app) return signApp(identity, path.resolve(app));
  if (rest.length === 0 || what === 'pack' || what === 'app') throw new Error('port-sign-mac: use --as=<throwaway|released> <folder>..., app <app> or pack <app> <folder of the bundler>');
  return sign(identity, rest.map((place) => path.resolve(place)));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
