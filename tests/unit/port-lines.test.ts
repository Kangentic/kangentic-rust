import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { asRanges, changedLines, codeOfApp, fromRanges, functionAt, functionsIn, joinRuns, readLcov, testParts, withoutListed } from '../../scripts/port-lines-code.mjs';
import { answerForChanged, answerForLimit, cratesToCount, filesAt, isHeld, joinKept, markOf, notSeenAmongChanged, openAmongChanged, programsOf, putPlugins, readEnvironment, rowsOf, stillTrue, testsMarkOf, toKeep } from '../../scripts/port-lines.mjs';

const rust = (...lines: string[]): string => `${lines.join('\n')}\n`;

describe('which code only tests have', () => {
  it('takes the item below cfg(test), with its other attributes', () => {
    const text = rust('fn real() {}', '#[cfg(test)]', '#[allow(dead_code)]', 'mod tests {', '    fn helper() {}', '}', 'fn after() {}');
    expect(testParts(text).lines).toEqual([[2, 6]]);
  });

  it('ends a field at its comma and a use at its semicolon', () => {
    expect(testParts(rust('struct A {', '    #[cfg(test)]', '    seen: u32,', '    real: u32,', '}', 'fn real() {}')).lines).toEqual([[2, 3]]);
    expect(testParts(rust('#[cfg(test)]', 'use a::b;', 'fn real() {}')).lines).toEqual([[1, 2]]);
  });

  it('keeps code that a build for users can have too', () => {
    expect(testParts(rust('#[cfg(any(test, feature = "devtools"))]', 'fn real() {}')).lines).toEqual([]);
    expect(testParts(rust('#[cfg(not(test))]', 'fn real() {}')).lines).toEqual([]);
    expect(testParts(rust('#[cfg(all(test, windows))]', 'fn helper() {}')).lines).toEqual([[1, 2]]);
    expect(testParts(rust('#[cfg(all(windows, all(unix, test)))]', 'fn helper() {}')).lines).toEqual([[1, 2]]);
    expect(testParts(rust('#[cfg(all(not(test), windows))]', 'fn real() {}')).lines).toEqual([]);
    expect(testParts(rust('#[cfg(all(any(test, unix), windows))]', 'fn real() {}')).lines).toEqual([]);
  });

  it('follows a module of tests into its file, and into the files that one names', () => {
    const code = codeOfApp([
      { file: 'crates/a/src/lib.rs', text: rust('mod work;', '#[cfg(test)]', 'mod helpers;') },
      { file: 'crates/a/src/helpers.rs', text: rust('mod fakes;') },
      { file: 'crates/a/src/helpers/fakes.rs', text: rust('fn fake() {}') },
      { file: 'crates/a/src/work.rs', text: rust('fn work() {}', '#[cfg(test)]', '#[path = "work_checks.rs"]', 'mod tests;') },
      { file: 'crates/a/src/work_checks.rs', text: rust('fn check() {}') },
      { file: 'crates/a/tests/whole.rs', text: rust('fn whole() {}') },
    ]);
    expect([...code.keys()]).toEqual(['crates/a/src/lib.rs', 'crates/a/src/work.rs']);
    expect(code.get('crates/a/src/work.rs')?.isTest(1)).toBe(false);
    expect(code.get('crates/a/src/work.rs')?.isTest(4)).toBe(true);
  });
});

describe('the function a line belongs to', () => {
  const text = rust(
    'impl<T: Fn() -> u32> Drop for Held<T> {', '    fn drop(&mut self) {', '        self.end();', '    }', '}',
    'fn free(text: [u8; 2]) -> u32 {', '    // fn not_this() {', '    fn inner() {}', '    1', '}',
    'trait Files { fn read(&self); }', 'macro_rules! made { () => { fn hidden() {} } }',
  );

  it('names it with its type', () => {
    expect(functionsIn(text).map(({ name, first, last }) => [name, first, last])).toEqual([['Held::drop', 2, 4], ['free', 6, 10], ['inner', 8, 8]]);
  });

  it('gives the innermost one, or none', () => {
    const functions = functionsIn(text);
    expect(functionAt(functions, 3)).toBe('Held::drop');
    expect(functionAt(functions, 8)).toBe('inner');
    expect(functionAt(functions, 9)).toBe('free');
    expect(functionAt(functions, 1)).toBe('(no function)');
  });
});

