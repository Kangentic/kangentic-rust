// What `port-coverage.mjs --check` asks about the place of a crate below crates/. The folders follow the original's src/, so somebody
// who knows a file there finds its port in the folder of the same name.
import path from 'node:path';

/** Stand-ins for JavaScript libraries. Nothing in src/ has a folder for them, because they were packages. */
export const LIBRARIES = 'crates/libraries/';

/**
 * The folder of originals that a crate's place stands for: the deepest one that is there on the way to it. `crates/main/git/core`
 * stands for `src/main/git`. Undefined where not even the first folder has a counterpart.
 */
export function standsFor(place, folders) {
  const below = place.replace(/^crates\//, '');
  for (let part = below; part !== '.'; part = path.posix.dirname(part)) {
    const found = [`src/${part}`, `packages/${part}`].find((folder) => folders.has(folder));
    if (found) return found;
  }
  return undefined;
}

/** Folders of the original that hold one folder for each part of the app. */
const HOLDS_ALL = new Set(['src/main', 'src/renderer', 'src/renderer/components', 'src/main/agent/adapters', 'src/main/boards/adapters']);

/** Folders of the original that are named for no subject. What one crate of the page uses of them lies in that crate, so its place says nothing. */
const NAMED_FOR_NOTHING = ['src/renderer/hooks/', 'src/renderer/lib/', 'src/renderer/utils/'];
const OF_THE_PAGE = ['crates/renderer/', LIBRARIES];

/** Every folder that holds an original, at any depth. */
export function foldersOf(originals) {
  const folders = new Set();
  for (const file of originals) for (let folder = path.posix.dirname(file); folder !== '.'; folder = path.posix.dirname(folder)) folders.add(folder);
  return folders;
}

/**
 * Which crates cover an original from outside the folder their place stands for. `exceptions` maps `<crate> <file or folder>` to its
 * reason. `wide` maps a crate whose place says no more than one of the folders in `HOLDS_ALL` to its reason, because such a place
 * would allow it everything.
 */
export function misplaced(crates, originals, { exceptions, wide }) {
  const folders = foldersOf(originals);
  const used = new Set();
  const problems = [];
  for (const { name, place, sources } of crates) {
    if (sources.length === 0) continue;
    const isOfPage = OF_THE_PAGE.some((one) => place.startsWith(one));
    const folder = standsFor(place, folders);
    if (HOLDS_ALL.has(folder)) {
      if (Object.hasOwn(wide, name)) used.add(name);
      else problems.push(`${name}: ${place} says no more than ${folder}, so it could cover everything there. Give it a folder, or name it in WIDE of scripts/port-coverage.mjs`);
    }
    for (const source of sources) {
      if (folder !== undefined && source.startsWith(`${folder}/`)) continue;
      if (isOfPage && NAMED_FOR_NOTHING.some((one) => source.startsWith(one))) continue;
      let allowed = source;
      while (allowed !== '.' && !Object.hasOwn(exceptions, `${name} ${allowed}`)) allowed = path.posix.dirname(allowed);
      if (allowed === '.') problems.push(`${name}: ${source} is not below ${folder ?? 'a folder of src/'}, which ${place} stands for. Move it, or name it in ELSEWHERE of scripts/port-coverage.mjs`);
      else used.add(`${name} ${allowed}`);
    }
  }
  for (const key of [...Object.keys(exceptions), ...Object.keys(wide)]) if (!used.has(key)) problems.push(`${key}: this exception of scripts/port-coverage.mjs is not needed any more`);
  return problems;
}

/**
 * Which crates of `libraries/` need something of the app. They may use each other and the plain `helpers` of `shared/`. The app's
 * texts and the way to its core lie in `shared/` too, and are none. `forTests` are allowed as dev-dependencies. It asks for
 * direct dependencies only.
 */
export function needsTheApp(crates, { helpers, forTests }) {
  const placeOf = new Map(crates.map(({ name, place }) => [name, place]));
  return crates.filter(({ place }) => place.startsWith(LIBRARIES)).flatMap(({ name, dependencies }) => dependencies.filter((one) => {
    const place = placeOf.get(one.name);
    if (place === undefined || (one.kind === 'dev' && forTests.includes(one.name))) return false;
    return !place.startsWith(LIBRARIES) && !helpers.includes(one.name);
  }).map((one) => `${name}: a stand-in for a library knows nothing of the app, and it depends on ${one.name}. Whoever uses it hands that in`));
}

/**
 * Files below crates/ that no crate has. A rebase over the move leaves a new file in the old folder of its crate, and nothing compiles
 * it. The page that says what a group of crates is for belongs to none of them.
 */
export function strays(files, crates) {
  const folders = crates.map(({ place }) => `${place}/`);
  return files.filter((file) => !file.endsWith('/README.md') && !folders.some((folder) => file.startsWith(folder)))
    .map((file) => `${file} is in no crate, so nothing compiles it. Move it to the folder its crate has now`);
}

/** Crates in the folder of another one. Cargo allows it, and then nobody can tell whose a file is. */
export function nested(crates) {
  return crates.flatMap(({ name, place }) => crates.filter((outer) => place.startsWith(`${outer.place}/`))
    .map((outer) => `${name}: ${place} lies in the folder of ${outer.name}. Give each a folder of its own beside the other`));
}
