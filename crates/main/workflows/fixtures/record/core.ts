// The rules that start a workflow's tasks.
import {
  blockersDone, blockersOf, inFlightKey, isComplete, planPass, readyTasks, reopenResume, wouldCreateCycle,
  type CoreLink, type CoreReopenedTask, type CoreTask, type CoreWorkflow,
} from '../../../../../src/main/workflows/engine/workflow-engine-core';

const task = (taskId: string, place: CoreTask['place'], extra: Partial<CoreTask> = {}): CoreTask => ({
  projectId: 'home', taskId, displayId: 1, place, todoPosition: 0, startColumnId: 'executing', startTakesSlot: true,
  archivedAt: place === 'done' ? '2026-10-03T00:00:00.000Z' : null, ...extra,
});
const blocks = (blockerTaskId: string, blockedTaskId: string, blockerProjectId = 'home'): CoreLink => ({ blockerProjectId, blockerTaskId, blockedProjectId: 'home', blockedTaskId });
const workflow = (tasks: CoreTask[], links: CoreLink[] = [], extra: Partial<CoreWorkflow> = {}): CoreWorkflow => ({
  workflowId: 'w1', homeProjectId: 'home', state: 'running', startedAt: '2026-10-04T00:00:00.000Z', tasks, links, goneLinks: [], reopenedTasks: null, ...extra,
});
const REOPENED_AT = '2026-10-05T00:00:00.000Z';
const AFTER = { archivedAt: '2026-10-05T00:00:01.000Z' };
const reopened = (...taskIds: string[]): CoreReopenedTask[] => taskIds.map((taskId) => ({ taskId, reopenedAt: REOPENED_AT }));
const paused = (tasks: CoreTask[], reopenedTasks: CoreReopenedTask[] | null, links: CoreLink[] = []): CoreWorkflow => workflow(tasks, links, { state: 'paused', reopenedTasks });
const workflows: CoreWorkflow[] = [
  workflow([]),
  workflow([task('t1', 'done'), task('t2', 'working'), task('t3', 'todo'), task('t4', 'todo')], [blocks('t1', 't3'), blocks('t1', 't4'), blocks('t2', 't4')]),
  workflow([task('t2', 'todo')], [blocks('unread', 't2')]),
  // The same task id in two projects.
  workflow([task('t1', 'done', { projectId: 'other' }), task('t1', 'todo'), task('t2', 'todo'), task('t3', 'todo')], [blocks('t1', 't2'), blocks('t1', 't3', 'other')]),
  workflow([task('t1', 'todo', { startColumnId: null }), task('t2', 'todo', { todoPosition: 2 }), task('t3', 'todo', { todoPosition: 1 }), task('t4', 'todo', { todoPosition: 1 }), task('t5', 'todo', { todoPosition: 0.5 })]),
  workflow([task('t1', 'done'), task('t2', 'done')]),
  paused([task('t1', 'done', AFTER), task('t2', 'done', AFTER), task('t3', 'working')], reopened('t1', 't2')),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], reopened('t1', 't2')),
  paused([task('t1', 'done'), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', { archivedAt: REOPENED_AT }), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', { archivedAt: null }), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'todo'), task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], null),
  paused([task('t1', 'done', AFTER), task('t2', 'working')], []),
  workflow([task('t1', 'done', AFTER), task('t2', 'working')], [], { reopenedTasks: reopened('t1') }),
  paused([task('t1', 'done', AFTER), task('t2', 'done', AFTER)], reopened('t1')),
  paused([task('t2', 'working')], reopened('t1')),
  paused([task('t1', 'done', AFTER), task('t2', 'todo')], reopened('t1')),
];
const three = [task('t1', 'todo', { todoPosition: 2 }), task('t2', 'todo'), task('t3', 'todo', { todoPosition: 1 })];
const named = (workflowId: string, startedAt: string | null, tasks: CoreTask[], extra: Partial<CoreWorkflow> = {}): CoreWorkflow => workflow(tasks, [], { workflowId, startedAt, ...extra });

export default {
  'workflow-facts': {
    call: (plan: CoreWorkflow) => [
      plan.tasks.map((entry) => [inFlightKey(entry.projectId, entry.taskId), blockersOf(plan, entry), blockersDone(plan, entry)]),
      readyTasks(plan).map((entry) => entry.taskId), isComplete(plan), reopenResume(plan),
    ],
    inputs: workflows.map((plan) => [plan]),
  },
  'workflow-plan-pass': {
    call: (plans: CoreWorkflow[], freeSlots: number, inFlight: string[], rooms: Record<string, number> | null) =>
      planPass(plans, freeSlots, new Set(inFlight), rooms ? (projectId, columnId) => rooms[`${projectId}:${columnId}`] ?? Infinity : undefined),
    inputs: [
      ...workflows.map((plan) => [[plan], 4, [], null]),
      [[workflow([task('t2', 'todo')], [], { goneLinks: [blocks('deleted', 't2')] })], 1, [], null],
      [[workflow([task('t2', 'todo')], [], { goneLinks: [blocks('deleted', 't2')], state: 'paused' })], 1, [], null],
      [[workflow([task('t1', 'done')], [], { goneLinks: [blocks('deleted', 't1')] })], 1, [], null],
      ...(['draft', 'done'] as const).map((state) => [[workflow([task('t1', 'todo')], [], { state, goneLinks: [blocks('deleted', 't1')] })], 1, [], null]),
      [[workflow(three)], 2, [], null], [[workflow(three)], 0, [], null], [[workflow(three)], 4, ['home\nt2'], null],
      [[workflow([task('t1', 'todo'), task('t2', 'todo', { todoPosition: 1, startTakesSlot: false, startColumnId: 'testing' })])], 0, [], { 'home:testing': 0 }],
      [[workflow(three)], 4, [], { 'home:executing': 1 }], [[workflow(three)], 4, [], { 'home:executing': 0 }], [[workflow(three)], 4, [], { 'home:executing': 2 }],
      [[workflow([task('t1', 'todo'), task('t2', 'todo', { todoPosition: 1, startColumnId: 'testing' })])], 1, [], { 'home:executing': 0 }],
      [[named('w2', '2026-10-04T02:00:00.000Z', [task('late', 'todo')]), named('w1', '2026-10-04T01:00:00.000Z', [task('early', 'todo')]), named('w3', null, [task('first', 'todo')])], 2, [], { 'home:executing': 3 }],
      [[named('w1', '2026-10-04T01:00:00.000Z', [task('a', 'todo')]), named('w2', '2026-10-04T01:00:00.000Z', [task('b', 'todo')])], 5, [], { 'home:executing': 1 }],
    ],
  },
  'workflow-cycle': {
    call: (links: Array<[string, string]>, blocker: string, blocked: string) => wouldCreateCycle(links.map(([blockerTaskId, blockedTaskId]) => ({ blockerTaskId, blockedTaskId })), blocker, blocked),
    inputs: [
      ...[['c', 'a'], ['a', 'a'], ['a', 'c'], ['d', 'a'], ['b', 'a'], ['a', 'd']].map(([blocker, blocked]) => [[['a', 'b'], ['b', 'c']], blocker, blocked]),
      [[], 'a', 'b'], [[['a', 'b'], ['b', 'a']], 'c', 'a'], [[['a', 'b'], ['a', 'c'], ['c', 'd']], 'd', 'a'],
    ],
  },
};
