// The engine: what it reads after a change, and how it starts tasks and ends workflows.
import { getWorkflowEngine, registerWorkflowEngine } from '../../../../../src/main/workflows/workflow-engine-host';
import { wakeWorkflowEngine } from '../../../../../src/main/workflows/workflow-wake';
import {
  B_DONE, B_EXECUTING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, PLANNING, link, liveSession, scenarios, workflow,
  type App, type Call, type Methods, type World,
} from './app';
import { removeLinksInWorkflowHome } from './engine-app';
import { card, inWorkflow } from './service';

type Listener = (event: { projectId: string; change: string }) => void;
const listeners = new WeakMap<App, Listener[]>();

export const methods: Methods = {
  register: (app: App) => {
    const list: Listener[] = [];
    listeners.set(app, list);
    (app.context.boardEvents as unknown as { onBoardChanged: unknown }).onBoardChanged = (listener: Listener) => list.push(listener);
    registerWorkflowEngine(app.context);
  },
  dispose: () => getWorkflowEngine()!.dispose(),
  wake: (_app: App, workflowId?: string) => wakeWorkflowEngine(workflowId),
  failed: (_app: App, projectId: string, taskId: string) => getWorkflowEngine()!.failedStart(projectId, taskId),
  stats: () => getWorkflowEngine()!.stats(),
  board: (app: App, projectId: string, change: string) => listeners.get(app)!.forEach((listener) => listener({ projectId, change })),
  ended: (app: App, event: 'exit' | 'session-removed') => app.emit(event, 's'),
  unlinkHome: (app: App, projectId: string, taskId: string) => removeLinksInWorkflowHome(app.task(projectId, taskId)),
};

const PASS: Call = ['tick', 150];
const FIRST: Call[] = [['register'], PASS];
const NEXT: Call[] = [['wake'], PASS];
const sql = (projectId: string, ...statements: string[]): Call => ['sql', projectId, ...statements];
const set = (changes: Record<string, unknown>): Call => ['set', changes];
const to = (column: string, ...taskIds: string[]) => `UPDATE tasks SET swimlane_id = '${column}' WHERE id IN (${taskIds.map((taskId) => `'${taskId}'`).join(', ')})`;
const state = (is: string, id = 'w') => `UPDATE workflows SET state = '${is}' WHERE id = '${id}'`;
const rename = (table: string) => `ALTER TABLE ${table} RENAME TO ${table}_away`;
const back = (table: string) => `ALTER TABLE ${table}_away RENAME TO ${table}`;

const run = (more: string[] = [], changes: World = {}, fields: Record<string, unknown> = {}): World =>
  ({ ...changes, rows: { a: [workflow('w', { started_at: '2026-12-23T01:00:00.000Z', ...fields }), ...more], ...changes.rows } });
const AB = [{ id: 'a' }, { id: 'b' }];
const LATER = [{ id: 'a' }, { id: 'b', at: 'unopened' as const }];
const three = [inWorkflow('t1', 1, { position: 1 }), inWorkflow('t2', 2, { position: 0 }), inWorkflow('t3', 3, { position: 2 }), link(['a', 't1'], ['a', 't3'])];
const member = (taskId: string, number: number, column = B_TO_DO) => inWorkflow(taskId, number, { swimlane_id: column });
const at = (hour: number) => `2026-12-23T0${hour}:00:00.000Z`;
const WAIT = [{ taskId: 't1', reopenedAt: at(5) }, { taskId: 't2', reopenedAt: at(5) }];
const reopened = (more: string[], entries: unknown[] = WAIT): World => run(more, {}, { state: 'paused', reopened_tasks: JSON.stringify(entries) });
const doneAt = (hour: number, ...taskIds: string[]) => `UPDATE tasks SET swimlane_id = '${DONE}', archived_at = '${at(hour)}' WHERE id IN (${taskIds.map((taskId) => `'${taskId}'`).join(', ')})`;

