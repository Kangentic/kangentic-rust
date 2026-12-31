// Fails when a crate that has to stay small has grown past its limit, or is compiled twice for its tests.
//
//   node scripts/port-crate-size.mjs           fails on a crate over its limit
//   node scripts/port-crate-size.mjs --count   the lines of each crate, largest first
//
// The compiler holds a whole crate in memory at once. Nine tasks that build beside each other share one computer, so its largest crate
// decides how many of them fit. These crates connect all the others, and each task is tempted to leave its code there. A subject's code
// lies in the crate of its subject.
//
// It counts every line of Rust below `src` and `tests`, because the test program is the larger one.
//
// A crate with a test program beside its unit tests (`[[test]]`, or a folder `tests/`) is compiled twice at the same moment: once
// with its unit tests, and once as that program takes it. So these have none.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isEntrypoint } from './lib/is-entrypoint.mjs';

/** The crates with a limit, by folder. Raise none to get a change through: move code to its subject's crate. */
export const LIMITS = {
  'crates/app': 40_000,
  'crates/main/core': 51_900,
};

/** The lines of all Rust files below a folder, and none when it is not there. */
export function linesBelow(folder) {
  if (!fs.existsSync(folder)) return 0;
  let lines = 0;
  for (const entry of fs.readdirSync(folder, { withFileTypes: true, recursive: true })) {
    if (entry.isFile() && entry.name.endsWith('.rs')) lines += fs.readFileSync(path.join(entry.parentPath, entry.name), 'utf8').split('\n').length - 1;
  }
  return lines;
}

/** The lines of a crate. A file in `tests` can be part of its unit tests, by `#[path]`. */
export const linesOf = (crate) => linesBelow(path.join(crate, 'src')) + linesBelow(path.join(crate, 'tests'));

/** Whether Cargo makes a test program of the crate besides the one of its unit tests. */
function isCompiledTwice(folder) {
  const manifest = fs.readFileSync(path.join(folder, 'Cargo.toml'), 'utf8');
  return /^\[\[test\]\]/m.test(manifest) || (fs.existsSync(path.join(folder, 'tests')) && !/^autotests\s*=\s*false/m.test(manifest));
}

/** What to say about each crate that is over its limit, or that is gone while its limit stands. */
export function tooLarge(root, limits = LIMITS) {
  return Object.entries(limits).flatMap(([folder, limit]) => {
    const crate = path.join(root, folder);
    if (!fs.existsSync(path.join(crate, 'src'))) return [`${folder} is not there. Give the limit in scripts/port-crate-size.mjs its new folder`];
    const lines = linesOf(crate);
    return [
      ...(lines <= limit ? [] : [`${folder} has ${lines} lines of Rust, and ${limit} are allowed. Move code to the crate of its subject`]),
      ...(isCompiledTwice(crate) ? [`${folder} has a test program beside its unit tests, so Cargo compiles it twice at once. Name the tests in its main.rs or lib.rs with #[path], or give them a crate`] : []),
    ];
  });
}

/** The folders below `crates/` that hold a crate. */
function crateFolders(folder) {
  const inside = fs.readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isDirectory() && !['src', 'tests', 'target', 'node_modules'].includes(entry.name));
  return [...(fs.existsSync(path.join(folder, 'Cargo.toml')) ? [folder] : []), ...inside.flatMap((entry) => crateFolders(path.join(folder, entry.name)))];
}

if (isEntrypoint(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  if (process.argv.includes('--count')) {
    const counted = crateFolders(path.join(root, 'crates')).filter((folder) => fs.existsSync(path.join(folder, 'src')))
      .map((folder) => [path.relative(root, folder).split(path.sep).join('/'), linesOf(folder)]);
    for (const [folder, lines] of counted.sort(([, one], [, other]) => other - one)) console.log(`${String(lines).padStart(7)}  ${folder}${folder in LIMITS ? `  (at most ${LIMITS[folder]})` : ''}`);
  } else {
    const found = tooLarge(root);
    for (const line of found) console.error(`port-crate-size: ${line}`);
    if (found.length > 0) process.exitCode = 1;
    else console.log(`port-crate-size: ${Object.keys(LIMITS).length} crates are within their limits`);
  }
}
