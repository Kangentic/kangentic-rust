import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { FIRST_UNCLEANED, makeLogReader, makeReader, mayGoThere } from '../../scripts/public-scan.mjs';

interface Finding { commit: string; file?: string; line: number; kind: string }

const list = { names: ['Blue-Heron-App'], weakSpots: ['\\bthe back door is open\\b'] };
const read = makeReader(list, 'casey');
// Put together here, so that no file of the repo holds one whole.
const TOKEN = `ghp_${'a1B2c3D4e5F6'.repeat(3)}`;
const ADDRESS = ['pat', 'somewhere.com'].join('@');
const RANDOM = ['q8Zr2Lw9Xc4V', 'b7Nm1Kj5Hg3F'].join('');
const KEY_FILE = [['-----BEGIN', 'PRIVATE KEY-----'].join(' '), RANDOM.repeat(3), ['-----END', 'PRIVATE KEY-----'].join(' ')];
const NOTES = ['por', 't/results'].join('');

describe('what a line may not show', () => {
  const inFile = (line: string, file = 'crates/app/src/main.rs'): string[] => read(line, { file });

  it('is a home folder of a person', () => {
    expect(inFile('C:\\Users\\casey\\code')).toEqual(['home']);
    expect(inFile('"C:\\\\Users\\\\pat\\\\code"')).toEqual(['home']);
    expect(inFile('/home/pat/code')).toEqual(['home']);
    expect(inFile('/mnt/c/Users/pat/code')).toEqual(['home']);
    expect(inFile('c:\\users\\pat')).toEqual(['home']);
    expect(inFile('PS C:\\Users\\pat>')).toEqual(['home']);
    expect(inFile('/c/users/pat/code')).toEqual(['home']);
    expect(inFile('projects/C--Users-pat-Documents')).toEqual(['home']);
    expect(inFile('it lies in /home/dev. projects/C--Users-dev-code')).toEqual([]);
    expect(inFile('C:\\Users\\dev\\code and /home/dev and /Users/<name>/x')).toEqual([]);
    expect(inFile('https://api.example.com/users/pat and docs/home/pat and /home/.ssh')).toEqual([]);
  });

  it('is only the home folder of this computer in a test, which makes up names', () => {
    expect(inFile('/home/pat/code', 'crates/app/fixtures/paths.json')).toEqual([]);
    expect(inFile('/home/Casey/code', 'crates/app/fixtures/paths.json')).toEqual(['home']);
  });

  it('is an address somebody could have', () => {
    expect(inFile(`write to ${ADDRESS}`)).toEqual(['address']);
    expect(inFile(`mailto:${ADDRESS}`)).toEqual(['address']);
    expect(inFile(`"one\\n${ADDRESS}"`)).toEqual(['address']);
    expect(inFile('the picture tray@2x.png')).toEqual([]);
    expect(inFile('dev@example.com git@github.com:a/b.git support@kangentic.com pat@build.test')).toEqual([]);
    expect(inFile('https://user:secret@raw.somewhere.com/x')).toEqual([]);
    expect(inFile(`Copyright Pat <${ADDRESS}>`, 'THIRD_PARTY_NOTICES')).toEqual([]);
    expect(inFile(`Copyright Pat <${ADDRESS}>`, 'fonts/LICENSE-sans.txt')).toEqual([]);
    expect(inFile(`// ${ADDRESS}`, 'crates/app/src/notice_store.rs')).toEqual(['address']);
  });

  it('is a key, and not a stand-in for one', () => {
    expect(inFile(`token: ${TOKEN}`)).toEqual(['key']);
    expect(inFile(`${TOKEN} xxxxxxxx`)).toEqual(['key']);
    for (const name of ['api_key', 'access_token', 'clientSecret']) expect(inFile(`${name} = "${RANDOM}"`)).toEqual(['key']);
    expect(inFile('api_key = "0123456789abcdef0123456789"')).toEqual([]);
    expect(inFile('token = "a-name-made-of-plain-words"')).toEqual([]);
  });

  it('is the name of another project, however it is written', () => {
    for (const name of ['Blue-Heron-App', 'blue heron app', 'BlueHeronApp', 'blue_heron_app']) expect(inFile(`in ${name}.`)).toEqual(['name']);
    expect(inFile('BlueHeronApplication')).toEqual([]);
  });

  it('is a path in the private notes, and not a name that only looks like one', () => {
    expect(inFile(`see ${NOTES}/start.md`)).toEqual(['notes']);
    expect(inFile(`import '../${NOTES}/hand.mjs'`)).toEqual(['notes']);
    expect(inFile(`path.join(root, '${NOTES.replace('/', "', '")}')`)).toEqual(['notes']);
    expect(inFile('crates/port-tools/results kangentic-port/tools refs/port/tools transport/results')).toEqual([]);
  });

  it('is a word about a weak spot, from the list everywhere and from here only in the text of a commit', () => {
    expect(inFile('// the back door is open')).toEqual(['weakSpot']);
    expect(inFile('// an attacker can read it')).toEqual([]);
    expect(read('an attacker can read it')).toEqual(['weakSpot']);
  });

  it('speaks of the owner only in the text of a commit, because the app has an owner too', () => {
    expect(read('The owner wants it so')).toEqual(['owner']);
    expect(inFile("// the owner's yes")).toEqual([]);
  });
});

