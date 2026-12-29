import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { changedBetween, filesNow, lastGood, passedAt, rememberPass } from '../../scripts/port-check-seen.mjs';

// Each test starts git many times, which takes seconds while other builds run. The limit of the tests is not the hook's.
describe('port-check-seen', { timeout: 60_000 }, () => {
  let root: string;
  const git = (...args: string[]): string => execFileSync('git', ['-C', root, '-c', 'user.name=dev', '-c', 'user.email=dev@example.com', ...args], { encoding: 'utf8' }).trim();
  const write = (file: string, text: string): void => fs.writeFileSync(path.join(root, file), text);

  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'port-check-seen-'));
    git('init', '--quiet');
    write('.gitignore', 'target/\n');
    write('one.rs', 'fn one() {}\n');
    git('add', '--all');
    git('commit', '--quiet', '-m', 'one');
    fs.mkdirSync(path.join(root, 'target'));
  }, 60_000);

  afterEach(() => {
    fs.rmSync(root, { recursive: true, force: true });
  });

  it('knows the files again after they were committed', () => {
    write('one.rs', 'fn one() { two() }\n');
    write('two.rs', 'fn two() {}\n');
    const files = filesNow(root);
    rememberPass(root, { files, mergeBase: 'a' });
    expect(git('status', '--porcelain')).toContain('?? two.rs');

    git('add', '--all');
    git('commit', '--quiet', '-m', 'two');

    expect(filesNow(root)).toBe(files);
    expect(filesNow(root)).toBe(git('rev-parse', 'HEAD^{tree}'));
    expect(passedAt(root, { files: filesNow(root), mergeBase: 'a' })).toMatch(/^\d{4}-.*Z$/);
  });

  it('checks again after a changed, a new and a deleted file', () => {
    rememberPass(root, { files: filesNow(root), mergeBase: 'a' });
    const isKnown = (): boolean => passedAt(root, { files: filesNow(root), mergeBase: 'a' }) !== undefined;

    write('one.rs', 'fn one() { }\n');
    expect(isKnown()).toBe(false);
    write('one.rs', 'fn one() {}\n');
    expect(isKnown()).toBe(true);
    write('new.rs', '');
    expect(isKnown()).toBe(false);
    fs.renameSync(path.join(root, 'new.rs'), path.join(root, 'target', 'new.rs'));
    expect(isKnown()).toBe(true);
    fs.rmSync(path.join(root, 'one.rs'));
    expect(isKnown()).toBe(false);
  });

  it('checks again when the branch is compared with another commit', () => {
    const files = filesNow(root);
    rememberPass(root, { files, mergeBase: 'a' });
    expect(passedAt(root, { files, mergeBase: 'b' })).toBeUndefined();
  });

  it('keeps a pass for the files as they were when one changed while the check ran', () => {
    const files = filesNow(root);
    write('one.rs', 'fn one() { }\n');
    expect(changedBetween(root, files, filesNow(root))).toEqual(['one.rs']);
    rememberPass(root, { files, mergeBase: 'a' }, ['one']);
    expect(passedAt(root, { files: filesNow(root), mergeBase: 'a' })).toBeUndefined();
    expect(lastGood(root, { files: filesNow(root) })).toMatchObject({ files, changed: ['one.rs'], owed: ['one'] });
    // Taken back later, it is still owed: the check may have read it while it was different.
    write('one.rs', 'fn one() {}\n');
    expect(passedAt(root, { files, mergeBase: 'a' })).toBeUndefined();
  });

  it('says what changed since the last pass, whatever the branch is compared with', () => {
    const files = filesNow(root);
    rememberPass(root, { files, mergeBase: 'a' });
    write('one.rs', 'fn one() { }\n');
    write('two.rs', 'fn two() {}\n');
    expect(lastGood(root, { files: filesNow(root) })).toMatchObject({ files, changed: ['one.rs', 'two.rs'] });
    git('add', '--all');
    git('commit', '--quiet', '-m', 'two');
    expect(lastGood(root, { files: filesNow(root) })?.changed).toEqual(['one.rs', 'two.rs']);
  });

  it('keeps which tests failed, and does not take that for a pass', () => {
    const files = filesNow(root);
    rememberPass(root, { files, mergeBase: 'a' }, ['app']);
    expect(passedAt(root, { files, mergeBase: 'a' })).toBeUndefined();
    expect(lastGood(root, { files })).toMatchObject({ files, changed: [], owed: ['app'] });
    rememberPass(root, { files, mergeBase: 'a' });
    expect(passedAt(root, { files, mergeBase: 'a' })).toBeDefined();
    expect(lastGood(root, { files })?.owed).toBeUndefined();
  });

  it('never takes a pass of the changed crates alone for a pass of all, nor the other way round', () => {
    const files = filesNow(root);
    rememberPass(root, { files, mergeBase: 'a', onlyOwn: true });
    expect(passedAt(root, { files, mergeBase: 'a', onlyOwn: true })).toBeDefined();
    expect(passedAt(root, { files, mergeBase: 'a' })).toBeUndefined();
    expect(lastGood(root, { files })).toBeUndefined();

    rememberPass(root, { files, mergeBase: 'a' }, ['app']);
    expect(lastGood(root, { files, onlyOwn: true })?.owed).toBeUndefined();
    expect(lastGood(root, { files })?.owed).toEqual(['app']);
  });

  it('knows nothing where git cannot say', () => {
    fs.rmSync(path.join(root, '.git'), { recursive: true, force: true });
    expect(filesNow(root)).toBeUndefined();
    expect(passedAt(root, { files: undefined, mergeBase: 'a' })).toBeUndefined();
    expect(lastGood(root, { files: undefined })).toBeUndefined();
    expect(changedBetween(root, undefined, 'a')).toBeUndefined();
    fs.writeFileSync(path.join(root, 'target', 'port-check.passed.json'), JSON.stringify({ files: 'a', mergeBase: 'a', at: 'then' }));
    expect(lastGood(root, { files: 'b' })).toBeUndefined();
  });
});
