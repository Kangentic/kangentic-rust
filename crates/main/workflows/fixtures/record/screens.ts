// What the screens of a workflow show, and what a person changes on them.
import type { PlanApproval, WorkflowCanvasPosition } from '../../../../../src/shared/types';
import * as view from '../../../../../src/main/workflows/workflow-view-service';
import {
  B_DONE, B_EXECUTING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, MERGE, PLANNING, TESTING, TO_DO, automation, link, liveSession, row, scenarios, session, workflow,
  type App, type Call, type Methods, type World,
} from './app';
import { CHAIN, PINNED, PROFILES, card, draftTask, inB, inWorkflow, members, outside, ready, running, taking, waits, workflowOf } from './service';

export const methods: Methods = {
  detail: (app: App, id: string) => view.readWorkflowDetail(app.context, 'a', id),
  summaries: (app: App, home: string) => view.listWorkflowSummaries(app.context, home),
  all: (app: App) => view.listAllWorkflowSummaries(app.context),
  supersessions: (_app: App, home: string) => view.listWorkflowSupersessions(home),
  make: (app: App, taskId: string | null) => workflowOf(view.createWorkflowForView(app.context, 'a', taskId)),
  add: (app: App, id: string, input: Parameters<typeof view.addViewTask>[3]) => view.addViewTask(app.context, 'a', id, input),
  update: (app: App, id: string, key: string, input: Parameters<typeof view.updatePlannedTask>[4]) => view.updatePlannedTask(app.context, 'a', id, key, input),
  remove: (app: App, id: string, key: string) => view.removeViewTask(app.context, 'a', id, key),
  link: (app: App, id: string, blocker: string, blocked: string, linked: boolean) => view.setViewLink(app.context, 'a', id, blocker, blocked, linked),
  candidates: (app: App, id: string, board: string) => view.listJoinCandidates(app.context, 'a', id, board),
  card: (app: App, id: string, blocked: string, projectId: string, taskId: string) => view.addCardBlocker(app.context, 'a', id, blocked, projectId, taskId),
  route: (app: App, id: string, key: string, columns: string[]) => view.setViewRoute(app.context, 'a', id, key, columns),
  wait: (app: App, id: string, key: string, columns: string[]) => view.setViewWait(app.context, 'a', id, key, columns),
  approval: (app: App, id: string, key: string, approval: PlanApproval | null) => view.setViewPlanApproval(app.context, 'a', id, key, approval),
  positions: (app: App, id: string, positions: WorkflowCanvasPosition[] | null) => view.setViewPositions(app.context, 'a', id, positions),
};

const DETAIL: Call[] = [['detail', 'w']];
const SUMMARY: Call[] = [['summaries', 'a']];
const run = (id: string, taskId: string, type: string, values: Record<string, unknown> = {}) => row('automation_runs', {
  id, automation_id: id, automation_name: id, type, task_id: taskId, swimlane_id: EXECUTING, trigger: 'turn_end', status: 'skipped', condition_reason: 'it stopped.', started_at: '2026-12-23T08:00:00.000Z', ...values,
});
const moved = (id: string, taskId: string, from: string | null, to: string, at: string) => row('task_moves', { id, task_id: taskId, from_swimlane_id: from, to_swimlane_id: to, origin: 'workflow', at });
/** Only a person moves a card on from Code Review. */
const SEND_BACK = automation('back', CODE_REVIEW, { final_line: 'Verdict: Blocked', config_json: '{"targetColumn":"Executing"}' });
const MOVES = [moved('m1', 't2', TO_DO, PLANNING, '2026-12-23T01:00:00.000Z'), moved('m2', 't2', PLANNING, EXECUTING, '2026-12-23T02:00:00.000Z'), moved('m3', 't2', null, EXECUTING, '2026-12-23T03:00:00.000Z'), moved('m4', 't3', MERGE, DONE, '2026-12-23T04:00:00.000Z')];
const WAITING = `UPDATE tasks SET wait_swimlane_ids = '["${PLANNING}","${CODE_REVIEW}","${TESTING}"]', canvas_x = 5, canvas_y = 6 WHERE id IN ('t1', 't2')`;
const PLANNED = [
  draftTask('x', { route_start_swimlane_id: EXECUTING, wait_swimlane_ids: [CODE_REVIEW, TESTING], canvas_x: 5, canvas_y: 6 }), inB('y', { plan_approval: 'manual', wait_swimlane_ids: [B_EXECUTING] }), taking('z', 't2'),
  draftTask('q', { wait_swimlane_ids: [PLANNING], skipped_swimlane_ids: [MERGE] }), draftTask('far', { project_id: 'gone' }),
];
const plannedWorld = (more: string[] = [], changes: World = {}, fields: Record<string, unknown> = {}): World => ready(PLANNED, [waits('y', 'x'), waits('z', 'y')], [...outside, ...more], { profiles: PROFILES, ...changes }, fields);
const HELD = [{ id: 'a' }, { id: 'b' }, { id: 'c', at: 'gone' as const }, { id: 'd', hidden: true, path: '/d' }];

