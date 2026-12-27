import { describe, expect, it } from 'vitest';
import {
  asLines, fieldInList, isScreen, keysOfInterface, keysOfObject, loadPlan, mergeInto, problemsOfPlan, repeats, sameRows, textsOfObject,
  titlesOf, withoutRow,
} from '../../scripts/port-tests-plan.mjs';

const row = (changes: Record<string, unknown> = {}) => ({
  id: 'task-move-saves-column',
  part: 'board',
  behavior: 'A card dropped on another column is saved there',
  loses: 'The card is back in its old column after a restart',
  failures: [{ kind: 'twice-at-once', how: 'An agent moves the same card while it is dropped' }],
  level: 'crate',
  originals: ['src/main/task-move.ts'],
  covers: ['message:task:move'],
  found: 'check',
  tests: [],
  ...changes,
});
const note = (changes: Record<string, unknown> = {}) => ({
  file: 'tests/unit/task-move.test.ts', verdict: 'covered', rows: ['task-move-saves-column'], reason: 'It moves a card and reads it back', ...changes,
});
function problems(changes: { rows?: unknown[]; notes?: unknown[]; names?: Map<string, string | undefined>; oldTests?: Set<string> } = {}): string[] {
  return problemsOfPlan({
    rows: [row()],
    notes: [note()],
    names: new Map([['message:task:move', undefined]]),
    originals: new Set(['src/main/task-move.ts', 'src/renderer/components/board/TaskCard.tsx']),
    oldTests: new Set(['tests/unit/task-move.test.ts']),
    ...changes,
  });
}

