// Remembers on which files scripts/port-check.mjs passed. A card runs it before its last commit, and Code Review
// starts with it on the same files. For a card that reaches most crates that was an hour for a known answer.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const NOTE = 'target/port-check.passed.json';

/**
 * The id git would give all files as they are now, committed or not, or undefined when git cannot say. So it stays
 * the same when open changes are committed. It works on a copy of the index, and a commit beside it is not disturbed.
 */
export function filesNow(root) {
  const git = (args, env = {}) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-check-'));
  try {
    const copy = path.join(folder, 'index');
    fs.copyFileSync(path.resolve(root, git(['rev-parse', '--git-path', 'index'])), copy);
    git(['add', '--all'], { GIT_INDEX_FILE: copy });
    return git(['write-tree'], { GIT_INDEX_FILE: copy });
  } catch {
    return undefined;
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

/** When the check passed on these files, compared with the same commit. That commit decides which crates it covers. */
export function passedAt(root, { files, mergeBase }) {
  try {
    const note = JSON.parse(fs.readFileSync(path.join(root, NOTE), 'utf8'));
    return files !== undefined && note.files === files && note.mergeBase === mergeBase ? note.at : undefined;
  } catch {
    return undefined;
  }
}

/** Keeps a pass, unless a file changed while the check ran. */
export function rememberPass(root, { files, mergeBase }) {
  if (files === undefined || filesNow(root) !== files) return;
  fs.writeFileSync(path.join(root, NOTE), JSON.stringify({ files, mergeBase, at: new Date().toISOString() }));
}