describe('what the counters say', () => {
  it('takes the highest count of a line that is there more than once', () => {
    const files = readLcov('SF:a.rs\nDA:1,0\nDA:2,4\nend_of_record\nSF:a.rs\nDA:1,3\nDA:2,0\nend_of_record\n');
    expect([...(files.get('a.rs') ?? [])]).toEqual([[1, 3], [2, 4]]);
  });

  it('keeps lines as ranges', () => {
    expect(asRanges([7, 1, 3, 2])).toBe('1-3,7');
    expect(fromRanges('1-3,7')).toEqual([1, 2, 3, 7]);
    expect(fromRanges('')).toEqual([]);
  });

  it('keeps the files of the port only, whatever way the path is written', () => {
    const lcov = 'SF:C:\\Work\\port\\crates\\a\\src\\lib.rs\nDA:1,1\nDA:2,0\nend_of_record\nSF:C:\\other\\crates\\b.rs\nDA:1,1\nend_of_record\n';
    expect(toKeep(lcov, 'c:\\work\\port', () => 'text')).toEqual({ 'crates/a/src/lib.rs': { mark: markOf('text'), run: '1', open: '2' } });
  });

  it('forgets a file that changed, and not one with other line ends', () => {
    const files = { 'a.rs': { mark: markOf('one\ntwo\n'), run: '1', open: '2' } };
    expect(stillTrue(files, codeOfApp([{ file: 'a.rs', text: 'one\r\ntwo\r\n' }])).get('a.rs')).toEqual({ run: new Set([1]), open: new Set([2]) });
    expect(stillTrue(files, codeOfApp([{ file: 'a.rs', text: 'one\nthree\n' }])).size).toBe(0);
  });

  it('joins two runs line by line, and starts anew where the tests of the crate changed', () => {
    const old = { mark: 'm', tests: 'before', run: '1-3', open: '4-5' };
    expect(joinKept({ 'a.rs': old }, {})).toEqual({ 'a.rs': old });
    // Seen by the tests of another crate, and by its own ones as they were.
    expect(joinKept({ 'a.rs': old }, { 'a.rs': { mark: 'm', run: '4', open: '1-3,5' } })).toEqual({ 'a.rs': { ...old, run: '1-4', open: '5' } });
    expect(joinKept({ 'a.rs': old }, { 'a.rs': { ...old, run: '5', open: '1-4' } })).toEqual({ 'a.rs': { ...old, run: '1-3,5', open: '4' } });
    for (const now of [{ ...old, tests: 'after', run: '1', open: '2-5' }, { ...old, mark: 'n', run: '1', open: '2-5' }]) {
      expect(joinKept({ 'a.rs': old }, { 'a.rs': now })).toEqual({ 'a.rs': now });
    }
  });

  it('finds the files at a place, and refuses one without any', () => {
    const files = ['crates/a/src/lib.rs', 'crates/ab/src/lib.rs'];
    expect([...filesAt(files, undefined)]).toEqual(files);
    for (const place of ['crates/a', 'crates\\a\\', './crates/a/src/lib.rs']) expect([...filesAt(files, place)]).toEqual([files[0]]);
    expect(() => filesAt(files, 'crates/b')).toThrow('no code of the app at crates/b');
  });

  it('puts the plugins of the agents beside the programs', () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-lines-'));
    try {
      const plugin = path.join(folder, 'crates', 'main', 'agent', 'adapters', 'opencode', 'plugin');
      fs.mkdirSync(plugin, { recursive: true });
      fs.mkdirSync(path.join(folder, 'crates', 'main', 'agent', 'adapters', 'codex'));
      fs.writeFileSync(path.join(plugin, 'activity.mjs'), 'export {};');
      putPlugins(path.join(folder, 'lines'), folder);
      expect(fs.readdirSync(path.join(folder, 'lines', 'debug', 'plugins'))).toEqual(['opencode']);
      expect(fs.readdirSync(path.join(folder, 'lines', 'debug', 'plugins', 'opencode'))).toEqual(['activity.mjs']);
    } finally {
      fs.rmSync(folder, { recursive: true, force: true });
    }
  });

  it('reads the environment and the programs', () => {
    expect(readEnvironment('info: hello\nA=1=2\r\nB=\'two words\'\n')).toEqual({ A: '1=2', B: 'two words' });
    expect(programsOf('{"executable":"a.exe"}\n{"executable":null}\nnoise\n{"executable":"a.exe"}\n')).toEqual(['a.exe']);
  });
});

