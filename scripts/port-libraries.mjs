// Asks `cargo tools libraries` for the outside libraries that another worktree has compiled, and gives it those of this one.
// How a copy is made and when Cargo takes nothing of it stands in crates/port-tools/repo-tools/src/libraries.rs.
//
// Neither ever stops a build: without a copy Cargo compiles them itself.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

/** The folder that says whether something of each kind was built. The words are those of the command. */
const KINDS = { program: 'debug', page: 'wasm-dev' };

/** Whether Cargo has built this kind here. Asking the command would cost a second. */
const hasBuilt = (root) => (kind) => fs.existsSync(path.resolve(root, process.env.CARGO_TARGET_DIR || 'target', KINDS[kind], '.fingerprint'));

/** Not in the container or on GitHub, where no other worktree is, nor in the folder for the VM, which has no Cargo. */
const canAsk = (root) => !process.env.CI && fs.existsSync(path.join(root, 'Cargo.toml'));

function ask(root, words, start) {
  const { status, error } = start('cargo', ['tools', 'libraries', ...words], { cwd: root, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true });
  if (status !== 0) console.log(`The finished libraries stay where they are${error ? `: ${error.message}` : ''}. Cargo compiles what is missing.`);
}

/** Before the first build of a worktree, for the kinds that this build needs. */
export function takeLibraries(root, kinds = Object.keys(KINDS), start = spawnSync) {
  const missing = kinds.filter((kind) => !hasBuilt(root)(kind));
  if (missing.length > 0 && canAsk(root)) ask(root, ['take', ...missing], start);
}

/** After a good build. It copies only when the shelf has none for these versions, or clearly fewer. */
export function keepLibraries(root, start = spawnSync) {
  if (Object.keys(KINDS).some(hasBuilt(root)) && canAsk(root)) ask(root, ['keep'], start);
}