describe('port-tests-plan', () => {
  it('has nothing to say about a whole plan', () => {
    expect(problems()).toEqual([]);
  });

  it.each([
    ['behavior', ''], ['loses', undefined], ['part', 'boards'], ['level', 'unit'], ['found', undefined], ['failures', []],
    ['failures', [{ kind: 'odd', how: 'It fails' }]], ['failures', [{ kind: 'slow', how: ' ' }]], ['originals', []],
    ['originals', ['src/main/gone.ts']], ['covers', ['message:task:gone']], ['id', 'Task 1'], ['system', 'beos'], ['harm', 'bad'],
    ['rank', 3], ['tests', undefined], ['extra', 'field'], ['behavior', 'The row of crates/board is saved'], ['loses', 'What queue.rs holds'],
  ])('fails on a row whose %s is %j', (field, value) => {
    expect(problems({ rows: [row({ [field]: value })] }).length).toBeGreaterThan(0);
  });

  it('takes the word rust-app for what only the Rust app does, and no file beside those of 0.74.0', () => {
    expect(problems({ rows: [row({ originals: ['rust-app'] })] })).toEqual([]);
    expect(problems({ rows: [row({ originals: ['docs/index.md'] })] })).toEqual(['task-move-saves-column: docs/index.md is no file of 0.74.0, and not rust-app']);
  });

  it('fails on two rows with one id, and on two with one rank', () => {
    const other = { behavior: 'A deleted label leaves every task', covers: [], harm: 'writes-data', rank: 1 };
    expect(problems({ rows: [row(), row({ behavior: 'A deleted label leaves every task' })] })).toContain('task-move-saves-column: two rows have this id');
    expect(problems({ rows: [row({ harm: 'writes-data', rank: 1 }), row({ ...other, id: 'label-delete' })] })).toContain('label-delete: two rows have the rank 1');
  });

  it('finds rows that say the same, in another order or with a word more', () => {
    const same = row({ id: 'other-row', part: 'columns', behavior: 'On another column, a card dropped is saved there.' });
    expect(sameRows([row(), same])).toEqual(['other-row says the same as task-move-saves-column']);
    const long = 'A paused task whose folder is gone shows Worktree missing and offers to make it again';
    const pair = (left: string[], right: string[]) => sameRows([row({ behavior: long, covers: left }), row({ id: 'near', behavior: `${long} now`, covers: right })]);
    expect(pair([], [])).toEqual(['near says nearly the same as task-move-saves-column']);
    expect(pair(['tool:a'], ['tool:b'])).toEqual([]);
    expect(sameRows([row(), row({ id: 'label-delete', behavior: 'A deleted label leaves every task' })])).toEqual([]);
  });

  it('fails on a sentence that stands in many rows', () => {
    const rows = Array.from({ length: 6 }, (_, index) => row({ id: `row-${index}`, loses: 'The user cannot use it' }));
    expect(repeats(rows)[0]).toEqual(expect.arrayContaining([6]));
    expect(repeats(rows.slice(0, 5))).toEqual([]);
  });

  it('fails on a name of the code without a row. The file of a screen is enough for a screen', () => {
    const names = new Map([['message:task:move', undefined], ['tool:new', undefined], ['screen:TaskCard', 'src/renderer/components/board/TaskCard.tsx']]);
    expect(withoutRow([row()], names)).toEqual(['tool:new', 'screen:TaskCard']);
    expect(withoutRow([row({ originals: ['src/renderer/components/board/TaskCard.tsx'] })], names)).toEqual(['tool:new']);
    expect(problems({ names })).toEqual(['tool:new: no row', 'screen:TaskCard: no row']);
  });

  it('fails on an old test without a note, and on a note that proves nothing', () => {
    expect(problems({ notes: [] })).toEqual(['tests/unit/task-move.test.ts: no note']);
    expect(problems({ notes: [note(), note()] })).toEqual(['tests/unit/task-move.test.ts: has two notes']);
    expect(problems({ notes: [note({ rows: ['gone'] })] })).toEqual(['tests/unit/task-move.test.ts: there is no row gone']);
    expect(problems({ notes: [note({ rows: [] })] })).toEqual(['tests/unit/task-move.test.ts: names no row']);
    expect(problems({ notes: [note({ verdict: 'not-needed' })] })).toEqual(['tests/unit/task-move.test.ts: is not needed, and yet names a row']);
    expect(problems({ notes: [note({ verdict: 'not-needed', rows: [], reason: '' })] })).toEqual(['tests/unit/task-move.test.ts: no reason']);
    expect(problems({ notes: [note({ verdict: 'done' })] })).toEqual(['tests/unit/task-move.test.ts: verdict is "done"']);
    expect(problems({ notes: [note({ level: 'logic' })] })).toEqual(['tests/unit/task-move.test.ts: unknown field level']);
    expect(problems({ notes: [note(), note({ file: 'tests/unit/gone.test.ts' })] })).toEqual(['tests/unit/gone.test.ts: is no test of 0.74.0']);
  });

  it('asks more of the note on a test of a screen', () => {
    const file = 'tests/ui/task-move.spec.ts';
    const oldTests = new Set([file]);
    expect(problems({ oldTests, notes: [note({ file })] })).toHaveLength(2);
    expect(problems({ oldTests, notes: [note({ file, screen: 'proves-it', why: 'Only a browser drags' })] })).toEqual([]);
  });

  it('reads the lists out of the code', () => {
    const source = [
      'export const LIST: readonly Entry[] = [{ id: \'a\', label: msg`A` }, { id: \'b\' }] as const;',
      'export const IPC = { ONE: \'one:do\', /* TWO: \'no\' */ THREE: "three:do" } as const;',
      'export interface Git { autoFetch: boolean; copy?: string[] }',
      'interface Config { theme: string; git: Git; inline: { deep: number }; byName: Record<string, string>; map: { [name: string]: number } }',
    ].join('\n');
    expect(fieldInList(source, 'LIST', 'id')).toEqual(['a', 'b']);
    expect(textsOfObject(source, 'IPC')).toEqual([['ONE', 'one:do'], ['THREE', 'three:do']]);
    expect(keysOfObject(source, 'IPC')).toEqual(['ONE', 'THREE']);
    expect(keysOfInterface(source, 'Config')).toEqual(['theme', 'git.autoFetch', 'git.copy', 'inline.deep', 'byName', 'map']);
    expect(() => fieldInList(source, 'GONE', 'id')).toThrow('GONE is not where it was');
    const parts = 'const PARTS = [{ id: \'a\' }, ...(DEV ? [{ id: \'b\' }] : []), { id: \'c\' }]; const MIXED = [{ id: \'a\' }, made()];';
    expect(fieldInList(parts, 'PARTS', 'id')).toEqual(['a', 'b', 'c']);
    expect(() => fieldInList(parts, 'MIXED', 'id')).toThrow('cannot read made() in a list');
    const split = 'import type { Accounts, Plan } from \'./accounts\';\ninterface Config { accounts: Accounts; plan: Plan }';
    const read = (from: string) => (from === './accounts' ? 'export interface Accounts { order: string; auto: boolean }\nexport type Plan = \'a\' | \'b\';' : undefined);
    expect(keysOfInterface(split, 'Config', read)).toEqual(['accounts.order', 'accounts.auto', 'plan']);
    expect(keysOfInterface(split, 'Config')).toEqual(['accounts', 'plan']);
    expect(isScreen('src/renderer/components/dialogs/NewTaskDialog.tsx')).toBe(true);
    expect(isScreen('src/renderer/components/board/HostDegradedStrip.tsx')).toBe(true);
    expect(isScreen('src/renderer/components/Pill.tsx')).toBe(false);
  });

  it('lists the titles of a test, also those of a table and of a title with a value', () => {
    const source = [
      'describe(\'moves\', () => {',
      '  it.each([[1], [2]])(\'moves %d\', () => {});',
      '  test.skipIf(process.platform === \'win32\')(`moves ${name}`, async () => { await test.step(\'a step\', async () => {}); });',
      '  test.use({ viewport: null });',
      '});',
    ].join('\n');
    expect(titlesOf(source)).toEqual(['moves', '  moves %d', '  moves ${name}', '    a step']);
  });

  it('puts a changed row in its old place and keeps what it does not name', () => {
    const merged = mergeInto({ rows: [row({ tests: ['a'] })], notes: [] }, [{ id: 'task-move-saves-column', level: 'logic' }, note()]);
    expect(merged.rows).toEqual([row({ level: 'logic', tests: ['a'] })]);
    expect(merged.notes).toEqual([note()]);
    expect(asLines(merged.rows).split('\n')).toHaveLength(4);
    expect(JSON.parse(asLines(merged.rows))).toEqual(merged.rows);
  });

  it('finds nothing wrong with the plan itself', () => {
    const plan = loadPlan();
    expect(plan.names.size).toBeGreaterThan(1000);
    expect(plan.oldTests.size).toBeGreaterThan(3000);
    // All old tests come in one answer of git, so a wrong length in one of them shows in the last.
    const last = [...plan.oldTests].at(-1) ?? '';
    expect(plan.read(last)).toMatch(/^import .*(vitest|playwright|helpers)/m);
    expect(problemsOfPlan(plan).slice(0, 20)).toEqual([]);
  }, 60_000);
});
