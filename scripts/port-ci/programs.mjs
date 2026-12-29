// The programs that the end to end tests start, built once for all parts of them, with the page of the app inside.
//
// `port-ci.mjs programs` builds them at the place the test container has too, and `port-box.mjs specs` hands them in with
// PORT_BOX_PROGRAMS. The compiler gets the words of scripts/port-box/inside.mjs, so its answers come out of the cache of `main`.
import fs from 'node:fs';
import path from 'node:path';
import { PROGRAMS } from './steps.mjs';

export const BUILD = ['build', '--locked', ...PROGRAMS.flatMap((name) => ['-p', name])];

/** The files that this build makes, from what `cargo metadata` says of the crates. */
export function programFiles(packages) {
  return PROGRAMS.flatMap((name) => {
    const programs = (packages.find((member) => member.name === name)?.targets ?? []).filter((target) => target.kind.includes('bin') && !target['required-features']);
    if (programs.length === 0) throw new Error(`The crate ${name} has no program`);
    return programs.map((target) => target.name);
  });
}

/**
 * Puts the page where the build of the app takes it from.
 *
 * The page's build has written the stylesheet into the crate of the look. `main` compiled the programs, which draw nothing with it,
 * beside an empty one, and with another one the compiler would not find its answers for that crate and all above it.
 */
export function putPageInside(root, page) {
  const screens = path.join(root, 'crates', 'app', 'screens');
  fs.rmSync(screens, { recursive: true, force: true });
  fs.cpSync(page, screens, { recursive: true });
  fs.writeFileSync(path.join(root, 'crates', 'renderer', 'kit', 'styles', 'built.css'), '');
}

/** Copies the programs into a folder of their own, and gives back how many megabytes they are. */
export function keepPrograms(files, from, folder) {
  fs.rmSync(folder, { recursive: true, force: true });
  fs.mkdirSync(folder, { recursive: true });
  for (const name of files) fs.copyFileSync(path.join(from, name), path.join(folder, name));
  return Math.round(files.reduce((total, name) => total + fs.statSync(path.join(folder, name)).size, 0) / 1024 ** 2);
}
