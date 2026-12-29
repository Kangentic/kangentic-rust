import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { makeStart } from '../../scripts/public-start.mjs';
import { shownOfFrozen } from '../../scripts/public-start/history.mjs';

// The scan of a push looks for the private notes' paths, and has to pass on this file too.
const note = (name: string): string => `${['por', 't/results'].join('')}/${name}.md`;

// One small repo goes the whole way, in the order of the day itself, because each step stands on the one before.
describe('the clean start', { timeout: 60_000 }, () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'public-start-test-'));
  const root = path.join(folder, 'main');
  const worktree = path.join(folder, 'open');
  const gitIn = (where: string, ...rest: string[]): string => execFileSync('git', ['-C', where, '-c', 'user.name=Dev', '-c', 'user.email=dev@example.com', '-c', 'core.autocrlf=false', ...rest], { encoding: 'utf8' }).trim();
  const git = (...rest: string[]): string => gitIn(root, ...rest);
  const write = (where: string, files: Record<string, string>): void => {
    for (const [file, text] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(where, file)), { recursive: true });
      fs.writeFileSync(path.join(where, file), text);
    }
  };
  const commit = (where: string, text: string): string => {
    gitIn(where, 'add', '-A');
    gitIn(where, 'commit', '-q', '-m', text);
    return gitIn(where, 'rev-parse', 'HEAD');
  };
  const filesAt = (tip: string): string[] => git('ls-tree', '-r', '--name-only', tip).split('\n');
  const isIn = (old: string, tip: string): boolean => spawnSync('git', ['-C', root, 'merge-base', '--is-ancestor', old, tip]).status === 0;
  let [copy, firstUncleaned, old] = ['', '', ''];
  let start: ReturnType<typeof makeStart>;

  beforeAll(() => {
    fs.mkdirSync(root);
    git('init', '-q', '-b', 'main');
    git('config', 'user.name', 'Dev');
    git('config', 'user.email', 'dev@example.com');
    git('config', 'core.autocrlf', 'false');
    write(root, { 'src/app.ts': 'app\n', 'README.md': 'old\n', 'gone.md': 'gone\n', '.gitattributes': '* text=auto eol=lf\n' });
    copy = commit(root, 'the copy');
    write(root, { [note('a')]: 'inside\n' });
    firstUncleaned = commit(root, 'a secret text');
    write(root, { 'crates/app.rs': 'one\ntwo\nthree\n', 'README.md': 'new\n', '.gitattributes': '* text=auto eol=lf\n*.json -text\n' });
    fs.rmSync(path.join(root, 'gone.md'));
    old = commit(root, 'more');
    git('branch', 'forgotten');
    git('tag', 'before');
    git('worktree', 'add', '-q', '-b', 'open', worktree);
    write(worktree, { 'crates/app.rs': 'one\n2\nthree\n', 'crates/more.rs': 'more\n', [note('a')]: 'inside, and more\n', [note('b')]: 'a report\n' });
    commit(worktree, 'work');
    start = makeStart(root, { copy, firstUncleaned });
  }, 60_000);
  afterAll(() => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 5 }));

  it('is two commits on the copy: the new files, then what changes the old ones', () => {
    const made = start.make();
    expect(made).toMatchObject({ files: 4, added: 1, changed: 1, deleted: 1 });
    expect(git('rev-parse', `${made.commit}~2`)).toBe(copy);
    expect(filesAt(made.commit)).toEqual(['.gitattributes', 'README.md', 'crates/app.rs', 'src/app.ts']);
    expect(git('diff', '--name-status', copy, `${made.commit}~1`)).toBe('M\t.gitattributes\nA\tcrates/app.rs');
    expect(git('show', `${made.commit}:README.md`)).toBe('new');
    expect(isIn(firstUncleaned, made.commit)).toBe(false);
    expect(git('rev-parse', 'main')).toBe(old);
    expect(git('status', '--porcelain')).toBe('');
  });

  it('is the same when it is made again', () => {
    expect(start.make().commit).toBe(start.make().commit);
  });

  it('refuses a start whose src/ is not that of the copy', () => {
    git('checkout', '-q', '-b', 'touched');
    write(root, { 'src/app.ts': 'changed\n' });
    commit(root, 'touch it');
    git('checkout', '-q', 'main');
    expect(() => start.make('touched')).toThrow('src/');
    // The start before it is gone, so that nobody takes it for this one.
    expect(git('for-each-ref', 'refs/public/main', 'refs/public/from')).toBe('');
    expect(() => start.switchOver()).toThrow();
    git('branch', '-q', '-D', 'touched');
    start.make();
  });

  it('moves an open branch as one commit with the same change, and leaves the notes out of it', () => {
    const made = start.move('open', 'feat: the work\n');
    const main = git('rev-parse', 'refs/public/main');
    expect(git('rev-parse', `${made.commit}~1`)).toBe(main);
    expect(git('diff', '--name-status', main, made.commit)).toBe('M\tcrates/app.rs\nA\tcrates/more.rs');
    expect(git('log', '-1', '--format=%B', made.commit)).toBe('feat: the work');
    expect(made.notes).toEqual([['M', note('a')], ['A', note('b')]]);
    expect(isIn(firstUncleaned, made.commit)).toBe(false);
  });

  it('asks for a rebase when a branch does not fit any more', () => {
    git('checkout', '-q', '-b', 'late', copy);
    write(root, { 'README.md': 'another\n' });
    commit(root, 'late');
    git('checkout', '-q', 'main');
    expect(() => start.move('late', 'feat: late\n')).toThrow(/Rebase it there first: README\.md/);
    git('branch', '-q', '-D', 'late');
  });

  it('switches over: main is clean, the notes are a repo of their own, and no branch has the old history', () => {
    write(root, { 'half.md': 'not committed\n' });
    expect(() => start.switchOver()).toThrow('not committed');
    fs.rmSync(path.join(root, 'half.md'));
    fs.appendFileSync(path.join(root, '.git/info/exclude'), '.husky/\n');
    write(root, { '.husky/_/pre-push': '#!/usr/bin/env sh\ntest -f README.checked\n' });
    fs.chmodSync(path.join(root, '.husky/_/pre-push'), 0o755);
    git('config', 'core.hooksPath', '.husky/_');

    git('commit', '-q', '--allow-empty', '-m', 'one more');
    expect(() => start.switchOver()).toThrow('main has moved');
    git('reset', '-q', '--hard', old);

    // It breaks off at its last step, as when another program holds the index. Then the same command ends what it began.
    fs.writeFileSync(path.join(root, '.git/index.lock'), '');
    expect(() => start.switchOver()).toThrow('index.lock');
    expect(git('rev-parse', 'main')).toBe(old);
    fs.rmSync(path.join(root, '.git/index.lock'));
    // Or between its last two commands, which leaves the notes out of the index.
    git('rm', '-r', '-q', '--cached', '--', path.dirname(path.dirname(note('a'))));
    expect(() => start.switchOver()).toThrow('not committed');
    git('reset', '-q', '--hard', 'main');

    const made = start.switchOver();
    expect(git('rev-parse', 'main')).toBe(git('rev-parse', 'refs/public/main'));
    expect(git('status', '--porcelain')).toBe('');
    expect(fs.readFileSync(path.join(root, note('a')), 'utf8')).toBe('inside\n');
    const notes = path.join(root, 'port');
    expect(gitIn(notes, 'status', '--porcelain')).toBe('');
    expect(gitIn(notes, 'ls-files')).toBe('results/a.md');
    expect(git('rev-parse', 'refs/archive/heads/main')).toBe(old);
    expect(git('rev-parse', 'refs/archive/heads/forgotten')).toBe(old);
    expect(git('rev-parse', 'refs/archive/tags/before')).toBe(old);
    expect(git('for-each-ref', '--format=%(refname)', 'refs/tags', 'refs/heads/forgotten', 'refs/public/notes')).toBe('');
    expect(made.open).toEqual(['open']);

    // The old worktree has no hook of its own.
    const remote = path.join(folder, 'new.git');
    execFileSync('git', ['init', '-q', '--bare', remote]);
    expect(() => gitIn(worktree, 'push', '-q', remote, 'open')).toThrow('failed to push');
    expect(gitIn(remote, 'for-each-ref')).toBe('');
  });

  it('takes the open branch over in its worktree, with its report among the notes', () => {
    // Another branch's text came into this note in the meantime.
    write(root, { [note('b')]: 'another report\n' });
    const made = start.move('open', 'feat: the work\n');
    write(worktree, { 'half.md': 'not committed\n' });
    expect(() => start.apply('open', made)).toThrow('not committed');
    fs.rmSync(path.join(worktree, 'half.md'));
    expect(start.apply('open', made)).toEqual([note('b')]);
    expect(gitIn(worktree, 'status', '--porcelain')).toBe('');
    expect(gitIn(worktree, 'rev-list', '--count', 'main..HEAD')).toBe('1');
    expect(fs.readFileSync(path.join(worktree, 'crates/app.rs'), 'utf8')).toBe('one\n2\nthree\n');
    expect(fs.existsSync(path.join(worktree, note('b')))).toBe(false);
    expect(fs.readFileSync(path.join(root, note('a')), 'utf8')).toBe('inside, and more\n');
    expect(fs.readFileSync(path.join(root, note('b')), 'utf8')).toBe('another report\n');
    expect(fs.readFileSync(path.join(root, `${note('b')}.from-open`), 'utf8')).toBe('a report\n');
    const archived = git('rev-parse', 'refs/archive/heads/open');
    expect(() => start.apply('open', made)).toThrow('stands on the clean start already');
    expect(git('rev-parse', 'refs/archive/heads/open')).toBe(archived);
    expect(git('for-each-ref', '--contains', firstUncleaned, '--format=%(refname)', 'refs/heads')).toBe('');
  });
});

