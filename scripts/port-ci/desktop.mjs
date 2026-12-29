// Tries to merge this commit with the main branch of the desktop repo, which this code goes back into one day. It only reads.
//
// It warns and never fails: the desktop repo moves by itself, and a pull request here is not at fault for that.
//
// The fetch goes into a repository of its own, made for it and removed after it, which borrows the objects of this one. A fetch
// with a depth writes into the repository where history ends, and all worktrees of a checkout share that: run in one, it cut the
// history of every other.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const DESKTOP = 'https://github.com/Kangentic/kangentic.git';
/** Where this repo left the desktop's. Given to Git by name, because the two may share no other history. */
export const LEFT_AT = 'ce556826c5b18db34fb0f5e507440814ce73cd76';
const SHOWN = 20;
/** The job has 20 minutes. A server that stops to answer must not take them, because this never fails. */
const LONGEST = 5 * 60_000;

/** The names of the files in conflict, from what `git merge-tree --write-tree --name-only` prints: the tree, then one file a line. */
export function conflictsIn(output) {
  const [head] = output.split('\n\n');
  return [...new Set(head.split('\n').slice(1).filter(Boolean))];
}

function git(args, environment = {}) {
  const { status, stdout, stderr, error } = spawnSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true, timeout: LONGEST, env: { ...process.env, ...environment } });
  return { status, stdout: (stdout ?? '').trim(), reason: error?.message ?? (stderr ?? '').trim().split('\n').at(-1) };
}

export function desktopMerge(root, { desktop = DESKTOP, leftAt = LEFT_AT } = {}) {
  const warning = (text) => `::warning title=Merge with the desktop repo::${text}`;
  const ours = git(['-C', root, 'rev-parse', 'HEAD']).stdout;
  const objects = git(['-C', root, 'rev-parse', '--path-format=absolute', '--git-path', 'objects']).stdout;
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-ci-desktop-'));
  try {
    git(['init', '--quiet', '--bare', folder]);
    const inside = (args) => git(['-C', folder, ...args], { GIT_ALTERNATE_OBJECT_DIRECTORIES: objects });
    let theirs = '';
    for (const what of [leftAt, 'refs/heads/main']) {
      const { status, reason } = inside(['fetch', '--quiet', '--no-tags', '--depth', '1', desktop, what]);
      if (status !== 0) return warning(`The desktop repo could not be read, so nobody knows whether it merges: ${reason}`);
      theirs = inside(['rev-parse', 'FETCH_HEAD']).stdout;
    }
    const { status, stdout, reason } = inside(['merge-tree', '--write-tree', '--name-only', `--merge-base=${leftAt}`, ours, theirs]);
    if (status === 0) return `This commit merges with ${theirs} of the desktop repo.`;
    if (status !== 1) return warning(`git merge-tree did not work: ${reason}`);
    const files = conflictsIn(stdout);
    return [
      warning(`${files.length} files are in conflict with ${theirs} of the desktop repo.`),
      ...files.slice(0, SHOWN).map((file) => `  ${file}`),
      ...(files.length > SHOWN ? [`  and ${files.length - SHOWN} more`] : []),
    ].join('\n');
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}
