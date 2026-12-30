// Fails when a crate that has to stay small has grown past its limit.
//
//   node scripts/port-crate-size.mjs           fails on a crate over its limit
//   node scripts/port-crate-size.mjs --count   the lines of each crate, largest first
//
// The compiler holds a whole crate in memory at once, and `cargo test` compiles it twice at the same time. Nine tasks that build beside each
// other share one computer, so its largest crate decides how many of them fit. These crates connect all the others, and each task is
// tempted to leave its code there. A subject's code lies in the crate of its subject.
//
// It counts every line of Rust below `src`, tests too, because the test program is one of the two.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** The crates with a limit, by folder. Raise none to get a change through: move code to its subject's crate. */
export const LIMITS = {
  'crates/app': 39_000,
  'crates/main/core': 59_000,
};

/** The lines of all Rust files below a folder. */
export function linesBelow(folder) {
  let lines = 0;
  for (const entry of fs.readdirSync(folder, { withFileTypes: true, recursive: true })) {
    if (entry.isFile() && entry.name.endsWith('.rs')) lines += fs.readFileSync(path.join(entry.parentPath, entry.name), 'utf8').split('\n').length - 1;
  }
  return lines;
}

/** What to say about each crate that is over its limit, or that is gone while its limit stands. */
export function tooLarge(root, limits = LIMITS) {
  return Object.entries(limits).flatMap(([folder, limit]) => {
    const source = path.join(root, folder, 'src');
    if (!fs.existsSync(source)) return [`${folder} is not there. Give the limit in scripts/port-crate-size.mjs its new folder`];
    const lines = linesBelow(source);
    return lines <= limit ? [] : [`${folder} has ${lines} lines of Rust, and ${limit} are allowed. Move code to the crate of its subject`];
  });
}

/** The folders below `crates/` that hold a crate. */
function crateFolders(folder) {
  const inside = fs.readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isDirectory() && !['src', 'tests', 'target', 'node_modules'].includes(entry.name));
  return [...(fs.existsSync(path.join(folder, 'Cargo.toml')) ? [folder] : []), ...inside.flatMap((entry) => crateFolders(path.join(folder, entry.name)))];
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  if (process.argv.includes('--count')) {
    const counted = crateFolders(path.join(root, 'crates')).filter((folder) => fs.existsSync(path.join(folder, 'src')))
      .map((folder) => [path.relative(root, folder).split(path.sep).join('/'), linesBelow(path.join(folder, 'src'))]);
    for (const [folder, lines] of counted.sort(([, one], [, other]) => other - one)) console.log(`${String(lines).padStart(7)}  ${folder}${folder in LIMITS ? `  (at most ${LIMITS[folder]})` : ''}`);
  } else {
    const found = tooLarge(root);
    for (const line of found) console.error(`port-crate-size: ${line}`);
    if (found.length > 0) process.exitCode = 1;
    else console.log(`port-crate-size: ${Object.keys(LIMITS).length} crates are within their limits`);
  }
}
