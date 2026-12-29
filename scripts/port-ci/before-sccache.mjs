// Compiles what stands before sccache. before-sccache.rs says why.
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
