// Clears stale parts of Rust's cache for quick rebuilds. Cargo never does it: each crate leaves a folder
// for every way it was built, and a worktree reached 7 GB of them in 90 minutes. A build that wants
// a cleared one again compiles that crate from the start, and nothing else changes. Half of what is left
// belongs to crates the card never edits, and Cargo does not compile those again, so they go at once.
//
// port-check.mjs calls this before its builds and when its checks are done.
import fs from 'node:fs';
import path from 'node:path';

const STALE_MINUTES = 40;
// A build that runs beside this one may be writing.
const IN_USE_MINUTES = 2;

function folders(parent) {
  try {
    return fs.readdirSync(parent, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => path.join(parent, entry.name));
  } catch {
    return [];
  }
}

/**
 * Deletes the cache folders under `target` that no build wrote to for 40 minutes, and answers how many went.
 * With `edited`, the names of the crates the branch changes, every other crate of the port goes after 2 minutes.
 */
export function pruneIncremental(target, { edited, now = Date.now() } = {}) {
  const kept = edited && new Set(edited.map((name) => name.replaceAll('-', '_')));
  // A folder is the crate's name and a hash. A test program has its file's name, so its crate is not known.
  const isSettled = (cache) => {
    const crate = path.basename(cache).replace(/-[^-]*$/, '');
    return kept !== undefined && crate.startsWith('kangentic_') && !kept.has(crate);
  };
  // target/<profile>/incremental, and target/<triple>/<profile>/incremental when a build names its system.
  const profiles = folders(target).flatMap((folder) => [folder, ...folders(folder)]);
  let removed = 0;
  for (const cache of profiles.flatMap((profile) => folders(path.join(profile, 'incremental')))) {
    try {
      const minutes = isSettled(cache) ? IN_USE_MINUTES : STALE_MINUTES;
      if (now - fs.statSync(cache).mtimeMs < minutes * 60_000) continue;
      fs.rmSync(cache, { recursive: true, force: true });
      removed += 1;
    } catch {
      // A build that runs now holds it open. The next check gets it.
    }
  }
  return removed;
}
