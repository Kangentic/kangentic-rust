// Compiles what stands before the compiler of a page, so that sccache can work beside `dx`. page-compiler.rs says why.
//
// Not in libraries.mjs, because the cache of the outside libraries is made anew whenever that file changes.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const ENDING = process.platform === 'win32' ? '.exe' : '';

/** Gives back its place. It lies in a folder of its own, as `rustc` too, because that folder comes first in PATH. */
export function makePageCompiler(root) {
  const folder = path.join(root, 'dist', 'port-ci', 'page-compiler');
  const program = path.join(folder, `page-compiler${ENDING}`);
  fs.mkdirSync(folder, { recursive: true });
  execFileSync('rustc', ['--edition', '2024', path.join(root, 'scripts', 'port-ci', 'page-compiler.rs'), '-o', program], { stdio: 'inherit' });
  fs.copyFileSync(program, path.join(folder, `rustc${ENDING}`));
  return program;
}