const DETAILS: Array<[World, Call[]]> = [
  [plannedWorld([SEND_BACK]), [...DETAIL, ['detail', 'gone']]],
  [plannedWorld([], {}, { plan_approval: 'manual' }), DETAIL],
  [ready([], [], [], {}, { draft_json: null }), DETAIL],
  [ready([draftTask('x'), inB('y')], [], [], { rows: { b: ['PRAGMA foreign_keys = OFF', 'DROP TABLE swimlanes'] } }), DETAIL],
  [members([...CHAIN, ...MOVES, SEND_BACK, WAITING, run('stall', 't2', 'workflow_stalled'), run('stall2', 't3', 'workflow_stalled', { swimlane_id: DONE })]), DETAIL],
  [members([...CHAIN, 'DROP TABLE task_moves']), DETAIL],
  // Blockers that are not there: one that is gone, and those that still hold.
  [members([link(['a', 'gone'], ['a', 't1']), link(['c', 'far'], ['a', 't1']), link(['d', 'hid'], ['a', 't1']), link(['c', 'far2'], ['a', 't4']), link(['a', 't1'], ['a', 'nothing'])], { projects: HELD }), [...DETAIL, ...SUMMARY]],
];

const SUMMARIES: Array<[World, Call[]]> = [
  [members([...CHAIN, workflow('d', { state: 'draft', draft_json: JSON.stringify({ tasks: PLANNED, links: [] }) }), workflow('e', { state: 'draft', source_task_id: 't5', created_at: 'u' }), workflow('f', { state: 'done', created_at: 'v', source_task_id: 't10' }), run('stall', 't2', 'workflow_stalled'), session('old', 't4')], {
    sessions: [liveSession('s2', 't2', { status: 'suspended', suspendedBy: 'user' }), liveSession('s1', 't1', { status: 'suspended', suspendedBy: 'user' })],
  }), [...SUMMARY, ['all'], ['summaries', 'b'], ['summaries', 'gone'], ['supersessions', 'a'], ['supersessions', 'gone']]],
  [members([run('stall', 't2', 'workflow_stalled'), run('later', 't2', 'workflow_step', { condition_met: 1, started_at: '2026-12-23T08:30:00.000Z' })]), SUMMARY],
  [members([run('stall', 't2', 'workflow_stalled')], {}, { state: 'paused' }), SUMMARY],
  [members([], { projects: [{ id: 'a' }, { id: 'b', hidden: true }] }), SUMMARY],
  [members(CHAIN, { projects: [{ id: 'a' }, { id: 'b' }, { id: 'closed', at: 'closed', path: '/closed' }, { id: 'c', at: 'gone' }] }), [['all'], ['summaries', 'c'], ['summaries', 'closed']]],
  [members([], { rows: { b: [workflow('v'), 'DROP TABLE task_links'] } }), [['all'], ['summaries', 'b']]],
  // Two homes, and a task that Start moved to Done because its workflow replaces it.
  [members([
    workflow('n', { source_task_id: 't10', started_at: '2026-12-23T05:00:00.000Z', color_slot: 3 }), workflow('o', { source_task_id: 't5', started_at: '2026-12-23T05:00:00.000Z' }),
    row('task_moves', { id: 'm1', task_id: 't10', to_swimlane_id: DONE, origin: 'workflow', reason: 'Superseded by Workflow n', at: '2026-12-23T05:00:00.000Z' }),
    row('task_moves', { id: 'm2', task_id: 't5', to_swimlane_id: DONE, origin: 'renderer', at: '2026-12-23T06:00:00.000Z' }),
  ], { rows: { b: [workflow('v', { state: 'done' }), workflow('u', { created_at: 'u' })] } }), [['supersessions', 'a'], ['all']]],
];

