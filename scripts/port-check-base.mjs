// Decides what scripts/port-check.mjs has to look at again.
//
// Two states of the files are known to be good: `main`, and the one this check passed on last in this checkout. A crate
// that is the same as in one of them, with everything it is built from, passes again. So the check compares with the one
// that leaves fewer crates to look at. After a rebase or a review that is often the last pass.

/** The crates with one of these files. */
export const cratesWith = (files, members) => new Set([...members].filter(([, { folder }]) => files.some((file) => file.startsWith(`${folder}/`))).map(([name]) => name));

/**
 * The crates that changed, and every crate that depends on one of them. With `own`, the crates of a branch, no other than those. One of
 * them that did not change itself is still in when it depends on one that did: `changed` may be only what is new since the last pass.
 * What is `owed` from last time is always in, also when the branch did not change it.
 */
export function affectedBy({ changed, members, everything = false, own, owed = [] }) {
  const affected = everything ? new Set(members.keys()) : cratesWith(changed, members);
  for (let size = -1; size !== affected.size;) {
    size = affected.size;
    for (const [name, { dependsOn }] of members) if (dependsOn.some((dependency) => affected.has(dependency))) affected.add(name);
  }
  if (own) for (const name of affected) if (!own.has(name)) affected.delete(name);
  for (const name of owed) if (members.has(name)) affected.add(name);
  return affected;
}

/** A branch that changed more crates than this plays them on GitHub. One crate takes about a minute here when nothing else builds. */
const MOST_HERE = 3;
/** Both are built from nearly all. */
const LARGEST = ['kangentic-app', 'kangentic-core'];

/** Whether the crates a branch changed are too much for a computer on which other cards build too. */
export const isForGitHub = (edited) => edited.size > MOST_HERE || LARGEST.some((name) => edited.has(name));

/** On how many Windows computers. 57 crates took one of them 39 minutes, and a job there has 60. */
const partsFor = (count) => (count > 30 ? 6 : count > 10 ? 3 : 1);

/** What starts them there. `trial/<word>` is the branch that /run-on-github pushes. */
export const runOnGitHub = (edited) => `gh workflow run rust-part.yml --repo Kangentic/kangentic-rust --ref trial/<word> -f run=crates -f parts=${partsFor(edited.size)} -f lines=true -f names="${[...edited].map((name) => name.replace(/^kangentic-/, '')).join(' ')}" -f id=<word>`;

/** The first of those with the fewest crates to look at. */
export function closest(candidates) {
  return candidates.reduce((best, one) => (one.affected.size < best.affected.size ? one : best));
}

/**
 * What the next check owes: the crates whose tests failed, and the names of the steps that say nothing about a crate
 * (`runsAgain`). All other crates are good then. Undefined when another step failed, and then it owes everything.
 */
export function owedAfter(failures) {
  const owed = new Set();
  for (const { label, isTests, runsAgain, text } of failures) {
    if (runsAgain) {
      owed.add(label);
      continue;
    }
    // Cargo ends with this list when everything compiled and some tests failed.
    const list = isTests ? /^error: (\d+) targets? failed:\r?\n((?: +`.*`\r?\n?)+)/m.exec(text) : null;
    if (!list) return undefined;
    const names = [...list[2].matchAll(/`-p (\S+)/g)].map(([, name]) => name);
    if (names.length !== Number(list[1])) return undefined;
    for (const name of names) owed.add(name);
  }
  return owed.size > 0 ? [...owed] : undefined;
}

/**
 * The crates to count when lines are open: the ones with those lines and all that use them directly. `open` is what
 * port-lines.mjs said. One with open lines may have been counted while a test of it failed, and then nothing was kept of it.
 */
export function toCountAgain({ open, members, counted }) {
  const own = [...members].filter(([, { folder }]) => open.includes(`no test runs ${folder}/`)).map(([name]) => name);
  return [...members].filter(([name, { dependsOn }]) => !counted.includes(name) && (own.includes(name) || dependsOn.some((dependency) => own.includes(dependency)))).map(([name]) => name);
}

const libraries = (lock) => new Set([...lock.replaceAll('\r', '').matchAll(/\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\nsource = /g)].map(([, name, version]) => `${name} ${version}`));

/** Whether a library that was there has gone or has another version now. A new one is used only by the crate that names it. */
export function changesALibrary(before, after) {
  const now = libraries(after);
  return [...libraries(before)].some((library) => !now.has(library));
}
