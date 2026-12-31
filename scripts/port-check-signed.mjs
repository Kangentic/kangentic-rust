/**
 * The gate of a signed package: every program and library in it has a valid signature with a timestamp, by us or by Microsoft.
 *
 *   node scripts/port-check-signed.mjs --as=<throwaway|released> <file or folder>...
 *
 * `package --signed` calls it for the finished installer and for what 7-Zip found in it, and the trial for the installed folder, which
 * has the uninstaller too. It fails when it finds nothing to look at. A certificate of the account lasts for days, so a file
 * without a timestamp would be refused by Windows soon after the release.
 */
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { programsIn, signaturesOf, THROWAWAY } from './port-sign-windows.mjs';

/** Whose libraries are packed as they come. */
const OTHERS = /^Microsoft (?:Corporation|Windows\b.*)$/;

/** What is wrong with the files, one line each. `who` is the kind of signer that the package was made with. */
export function faultsOf(signatures, who) {
  if (signatures.length === 0) return ['there is no program in it'];
  const faults = signatures.flatMap(({ file, status, kind, signer, hasTimestamp }) => {
    if (status !== 'Valid') return [`${file} has no valid signature: ${status}`];
    // One in a catalog of Windows is good on this computer, and says nothing of another.
    if (kind !== 'Authenticode') return [`${file} has its signature not in itself: ${kind}`];
    if (!hasTimestamp) return [`${file} has a signature without a timestamp`];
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
  const signatures = signaturesOf(programsIn(places));
  for (const { file, status, signer, hasTimestamp } of signatures) console.log(`  ${status}${hasTimestamp ? '' : ', no timestamp'}  ${signer ?? 'nobody'}  ${file}`);
  const faults = faultsOf(signatures, who);
  if (faults.length > 0) {
    for (const fault of faults) console.log(`::error::${fault}`);
    throw new Error(`port-check-signed: ${faults.length} faults, so this package goes nowhere`);
  }
  console.log(`port-check-signed: all ${signatures.length} programs and libraries are signed, with a timestamp`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
