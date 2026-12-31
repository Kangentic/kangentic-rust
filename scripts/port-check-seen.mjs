// Remembers on which files scripts/port-check.mjs passed. A large card runs it with --own before its last commit, and Code Review
// starts with --short on the same files. Then the answer is known, and nothing runs again. A pass of --short is never kept.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const NOTE = 'target/port-check.passed.json';
/** A pass of the changed crates alone says nothing about the ones that use them. So it is kept apart, and no whole check reads it. */
const OWN_NOTE = 'target/port-check.passed-own.json';
const noteOf = (root, onlyOwn) => path.join(root, onlyOwn ? OWN_NOTE : NOTE);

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
export function passedAt(root, { files, mergeBase, onlyOwn }) {
  try {
    const note = JSON.parse(fs.readFileSync(noteOf(root, onlyOwn), 'utf8'));
    return files !== undefined && note.files === files && note.mergeBase === mergeBase && !note.owed ? note.at : undefined;
  } catch {
    return undefined;
  }
}

/**
 * The files it passed on last, when that was, and what is different now, or undefined when nobody can say. `owed` names the
 * crates whose tests failed then, or that changed while it ran, and the steps that failed without saying anything of a crate.
 */
export function lastGood(root, { files, onlyOwn }) {
  if (files === undefined) return undefined;
  try {
    const { files: were, at, owed } = JSON.parse(fs.readFileSync(noteOf(root, onlyOwn), 'utf8'));
    const changed = changedBetween(root, were, files);
    return changed && { files: were, at, owed, changed };
  } catch {
    return undefined;
  }
}

/** What is different between two states of the files, or undefined when nobody can say. */
export function changedBetween(root, before, after) {
  if (before === undefined || after === undefined) return undefined;
  try {
    const args = ['-C', root, 'diff-tree', '-r', '--name-only', '--no-renames', '-z', before, after];
    return execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'] }).split('\0').filter(Boolean);
  } catch {
    return undefined;
  }
}

/** Keeps a pass on the files as they were when the check began. `owed` names the crates and steps it does not hold for. */
export function rememberPass(root, { files, mergeBase, onlyOwn }, owed) {
  if (files === undefined) return;
  fs.writeFileSync(noteOf(root, onlyOwn), JSON.stringify({ files, mergeBase, at: new Date().toISOString(), owed }));
}
