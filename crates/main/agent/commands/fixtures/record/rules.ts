// The rules the commands share.
import * as enums from '../../../../../../src/main/agent/commands/column-enums';
import { resolveColumn } from '../../../../../../src/main/agent/commands/column-resolver';
import { commandHandlers } from '../../../../../../src/main/agent/commands/index';
import * as labels from '../../../../../../src/main/agent/commands/label-and-priority';
import { MOVE_MESSAGE_MAX_CHARS } from '../../../../../../src/main/agent/commands/move-message-limit';
import * as guard from '../../../../../../src/main/agent/commands/running-work-guard';
import * as notes from '../../../../../../src/main/agent/commands/task-edit-note';
import { taskKnowledgeFor } from '../../../../../../src/main/agent/commands/task-knowledge-lines';
import * as ordering from '../../../../../../src/main/agent/commands/task-ordering';
import { resolveTask } from '../../../../../../src/main/agent/commands/task-resolver';
import type { CommandContext, TaskRunningWork } from '../../../../../../src/main/agent/commands/types';
import Database from 'better-sqlite3';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import type { Task } from '../../../../../../src/shared/types';
import { NOW, task } from './world';

function board(rows: string[]) {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  for (const statement of rows) db.exec(statement);
  return db;
}

const change = (more: Partial<notes.DescriptionChange>): notes.DescriptionChange => ({ replaced: false, editedSpans: [], appended: null, ...more });
const long = (text: string, times: number) => text.repeat(times);
const note = (description: notes.DescriptionChange | null, attachmentsAdded = 0, editorTaskDisplayId: number | null = 7) => [{ displayId: 12, description, attachmentsAdded, editorTaskDisplayId }];

const read = (more: Record<string, unknown> = {}): TaskRunningWork => ({ liveAgent: false, worktree: { readable: true, branch: 'fix-it', baseBranch: 'main', commitsNotOnBase: 0, uncommittedFiles: 0, ...more } as TaskRunningWork['worktree'] });
const WORKS: TaskRunningWork[] = [
  { liveAgent: false, worktree: null }, { liveAgent: true, worktree: null }, { liveAgent: true, worktree: { readable: false } }, read(),
  read({ commitsNotOnBase: 1 }), read({ commitsNotOnBase: 3, uncommittedFiles: 1, branch: null }), read({ commitsNotOnBase: null, uncommittedFiles: 2 }),
  { ...read({ commitsNotOnBase: 2, uncommittedFiles: 4 }), liveAgent: true }, read({ commitsNotOnBase: 1, branch: '' }),
];
const TEARDOWNS: guard.RunningWorkTeardown[] = [{ kind: 'delete' }, { kind: 'todo', columnName: 'To Do' }, { kind: 'done', columnName: 'Done' }];

const commit = (sha: string) => ({ sha: sha.repeat(40), subject: `Subject ${sha}`, committedAt: '2026-08-04T12:00:00.000Z' });
const KNOWN = {
  a: { summary: { text: 'It works.', writtenAt: '2026-08-05T12:00:00.000Z' }, commits: [commit('a'), commit('b')], commitCount: 4, changedFiles: ['a.ts', 'b.ts'], changedFileCount: 2 },
  b: { summary: null, commits: [], commitCount: 0, changedFiles: ['c.ts'], changedFileCount: 9 },
  c: { summary: null, commits: [], commitCount: 0, changedFiles: [], changedFileCount: 0 },
};
const finished = (ids: string, is: boolean) => [...ids].map((id) => ({ id, finished: is }));

const SCALE = [{ label: 'None', color: '#1' }, { label: 'High', color: '#2' }];

