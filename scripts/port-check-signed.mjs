/**
 * The gate of a signed package: every program and library in it has a valid signature with a timestamp, by us or by Microsoft. On a
 * Mac it is always by us, and asks for the hardened runtime, as Apple does.
 *
 *   node scripts/port-check-signed.mjs --as=<throwaway|released> <file or folder>...
 *
 * `package --signed` calls it for the finished installer and for what lies in it, and the trial for the installed app, which
 * has the uninstaller of Windows too. It fails when it finds nothing to look at. A certificate of the account lasts for days, so a file
 * without a timestamp would be refused by Windows soon after the release.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { programsOfMac, teamOfTheReleased } from './port-sign-mac.mjs';
import { programsIn, signaturesOf, THROWAWAY } from './port-sign-windows.mjs';

/** Whose libraries are packed as they come. */
const OTHERS = /^Microsoft (?:Corporation|Windows\b.*)$/;
/** Signatures that lie in the file. One in a catalog of Windows is good on this computer, and says nothing of another. */
const IN_THE_FILE = ['Authenticode', 'codesign'];

/** What `codesign` says of a file, as the gate reads it. `error` is what it finds wrong, if it does. */
export function signatureOfMac(file, told, error) {
  const value = (name) => new RegExp(`^${name}=(.*)$`, 'm').exec(told)?.[1];
  const team = value('TeamIdentifier');
  return {
    file,
    status: error ?? 'Valid',
    kind: 'codesign',
    signer: value('Authority') ?? null,
    team: team === 'not set' ? null : team ?? null,
    // The time of the computer itself is under another name.
    hasTimestamp: value('Timestamp') !== undefined,
    // An image has no program in it that could run.
    isHardened: file.endsWith('.dmg') || /^CodeDirectory .*\bflags=\S*\([^)]*\bruntime\b/m.test(told),
  };
}

function signaturesOnMac(places) {
  const images = places.filter((place) => place.endsWith('.dmg') && fs.statSync(place).isFile());
  return [...images, ...programsOfMac(places)].map((file) => {
    const ask = (words) => spawnSync('codesign', [...words, file], { encoding: 'utf8', timeout: 120_000 });
    const checked = ask(['--verify', '--strict']);
    const error = checked.status === 0 ? undefined : (checked.stderr ?? '').trim().split('\n')[0].split(': ').at(-1) || `codesign ended with ${checked.status}`;
    return signatureOfMac(file, ask(['--display', '--verbose=4']).stderr ?? '', error);
  });
}

/** What is wrong with the files, one line each. `who` is the kind of signer that the package was made with, and `team` Apple's name for it. */
export function faultsOf(signatures, who, team = null) {
  if (signatures.length === 0) return ['there is no program in it'];
  const faults = signatures.flatMap(({ file, status, kind, hasTimestamp, isHardened = true, team: found = null }) => {
    if (status !== 'Valid') return [`${file} has no valid signature: ${status}`];
    if (!IN_THE_FILE.includes(kind)) return [`${file} has its signature not in itself: ${kind}`];
    if (!hasTimestamp) return [`${file} has a signature without a timestamp`];
    if (!isHardened) return [`${file} runs without the hardened runtime`];
    if (found !== team) return [`${file} is signed by the team ${found ?? 'of nobody'}, and not by ${team ?? 'one without a team'}`];
    return [];
  });
  const ours = [...new Set(signatures.map(({ signer }) => signer).filter((signer) => signer && !OTHERS.test(signer)))];
  if (ours.length === 0) faults.push('we signed none of it');
  if (ours.length > 1) faults.push(`more than one name of ours signed it: ${ours.join('; ')}`);
  if (who === 'throwaway' && ours.some((name) => name !== THROWAWAY)) faults.push(`a trial is signed by ${ours.join('; ')}`);
  if (who === 'released' && ours.includes(THROWAWAY)) faults.push('a release has the signature of a trial');
  return faults;
}

function main() {
  const [first = '', ...places] = process.argv.slice(2);
  const who = first.replace(/^--as=/, '');
  if (!['throwaway', 'released'].includes(who) || places.length === 0) throw new Error('port-check-signed: use --as=<throwaway|released> <file or folder>...');
  const isMac = process.platform === 'darwin';
  const signatures = isMac ? signaturesOnMac(places) : signaturesOf(programsIn(places));
  for (const { file, status, signer, hasTimestamp } of signatures) console.log(`  ${status}${hasTimestamp ? '' : ', no timestamp'}  ${signer ?? 'nobody'}  ${file}`);
  const faults = faultsOf(signatures, who, isMac && who === 'released' ? teamOfTheReleased() : null);
  if (faults.length > 0) {
    for (const fault of faults) console.log(`::error::${fault}`);
    throw new Error(`port-check-signed: ${faults.length} faults, so this package goes nowhere`);
  }
  console.log(`port-check-signed: all ${signatures.length} programs and libraries are signed, with a timestamp`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
