import { describe, expect, it } from 'vitest';
import { candidates, mended, problemsOfTests, testsIn, testsOf } from '../../scripts/port-tests-rows.mjs';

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
    ['leaves a failure open that it does not have', { open: [{ kind: 'no-right', why: 'Nothing holds the clock.' }] }],
    ['leaves a failure open without a reason', { open: [{ kind: 'slow', why: '' }] }],
    ['does harm and leaves a failure open', { harm: 'removes-files', open: [{ kind: 'slow', why: 'No test has that many.' }] }],
  ])('fails on a row that %s', (_, changes) => {
    expect(problemsOfTests([row(changes)], tests)).toHaveLength(1);
  });

  it('asks nothing of a level that another card fills, but a named test has to be there', () => {
    expect(problemsOfTests([row({ level: 'screen', tests: [] })], tests)).toEqual([]);
    const titles = (file: string) => (file === 'tests/app/drag.spec.ts' ? ['a card is dragged'] : undefined);
    const problems = (test: string) => problemsOfTests([row({ level: 'screen', tests: [test] })], tests, { titles });
    expect(problems('tests/app/drag.spec.ts#a card is dragged')).toEqual([]);
    expect(problems('tests/app/drag.spec.ts#a card is thrown')).toHaveLength(1);
    expect(problems('tests/app/gone.spec.ts#a card is dragged')).toHaveLength(1);
  });

  it('gives a test that moved its new place, and leaves one that could be two', () => {
    const moved = mended([row({ tests: ['crates/main/git/tests/all.rs#a_fetch_that_hangs_is_ended'] })], tests);
    expect(moved).toEqual({ changed: [{ id: 'fetch-ends', tests: ['crates/main/git/src/fetch.rs#a_fetch_that_hangs_is_ended'] }], open: [] });
    expect(mended([row({ tests: ['crates/main/git/tests/all.rs#plain'] })], tests).changed).toEqual([{ id: 'fetch-ends', tests: ['crates/main/git/src/fetch.rs#plain'] }]);
    expect(mended([row({ tests: ['crates/shared/all.rs#plain'] })], tests)).toEqual({ changed: [], open: ['fetch-ends: crates/shared/all.rs#plain'] });
    expect(mended([row()], tests)).toEqual({ changed: [], open: [] });
  });

  it('looks for a test in the crates that port the originals of a row', () => {
    const sources = new Map([['kangentic-git', new Set(['src/main/git/fetch.ts'])], ['kangentic-queue', new Set(['src/main/queue.ts'])]]);
    const [found] = candidates([row({ tests: [] })], tests, sources);
    expect(found.crates).toEqual(['kangentic-git']);
    expect(found.tests[0]).toBe('crates/main/git/src/fetch.rs#a_fetch_that_hangs_is_ended');
  });
});
