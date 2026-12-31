import { describe, expect, it } from 'vitest';
import { candidates, markedLater, mended, problemsOfTests, testsIn, testsOf } from '../../scripts/port-tests-rows.mjs';

const text = [
  '#[test]',
  'fn plain() {}',
  '#[tokio::test(start_paused = true)]',
  '#[ignore = "needs the VM"]',
  'async fn ends_a_program() {}',
  '// #[test]',
  '// fn only_a_comment() {}',
  '#[expect(clippy::unwrap_used, reason = "a test")]',
  'fn helper() {}',
  'recorded! {',
  '    small_stores "small-stores",',
  '}',
].join('\n');
const crates = [
  { name: 'kangentic-queue', dependsOn: [], files: [{ file: 'crates/main/queue/src/tests.rs', text }] },
  { name: 'kangentic-git', dependsOn: [], files: [{ file: 'crates/main/git/src/fetch.rs', text: '#[test]\nfn a_fetch_that_hangs_is_ended() {}\n#[test]\nfn plain() {}' }] },
];
const tests = testsOf(crates);
const PLAIN = 'crates/main/queue/src/tests.rs#plain';
const row = (changes: Record<string, unknown> = {}) => ({
  id: 'fetch-ends', behavior: 'A fetch that hangs is ended', failures: [{ kind: 'slow', how: 'The server never answers' }], level: 'crate',
  originals: ['src/main/git/fetch.ts'], tests: [PLAIN], ...changes,
});

