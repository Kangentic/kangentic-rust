// Fails when a Rust package the port pulls in, directly or not, has a license we have not cleared, and when a crate of
// this repo does not name ours.
//
//   node scripts/port-licenses.mjs [folder with a Cargo.toml]
//   node scripts/port-licenses.mjs --notices <file>    writes the texts of all that is in a package (port-notices.mjs)
//
// The other half of the library rule, that a package is widely used and maintained, is judged when
// one is added (.claude/rules/rust-port.md).
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { writeNotices } from './port-notices.mjs';

const CLEARED = new Set([
  'MIT', 'MIT-0', 'Apache-2.0', 'Apache-2.0 WITH LLVM-exception', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', '0BSD', 'BSL-1.0',
  'CC0-1.0', 'Unlicense', 'Unicode-3.0',
  // Data only: the certificate roots browsers trust.
  'CDLA-Permissive-2.0',
  // Its terms cover changes to its own files, so take such a package as published and never patch it.
  'MPL-2.0',
]);

/** `(MIT OR Apache-2.0) AND Unicode-3.0`: every part joined by AND needs one cleared choice. */
export function isCleared(license) {
  const tokens = license.replaceAll('/', ' OR ').match(/\(|\)|[^\s()]+/g) ?? [];
  let position = 0;
  const single = () => {
    if (tokens[position] === '(') {
      position += 1;
      const inner = either();
      position += 1;
      return inner;
    }
    let name = tokens[position++];
    if (tokens[position] === 'WITH') name += ` WITH ${tokens[(position += 2) - 1]}`;
    return CLEARED.has(name);
  };
  const every = () => {
    let result = single();
    while (tokens[position] === 'AND') {
      position += 1;
      result = single() && result;
    }
    return result;
  };
  const either = () => {
    let result = every();
    while (tokens[position] === 'OR') {
      position += 1;
      result = every() || result;
    }
    return result;
  };
  return tokens.length > 0 && either() && position === tokens.length;
}

const CHECKOUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url) && process.argv[2] === '--notices') {
  if (!process.argv[3]) throw new Error('name the file to write the notices to');
  const { crates, without } = writeNotices(CHECKOUT, process.argv[3]);
  console.log(`port-licenses: wrote the notices of ${crates} crates. ${without.length} of them have no license file: ${without.join(', ')}`);
} else if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const folder = path.resolve(process.argv[2] ?? CHECKOUT);
  const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1'], { cwd: folder, encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'inherit'] }));
  const outside = packages.filter((entry) => entry.source);
  const refused = outside.filter((entry) => !isCleared(entry.license ?? ''));
  for (const entry of refused) console.error(`port-licenses: ${entry.name} ${entry.version} has the license ${entry.license ?? `file ${entry.license_file ?? 'missing'}`}`);
  if (refused.length > 0) {
    console.error('port-licenses: use another package. If none exists, end your turn on `Needs owner:` and name this one.');
    process.exit(1);
  }
  const unnamed = folder === path.resolve(CHECKOUT) ? packages.filter((entry) => !entry.source && entry.license !== 'AGPL-3.0-only') : [];
  if (unnamed.length > 0) {
    console.error(`port-licenses: write \`license.workspace = true\` below the edition in the Cargo.toml of ${unnamed.map((entry) => entry.name).join(', ')}`);
    process.exit(1);
  }
  console.log(`port-licenses: ${outside.length} packages, every license cleared`);
}