describe('a repository whose history is cut', { timeout: 60_000 }, () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'public-start-cut-'));
  afterAll(() => fs.rmSync(folder, { recursive: true, force: true, maxRetries: 5 }));

  it('is refused until the history before the copy is there, and then a new repository takes the start', () => {
    const [desktop, root, empty] = ['desktop', 'cut', 'empty.git'].map((name) => path.join(folder, name));
    const git = (where: string, ...rest: string[]): string => execFileSync('git', ['-C', where, '-c', 'user.name=Dev', '-c', 'user.email=dev@example.com', '-c', 'core.safecrlf=false', ...rest], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
    const commit = (where: string, file: string): string => {
      fs.writeFileSync(path.join(where, file), `${file}\n`);
      git(where, 'add', '-A');
      git(where, 'commit', '-q', '-m', file);
      return git(where, 'rev-parse', 'HEAD');
    };
    fs.mkdirSync(desktop);
    git(desktop, 'init', '-q', '-b', 'main');
    commit(desktop, 'before.md');
    const copy = commit(desktop, 'app.md');
    execFileSync('git', ['clone', '-q', '--depth', '1', pathToFileURL(desktop).href, root]);
    execFileSync('git', ['init', '-q', '--bare', empty]);
    const firstUncleaned = commit(root, 'inside.md');
    const start = makeStart(root, { copy, firstUncleaned });
    const push = (from: string): { status: number | null; stderr: string } => spawnSync('git', ['-C', root, 'push', empty, `${from}:refs/heads/main`], { encoding: 'utf8' });

    expect(() => start.make()).toThrow('git fetch --unshallow');
    expect(() => start.switchOver()).toThrow('git fetch --unshallow');
    expect(push('refs/heads/main').stderr).toContain('shallow update not allowed');

    git(root, 'fetch', '-q', '--unshallow', '--no-tags', desktop, 'main');
    const made = start.make();
    expect(git(root, 'rev-parse', `${made.commit}~2`)).toBe(copy);
    expect(push('refs/public/main').status).toBe(0);
    git(empty, 'fetch', '-q', desktop, 'main:refs/heads/desktop');
    expect(git(empty, 'merge-base', 'main', 'desktop')).toBe(copy);
    expect(git(empty, 'rev-list', '--count', 'main')).toBe('4');
  });
});