describe('what is read of a log', () => {
  const findingsOf = (text: string, isBefore = false): Finding[] => {
    const found: Finding[] = [];
    const reader = makeLogReader(read, { isBefore, found: (one: Finding) => found.push(one) });
    for (const line of text.split('\n')) reader(line);
    return found;
  };
  const text = (...lines: string[]): string => ['\u0001abc', ...lines, '\u0002'].join('\n');
  const added = (file: string, at: number, ...lines: string[]): string => `diff --git a/${file} b/${file}\n--- a/${file}\n+++ b/${file}\n@@ -1,0 +${at},${lines.length} @@\n${lines.map((line) => `+${line}`).join('\n')}`;

  it('names the commit, the file and the line', () => {
    const log = [text('a title', '', 'The owner asked'), added('a.rs', 7, 'fine', '/home/pat/x')].join('\n');
    expect(findingsOf(log)).toEqual([
      { commit: 'abc', line: 3, kind: 'owner' },
      { commit: 'abc', file: 'a.rs', line: 8, kind: 'home' },
    ]);
  });

  it('leaves out what a commit takes away', () => {
    const log = `${text('a title')}\n+++ b/a.rs\n@@ -3,1 +3,1 @@\n-/home/pat/x\n+/home/dev/x`;
    expect(findingsOf(log)).toEqual([]);
  });

  it('takes an added line that looks like a header for what it is', () => {
    const log = `${text('a title')}\n${added('a.patch', 1, '++ b/other.rs', '/home/pat/x')}`;
    expect(findingsOf(log)).toEqual([{ commit: 'abc', file: 'a.patch', line: 2, kind: 'home' }]);
  });

  it('finds a key on the lines below its head, and no head alone', () => {
    expect(findingsOf(`${text('a title')}\n${added('a.pem', 1, ...KEY_FILE)}`)).toEqual([{ commit: 'abc', file: 'a.pem', line: 2, kind: 'key' }]);
    expect(findingsOf(`${text('a title')}\n${added('a.rs', 1, KEY_FILE[0], 'is what it begins with')}`)).toEqual([]);
  });

  it('knows the people of a commit, and lets their addresses be', () => {
    expect(findingsOf(`\u0001abc\u001fPat ${ADDRESS}\na title\n\u0002`)).toEqual([]);
    expect(findingsOf(`\u0001abc\u001fPat ${['pat', 'blue-heron-app.com'].join('@')}\na title\n\u0002`)).toEqual([{ commit: 'abc', line: 0, kind: 'name' }]);
  });

  it('leaves the private notes alone while they are still in the repo, and stops them afterwards', () => {
    const log = `${text('a title')}\n${added(`${NOTES}/a.md`, 1, 'The owner asked', '/home/pat/x')}`;
    expect(findingsOf(log, true)).toEqual([]);
    expect(findingsOf(log).map((one) => one.kind)).toEqual(['notesFile', 'home']);
  });
});