describe('what port-check asks for', () => {
  const plain = { manifest: '[dependencies]\nserde.workspace = true\n' };
  const screen = { manifest: '[dependencies]\ndioxus.workspace = true\n' };

  it('holds new lines of code that a test here can run', () => {
    expect(isHeld('crates/main/git/core/src/git.rs', plain)).toBe(true);
    expect(isHeld('crates/renderer/components/board/src/card.rs', screen)).toBe(false);
    expect(isHeld('crates/main/window/src/pushes.rs', plain)).toBe(true);
    expect(isHeld('crates/app/src/screen/app.rs', screen)).toBe(false);
    expect(isHeld('crates/libraries/drag/src/lib.rs', plain)).toBe(false);
  });

  it('counts a crate again when a file of it changed, and not when only its tests or its texts did', () => {
    const text = rust('fn one() {', '    a();', '}');
    const files = [{ file: 'crates/a/src/lib.rs', text }, { file: 'crates/a/tests/main.rs', text }, { file: 'crates/a/src/names.rs', text: 'const A: u8 = 1;\n' }];
    const crates = [{ name: 'a', files, ...plain }];
    const code = codeOfApp(files);
    const run = (mark: string, { name = 'win32', tests }: { name?: string; tests?: string } = {}) => ({ name, files: { 'crates/a/src/lib.rs': { mark, run: '1-3', open: '', tests } } });
    const changed = (file: string, lines = [1]) => new Map([[file, new Set(lines)]]);
    const count = (runs: unknown[], what: Map<string, Set<number>>) => cratesToCount({ crates, code, runs }, what, 'win32');
    expect(count([], changed('crates/a/src/lib.rs'))).toEqual(['a']);
    expect(count([run('old')], changed('crates/a/src/lib.rs'))).toEqual(['a']);
    expect(count([run('old'), run(markOf(text))], changed('crates/a/src/lib.rs'))).toEqual([]);
    // Another system compiles other lines, and a test that ran these can be gone.
    expect(count([run(markOf(text), { name: 'linux' })], changed('crates/a/src/lib.rs'))).toEqual(['a']);
    expect(count([run(markOf(text), { tests: testsMarkOf({ files }, code) })], changed('crates/a/src/lib.rs'))).toEqual([]);
    expect(count([run(markOf(text), { tests: 'of a test that is gone' })], changed('crates/a/src/lib.rs'))).toEqual(['a']);
    expect(count([], changed('crates/a/src/lib.rs', []))).toEqual([]);
    expect(count([], changed('crates/a/tests/main.rs'))).toEqual([]);
    expect(count([], changed('crates/a/src/names.rs'))).toEqual([]);
  });
});

it('marks the tests of a crate, wherever they lie, and not its code', () => {
  const lib = rust('fn one() {}', '#[cfg(test)]', 'mod tests { fn t() {} }');
  const mark = (own: string, whole: string) => {
    const files = [{ file: 'crates/a/tests/main.rs', text: whole }, { file: 'crates/a/src/lib.rs', text: own }];
    return testsMarkOf({ files }, codeOfApp(files));
  };
  const before = mark(lib, 'fn whole() {}');
  expect(mark(lib.replace('one', 'two'), 'fn whole() {}')).toBe(before);
  expect(mark(lib.replaceAll('\n', '\r\n'), 'fn whole() {}')).toBe(before);
  expect(mark(lib.replace('fn t()', 'fn u()'), 'fn whole() {}')).not.toBe(before);
  expect(mark(lib, '')).not.toBe(before);
});