const PASSES: Array<[World, Call[]]> = [
  // Two start, the third waits, and with all of them done the workflow is.
  [run(three, { sessions: [liveSession('agent', '', { workflowId: 'w', transient: true })] }), [
    ...FIRST, PASS, sql('a', to(DONE, 't1')), ['board', 'a', 'task-updated'], PASS, sql('a', to(DONE, 't2', 't3')), ['ended', 'exit'], PASS, ['ended', 'session-removed'], PASS,
  ]],
  // Slots: too few, and one that a start still under way will take.
  [run(three, { turns: { freeSlots: 1 } }), [...FIRST, set({ freeSlots: 0 }), ...NEXT, set({ freeSlots: 5 }), ...NEXT]],
  [run([...three, inWorkflow('t4', 4, { position: 5 }), inWorkflow('t5', 5, { position: 6 })], { turns: { freeSlots: 1, moveTakes: 1000 } }), [
    ...FIRST, set({ freeSlots: 2, moveTakes: 0 }), ...NEXT, ...NEXT, ['tick', 700], PASS,
  ]],
  [run([...three, `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${PLANNING}'`], { turns: { freeSlots: 0, moveTakes: 1000 } }), [...FIRST, ...NEXT]],
  // A column's own limit.
  [run([...three, `UPDATE swimlanes SET max_agents = 2 WHERE id = '${PLANNING}'`, card('t9', 9, { swimlane_id: PLANNING })], { turns: { claims: { a: ['t9', 't1'] } } }), [...FIRST, set({ claims: {} }), ...NEXT]],
  // A task with a route of its own, one whose board has nowhere to start it, and one that is archived.
  [run([inWorkflow('t1', 1, { route_start_swimlane_id: CODE_REVIEW }), inWorkflow('t2', 2, { route_start_swimlane_id: EXECUTING, position: 1 }), inWorkflow('t3', 3, { archived_at: 't' }), inWorkflow('t4', 4, { swimlane_id: EXECUTING }), inWorkflow('t5', 5, { skipped_swimlane_ids: JSON.stringify([PLANNING]), position: 3 })]), FIRST],
  // Two homes, and tasks on both boards.
  [run([inWorkflow('t1', 1), card('t2', 2, { workflow_id: 'v', workflow_project_id: 'b' })], { projects: AB, turns: { freeSlots: 3 }, rows: {
    b: [workflow('v', { started_at: at(0) }), member('t3', 3), card('t4', 4, { swimlane_id: B_TO_DO, workflow_id: 'v' }), card('t5', 5, { swimlane_id: B_TO_DO, workflow_id: 'w', workflow_project_id: 'c' })],
  } }), [...FIRST, PASS]],
  // Nothing to do: a draft, a pause, no tasks, and a workflow that is over.
  [run([inWorkflow('t1', 1)], {}, { state: 'draft' }), FIRST],
  [run([inWorkflow('t1', 1)], {}, { state: 'paused' }), [...FIRST, sql('a', to(DONE, 't1')), ...NEXT]],
  [run([workflow('v', { state: 'done' })]), FIRST],
  [{ rows: { a: [card('t1', 1)] } }, FIRST],
  // Links to tasks that are gone, and those that cannot be read.
  [run([inWorkflow('t1', 1), inWorkflow('t2', 2, { position: 1 }), link(['a', 'gone'], ['a', 't1']), link(['c', 'far'], ['a', 't1']), link(['a', 't1'], ['b', 'gone']), link(['b', 'other'], ['a', 't2']), link(['d', 'hid'], ['a', 't2'])], {
    projects: [{ id: 'a' }, { id: 'b' }, { id: 'd', hidden: true, path: '/d' }], rows: { b: [card('other', 7, { swimlane_id: B_EXECUTING })] },
  }), [...FIRST, PASS]],
  [run([inWorkflow('t1', 1), link(['a', 'gone'], ['a', 't1'])], { during: { plan: [sql('a', rename('task_links'))] } }), [...FIRST, PASS, sql('a', back('task_links')), PASS]],
  // The workflow cannot be read, or its end not stored.
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { during: { plan: [sql('a', rename('workflows'))] } }), [...FIRST, sql('a', back('workflows')), ...NEXT]],
  [run([inWorkflow('t1', 1), 'DROP TABLE task_links']), FIRST],
  // How long passes take.
  [run([], { turns: { passMs: [5, 1, 9, 2] } }), [['register'], ['stats'], PASS, ['stats'], ...NEXT, ...NEXT, ['stats'], ...NEXT, ['stats']]],
  // Only the last 200 passes count, so the first and slowest one drops out.
  [run([], { turns: { passMs: [900, ...Array.from({ length: 200 }, (_, index) => (index * 7) % 201)] } }), [...FIRST, ...Array.from({ length: 199 }, () => NEXT).flat(), ['stats'], ...NEXT, ['stats']]],
];

