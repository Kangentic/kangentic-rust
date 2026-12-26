/** Folders that a check made for itself. */
import fs from 'node:fs';

const LOOK_AGAIN_MS = 250;

/**
 * Deletes a folder that a program used until a moment ago. Windows holds the files of a browser for some seconds after
 * its end. `maxRetries` of `rmSync` is no help there: Node 24 does not count that refusal among those it tries again.
 */
export function removeFolder(folder, timeoutMs = 30_000) {
  const end = Date.now() + timeoutMs;
  for (;;) {
    try {
      fs.rmSync(folder, { recursive: true, force: true });
      return;
    } catch (error) {
      if (Date.now() > end) throw error;
    }
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, LOOK_AGAIN_MS);
  }
}
