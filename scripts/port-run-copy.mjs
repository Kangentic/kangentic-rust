/**
 * Runs a program from a copy, so that Cargo can replace the program meanwhile. Windows replaces none that runs, and
 * `cargo run -p kangentic-app -- screens` runs for minutes. A check beside it then failed with "failed to remove file".
 * Cargo starts this as its runner: `cargo run ...FROM_A_COPY -p <crate> -- <words>`.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = fileURLToPath(import.meta.url);
/** What Cargo is told to run a program this way. Its own switches come before the `--` of the program's. */
export const FROM_A_COPY = ['--config', `target.'cfg(all())'.runner=['node', '${HERE.replaceAll('\\', '/')}']`];

const gone = (place) => fs.rmSync(place, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });

/** The program puts what it makes beside itself, such as the page of the artifact viewer. That goes beside the real one. */
function handOver(from, to, isCopy) {
  for (const name of fs.readdirSync(from)) {
    if (isCopy(name)) continue;
    gone(path.join(to, name));
    fs.renameSync(path.join(from, name), path.join(to, name));
  }
}

/** The program's own exit code. */
export function runFromACopy(program, words) {
  // Below the build folder, because the program looks for its checkout above itself.
  const beside = path.dirname(path.resolve(program));
  const folder = path.join(beside, `run-copy-${process.pid}`);
  const copy = path.join(folder, path.basename(program));
  fs.mkdirSync(folder, { recursive: true });
  try {
    fs.copyFileSync(program, copy);
    const { status, error } = spawnSync(copy, words, { stdio: 'inherit', windowsHide: true });
    if (error) throw error;
    handOver(folder, beside, (name) => name === path.basename(copy));
    return status ?? 1;
  } finally {
    gone(folder);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === HERE) {
  const [program, ...words] = process.argv.slice(2);
  process.exitCode = runFromACopy(program, words);
}