const FAILED: Call = ['failed', 'a', 't1'];
const one = (more: string[] = [], changes: World = {}): World => run([inWorkflow('t1', 1), ...more], { ...changes, turns: { moveFails: 'No worktree.', ...changes.turns } });
const later = (milliseconds: number): Call[] => [['tick', milliseconds], PASS];
const STARTS: Array<[World, Call[]]> = [
  // Every retry until the task counts as stalled, with another reason once on the way.
  [one(), [...FIRST, FAILED, PASS, ...NEXT, ...later(30_000), FAILED, set({ moveFails: 'No space.' }), ...later(60_000), ...later(120_000), FAILED, ...Array.from({ length: 7 }, () => later(300_000)).flat(), FAILED, set({ moveFails: null }), ...later(300_000), FAILED]],
  // Another try at once: for this workflow, and not for another one.
  [one([workflow('v', { started_at: at(2) }), card('t2', 2, { workflow_id: 'v', position: 1 })]), [...FIRST, PASS, ['wake'], PASS, ['wake', 'gone'], PASS, ['wake', 'w'], FAILED, PASS, FAILED, ['failed', 'a', 't2']]],
  // What ends the wait for the next try.
  ...[to(EXECUTING, 't1'), "DELETE FROM tasks WHERE id = 't1'", "UPDATE tasks SET workflow_id = NULL WHERE id = 't1'", state('done')].map((statement): [World, Call[]] => [one(), [...FIRST, sql('a', statement), ...NEXT, FAILED, ['tick', 30_000]]]),
  [one(), [...FIRST, sql('a', state('paused')), ...NEXT, FAILED, sql('a', state('running')), ...NEXT, FAILED]],
  // A pause while the move runs is no failure.
  [one([], { during: { move: [sql('a', state('paused'))] } }), [...FIRST, FAILED, PASS]],
  [one([], { during: { move: [sql('a', rename('workflows'))] } }), [...FIRST, FAILED]],
  // The task or its workflow moved on between the pass and the start.
  ...[to(EXECUTING, 't1'), "DELETE FROM tasks WHERE id = 't1'", "UPDATE tasks SET workflow_id = 'v' WHERE id = 't1'", "UPDATE tasks SET archived_at = 't' WHERE id = 't1'", state('paused'), 'DELETE FROM workflows'].map((statement): [World, Call[]] => [
    run([inWorkflow('t1', 1)], { during: { plan: [sql('a', statement)] } }), [...FIRST, FAILED],
  ]),
  // The user cannot be told.
  [one([], { fails: ['notice'] }), FIRST],
  [one([], { during: { move: [sql('a', "DELETE FROM tasks WHERE id = 't1'")] } }), [...FIRST, FAILED]],
  [one([], { during: { move: [sql('a', rename('tasks'))] } }), [...FIRST, FAILED]],
  // Two starts at once: both are asked for before one of them ends.
  [one([inWorkflow('t2', 2, { position: 1 })]), [...FIRST, PASS]],
  // Nothing new starts after the end.
  [one(), [...FIRST, ['dispose'], FAILED, ['wake'], ['board', 'a', 'task-updated'], ['tick', 60_000]]],
  [one([], { turns: { moveTakes: 1000 } }), [...FIRST, ['dispose'], ['tick', 1000], FAILED, ['tick', 60_000]]],
  [one(), [...FIRST, ['register'], FAILED, PASS, FAILED]],
];