const drafts = (tasks: unknown[], links: unknown[] = [], more: string[] = []) => ready(tasks, links, [...outside, ...more], { profiles: PROFILES, rows: { b: [card('b1', 1, { swimlane_id: B_TO_DO }), card('b2', 2, { swimlane_id: B_EXECUTING, profile_id: 'fast', plan_approval: 'automatic' }), card('b3', 3, { swimlane_id: B_DONE })] } });
const FORM = { title: ' New ', description: 'Do it.', labels: ['ui'], priority: 2, base_branch: ' main ', use_worktree: 1, profile_id: 'fast' };
const full = Array.from({ length: 100 }, (_, index) => draftTask(`task-${index + 1}`));
const TASKS: Array<[World, Call[]]> = [
  [drafts([draftTask('task-2')]), [
    ['add', 'w', FORM], ['add', 'w', { title: 'Plain', projectId: 'project B' }], ['add', 'w', { title: 'Home', projectId: 'a', agent_override: 'writer' }], ['add', 'w', { title: ' ' }], ['add', 'w', {}], ['add', 'w', { title: 'x', projectId: 'C' }],
    ['add', 'w', { title: 'x', base_branch: 5 }], ['add', 'w', { title: 'x', profile_id: 'slow' }], ['add', 'gone', { title: 'x' }], ['remove', 'w', 'task-2'], ['remove', 'w', 'task-2'],
  ]],
  [drafts(full), [['add', 'w', FORM], ['card', 'w', 'task-1', 'a', 't1']]],
  [members([], { profiles: PROFILES }), [['add', 'w', FORM], ['add', 'w', { title: 'Plain', projectId: 'b' }], ['remove', 'w', 't2'], ['remove', 'w', 't3'], ['remove', 'w', 't5'], ['update', 'w', 't1', { title: 'x' }]]],
  [members([], {}, { state: 'done' }), [['add', 'w', FORM], ['remove', 'w', 't1'], ['update', 'w', 't1', {}], ['link', 'w', 't2', 't1', true], ['route', 'w', 't1', []], ['wait', 'w', 't1', []], ['approval', 'w', 't1', null], ['card', 'w', 't1', 'a', 't5'], ['positions', 'w', [{ key: 't1', x: 1, y: 2 }]]]],
  [drafts([draftTask('x', { ...PINNED, base_branch: 'develop', route_start_swimlane_id: EXECUTING, wait_swimlane_ids: [TESTING], plan_approval: 'manual' }), taking('z', 't1'), draftTask('p', { profile_id: 'fast', base_branch: 'main' })]), [
    ['update', 'w', 'x', { title: ' Better ', description: '', labels: [], priority: 3 }], ['update', 'w', 'x', { title: ' ' }], ['update', 'w', 'x', {}], ['update', 'w', 'x', { projectId: null }], ['update', 'w', 'p', { projectId: 'b' }], ['update', 'w', 'p', { projectId: 'b', profile_id: 'deep' }],
    ['update', 'w', 'x', { projectId: 'b' }], ['update', 'w', 'x', { projectId: 'Project a' }], ['update', 'w', 'x', { projectId: 'C' }], ['update', 'w', 'x', { profile_id: 'fast' }], ['update', 'w', 'x', { profile_id: 'slow' }], ['update', 'w', 'x', { run_mode: 'other' }], ['update', 'w', 'x', { model_override: 'small', use_worktree: null }],
    ['update', 'w', 'z', { projectId: 'b' }], ['update', 'w', 'z', { title: 'Taken' }], ['update', 'w', 'z', { base_branch: 'main' }], ['update', 'w', 'nothing', { title: 'x' }],
  ]],
  // A task that becomes a workflow.
  [running([card('t1', 1, { title: ' Split it ', description: ' In two. ' }), card('t2', 2, { swimlane_id: EXECUTING }), card('t3', 3, { archived_at: 't' }), inWorkflow('t4', 4), card('t5', 5, { description: ' ' })]), [['make', 't1'], ['make', 't2'], ['make', 't3'], ['make', 't4'], ['make', 't5'], ['make', 'gone'], ['make', null], ['make', '']]],
  // What the screen sends in another type than it should.
  [drafts([draftTask('x')]), [
    ['add', 'w', { title: 5 } as never], ['add', 'w', { title: null } as never], ['update', 'w', 'x', { labels: ['ui', 3, null] } as never],
  ]],
  [members(), [['add', 'w', { title: 'x', labels: ['ui', 3], priority: 'high', description: 7 } as never], ['add', 'w', { title: 'y', labels: null, priority: null, description: null } as never]]],
  // The project of a task cannot be read.
  [{ ...drafts([draftTask('x')]), fails: ['project'] }, [['detail', 'w'], ['wait', 'w', 'x', [PLANNING]], ['approval', 'w', 'x', 'automatic'], ['add', 'w', { title: 'New' }]]],
  [members([], { fails: ['project'] }), [['detail', 'w'], ['wait', 'w', 't1', [TESTING]], ['approval', 'w', 't1', 'automatic'], ['route', 'w', 't1', [EXECUTING]]]],
];

