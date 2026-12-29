// Compiles what stands before sccache. before-sccache.rs says why. And takes out of its folder what nobody asked for.
//
// Not in libraries.mjs, because the cache of the outside libraries is made anew whenever that file changes.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const ENDING = process.platform === 'win32' ? '.exe' : '';

/** Gives back its place. It lies in a folder of its own, as `rustc` too, because that folder comes first in PATH for `dx`. */
export function makeFront(root) {
  const folder = path.join(root, 'dist', 'port-ci', 'before-sccache');
  const program = path.join(folder, `before-sccache${ENDING}`);
  fs.mkdirSync(folder, { recursive: true });
  execFileSync('rustc', ['--edition', '2024', path.join(root, 'scripts', 'port-ci', 'before-sccache.rs'), '-o', program], { stdio: 'inherit' });
  fs.copyFileSync(program, path.join(folder, `rustc${ENDING}`));
  return program;
}

/**
 * Takes out what was not used since a time. A new cache begins with the last one, so without this each would carry the answers of all
 * before it, and the 10 GB of GitHub would push out what every job needs. sccache renews the time of a file it answers from.
 */
export function dropUnused(folder, since) {
  if (!Number.isFinite(since) || since <= 0) throw new Error('Nobody knows since when. Run: node scripts/port-ci.mjs sccache');
  const files = fs.readdirSync(folder, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => path.join(entry.parentPath, entry.name));
  const old = files.filter((file) => fs.statSync(file).mtimeMs < since);
  if (old.length === files.length) throw new Error('No answer was used, so an empty cache would be saved');
  for (const file of old) fs.rmSync(file, { force: true });
  return { kept: files.length - old.length, dropped: old.length };
}
