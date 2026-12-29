// Makes the start of the public repo from `main`, on COPY, the last commit the desktop repo has too. First come the commits one by
// one, made anew with only the files the desktop repo does not have (scripts/public-start/history.mjs). Then one commit brings the
// rest of the new files, and the last what changes or deletes a file of the desktop repo. So it can be merged back. It pushes
// nothing and touches no remote.
//
//   node scripts/public-start.mjs make [<from>]      writes refs/public/main from <from> (main). Again on a later main: the same way.
//                                                    What is held back stands in public-start.json, beside the scan's list of names
//   node scripts/public-start.mjs make [<from>] --without-history    only the last two commits
//   node scripts/public-start.mjs move <branch> --text <file>   writes refs/public/moved/<branch>: all the branch changed, as one
//                                                    commit on refs/public/main, with that text. Then --apply takes it over
//   node scripts/public-start.mjs switch             in the main checkout, when nothing is open: `main` becomes the clean start, the
//                                                    private notes become a repo of their own in port/, and every branch and tag
//                                                    with the old history goes to refs/archive/, where no push takes it from
//
// The same `main` always gives the same hashes. After a new `make`, run `move` again for the branches that were moved before.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { makeHistory, shownOfFrozen } from './public-start/history.mjs';

// The first two stand in crates/port-tools/repo-tools/src/public_scan.rs too, and so does the place of the list.
/** The last commit that the desktop repo has too. */
const COPY = 'ce556826c5b18db34fb0f5e507440814ce73cd76';
/** The first commit after it in the history that was never cleaned. */
const FIRST_UNCLEANED = '772d1aa6f5866e9f49f31599a4d563016664b6d5';
const LIST = path.join(os.homedir(), '.config', 'kangentic-rust', 'public-scan.json');

const NOTES = 'port';
const START = 'refs/public/main';
/** Where `make` keeps the commit it started from. */
const FROM = 'refs/public/from';
const NEW_FILES = `feat: the desktop app in Rust

The same app as 0.74.0, with the same screens, texts and files. The Rust code is in crates/, in the
folders of src/. This commit has only files that were not there before.
`;
const REST_OF_NEW_FILES = `chore: add the project's rules, skills and scripts as they are today

Also the line in each crate that names the license.
`;
const CHANGED_FILES = `chore: let the project's files speak of the Rust app

What changes or deletes a file that was there before: docs, rules, skills, tests that moved to
tests/app/, and settings. src/ is as it was.
`;

const lines = (text) => text.split('\n').filter(Boolean);