const RESUMES: Array<[World, Call[]]> = [
  [reopened([inWorkflow('t1', 1, { swimlane_id: DONE, archived_at: at(1) }), inWorkflow('t2', 2, { swimlane_id: EXECUTING }), inWorkflow('t3', 3)]), [...FIRST, sql('a', doneAt(6, 't1')), ...NEXT, sql('a', doneAt(6, 't2')), ...NEXT, PASS]],
  // None of them is in the workflow any more.
  [reopened([inWorkflow('t3', 3)]), [...FIRST, ...NEXT]],
  [{ ...reopened([inWorkflow('t3', 3)]), during: { plan: [sql('a', rename('workflows'))] } }, FIRST],
  // It fails, and is tried again only later.
  [{ ...reopened([inWorkflow('t1', 1), inWorkflow('t3', 3), doneAt(6, 't1')]), during: { plan: [sql('a', rename('workflows'))] } }, [...FIRST, sql('a', back('workflows')), ...NEXT, ...later(29_000), ...later(1_000), PASS]],
  [{ ...reopened([inWorkflow('t1', 1), inWorkflow('t3', 3), doneAt(6, 't1')]), during: { plan: [sql('a', rename('workflows'))] } }, [...FIRST, sql('a', back('workflows')), ['dispose'], ['tick', 60_000]]],
  // The wait changed after the pass, and the workflow was resumed by hand.
  [{ ...reopened([inWorkflow('t1', 1), inWorkflow('t3', 3), doneAt(6, 't1')]), during: { plan: [sql('a', "UPDATE workflows SET reopened_tasks = NULL")] } }, [...FIRST, PASS]],
  // Each failure doubles the wait.
  [reopened([inWorkflow('t1', 1), inWorkflow('t3', 3), doneAt(6, 't1'), `CREATE TRIGGER stops_update BEFORE UPDATE ON workflows BEGIN SELECT RAISE(ABORT, 'It is locked.'); END`]), [
    ...FIRST, ...later(29_000), ...later(1_000), ...later(58_000), ...later(2_000), sql('a', 'DROP TRIGGER stops_update'), ...later(118_000), ...later(2_000), PASS,
  ]],
  // The last card done ends it, which wins over the resume.
  [reopened([inWorkflow('t1', 1), inWorkflow('t2', 2), doneAt(6, 't1', 't2')]), FIRST],
];

const readable = set({ unreadable: {} });
const locked = { unreadable: { b: 'locked' as const } };
const away = (hidden: World['projects'], more: World = {}): World => run([inWorkflow('t1', 1), workflow('v', { started_at: at(2) }), card('t2', 2, { workflow_id: 'v', position: 1 }), link(['a', 'gone'], ['a', 't1'])], { projects: [{ id: 'a' }, ...hidden!], ...more });
const BOARDS: Array<[World, Call[]]> = [
  // Only the projects that workflows need are opened.
  [run([inWorkflow('t1', 1)], { projects: [{ id: 'a' }, { id: 'b', at: 'unopened' }, { id: 'c', at: 'unopened' }, { id: 'd', at: 'unopened' }, { id: 'e', at: 'gone' }], rows: {
    b: [member('t3', 3)], c: [card('t4', 4, { swimlane_id: null as never })].slice(1), d: ['DROP TABLE task_links', 'DROP TABLE workflows'],
  } }), [...FIRST, ...NEXT]],
  [{ projects: [{ id: 'a', at: 'unopened' }, { id: 'b', at: 'unopened' }], rows: { a: [workflow('w'), inWorkflow('t1', 1, { swimlane_id: DONE })], b: [member('t3', 3, B_DONE)] } }, [...FIRST, PASS]],
  [{ projects: LATER, rows: { b: [workflow('v', { state: 'draft' })] } }, [...FIRST, ...NEXT]],
  // A board that was read, and then cannot be opened.
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { projects: LATER, rows: { b: [member('t3', 3, B_DONE)] } }, { state: 'draft' }), [
    ...FIRST, sql('a', state('running')), set(locked), ...NEXT, readable, ...later(5_000),
  ]],
  // One that cannot be read: nothing ends, and it is looked at again, later each time.
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { projects: LATER, turns: locked }), [
    ...FIRST, ['tick', 4_999], ['tick', 1], PASS, ...NEXT, ...later(30_000), ...later(60_000), ...later(120_000), ...later(300_000), ...later(300_000), readable, ...later(300_000), ['tick', 600_000],
  ]],
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { projects: LATER, turns: locked }), [...FIRST, readable, ...NEXT, ['tick', 60_000]]],
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { projects: LATER, turns: locked }), [...FIRST, ['dispose'], ['tick', 60_000]]],
  [run([inWorkflow('t1', 1)], { projects: LATER, turns: { unreadable: { b: 'other' } } }), [...FIRST, readable, ...NEXT]],
  // A task that waits for one on the board that cannot be read, and one that does not.
  [run([inWorkflow('t1', 1), inWorkflow('t2', 2, { position: 1 }), link(['b', 't3'], ['a', 't1'])], { projects: LATER, turns: locked, rows: { b: [member('t3', 3, B_DONE)] } }), [...FIRST, readable, ...later(5_000), PASS]],
  // An open board whose tables fail.
  [run([inWorkflow('t1', 1, { swimlane_id: DONE })], { projects: AB, rows: { b: [member('t3', 3, B_DONE)] } }), [sql('b', rename('swimlanes')), ...FIRST, sql('b', back('swimlanes'), rename('tasks')), ...NEXT, sql('b', back('tasks'), rename('workflows')), ...NEXT, sql('b', back('workflows')), ...NEXT]],
  // A failed start keeps its place while its board cannot be read.
  [run([], { projects: AB, turns: { moveFails: 'No worktree.' }, rows: { b: [member('t3', 3)] } }), [...FIRST, sql('b', rename('tasks')), ...NEXT, ['failed', 'b', 't3'], sql('b', back('tasks')), ...NEXT, ['failed', 'b', 't3']]],
  // The app stops, or more changes, between two looks.
  [run([inWorkflow('t1', 1)], { projects: [...LATER, { id: 'c', at: 'unopened' }], during: { look: [['dispose']] } }), [...FIRST, ['wake'], PASS]],
  [run([inWorkflow('t1', 1)], { projects: LATER, during: { look: [['wake'], ['tick', 150]] } }), [...FIRST, PASS, PASS]],
  // A reopened task on a board that cannot be read.
  [run([inWorkflow('t1', 1), doneAt(6, 't1'), inWorkflow('t3', 3)], { projects: LATER, turns: locked }, { state: 'paused', reopened_tasks: JSON.stringify([WAIT[0]]) }), [...FIRST, readable, ...later(5_000)]],
];