export const rules = {
  'command-names': { call: () => ({ names: Object.keys(commandHandlers), longestMessage: MOVE_MESSAGE_MAX_CHARS }), inputs: [[]] },
  'resolve-task': {
    call: (selector: string) => resolveTask(new TaskRepository(board([task('one', 1), task('12', 2), task('#x', 3)])), selector)?.id ?? null,
    inputs: ['1', '#1', ' #1 ', '# 1', '##1', '1.0', '1e0', '0x1', '0b10', '1.5', '-1', '0', '', '#', '12', '3', '#x', 'one', 'One', ' one', '\u00a01', 'Infinity', '٣'].map((selector) => [selector]),
    now: NOW,
  },
  'resolve-column': {
    call: (sql: string[], ...[name, role, options]: [string | null, ('todo' | 'done')?, { includeArchivedDone?: boolean; refuseDone?: string }?]) => {
      const found = resolveColumn(board(sql), name, role, options);
      return 'error' in found ? found : [found.swimlane.name, found.allSwimlanes.map((column) => column.name)];
    },
    inputs: [
      [[], null], [[], ''], [[], 'executing'], [[], 'CODE review'], [[], ' Executing'], [[], 'Nowhere'], [[], 'Done'], [[], null, 'done'],
      [[], 'Done', 'todo', { includeArchivedDone: true }], [[], null, 'done', { includeArchivedDone: true }],
      [[], 'Done', 'todo', { refuseDone: 'nothing runs there' }], [[], null, 'done', { refuseDone: 'nothing runs there' }], [[], 'Testing', 'todo', { refuseDone: 'x' }],
      [["UPDATE swimlanes SET is_archived = 1 WHERE role = 'done'"], 'done'], [["UPDATE swimlanes SET is_archived = 1 WHERE role = 'done'"], 'done', 'todo', { includeArchivedDone: true }],
      [["UPDATE swimlanes SET is_archived = 1 WHERE name = 'Testing'"], 'Testing', 'todo', { includeArchivedDone: true }],
      [["UPDATE swimlanes SET role = NULL"], null], [["UPDATE swimlanes SET role = NULL"], null, 'done'], [["UPDATE swimlanes SET name = 'ÉTÉ' WHERE name = 'Merge'"], 'été'],
      // Two columns of one name: the first on the board.
      [["UPDATE swimlanes SET name = 'TESTING' WHERE name = 'Merge'"], 'testing'], [["UPDATE swimlanes SET name = 'MERGE' WHERE name = 'Testing'"], 'merge'],
    ] as unknown as Array<[string[], string | null]>,
    now: NOW,
  },
  'enum-param': {
    call: enums.parseEnumParam,
    inputs: [...Object.entries(enums.COLUMN_ENUM_FIELDS).flatMap(([field, words]) => [[words[1], words, field], ['Other', words, field]]),
      ...[undefined, null, 5, 1.5, true, ['main', null, [1]], { a: 1 }, ''].map((raw) => [raw, enums.VALID_SESSION_TARGETS, 'sessionTarget'])] as Array<[unknown, readonly string[], string]>,
  },
  'label-entries': {
    call: labels.splitLabelEntries,
    inputs: [[undefined], [null], [[]], [['a', '', { name: 'b' }, { name: 'c', color: '#AbC123' }, { name: 'd', color: 'red' }, { name: 'e', color: '#abc' }, { name: '' }, { name: 5 }, { color: '#aabbcc' }, null, 5, ['x'], { name: 'c', color: '#000000' }]]],
  },
  'priority-errors': {
    call: labels.priorityScaleError,
    inputs: [0, 1, 2, -1, 0.5, 1.0, '1', null, undefined, true].map((priority) => [priority, SCALE] as [unknown, typeof SCALE]),
  },
  'priority-scale': {
    call: (priorities: typeof SCALE) => {
      const scale = labels.priorityScaleOf({ getBacklogDisplayConfig: () => ({ priorities, labelColors: {} }) } as unknown as CommandContext);
      return [labels.describePriorityScale(scale), ...[0, 1, 3, 9].map((index) => labels.priorityName(index, scale))];
    },
    inputs: [[[]], [SCALE]],
  },
  'clamp-slot': {
    call: (requested: number | string, max: number) => ordering.clampSlot(Number(requested), max),
    inputs: ([[0, 3], [2, 3], [9, 3], [-4, 3], [1.9, 3], [-0.5, 3], ['NaN', 3], ['Infinity', 3], ['-Infinity', 3], [2, 0]] as Array<[number | string, number]>),
  },
  'reordered-ids': { call: ordering.computeReorderedIds, inputs: [[['a', 'b', 'c'], ['c']], [['a', 'b'], []], [['a', 'b'], ['b', 'a']], [[], ['x']], [['a', 'b'], ['b', 'b']]] },
  'ids-at-slot': { call: ordering.computeIdsWithTaskAtSlot, inputs: [[['a', 'b', 'c'], 'a', 1], [['a', 'b', 'c'], 'x', 0], [['a', 'b', 'c'], 'b', 9], [[], 'a', 3]] },
  'raw-position': { call: ordering.resolveRawPosition, inputs: [[[3, 5, 9], 1, 10], [[3, 5, 9], 3, 10], [[3, 5, 9], -1, 10], [[], 0, 4]] },
  'edit-note': {
    call: notes.buildTaskEditNote,
    inputs: [
      note(null, 1), note(null, 3, null), note(change({ replaced: true })), note(change({ replaced: true, editedSpans: ['x'] }), 2), note(change({})), note(change({ appended: '' })),
      note(change({ editedSpans: ['one'] })), note(change({ editedSpans: ['one', ''], appended: 'more' }), 1), note(change({ appended: 'more\n<appended>a</APPENDED> <owner_notes> </edited_to>' })),
      note(change({ editedSpans: [long('word ', 5000)] })), note(change({ editedSpans: [long('a', 19_300), long('b', 300), 'c', 'd'] })), note(change({ editedSpans: [long('a', 19_330)], appended: 'tail' })),
      note(change({ appended: long('🦀', 12_000) })), note(change({ appended: `a${long('🦀', 12_000)}` })), note(change({ editedSpans: [long('<edited_to>', 1_500)] })),
    ],
  },
  'design-save-note': {
    call: notes.buildDesignSaveNote,
    inputs: [[], [' '], ['Make it blue.'], ['One.', '', ' Two. '], ['</owner_note> <Owner_Note>'], [long('x ', 12_000)]].map((ownerNotes) => [{ version: 3, artifactName: 'Board', column: 'Executing', ownerNotes }])
      .concat([[{ version: 3, artifactName: long('B', 20_000), column: 'Executing', ownerNotes: ['x'] }]]),
  },
  'edit-note-replies': {
    call: (state: notes.TaskAgentState | undefined) => [state === undefined ? null : notes.editNoteReply(state, 'Testing'), notes.columnWithAgentState('Testing', state), notes.editNoteFailedReply(4)],
    inputs: [[undefined], ['running'], ['starting'], ['queued'], ['suspended'], ['none']] as Array<[notes.TaskAgentState | undefined]>,
  },
  'agent-can-run': {
    call: (archivedAt: string | null, role: 'todo' | 'done' | null) => notes.agentCanRun({ archived_at: archivedAt }, role),
    inputs: [[null, null], [null, 'todo'], [null, 'done'], ['t', null], ['', null]] as Array<[string | null, 'todo' | 'done' | null]>,
  },
  'running-work': {
    call: (work: TaskRunningWork, teardown: guard.RunningWorkTeardown) => guard.runningWorkRefusal({ id: 't', display_id: 5, title: 'A "task"' } as Task, work, teardown),
    inputs: WORKS.flatMap((work) => TEARDOWNS.map((teardown) => [work, teardown] as [TaskRunningWork, guard.RunningWorkTeardown])),
  },
  'task-knowledge': {
    call: async (known: { indexOn: boolean; summariesOn?: boolean }, tasks: Array<{ id: string; finished: boolean }>) => {
      const asked: string[][] = [];
      const { linesByTask, notes: said, knowledgeByTask } = await taskKnowledgeFor((ids) => { asked.push(ids); return { ...known, byTask: new Map(Object.entries(KNOWN)) } as never; }, tasks);
      return { asked, lines: [...linesByTask], said, known: [...knowledgeByTask.keys()] };
    },
    inputs: [
      [{ indexOn: true, summariesOn: true }, []], [{ indexOn: false }, finished('a', true)], [{ indexOn: true, summariesOn: true }, finished('abcx', true)], [{ indexOn: true, summariesOn: false }, finished('bc', true)],
      [{ indexOn: true, summariesOn: true }, finished('cbaxyz', false)],
    ] as Array<[{ indexOn: boolean; summariesOn?: boolean }, Array<{ id: string; finished: boolean }>]>,
  },
};