/** What the script does, in the repository at `root`. Each function says what it made. */
export function makeStart(root, { copy = COPY, firstUncleaned = FIRST_UNCLEANED } = {}) {
  const run = (rest, { input, env } = {}) => execFileSync('git', ['-C', root, '-c', 'core.quotepath=false', ...rest], { encoding: 'utf8', input, maxBuffer: 1 << 30, env: { ...process.env, ...env }, stdio: ['pipe', 'pipe', 'pipe'] });
  const git = (...rest) => run(rest).trim();
  const has = (...rest) => spawnSync('git', ['-C', root, ...rest], { stdio: 'ignore' }).status === 0;
  const contains = (tip, commit) => has('merge-base', '--is-ancestor', commit, tip);

  /** A tree made in an index of its own, so that neither the checkout nor its index changes. */
  const treeOf = (from, change) => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'public-start-'));
    const env = { GIT_INDEX_FILE: path.join(folder, 'index') };
    try {
      run(['read-tree', from], { env });
      change((rest, input) => run(rest, { env, input }));
      return run(['write-tree'], { env }).trim();
    } finally {
      fs.rmSync(folder, { recursive: true, force: true });
    }
  };
  const withoutNotes = (from) => treeOf(from, (index) => index(['rm', '-r', '-f', '-q', '--cached', '--ignore-unmatch', '--', NOTES]));
  /** Path, mode and hash of each file. */
  const filesOf = (tree) => new Map(run(['ls-tree', '-r', '-z', tree]).split('\0').filter(Boolean).map((entry) => {
    const [about, file] = entry.split('\t');
    const [mode, , hash] = about.split(' ');
    return [file, `${mode} ${hash}`];
  }));
  /** Everything about a commit comes from here or from `like`, so the same start always has the same hash. */
  const commit = (tree, parent, text, like) => {
    const [name, email, date] = git('log', '-1', '--format=%an%n%ae%n%aI', like).split('\n');
    const env = { GIT_AUTHOR_NAME: name, GIT_AUTHOR_EMAIL: email, GIT_AUTHOR_DATE: date, GIT_COMMITTER_NAME: name, GIT_COMMITTER_EMAIL: email, GIT_COMMITTER_DATE: date };
    return run(['commit-tree', tree, '-p', parent, '-F', '-'], { input: text, env }).trim();
  };
  const changes = (from, to, ...paths) => run(['diff-tree', '-r', '--no-renames', '--raw', '--abbrev=40', from, to, ...paths]);

  /** A new repository takes no push from one whose history is cut. */
  const refuseCutHistory = () => {
    if (git('rev-parse', '--is-shallow-repository') === 'true') throw new Error('the history before the copy is not here, and no new repository takes a push without it. Get it with: git fetch --unshallow --no-tags https://github.com/Kangentic/kangentic.git main');
  };

  /** `list` says what is held back of the old commits. Without one they stay behind. */
  const make = (from = 'main', list = undefined) => {
    // Else a `switch` after a start that failed would take the one before it.
    for (const ref of [START, FROM]) git('update-ref', '-d', ref);
    refuseCutHistory();
    const source = git('rev-parse', '--verify', `${from}^{commit}`);
    if (!contains(source, copy)) throw new Error(`${from} does not come from ${copy.slice(0, 10)}`);
    const before = filesOf(copy);
    const last = withoutNotes(source);
    const after = filesOf(last);
    const added = [...after].filter(([file]) => !before.has(file));
    // Git reads it while it writes the files of the first commit, and without its lines it changes their line ends.
    const first = [...added, ...[...after].filter(([file]) => file === '.gitattributes')];
    const firstTree = treeOf(copy, (index) => index(['update-index', '-z', '--index-info'], first.map(([file, about]) => `${about}\t${file}\0`).join('')));
    const history = list && makeHistory(run, { copy, source, notes: NOTES, older: before, last: after, first: first.slice(added.length), list });
    const one = commit(firstTree, history?.tip ?? copy, history ? REST_OF_NEW_FILES : NEW_FILES, source);
    const shown = history ? shownOfFrozen(run, { copy, tip: one, frozen: history.frozen, last: after }) : [];
    if (shown.length > 0) throw new Error(`${shown.length} old versions of held back files can be seen: ${shown.slice(0, 5).join(', ')}`);
    const two = commit(last, one, CHANGED_FILES, source);

    const wanted = filesOf(source);
    for (const file of [...wanted.keys()]) if (file.startsWith(`${NOTES}/`)) wanted.delete(file);
    const got = filesOf(two);
    const differs = [...new Set([...wanted.keys(), ...got.keys()])].filter((file) => wanted.get(file) !== got.get(file));
    if (differs.length > 0) throw new Error(`the start is not ${from} without ${NOTES}/: ${differs.slice(0, 5).join(', ')}`);
    if (changes(copy, two, '--', 'src') !== '') throw new Error('src/ is not what it was in the copy');
    if (contains(two, firstUncleaned)) throw new Error('the old history is in it');
    git('update-ref', START, two);
    git('update-ref', FROM, source);
    const touched = lines(changes(one, two)).map((line) => line.split(/\s+/)[4]);
    return { commit: two, kept: history?.count ?? 0, frozen: history?.frozen.size ?? 0, files: got.size, added: added.length, changed: touched.filter((kind) => kind === 'M').length, deleted: touched.filter((kind) => kind === 'D').length };
  };

  const move = (branch, text) => {
    if (text.trim() === '') throw new Error('the text is empty');
    const [from, start] = [git('rev-parse', '--verify', FROM), git('rev-parse', '--verify', START)];
    const tip = git('rev-parse', '--verify', `refs/heads/${branch}^{commit}`);
    const merged = spawnSync('git', ['-C', root, 'merge-tree', '--write-tree', '--name-only', '--no-messages', from, tip], { encoding: 'utf8' });
    const [tree, ...conflicts] = lines(merged.stdout);
    if (merged.status !== 0) throw new Error(`${branch} does not fit on ${from.slice(0, 10)}, from which the start was made. Rebase it there first: ${conflicts.slice(0, 10).join(', ')}`);
    const clean = withoutNotes(tree);
    const moved = commit(clean, start, text, tip);
    const outside = ['--', '.', `:(exclude)${NOTES}`];
    if (changes(from, tree, ...outside) !== changes(start, moved)) throw new Error(`${branch} would not change the same as before`);
    git('update-ref', `refs/public/moved/${branch}`, moved);
    const notes = lines(run(['diff-tree', '-r', '--no-renames', '--name-status', from, tree, '--', NOTES])).map((line) => line.split('\t'));
    return { commit: moved, tree, files: lines(changes(start, moved)).length, notes };
  };

  /** Where a branch is checked out, if it is. */
  const worktreeOf = (branch) => {
    const found = run(['worktree', 'list', '--porcelain']).split('\n\n').find((entry) => entry.split('\n').includes(`branch refs/heads/${branch}`));
    return found?.split('\n')[0].replace('worktree ', '');
  };
  const isClean = (folder) => execFileSync('git', ['-C', folder, 'status', '--porcelain'], { encoding: 'utf8' }).trim() === '';
  const mainCheckout = () => run(['worktree', 'list', '--porcelain']).split('\n')[0].replace('worktree ', '');

  /**
   * Takes a moved branch over. What it wrote into the notes goes into their repo, and is not committed there. A note that somebody
   * else changed since the start was made stays, and the branch's version lies beside it. The answer names those.
   */
  const apply = (branch, { commit: moved, tree, notes }) => {
    if (!contains(`refs/heads/${branch}`, firstUncleaned)) throw new Error(`${branch} stands on the clean start already`);
    const notesRepo = path.join(mainCheckout(), NOTES);
    if (notes.length > 0 && !fs.existsSync(path.join(notesRepo, '.git'))) throw new Error(`${notesRepo} is no repo yet. Run switch first`);
    const folder = worktreeOf(branch);
    if (folder && !isClean(folder)) throw new Error(`${folder} has changes that are not committed`);
    const textAt = (tip, file) => (has('cat-file', '-e', `${tip}:${file}`) ? run(['show', `${tip}:${file}`]).replaceAll('\r\n', '\n') : undefined);
    const beside = [];
    for (const [kind, file] of notes) {
      const target = path.join(notesRepo, path.relative(NOTES, file));
      const now = fs.existsSync(target) ? fs.readFileSync(target, 'utf8').replaceAll('\r\n', '\n') : undefined;
      if (now === textAt(tree, file)) continue;
      const isChanged = now !== textAt(FROM, file);
      if (isChanged) beside.push(file);
      if (kind === 'D') {
        if (!isChanged) fs.rmSync(target, { force: true });
      } else {
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.writeFileSync(isChanged ? `${target}.from-${branch.replaceAll('/', '-')}` : target, execFileSync('git', ['-C', root, 'show', `${tree}:${file}`], { maxBuffer: 1 << 30 }));
      }
    }
    git('update-ref', `refs/archive/heads/${branch}`, `refs/heads/${branch}`);
    if (folder) execFileSync('git', ['-C', folder, 'reset', '-q', '--hard', moved]);
    else git('update-ref', `refs/heads/${branch}`, moved);
    return beside;
  };

  const switchOver = () => {
    refuseCutHistory();
    const folder = mainCheckout();
    const inMain = (...rest) => execFileSync('git', ['-C', folder, ...rest], { encoding: 'utf8' }).trim();
    if (inMain('rev-parse', '--abbrev-ref', 'HEAD') !== 'main') throw new Error(`${folder} is not on main`);
    if (!isClean(folder)) throw new Error(`${folder} has changes that are not committed`);
    const [old, start] = [git('rev-parse', 'refs/heads/main'), git('rev-parse', '--verify', START)];
    if (git('rev-parse', FROM) !== old) throw new Error('main has moved since the start was made. Run make again');

    // The notes keep their files where they are, and get a repo there.
    const notes = path.join(folder, NOTES);
    const inNotes = (...rest) => execFileSync('git', ['-C', notes, ...rest], { encoding: 'utf8' }).trim();
    execFileSync('git', ['init', '-q', '-b', 'notes', notes]);
    const first = run(['commit-tree', `${old}:${NOTES}`, '-F', '-'], { input: `docs: the notes as they were at ${old}\n` }).trim();
    git('update-ref', 'refs/public/notes', first);
    inNotes('config', 'core.autocrlf', 'false');
    inNotes('fetch', '-q', folder, 'refs/public/notes');
    git('update-ref', '-d', 'refs/public/notes');
    inNotes('reset', '-q', first);
    const exclude = path.join(folder, git('rev-parse', '--git-common-dir') === '.git' ? '.git' : path.relative(folder, path.resolve(root, git('rev-parse', '--git-common-dir'))), 'info', 'exclude');
    const excluded = fs.existsSync(exclude) ? fs.readFileSync(exclude, 'utf8') : '';
    if (!excluded.split(/\r?\n/).includes(`/${NOTES}/`)) {
      fs.mkdirSync(path.dirname(exclude), { recursive: true });
      fs.writeFileSync(exclude, `${excluded.replace(/\n?$/, '\n')}/${NOTES}/\n`);
    }

    // A worktree of an old branch lacks the check before a push. With the hooks of this checkout it has one, which refuses there.
    if (fs.existsSync(path.join(folder, '.husky', '_', 'pre-push'))) git('config', 'core.hooksPath', path.join(folder, '.husky', '_').replaceAll('\\', '/'));

    // `main` comes last. As long as it is the old one, a run that broke off can be done again.
    const open = [];
    for (const ref of lines(run(['for-each-ref', '--format=%(refname)', '--contains', firstUncleaned, 'refs/heads', 'refs/tags']))) {
      const branch = ref.startsWith('refs/heads/') ? ref.slice('refs/heads/'.length) : undefined;
      if (branch === 'main') continue;
      if (branch !== undefined && worktreeOf(branch)) open.push(branch);
      else {
        git('update-ref', ref.replace('refs/', 'refs/archive/'), ref);
        git('update-ref', '-d', ref);
      }
    }
    git('update-ref', 'refs/archive/heads/main', old);
    // Out of the index first, so that the reset leaves the files of the notes alone.
    inMain('rm', '-r', '-q', '--cached', '--', NOTES);
    inMain('reset', '-q', '--hard', start);
    return { old, start, notes, open };
  };

  return { make, move, apply, switchOver };
}