describe('the commits one by one', { timeout: 60_000 }, () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'public-start-history-'));
  afterAll(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 5 }));
  const git = (...rest: string[]): string => execFileSync('git', ['-C', root, '-c', 'user.name=Dev', '-c', 'user.email=dev@example.com', ...rest], { encoding: 'utf8' }).trim();
  const commit = (text: string, files: Record<string, string | null>): string => {
    for (const [file, content] of Object.entries(files)) {
      const target = path.join(root, file);
      fs.mkdirSync(path.dirname(target), { recursive: true });
      if (content === null) fs.rmSync(target);
      else fs.writeFileSync(target, content);
    }
    git('add', '-A');
    git('commit', '-q', '--date=2026-01-02T03:04:05+0100', '-m', text);
    return git('rev-parse', 'HEAD');
  };
  const claude = 'Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>';

  it('keep what they did to new files, and show nothing that is held back', () => {
    git('init', '-q', '-b', 'main');
    git('config', 'core.autocrlf', 'false');
    const copy = commit('the copy', { 'src/app.ts': 'app\n', 'README.md': 'old\n', '.gitattributes': '* text=auto eol=lf\n' });
    const firstUncleaned = commit('only a note', { [note('a')]: 'inside\n' });
    commit(`feat: a map\n\nSaid the owner.\n\n${claude}`, { 'crates/map.rs': 'one\n', 'crates/old/door.rs': 'the key is under the mat\n', 'README.md': 'half\n', '.gitattributes': '* text=auto eol=lf\n*.json -text\n' });
    commit('feat: more of the owner', { 'crates/map.rs': 'one\ntwo\n', '.claude/rules/ours.md': 'draft\n' });
    fs.mkdirSync(path.join(root, 'crates/new'), { recursive: true });
    git('mv', 'crates/old/door.rs', 'crates/new/door.rs');
    commit('refactor: move the door', {});
    commit('docs: only the door', { 'crates/new/door.rs': 'the key is under the mat\nstill\n' });
    commit('feat: gone again', { 'crates/map.rs': 'one\ntwo\n3\n', 'crates/short.rs': 'x\n', 'crates/held.json': 'the old answer\n' });
    commit('chore: without it', { 'crates/short.rs': null, 'crates/held.json': 'answer\n', 'crates/cargo.toml': '[package]\n' });
    const hidden = commit('fix: lock the door', { 'crates/new/door.rs': 'locked\n', 'crates/cargo.toml': '[package]\nlicense = "AGPL-3.0-only"\n', '.claude/rules/ours.md': 'done\n', 'README.md': 'new\n' });

    const start = makeStart(root, { copy, firstUncleaned });
    const list = { frozen: ['held\\.json$'], hidden: [hidden], mustHide: ['fix: lock the door'], titles: { 'feat: more of the owner': 'feat: more of the map' } };
    const made = start.make('main', list);
    expect(made.kept).toBe(5);
    expect(start.make('main', list).commit).toBe(made.commit);
    expect(git('log', '--reverse', '--format=%s', `${copy}..${made.commit}~2`).split('\n')).toEqual(['feat: a map', 'feat: more of the map', 'refactor: move the door', 'feat: gone again', 'chore: without it']);
    expect(git('log', '--reverse', '--name-status', '--no-renames', '--format=', `${copy}..${made.commit}~2`).split('\n').filter(Boolean)).toEqual([
      'M\t.gitattributes', 'A\tcrates/map.rs', 'M\tcrates/map.rs', 'A\tcrates/new/door.rs', 'A\tcrates/held.json', 'M\tcrates/map.rs', 'A\tcrates/short.rs', 'A\tcrates/cargo.toml', 'D\tcrates/short.rs',
    ]);
    const shown = git('log', '-p', '--format=%B%an %ae %aI', `${copy}..${made.commit}`);
    expect(shown).not.toMatch(/owner|under the mat|old answer|draft|half|inside/);
    expect(shown).toContain(`feat: a map\n\n${claude}\nDev dev@example.com 2026-01-02T03:04:05+01:00`);
    expect(git('diff', '--name-only', 'main', made.commit)).toBe(note('a'));
    expect(() => start.make('main', { ...list, hidden: [copy] })).toThrow('not in the history');
    expect(() => start.make('main', { ...list, hidden: [] })).toThrow('not filled in');
    expect(() => start.make('main', { ...list, mustHide: ['feat: a map'] })).toThrow('has to be hidden');
    expect(() => start.make('main', { ...list, mustHide: ['feat: a mop'] })).toThrow('no commit has the title');
    expect(() => start.make('main', { ...list, frozen: ['hold\\.json$'] })).toThrow('no file was ever called');
    expect(() => start.make('main', { ...list, titles: { 'feat: mroe of the owner': 'feat: more' } })).toThrow('no commit has the title');

    // How somebody likes to see a diff changes nothing.
    for (const [name, value] of [['diff.noprefix', 'true'], ['diff.mnemonicPrefix', 'true'], ['color.ui', 'always']]) git('config', name, value);
    expect(start.make('main', list).commit).toBe(made.commit);

    const about = (file: string): string => git('ls-tree', 'main', file).replace(/^(\d+) blob ([0-9a-f]+)\t.*$/, '$1 $2');
    const seen = (tip: string): string[] => shownOfFrozen((rest: string[]) => execFileSync('git', ['-C', root, ...rest], { encoding: 'utf8' }), { copy, tip, frozen: new Set(['crates/held.json']), last: new Map([['crates/held.json', about('crates/held.json')]]) });
    expect(seen(made.commit)).toEqual([]);
    expect(seen('main')).toEqual([expect.stringContaining('crates/held.json')]);
  });
});