const LINKED: Array<[World, Call[]]> = [
  [drafts([draftTask('x'), draftTask('y'), draftTask('z'), taking('t', 't2')], [waits('y', 'x')]), [
    ['link', 'w', 'x', 'y', true], ['link', 'w', 'y', 'z', true], ['link', 'w', 'z', 'x', true], ['link', 'w', 'x', 'x', true], ['link', 'w', 'x', 't', true], ['link', 'w', 't', 'x', true], ['link', 'w', 'x', 'y', false], ['link', 'w', 'x', 'y', false], ['link', 'w', 'q', 'x', true], ['link', 'w', 'x', 'q', true],
  ]],
  [members(), [['link', 'w', 't2', 't1', true], ['link', 'w', 't6', 't1', true], ['link', 'w', 't2', 't1', false], ['link', 'w', 't1', 't2', true], ['link', 'w', 't5', 't1', true], ['link', 'w', 't1', 't5', true]]],
  [drafts([draftTask('x'), taking('z', 't1'), taking('t', 't2')]), [
    ['candidates', 'w', 'a'], ['candidates', 'w', 'b'], ['candidates', 'w', ''], ['candidates', 'w', 'C'], ['candidates', 'gone', 'a'], ['card', 'w', 'x', 'b', 'b2'], ['card', 'w', 'x', 'b', 'b2'], ['card', 'w', 'x', 'b', 'b3'], ['card', 'w', 'x', 'a', 't1'], ['card', 'w', 'x', 'a', 't3'], ['card', 'w', 'x', 'a', 't5'],
    ['card', 'w', 'x', 'a', 'gone'], ['card', 'w', 'x', 'C', 't1'], ['card', 'w', 'q', 'b', 'b1'], ['card', 'w', 't', 'b', 'b1'], ['card', 'w', 'x', 'b', 'b1'],
  ]],
  [members(), [['candidates', 'w', 'a'], ['card', 'w', 't1', 'a', 't10'], ['card', 'w', 't2', 'a', 't5'], ['card', 'w', 't1', 'b', 't7'], ['card', 'w', 'nothing', 'a', 't5']]],
  [ready([draftTask('x')], [], [], { projects: [{ id: 'a' }, { id: 'b', at: 'gone' }] }), [['candidates', 'w', 'b'], ['card', 'w', 'x', 'b', 'b1']]],
];