describe('where a push may go', () => {
  /** `old` and `older` are of the history that was never cleaned. */
  const contains = (tip: string): boolean => tip.startsWith('old');

  it('is the archive alone, for the history that was never cleaned', () => {
    expect(mayGoThere({ tip: 'old', there: 'older', contains })).toBe(true);
    expect(mayGoThere({ tip: 'old', there: 'clean', contains })).toBe(false);
    expect(mayGoThere({ tip: 'old', there: undefined, contains })).toBe(false);
  });

  it('is anywhere for the clean one', () => {
    expect(mayGoThere({ tip: 'clean', there: undefined, contains })).toBe(true);
    expect(mayGoThere({ tip: 'clean', there: 'clean', contains })).toBe(true);
  });
});

// Each test starts git and node many times, which takes seconds while other builds run. The hook has a limit of its own.
describe('the script', { timeout: 60_000 }, () => {
  let root = '';
  const git = (...rest: string[]): string => execFileSync('git', ['-C', root, '-c', 'user.name=Dev', '-c', 'user.email=dev@example.com', '-c', 'core.hooksPath=none', '-c', 'core.autocrlf=false', ...rest], { encoding: 'utf8' });
  const scan = (...options: string[]): { status: number | null; stdout: string; stderr: string } => spawnSync(process.execPath, [path.resolve(__dirname, '../../scripts/public-scan.mjs'), ...options], { cwd: root, encoding: 'utf8' });

  beforeAll(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'public-scan-'));
    git('init', '-q', '-b', 'main');
    fs.writeFileSync(path.join(root, '.git', 'list.json'), JSON.stringify(list));
    git('config', 'kangentic.publicScanList', path.join(root, '.git', 'list.json'));
    git('commit', '-q', '--allow-empty', '-m', 'first');
  }, 60_000);
  afterAll(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 5 }));

  it('stops a commit before it is made, and does not repeat what it found', () => {
    fs.writeFileSync(path.join(root, 'notes.md'), `one\n${TOKEN}\n`);
    fs.writeFileSync(path.join(root, '.git', 'message.tmp'), 'feat: a thing\n\nLike in Blue Heron App.\n');
    git('add', 'notes.md');
    const { status, stdout } = scan('--staged', '--message', path.join(root, '.git', 'message.tmp'));
    expect(status).toBe(1);
    expect(stdout).toContain('text, line 3  the name of another project');
    expect(stdout).toContain('notes.md:2  what looks like a key or a token');
    expect(stdout).not.toMatch(/ghp_|heron/i);
    expect(stdout.trimEnd().endsWith('Public scan: failed')).toBe(true);
  });

  /** What a commit of these files shows, made on a branch of its own. */
  const scanOf = (files: Record<string, string | Buffer>, ...rest: string[]): string => {
    git('checkout', '-q', '-f', '-B', 'one', 'main');
    for (const [file, content] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
      fs.writeFileSync(path.join(root, file), content);
    }
    git('add', ...Object.keys(files));
    git('commit', '-q', '-m', 'feat: a thing', ...rest);
    const { stdout } = scan('main..HEAD');
    git('checkout', '-q', '-f', 'main');
    return stdout.trim();
  };

  it('reads the name of a picture and of an empty file, and does not repeat it', () => {
    for (const content of [Buffer.from([137, 80, 0, 1]), '']) {
      expect(scanOf({ 'docs/blue-heron-app.png': content })).toMatch(/^STOP {2}[0-9a-f]{10} docs\/\*\*\*, its name {2}the name of another project\nPublic scan: failed$/);
    }
  });

  it('reads on after a carriage return in the middle of a line', () => {
    expect(scanOf({ 'log.txt': 'one\r/home/pat/x\ntwo\n' })).toContain('log.txt:1  a home folder');
  });

  it('reads a file that only moved, because its old place may not have been looked at', () => {
    git('checkout', '-q', '-f', '-B', 'moved', 'main');
    fs.mkdirSync(path.join(root, 'tests'), { recursive: true });
    fs.writeFileSync(path.join(root, 'tests/a.md'), '/home/pat/x\n');
    git('add', 'tests/a.md');
    git('commit', '-q', '-m', 'test: a thing');
    git('mv', 'tests/a.md', 'a.md');
    git('commit', '-q', '-m', 'refactor: move it');
    expect(scan('HEAD~1..HEAD').stdout).toContain('a.md:1  a home folder');
    git('checkout', '-q', '-f', 'main');
  });

  it('takes back nothing about a large file', () => {
    expect(scanOf({ 'large.md': `see ${NOTES}/start.md\n${'a line\n'.repeat(200_000)}` })).toContain('large.md:1  a path in the private notes');
  });

  it('does not repeat what a list that cannot be read has in it', () => {
    for (const broken of ['{ "names": ["Blue-Heron-App",] }', '{ "names": [], "weakSpots": ["heron("] }']) {
      fs.writeFileSync(path.join(root, '.git', 'broken.json'), broken);
      git('config', 'kangentic.publicScanList', path.join(root, '.git', 'broken.json'));
      const { status, stdout, stderr } = scan('HEAD..HEAD');
      expect(status).toBe(2);
      expect(stdout + stderr).not.toMatch(/heron/i);
    }
    git('config', 'kangentic.publicScanList', path.join(root, '.git', 'list.json'));
  });

  it('passes a commit that shows nothing', () => {
    fs.writeFileSync(path.join(root, 'notes.md'), 'one\n');
    git('add', 'notes.md');
    git('commit', '-q', '-m', 'feat: a thing');
    const { status, stdout } = scan('HEAD~1..HEAD');
    expect(stdout.trim()).toBe('Public scan: passed');
    expect(status).toBe(0);
  });

  it('does not pass when it could not look', () => {
    expect(scan().status).toBe(2);
    expect(scan('nothing..HEAD').status).toBe(2);
    fs.writeFileSync(path.join(root, '.git', 'broken.json'), '{}');
    git('config', 'kangentic.publicScanList', path.join(root, '.git', 'broken.json'));
    const { status, stderr } = scan('HEAD~1..HEAD');
    expect(status).toBe(2);
    expect(stderr).toContain('cannot be read');
  });

  it('looks for everything else where there are no names to give away', () => {
    git('config', 'kangentic.publicScanList', path.join(root, 'nowhere.json'));
    const { status, stdout } = scan('HEAD~1..HEAD');
    expect(status).toBe(0);
    expect(stdout).toContain('there is no list of names here');
  });

  it('reads only what the remote does not have, for a branch that left main a while ago too', () => {
    git('config', 'kangentic.publicScanList', path.join(root, '.git', 'list.json'));
    const remote = path.join(root, '.git', 'remote.git');
    execFileSync('git', ['init', '-q', '--bare', '-b', 'main', remote]);
    const add = (file: string, text: string): void => {
      fs.writeFileSync(path.join(root, file), text);
      git('add', file);
      git('commit', '-q', '-m', 'feat: a thing');
    };
    add('there.md', `${TOKEN}\n`);
    git('branch', 'aside');
    add('later.md', 'on main only\n');
    git('push', '-q', remote, 'main');
    git('checkout', '-q', 'aside');
    add('mine.md', 'clean\n');
    const push = (): string => spawnSync(process.execPath, [path.resolve(__dirname, '../../scripts/public-scan.mjs'), '--pre-push', remote], { cwd: root, encoding: 'utf8', input: `refs/heads/aside ${git('rev-parse', 'HEAD').trim()} refs/heads/aside ${'0'.repeat(40)}\n` }).stdout.trim();
    expect(push()).toBe('Public scan: passed');
    add('mine.md', `clean\n${TOKEN}\n`);
    expect(push()).toMatch(/^STOP .* mine\.md:2 [^\n]*\nPublic scan: failed$/);
  });

  it('reads the name of a pushed branch and the text of a tag', () => {
    const remote = path.join(root, '.git', 'remote.git');
    const none = '0'.repeat(40);
    const answer = (...lines: string[]): string => spawnSync(process.execPath, [path.resolve(__dirname, '../../scripts/public-scan.mjs'), '--pre-push', 'origin', remote], { cwd: root, encoding: 'utf8', input: lines.join('') }).stdout.trim();
    const line = (from: string, to: string): string => `${from} ${git('rev-parse', from).trim()} ${to} ${none}\n`;
    const pushed = (from: string, to: string): string => answer(line(from, to));
    git('tag', '-a', 'v1', '-m', 'Like in Blue Heron App', 'main');
    git('tag', '-a', 'v2', '-m', 'the second', 'main');
    expect(pushed('refs/tags/v1', 'refs/tags/v1')).toMatch(/^STOP .*the text of the tag {2}the name of another project\nPublic scan: failed$/);
    expect(pushed('refs/tags/v2', 'refs/tags/v2')).toBe('Public scan: passed');
    expect(pushed('refs/heads/main', 'refs/heads/blue-heron-app')).toMatch(/^STOP .*the name of the branch/);
    // A branch that is deleted shows nothing, and does not end the look at those after it.
    const deleted = `(delete) ${none} refs/heads/blue-heron-app ${git('rev-parse', 'main').trim()}\n`;
    expect(answer(deleted)).toBe('Public scan: passed');
    expect(answer(deleted, line('refs/tags/v2', 'refs/tags/v2'), line('refs/tags/v1', 'refs/tags/v1'))).toMatch(/^STOP .*the text of the tag/);
  });

  it('lets a path in the notes be in an old version of a file, and not in the last', () => {
    const clean = git('rev-parse', 'HEAD').trim();
    const add = (text: string): void => {
      fs.writeFileSync(path.join(root, 'about.md'), text);
      git('add', 'about.md');
      git('commit', '-q', '-m', 'docs: a thing');
    };
    add(`see ${NOTES}/start.md\n`);
    expect(scan(`${clean}..HEAD`).stdout).toMatch(/about\.md:1  a path in the private notes\nPublic scan: failed/);
    add('see above\n');
    expect(scan(`${clean}..HEAD`).stdout.trim()).toBe('Public scan: passed');
  });

  const checkout = path.resolve(__dirname, '../..');
  const hasOldHistory = spawnSync('git', ['-C', checkout, 'cat-file', '-e', FIRST_UNCLEANED]).status === 0;

  // The public repo does not have that commit, so there is nothing to refuse there.
  it.runIf(hasOldHistory)('refuses a push of the history that was never cleaned, at the address the push goes to', () => {
    const objects = execFileSync('git', ['-C', checkout, 'rev-parse', '--path-format=absolute', '--git-path', 'objects'], { encoding: 'utf8' }).trim();
    fs.writeFileSync(path.join(root, '.git', 'objects', 'info', 'alternates'), `${objects}\n`);
    const [archive, fresh] = ['archive.git', 'fresh.git'].map((name) => path.join(root, '.git', name));
    for (const place of [archive, fresh]) {
      execFileSync('git', ['init', '-q', '--bare', '-b', 'main', place]);
      fs.writeFileSync(path.join(place, 'objects', 'info', 'alternates'), `${objects}\n`);
    }
    execFileSync('git', ['-C', archive, 'update-ref', 'refs/heads/main', FIRST_UNCLEANED]);
    git('remote', 'add', 'origin', archive);
    git('remote', 'set-url', '--push', 'origin', fresh);
    // As git hands it to the hook, which runs the script with both of its words.
    fs.mkdirSync(path.join(root, 'scripts'), { recursive: true });
    fs.copyFileSync(path.join(checkout, 'scripts/public-scan.mjs'), path.join(root, 'scripts/public-scan.mjs'));
    const push = (address: string, to: string) => spawnSync('sh', [path.join(checkout, '.husky/pre-push').replaceAll('\\', '/'), 'origin', address], { cwd: root, encoding: 'utf8', input: `refs/heads/old ${FIRST_UNCLEANED} ${to} ${'0'.repeat(40)}\n` });
    const refused = push(fresh, 'refs/heads/old');
    expect(refused.stderr).toContain('REFUSED');
    expect(refused.status).toBe(1);
    expect(push(archive, 'refs/archive/heads/old')).toMatchObject({ status: 0, stderr: '' });
  });

  it('runs before a push from a worktree where nothing was installed', () => {
    const tracked = execFileSync('git', ['-C', checkout, 'ls-files', '-s', '.husky'], { encoding: 'utf8' }).split('\n').map((line) => line.replace(/ .*\t/, ' '));
    // Git runs a hook only when it may be run, which Windows does not show.
    expect(tracked).toEqual(expect.arrayContaining(['100755 .husky/_/h', '100755 .husky/_/pre-push', '100644 .husky/pre-push']));
    // As husky writes it, so that an install changes nothing.
    expect(fs.readFileSync(path.join(checkout, '.husky/_/pre-push'), 'utf8')).toBe('#!/usr/bin/env sh\n. "$(dirname "$0")/h"');
    expect(fs.readFileSync(path.join(checkout, '.husky/_/h'), 'utf8')).toBe(fs.readFileSync(path.join(checkout, 'node_modules/husky/husky'), 'utf8'));
  });
});