describe('port-tests-rows', () => {
  it('finds the tests of a file, those a macro makes too, and no helper or comment', () => {
    expect(testsIn(text)).toEqual([
      { name: 'plain', line: 2, isIgnored: false },
      { name: 'ends_a_program', line: 5, isIgnored: true },
      { name: 'small_stores', line: 11, isIgnored: false, recording: 'small-stores' },
    ]);
  });

  it('takes a row whose tests are there, or that says why it has none', () => {
    expect(problemsOfTests([row(), row({ tests: [], untested: 'Only a second computer shows it.' }), row({ open: [{ kind: 'slow', why: 'No test has that many.' }] })], tests)).toEqual([]);
  });

  it.each([
    ['has no test', { tests: [] }],
    ['names one that is gone', { tests: ['crates/main/queue/src/tests.rs#gone'] }],
    ['names one in another way', { tests: ['queue::tests::plain'] }],
    ['names one twice', { tests: [PLAIN, PLAIN] }],
    ['does harm and only gives a reason', { tests: [], untested: 'Hard to show.', harm: 'ends-processes' }],
    ['has a test and says that it has none', { untested: 'Hard to show.' }],
    ['gives an empty reason', { tests: [], untested: ' ' }],
    ['has only a test that never runs here', { tests: ['crates/main/queue/src/tests.rs#ends_a_program'] }],
    ['leaves a failure open and has no list of them', { failures: undefined, open: [{ kind: 'slow', why: 'Nobody wrote it.' }] }],
    ['leaves a failure open that it does not have', { open: [{ kind: 'no-right', why: 'Nothing holds the clock.' }] }],
    ['leaves a failure open without a reason', { open: [{ kind: 'slow', why: '' }] }],
    ['does harm and leaves a failure open', { harm: 'removes-files', open: [{ kind: 'slow', why: 'No test has that many.' }] }],
  ])('fails on a row that %s', (_, changes) => {
    expect(problemsOfTests([row(changes)], tests)).toHaveLength(1);
  });

  it('lets a row of main wait for its test, and no new one, and none that lacks nothing', () => {
    const open = [{ kind: 'slow', why: 'Nobody wrote it.' }];
    const lacking = [{ tests: [] }, { harm: 'removes-files', open }];
    const before = [row({ tests: [] })];
    for (const changes of lacking) {
      const waiting = row({ ...changes, waits: 'test-rest' });
      const lost = row({ tests: ['crates/main/git/src/fetch.rs#gone'] });
      expect(problemsOfTests([waiting], tests, { before: [lost] })).toEqual(['fetch-ends: had its test before this branch, so it cannot wait for one']);
      expect(problemsOfTests([waiting], tests, { before })).toEqual([]);
      expect(problemsOfTests([waiting], tests, { before: [] })).toEqual(['fetch-ends: is new, so its test comes with it']);
      expect(markedLater([row(changes)])).toEqual([{ id: 'fetch-ends', waits: 'test-rest' }]);
      expect(markedLater([waiting])).toEqual([]);
    }
    expect(problemsOfTests([row({ tests: [], waits: 'later' })], tests, { before })).toHaveLength(2);
    for (const changes of [{}, { open }, { tests: [], untested: 'Only a second computer shows it.' }]) {
      const waiting = row({ ...changes, waits: 'test-rest' });
      expect(problemsOfTests([waiting], tests, { before })).toEqual(['fetch-ends: waits for test-rest, and lacks no test']);
      expect(markedLater([waiting])).toEqual([{ id: 'fetch-ends', waits: null }]);
    }
  });

  it('lets a row say that its tests show less than was thought, and not that a new failure has none', () => {
    const admits = row({ harm: 'writes-data', open: [{ kind: 'slow', why: 'Nobody tried it.' }], waits: 'test-rest' });
    expect(problemsOfTests([admits], tests, { before: [row({ harm: 'writes-data' })] })).toEqual([]);
    const fewer = row({ harm: 'writes-data', failures: [] });
    expect(problemsOfTests([admits], tests, { before: [fewer] })).toEqual([expect.stringContaining('cannot wait for one')]);
  });

  it('misses a row that is gone, unless another one names its tests', () => {
    const other = row({ id: 'fetch-hangs' });
    expect(problemsOfTests([other], tests, { before: [row()] })).toEqual([]);
    expect(problemsOfTests([], tests, { before: [row()] })).toEqual([`fetch-ends: is gone. A row that takes its place names its tests too: ${PLAIN}`]);
    expect(problemsOfTests([other], tests, { before: [row({ tests: [], waits: 'test-rest' })] })).toEqual([expect.stringContaining('still waited for a test')]);
  });

  it('takes a test that runs beside one of the container, and any at the level of the container', () => {
    const ends = 'crates/main/queue/src/tests.rs#ends_a_program';
    expect(problemsOfTests([row({ tests: [PLAIN, ends] }), row({ level: 'container', tests: [ends] })], tests)).toEqual([]);
  });

  it('refuses a name that two tests of one file have', () => {
    const twice = testsOf([{ name: 'a', dependsOn: [], files: [{ file: 'crates/a/src/lib.rs', text: 'mod one {\n#[test]\nfn works() {}\n}\nmod two {\n#[test]\nfn works() {}\n}' }] }]);
    expect(problemsOfTests([row({ tests: ['crates/a/src/lib.rs#works'] })], twice)).toEqual([expect.stringContaining('Give each its own name')]);
  });

  it('asks nothing of a level that is not held, but a named test has to be there', () => {
    expect(problemsOfTests([row({ level: 'screen', tests: [] })], tests, { levels: ['crate'] })).toEqual([]);
    expect(problemsOfTests([row({ level: 'screen', tests: [] })], tests)).toEqual(['fetch-ends: no test proves it (screen)']);
    const titles = (file: string) => (file === 'tests/app/drag.spec.ts' ? ['a card is dragged'] : undefined);
    const problems = (test: string) => problemsOfTests([row({ level: 'screen', tests: [test] })], tests, { titles });
    expect(problems('tests/app/drag.spec.ts#a card is dragged')).toEqual([]);
    expect(problems('tests/app/drag.spec.ts#a card is thrown')).toHaveLength(1);
    expect(problems('tests/app/gone.spec.ts#a card is dragged')).toHaveLength(1);
  });

  it('takes a test of the page of one of our own parts', () => {
    const page = 'crates/libraries/drag/tests/page/lists.spec.ts';
    const titles = (file: string) => (file === page ? ['a row is dragged'] : undefined);
    const problems = (test: string) => problemsOfTests([row({ level: 'screen', tests: [test] })], tests, { titles });
    expect(problems(`${page}#a row is dragged`)).toEqual([]);
    expect(problems(`${page}#a row is thrown`)).toHaveLength(1);
    expect(problems('crates/libraries/drag/tests/page/gone.spec.ts#a row is dragged')).toHaveLength(1);
    expect(problems('crates/renderer/board/tests/lists.spec.ts#a row is dragged')).toHaveLength(1);
  });

  it.each(['screens', 'end_to_end/files'])('takes a test in Rust of %s at each level, by its title with or without the group', (folder) => {
    const file = `crates/port-tools/screen-tests/tests/${folder}/drag.rs`;
    const text = 'pub const FILE: File = File::free(&[\n    ("The board > a card is dragged", dragged),\n    ("Settings > Behavior shows one value", shown),\n]);\n// a card is thrown\n';
    const textOf = (asked: string) => (asked === file ? text : undefined);
    for (const level of ['logic', 'container', 'screen', 'whole-program']) {
      const problems = (test: string) => problemsOfTests([row({ level, tests: [test] })], tests, { textOf });
      for (const name of ['a card is dragged', 'The board > a card is dragged', 'Settings > Behavior shows one value']) expect(problems(`${file}#${name}`), name).toEqual([]);
      expect(problems(`${file}#a card is thrown`)).toEqual([`fetch-ends: there is no test ${file}#a card is thrown`]);
      expect(problems(`${file}#a card`)).toHaveLength(1);
      expect(problems(`${file.replace('drag', 'gone')}#a card is dragged`)).toHaveLength(1);
    }
  });

  it('finds the sentence of a check of the real window in its program', () => {
    const texts = new Map([['crates/app/drive/drive.mjs', "// said('moved nothing');\nsaid('moved a card\\'s place');"], ['crates/main/pane/checks.rs', 'check("a page is drawn")']]);
    const problems = (test: string) => problemsOfTests([row({ level: 'screen', tests: [test] })], tests, { textOf: (file: string) => texts.get(file) });
    expect(problems("crates/app/drive/drive.mjs#moved a card's place")).toEqual([]);
    expect(problems('crates/main/pane/checks.rs#a page is drawn')).toEqual([]);
    expect(problems('crates/app/drive/drive.mjs#moved a column')).toEqual(['fetch-ends: no check says crates/app/drive/drive.mjs#moved a column']);
    expect(problems('crates/app/gone.mjs#moved a card')).toHaveLength(1);
    // A part of a word, and a sentence that only a comment has.
    for (const sentence of ['a car', 'oved', 'moved nothing']) expect(problems(`crates/app/drive/drive.mjs#${sentence}`)).toHaveLength(1);
    expect(problemsOfTests([row({ tests: ['crates/main/pane/checks.rs#a page is drawn'] })], tests, { textOf: (file: string) => texts.get(file) })).toHaveLength(1);
  });

  it('gives a test that moved its new place, and leaves one that could be two', () => {
    const moved = mended([row({ tests: ['crates/main/git/tests/all.rs#a_fetch_that_hangs_is_ended'] })], tests);
    expect(moved).toEqual({ changed: [{ id: 'fetch-ends', tests: ['crates/main/git/src/fetch.rs#a_fetch_that_hangs_is_ended'] }], open: [] });
    expect(mended([row({ tests: ['crates/main/git/tests/all.rs#plain'] })], tests).changed).toEqual([{ id: 'fetch-ends', tests: ['crates/main/git/src/fetch.rs#plain'] }]);
    expect(mended([row({ tests: ['crates/shared/all.rs#plain'] })], tests)).toEqual({ changed: [], open: ['fetch-ends: crates/shared/all.rs#plain'] });
    expect(mended([row()], tests)).toEqual({ changed: [], open: [] });
    // Only a crate elsewhere has a test of that name. A crate that moved has it in the same file.
    const elsewhere = 'crates/shared/time/src/late.rs#a_fetch_that_hangs_is_ended';
    expect(mended([row({ tests: [elsewhere] })], tests)).toEqual({ changed: [], open: [`fetch-ends: ${elsewhere}`] });
    expect(mended([row({ tests: ['crates/git/src/fetch.rs#plain'] })], tests).changed).toEqual([{ id: 'fetch-ends', tests: ['crates/main/git/src/fetch.rs#plain'] }]);
    // What a program says is no test in Rust.
    expect(mended([row({ tests: ['crates/app/drive/drive.mjs#moved a card', 'crates/main/pane/checks.rs#a page is drawn'] })], tests)).toEqual({ changed: [], open: [] });
  });

  it('looks for a test in the crates that port the originals of a row', () => {
    const sources = new Map([['kangentic-git', new Set(['src/main/git/fetch.ts'])], ['kangentic-queue', new Set(['src/main/queue.ts'])]]);
    const [found] = candidates([row({ tests: [] })], tests, sources);
    expect(found.crates).toEqual(['kangentic-git']);
    expect(found.tests[0]).toBe('crates/main/git/src/fetch.rs#a_fetch_that_hangs_is_ended');
  });
});
