/**
 * The folders of crates/ follow the original's src/. Without this check the next crate goes wherever its author likes, and a
 * stand-in for a library slowly learns what the app is.
 */
import { describe, expect, it } from 'vitest';
import { misplaced, needsTheApp, nested, strays } from '../../scripts/port-places.mjs';

const originals = ['src/renderer/components/board/e.tsx', 'src/main/git/a.ts', 'src/main/git/deep/b.ts', 'src/main/index.ts', 'src/main/notes/c.ts', 'packages/protocol/src/d.ts'];
const none = { exceptions: {}, wide: {} };
const crate = (name: string, place: string, sources: string[]) => ({ name, place, sources });

describe('the place of a crate', () => {
  it('allows what lies in the folder of the same name, or below it', () => {
    expect(misplaced([
      crate('core', 'crates/main/git/core', ['src/main/git/a.ts', 'src/main/git/deep/b.ts']), crate('protocol', 'crates/protocol', ['packages/protocol/src/d.ts']),
      crate('kit', 'crates/libraries/kit', []),
    ], originals, none)).toEqual([]);
  });

  it('refuses what lies beside it, unless somebody said why', () => {
    const crates = [crate('deep', 'crates/main/git/deep', ['src/main/git/a.ts', 'src/main/notes/c.ts'])];
    expect(misplaced(crates, originals, none)).toHaveLength(2);
    expect(misplaced(crates, originals, { exceptions: { 'deep src/main/git': 'why', 'deep src/main/notes/c.ts': 'why' }, wide: {} })).toEqual([]);
  });

  it('allows what comes from a folder that is named for no subject', () => {
    const helper = 'src/renderer/utils/lanes.ts';
    expect(misplaced([crate('board', 'crates/renderer/components/board', ['src/renderer/components/board/e.tsx', helper])], [...originals, helper], none)).toEqual([]);
    // No part of the core takes from there.
    expect(misplaced([crate('core', 'crates/main/git/core', [helper])], [...originals, helper], none)).toHaveLength(1);
  });

  it('refuses a place that would allow everything', () => {
    const crates = [crate('start', 'crates/main/start', ['src/main/index.ts'])];
    expect(misplaced(crates, originals, none)[0]).toContain('says no more than src/main');
    expect(misplaced(crates, originals, { exceptions: {}, wide: { start: 'why' } })).toEqual([]);
    expect(misplaced([crate('new', 'crates/renderer/components/new', ['src/renderer/components/board/e.tsx'])], originals, none)[0]).toContain('says no more than src/renderer/components');
  });

  it('refuses an exception that nobody needs any more', () => {
    expect(misplaced([crate('core', 'crates/main/git/core', ['src/main/git/a.ts'])], originals, { exceptions: { 'core src/main/notes': 'why' }, wide: {} })[0]).toContain('not needed any more');
  });
});

it('finds a file that a rebase left in the old folder of its crate', () => {
  // A made-up crate, because the move writes the new place wherever it finds a real one.
  const files = ['crates/main/git/core/src/lib.rs', 'crates/old-core/src/new.rs', 'crates/main/git/new.rs'];
  const page = 'crates/main/git/README.md';
  const found = strays([page, ...files], [crate('core', 'crates/main/git/core', [])]);
  expect(found.map((words) => words.split(' ')[0])).toEqual(files.slice(1));
});

it('refuses a crate in the folder of another one', () => {
  expect(nested([crate('git', 'crates/main/git', []), crate('core', 'crates/main/git/core', []), crate('hub', 'crates/main/github', [])])).toHaveLength(1);
});

describe('a stand-in for a library', () => {
  const others = [crate('page', 'crates/libraries/page', []), crate('types', 'crates/shared/types', []), crate('texts', 'crates/shared/texts', []), crate('store', 'crates/renderer/stores', []), crate('recordings', 'crates/port-tools/recordings', [])]
    .map((one) => ({ ...one, dependencies: [] }));
  const refused = (...dependencies: { name: string; kind: string | null }[]) => needsTheApp([{ ...crate('drag', 'crates/libraries/drag', []), dependencies }, ...others], { helpers: ['types'], forTests: ['recordings'] });

  it('may use other stand-ins, helpers of shared/ and packages', () => {
    expect(refused({ name: 'page', kind: null }, { name: 'types', kind: null }, { name: 'serde', kind: null }, { name: 'recordings', kind: 'dev' })).toEqual([]);
  });

  it('may not use the app, its texts, or a tool of the tests in its own code', () => {
    expect(refused({ name: 'store', kind: 'dev' }, { name: 'texts', kind: null }, { name: 'recordings', kind: null })).toHaveLength(3);
  });
});