const HIDDEN: Array<[World, Call[]]> = [
  [away([{ id: 'b', hidden: true }], { rows: { b: [member('t3', 3)] } }), [...FIRST, PASS, set({ shown: ['b'] }), ...NEXT]],
  [away([{ id: 'b', hidden: true, at: 'unopened' }], { rows: { b: [member('t3', 3)] } }), [...FIRST, ...NEXT, set({ shown: ['b'] }), ...NEXT, set({ shown: [] }), ...NEXT]],
  [away([{ id: 'b', hidden: true, at: 'unopened' }], { turns: locked, rows: { b: [member('t3', 3)] } }), [...FIRST, ...NEXT, readable, ...NEXT, ...NEXT]],
  [away([{ id: 'b', hidden: true, at: 'unopened' }], { turns: { unreadable: { b: 'other' } } }), FIRST],
  [away([{ id: 'b', hidden: true, at: 'gone' }]), FIRST],
];

const NOTICES: Array<[World, Call[]]> = [
  [run([inWorkflow('t1', 1, { swimlane_id: EXECUTING }), workflow('v', { state: 'draft' }), workflow('u', { state: 'done' })], { projects: AB }), [
    ...FIRST, ['board', 'a', 'task-deleted'], ['tick', 30], ['board', 'a', 'task-updated'], ['tick', 200], ['board', 'b', 'task-deleted'], ['tick', 200], sql('a', rename('workflows')), ['board', 'a', 'task-deleted'],
  ]],
  [run([link(['b', 't3'], ['a', 't1']), link(['a', 't1'], ['a', 't2'])], { projects: AB, rows: { b: [member('t3', 3), card('t4', 4, { swimlane_id: B_TO_DO, workflow_id: 'x', workflow_project_id: 'gone' })] } }), [
    ['unlinkHome', 'b', 't3'], ['register'], ['unlinkHome', 'b', 't3'], ['unlinkHome', 'b', 't4'], sql('a', 'DROP TABLE task_links'), ['unlinkHome', 'b', 't3'],
  ]],
];

export default {
  'engine-passes': scenarios(methods, PASSES),
  'engine-starts': scenarios(methods, STARTS),
  'engine-resumes': scenarios(methods, RESUMES),
  'engine-boards': scenarios(methods, BOARDS),
  'engine-hidden-boards': scenarios(methods, HIDDEN),
  'engine-notices': scenarios(methods, NOTICES),
};