const STEPS: Array<[World, Call[]]> = [
  [drafts([draftTask('x', { wait_swimlane_ids: [EXECUTING, TESTING] }), inB('y')], [], [SEND_BACK]), [
    ['route', 'w', 'x', [EXECUTING, CODE_REVIEW]], ['route', 'w', 'x', [PLANNING, EXECUTING, TESTING, MERGE]], ['route', 'w', 'x', []], ['route', 'w', 'x', [TO_DO]], ['route', 'w', 'x', [PLANNING, EXECUTING, CODE_REVIEW, TESTING, MERGE]], ['route', 'w', 'q', [PLANNING]], ['route', 'w', 'y', [B_EXECUTING]],
    ['wait', 'w', 'x', [EXECUTING, EXECUTING, CODE_REVIEW]], ['wait', 'w', 'x', [PLANNING, TESTING]], ['wait', 'w', 'x', []], ['wait', 'w', 'x', [DONE]], ['wait', 'w', 'x', ['nowhere']], ['wait', 'w', 'x', 'no list' as never], ['wait', 'w', 'x', [5] as never], ['wait', 'w', 'q', []],
    ['route', 'w', 'x', [EXECUTING, TESTING]], ['wait', 'w', 'x', [CODE_REVIEW]], ['wait', 'w', 'x', [MERGE]], ['wait', 'w', 'y', [B_EXECUTING]],
    ['approval', 'w', 'y', 'automatic'], ['approval', 'w', 'y', 'manual'], ['approval', 'w', 'y', null], ['approval', 'w', 'x', 'automatic'], ['approval', 'w', 'q', 'manual'],
  ]],
  [drafts([draftTask('x')], [], [`UPDATE swimlanes SET plan_approval = 'automatic'`]), [['approval', 'w', 'x', 'automatic'], ['approval', 'w', 'x', 'manual'], ['wait', 'w', 'x', [PLANNING]]]],
  [members(), [
    ['route', 'w', 't1', [EXECUTING, TESTING]], ['route', 'w', 't1', []], ['route', 'w', 't2', [EXECUTING, MERGE]], ['route', 'w', 't2', [TESTING]], ['route', 'w', 't5', [TESTING]], ['wait', 'w', 't1', [TESTING, TESTING]], ['wait', 'w', 't1', [DONE]], ['wait', 'w', 't3', [TESTING]], ['wait', 'w', 't5', []],
    ['approval', 'w', 't4', 'automatic'], ['approval', 'w', 't4', null], ['approval', 'w', 't3', 'manual'], ['approval', 'w', 't5', 'manual'],
  ]],
  [drafts([draftTask('x', { canvas_x: 1, canvas_y: 1 }), draftTask('y')]), [['positions', 'w', [{ key: 'x', x: 10.5, y: -10.5 }, { key: 'q', x: 1, y: 1 }]], ['positions', 'w', [{ key: 'y', x: 1, y: 1 }, { key: 'y', x: 2, y: 2 }]], ['positions', 'w', []], ['positions', 'w', null], ['positions', 'gone', null]]],
  [members(), [['positions', 'w', [{ key: 't1', x: 10.4, y: 1e3 }, { key: 't6', x: 0, y: 0 }]], ['positions', 'w', []], ['positions', 'w', null]]],
  [ready([], [], [], {}, { draft_json: null }), [['positions', 'w', null], ['add', 'w', { title: 'First' }]]],
];

export default {
  'screen-details': scenarios(methods, DETAILS),
  'screen-summaries': scenarios(methods, SUMMARIES),
  'screen-tasks': scenarios(methods, TASKS),
  'screen-links': scenarios(methods, LINKED),
  'screen-steps': scenarios(methods, STEPS),
};