describe('what is left open', () => {
  const file = 'crates/a/src/lib.rs';
  const text = rust('fn one() {', '    a();', '    b();', '}', 'fn two() {', '    c();', '}', 'fn three() {', '    d();', '}', '#[cfg(test)]', 'mod tests { fn t() {} }');
  const code = codeOfApp([{ file, text }]);
  const saw = (run: number[], open: number[]) => new Map([[file, { run: new Set(run), open: new Set(open) }]]);
  const joined = joinRuns(code, [saw([1, 2], [3, 5, 6, 12]), saw([1, 5, 6], [2, 3])]);

  it('joins the runs of two systems, without the tests', () => {
    expect(joined.get(file)?.open).toEqual([{ line: 3, name: 'one' }]);
    expect(joined.get(file)?.run).toEqual(new Set([1, 2, 5, 6]));
  });

  it('names a function that no run compiled', () => {
    expect(joined.get(file)?.notSeen.map(({ name }: { name: string }) => name)).toEqual(['three']);
  });

  it('leaves out a Debug that lists its fields, as a derived one, and counts one that picks what it shows', () => {
    const printer = (body: string) => joinRuns(codeOfApp([{ file, text: rust('impl fmt::Debug for Held {', '    fn fmt(&self, f: &mut fmt::Formatter<\'_>) -> fmt::Result {', `        ${body}`, '    }', '}') }]), [saw([], [2, 3, 4])]).get(file)?.open.length;
    expect(['f.debug_struct("Held").finish_non_exhaustive()', 'f.debug_struct("Held").field("id", &self.id).field("at", &self.row.at).finish()', 'f.write_str("Held")', 'formatter.debug_struct(stringify!($name)).finish_non_exhaustive()'].map(printer)).toEqual([0, 0, 0, 0]);
    expect(['f.debug_struct("Held").field("ids", &self.names()).finish()', 'let ids = self.names(); f.debug_struct("Held").field("ids", &ids).finish()', 'write!(f, "Held({})", self.id)'].map(printer)).toEqual([3, 3, 3]);
  });

  const entry = { file, function: 'one', most: 1, kind: 'other-system', reason: 'Only macOS gives this answer.' };

  it('lets the list explain as many lines as it says, and no more', () => {
    expect(withoutListed(joined, [entry]).left.size).toBe(0);
    const two = joinRuns(code, [saw([1], [2, 3])]);
    expect(rowsOf(file, withoutListed(two, [entry]).left.get(file) ?? [])).toEqual([`${file}: one: 2-3`]);
  });

  it('takes one entry for a whole file, up to its number of lines', () => {
    const two = joinRuns(code, [saw([1], [2, 5, 6])]);
    const whole = (most: number) => withoutListed(two, [{ ...entry, function: '*', most }]);
    expect(whole(3).problems).toEqual([]);
    expect(whole(3).left.size).toBe(0);
    expect(whole(2).left.get(file)).toHaveLength(3);
    expect(withoutListed(two, [entry, { ...entry, function: '*', most: 2 }]).left.size).toBe(0);
    // One with an entry of its own keeps to that, whatever room the file has.
    const over = joinRuns(code, [saw([1], [2, 3, 5])]);
    const left = withoutListed(over, [entry, { ...entry, function: '*', most: 3 }]).left;
    expect(rowsOf(file, left.get(file) ?? [])).toEqual([`${file}: one: 2-3`]);
  });

  it('says what is wrong with the list', () => {
    expect(withoutListed(joined, [entry]).problems).toEqual([]);
    expect(withoutListed(joined, [{ ...entry, reason: ' ' }]).problems).toHaveLength(1);
    expect(withoutListed(joined, [{ ...entry, most: 0, kind: 'later', file: 'gone.rs' }]).problems).toHaveLength(3);
    expect(withoutListed(joined, [entry, entry]).problems).toHaveLength(1);
    expect(withoutListed(joined, [{ ...entry, function: 'gone' }]).problems).toEqual([`${file}: gone: there is no such function`]);
    expect(withoutListed(joined, [{ ...entry, function: '(no function)' }]).problems).toEqual([]);
  });

  it('finds a changed line that nothing runs, and leaves an old one', () => {
    const diff = '--- a/x\n+++ b/crates/a/src/lib.rs\n@@ -3 +3 @@ fn one() {\n-    old();\n+    b();\n@@ -9,2 +8,0 @@\n-gone\n';
    expect(changedLines(diff).get(file)).toEqual(new Set([3]));
    expect(openAmongChanged({ joined, list: [], changed: changedLines(diff) })).toEqual([`${file}: one: 3`]);
    expect(openAmongChanged({ joined, list: [], changed: new Map([[file, new Set([2])]]) })).toEqual([]);
    expect(openAmongChanged({ joined, list: [entry], changed: changedLines(diff) })).toEqual([]);
  });

  it('takes a line for old when only the way to its names changed', () => {
    const changed = (gone: string[], come: string[]) => changedLines(`--- a/x\n+++ b/${file}\n@@ -3,${gone.length} +3,${come.length} @@ fn one() {\n${[...gone.map((line) => `-${line}`), ...come.map((line) => `+${line}`)].join('\n')}\n`).get(file);
    expect(changed(['    crate::queue::push(row);'], ['    crate::git::queue::push(row);'])).toEqual(new Set());
    expect(changed(['pub fn a(row: super::Row) {'], ['pub(crate) fn a(row: crate::tasks::Row) {'])).toEqual(new Set());
    // The longer way broke the line.
    expect(changed(['    crate::push(row, 1);'], ['    crate::git::push(', '        row,', '        1,', '    );'])).toEqual(new Set());
    // Another type, another module of somebody else and another call are changes.
    for (const [gone, come] of [['Row::new()', 'Task::new()'], ['fs::read(a)', 'net::read(a)'], ['crate::push(a)', 'crate::git::pull(a)'], ['say("Open task")', 'say("Opentask")']]) expect(changed([gone], [come]), come).toEqual(new Set([3]));
  });

  it('takes lines for old that came from another file, and not one that is there by chance', () => {
    const block = ['let a = super::one();', '', 'let b = two();', 'if a > b {', '    return None;', '}'];
    const diff = (come: string[]) => ['--- a/old.rs', '+++ /dev/null', '@@ -1,6 +0,0 @@', ...block.map((line) => `-${line}`), '--- a/x', `+++ b/${file}`, `@@ -0,0 +10,${come.length} @@`, ...come.map((line) => `+${line}`), ''].join('\n');
    const moved = ['fn new() {', ...block.map((line) => `    ${line.replace('super', 'crate::rows')}`), '    more();'];
    expect(changedLines(diff(moved)).get(file)).toEqual(new Set([10, 17]));
    expect(changedLines(diff(['    return None;', '}'])).get(file)).toEqual(new Set([10, 11]));
    // It went away once, so a second copy is new.
    expect(changedLines(diff([...block, 'between();', ...block])).get(file)).toEqual(new Set([16, 17, 18, 19, 20, 21, 22]));
  });

  it('reads a removed line that looks like the head of a file as a line', () => {
    const diff = `--- a/x\n+++ b/${file}\n@@ -3,2 +3,2 @@\n--- a/y\n-old();\n+++ b/z\n+b();\n`;
    expect([...changedLines(diff)]).toEqual([[file, new Set([3, 4])]]);
  });

  it('names a changed function that no run compiled, and not an old one', () => {
    expect(notSeenAmongChanged({ joined, changed: new Map([[file, new Set([9])]]) })).toEqual([`${file}: three: 8-10`]);
    expect(notSeenAmongChanged({ joined, changed: new Map([[file, new Set([3])]]) })).toEqual([]);
    expect(notSeenAmongChanged({ joined, changed: new Map([[file, new Set([9])]]), isMine: () => false })).toEqual([]);
  });

  it('holds the share of lines that are run, and takes no number from another commit or one system alone', () => {
    const commit = 'a'.repeat(40);
    const runs = [{ name: 'linux', commit }, { name: 'win32', commit }];
    const ask = (more = {}) => answerForLimit({ joined, left: withoutListed(joined, []).left, runs, commit, least: 80, ...more });
    // Four lines are run and one is open.
    expect(ask()).toEqual({ isGood: true, says: '80.0% of 5 lines are run by a test or in the list, and 80% is the least' });
    expect(ask({ least: 81 })).toMatchObject({ isGood: false });
    expect(ask({ least: 90, left: withoutListed(joined, [entry]).left })).toEqual({ isGood: true, says: expect.stringContaining('Raise LEAST_SHARE in scripts/port-lines.mjs to 100') });
    expect(ask({ runs: runs.slice(1) })).toEqual({ isGood: false, says: expect.stringContaining('no count of linux at') });
    expect(ask({ runs: [runs[0], { name: 'win32', commit: 'b'.repeat(40) }] })).toEqual({ isGood: false, says: expect.stringContaining('no count of win32 at') });
    expect(ask({ joined: new Map(), left: new Map() })).toMatchObject({ isGood: false });
  });

  it('is good only when nothing is open, all is counted and each excuse has its reason', () => {
    const good = { rows: [], uncounted: [], problems: [], notSeen: [] };
    expect(answerForChanged(good)).toEqual({ says: [], isGood: true });
    const { problems } = withoutListed(joined, [{ ...entry, reason: '' }]);
    expect(answerForChanged({ ...good, problems })).toEqual({ says: [`tests/app/lines-not-run.json: ${file}: one: it needs a reason`], isGood: false });
    expect(answerForChanged({ ...good, rows: ['a: b: 3'] })).toMatchObject({ says: ['no test runs a: b: 3', expect.stringContaining('write the test')], isGood: false });
    expect(answerForChanged({ ...good, uncounted: ['a', 'b'] })).toMatchObject({ says: [expect.stringContaining('run a b')], isGood: false });
    expect(answerForChanged({ ...good, notSeen: ['a: b: 3-5'] })).toMatchObject({ says: [expect.stringContaining('no run compiled a: b: 3-5')], isGood: true });
  });
});
