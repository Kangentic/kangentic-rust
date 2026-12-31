// Asks `cargo tools libraries` for the outside libraries that another worktree has compiled, and gives it those of this one.
// How a copy is made and when Cargo takes nothing of it stands in crates/port-tools/repo-tools/src/libraries.rs.
//
// Neither ever stops a build: without a copy Cargo compiles them itself.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

/** Whether Cargo has built a program here. Then there is nothing to take, and asking would cost a second. */
export function hasBuilt(root, target = process.env.CARGO_TARGET_DIR || 'target') {
  return fs.existsSync(path.join(path.resolve(root, target), 'debug', '.fingerprint'));
}

function ask(root, word) {
  const { status, error } = spawnSync('cargo', ['tools', 'libraries', word], { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true });
  if (status !== 0) console.log(`The finished libraries stay where they are${error ? `: ${error.message}` : ''}. Cargo compiles what is missing.`);
}

/** Before the first build of a worktree. */
export function takeLibraries(root) {
  if (!hasBuilt(root)) ask(root, 'take');
}

/** After a good build. It copies only when the shelf has none for these versions, or clearly fewer. */
export function keepLibraries(root) {
  if (hasBuilt(root)) ask(root, 'keep');
}