async function main([what, ...options]) {
  const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
  const start = makeStart(root);
  if (what === 'make') {
    const place = path.join(path.dirname(spawnSync('git', ['config', 'kangentic.publicScanList'], { encoding: 'utf8' }).stdout.trim() || LIST), 'public-start.json');
    const isWithout = options.includes('--without-history');
    if (!isWithout && !fs.existsSync(place)) throw new Error(`${place} is not there, which says what of the old commits is held back. Or say --without-history`);
    const made = start.make(options.find((option) => !option.startsWith('--')), isWithout ? undefined : JSON.parse(fs.readFileSync(place, 'utf8')));
    console.log(`public-start: ${made.commit} has ${made.files} files. ${made.added} are new, and the last commit changes ${made.changed} and deletes ${made.deleted}`);
    if (!isWithout) console.log(`public-start: ${made.kept} commits were made anew, and ${made.frozen} paths show only their last version`);
  } else if (what === 'move' && options.includes('--text')) {
    const [branch] = options;
    const made = start.move(branch, fs.readFileSync(options[options.indexOf('--text') + 1], 'utf8'));
    console.log(`public-start: ${branch} is ${made.commit}, ${made.files} files, and ${made.notes.length} of the notes`);
    if (options.includes('--apply')) {
      const beside = start.apply(branch, made);
      console.log(`public-start: ${branch} stands on the clean start now, and refs/archive/heads/${branch} is as it was`);
      for (const file of beside) console.log(`public-start: CHANGED SINCE: ${file} stays as it is. What the branch wrote is beside it, unless the branch deleted it`);
    }
  } else if (what === 'switch') {
    const made = start.switchOver();
    console.log(`public-start: main is ${made.start} now. The old one is refs/archive/heads/main (${made.old}), and the notes are a repo in ${made.notes}`);
    for (const branch of made.open) console.log(`public-start: STILL OLD: ${branch}. Move it with --apply`);
  } else throw new Error('say make, move or switch. The top of scripts/public-start.mjs has the ways');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await main(process.argv.slice(2)).catch((error) => {
    console.error(`public-start: ${error.stderr?.toString().trim() || error.message}`);
    process.exitCode = 1;
  });
}
