// What a person or an agent does with a workflow: plan, start, pause, change and delete it.
import { pauseWorkflowsOfProject } from '../../../../../src/main/workflows/workflow-hidden-project';
import { detachProjectFromWorkflows } from '../../../../../src/main/workflows/workflow-project-delete';
import { armWorkflowRecoveryOnIdle } from '../../../../../src/main/workflows/workflow-recovery';
import * as reopens from '../../../../../src/main/workflows/workflow-reopen';
import * as service from '../../../../../src/main/workflows/workflow-service';
import type { Task, Workflow, WorkflowReopenedTask, WorkflowTaskRunSettings } from '../../../../../src/shared/types';
import {
  B_DONE, B_EXECUTING, B_TO_DO, CODE_REVIEW, DONE, EXECUTING, MERGE, NOW, PLANNING, TESTING, TO_DO, id, link, liveSession, scenarios, session, task, workflow,
  type App, type Call, type Methods, type World,
} from './app';
import { visit } from './step';
import type { Turns } from './turns';

export const workflowOf = ({ id, title, state, revision }: Workflow) => ({ id, title, state, revision });
const taskOf = ({ id, title, display_id, swimlane_id, workflow_id }: Task) => ({ id, title, display_id, swimlane_id, workflow_id });

type Plan = service.PlanInput;
type Selected = { task: string; project?: string | null };
export const methods: Methods = {
  create: (_app: App, home: string, input: Parameters<typeof service.createWorkflow>[1]) => workflowOf(service.createWorkflow(home, input)),
  save: (app: App, id: string, input: Plan) => workflowOf(service.savePlan(app.context, 'a', id, input)),
  createPlan: (app: App, { brief, ...input }: Plan & { brief?: string }) => workflowOf(service.createWorkflowWithPlan(app.context, 'a', { brief }, input)),
  models: (app: App, tasks: service.PlannedTaskInput[]) => service.checkPlannedModels(app.context, 'a', tasks),
  parse: (_app: App, input: Record<string, unknown>) => service.parseRunSettingsInput(input),
  merge: (_app: App, now: WorkflowTaskRunSettings, input: Record<string, unknown>) => service.mergeRunSettings(now, service.parseRunSettingsInput(input)),
  profile: (app: App, projectId: string, profileId: string | null) => service.requireProfileOnBoard(app.context, projectId, profileId),
  start: async (app: App, id: string, resetTaskIds: string[] = []) => {
    const { workflow: started, ...rest } = await service.startWorkflow(app.context, 'a', id, { resetTaskIds });
    return { ...rest, workflow: workflowOf(started) };
  },
  resets: (app: App, id: string) => service.planStart(app.context, 'a', id).resets,
  pause: async (app: App, id: string, options: Parameters<typeof service.pauseWorkflow>[4] = {}) => {
    const { workflow: paused, ...rest } = await service.pauseWorkflow(app.context, 'a', id, 'a test', options);
    return { ...rest, workflow: workflowOf(paused) };
  },
  resume: async (app: App, id: string) => {
    const { workflow: resumed, ...rest } = await service.resumeWorkflow(app.context, 'a', id, 'a test');
    return { ...rest, workflow: workflowOf(resumed) };
  },
  resumeAgain: (app: App, id: string) => service.resumeWorkflow(app.context, 'a', id, 'a test'),
  link: (app: App, id: string, input: Parameters<typeof service.linkTasks>[3]) => {
    const linked = service.linkTasks(app.context, 'a', id, input);
    return { link: linked.link, joined: linked.joined.map(taskOf) };
  },
  unlink: (app: App, id: string, input: Parameters<typeof service.unlinkTasks>[3]) => service.unlinkTasks(app.context, 'a', id, input),
  route: (app: App, id: string, input: Parameters<typeof service.setTaskRoute>[3]) => taskOf(service.setTaskRoute(app.context, 'a', id, input)),
  waits: (app: App, id: string, projectId: string, taskId: string, waits: string[]) => taskOf(service.setTaskWaitsByIds(app.context, 'a', id, { taskId, projectId, waits })),
  routeIds: (app: App, id: string, projectId: string, taskId: string, start: string | null, last: string | null, skipped: string[]) => taskOf(service.setTaskRouteByIds(app.context, 'a', id, {
    taskId, projectId, route: { route_start_swimlane_id: start, route_last_swimlane_id: last, skipped_swimlane_ids: skipped },
  })),
  add: (app: App, id: string, input: Parameters<typeof service.addWorkflowTask>[3]) => taskOf(service.addWorkflowTask(app.context, 'a', id, input)),
  remove: (app: App, id: string, input: Selected) => {
    const removal = service.removeFromWorkflow(app.context, 'a', id, input);
    return { ...removal, task: taskOf(removal.task) };
  },
  sendBack: async (app: App, id: string, input: Selected) => {
    const sent = await service.sendWorkflowTaskToTodo(app.context, 'a', id, input);
    return { ...sent, task: taskOf(sent.task) };
  },
  delete: (app: App, id: string) => {
    const { workflow: deleted, released } = service.deleteWorkflow(app.context, 'a', id);
    return { released, workflow: workflowOf(deleted) };
  },
  /** Deletes a workflow, and then its tasks that never started. */
  deleteAll: async (app: App, id: string) => service.deleteNeverStartedTasks(app.context, service.deleteWorkflow(app.context, 'a', id).released),
  idle: (app: App, sessionId: string) => armWorkflowRecoveryOnIdle(app.context, sessionId),
  rename: (app: App, id: string, title: string) => workflowOf(service.renameWorkflow(app.context, 'a', id, title)),
  resolve: (_app: App, selector: string) => workflowOf(service.resolveWorkflow('a', selector)),
  reopen: (app: App, projectId: string, taskIds: string[]) => reopens.pauseForReopen(app.context, projectId, taskIds.map((taskId) => app.task(projectId, taskId))),
  undo: (app: App, projectId: string, records: reopens.ReopenRecord[]) => reopens.undoReopen(app.context, projectId, records),
  redone: (app: App, id: string, taskIds: string[], waitedOn: WorkflowReopenedTask[]) => reopens.resumeAfterReopen(app.context, 'a', id, taskIds, waitedOn),
  forgetWait: (_app: App, id: string) => reopens.forgetReopenWait('a', id),
  hidden: (app: App, projectId: string) => pauseWorkflowsOfProject(app.context, projectId),
  detach: (app: App, projectId: string) => detachProjectFromWorkflows(app.context, projectId),
};

/** A task with a number of its own. */
export const card = (taskId: string, number: number, values: Record<string, unknown> = {}) => task(taskId, { display_id: number, ...values });
export const inWorkflow = (taskId: string, number: number, values: Record<string, unknown> = {}) => card(taskId, number, { workflow_id: 'w', workflow_project_id: 'a', ...values });
export const AB: World['projects'] = [{ id: 'a' }, { id: 'b' }];
export const PROFILES = [
  { id: 'fast', name: 'Fast', columns: {} }, { id: 'deep', name: ' Deep Work ', columns: {} },
] as unknown as World['profiles'];

// Plans.
const entry = (key: string, more: Record<string, unknown> = {}) => ({ key, title: `Task ${key}`, ...more }) as service.PlannedTaskInput;
const plan = (tasks: unknown, links: unknown = [], more: Record<string, unknown> = {}): Call => ['save', 'w', { tasks, links, ...more }];
export const waits = (blocked: string, blocker: string) => ({ blocked, blocker });
const planned = (more: Record<string, unknown> = {}): Call => plan([entry('x', more)]);
const drafts = (more: string[] = [], changes: World = {}): World => ({ projects: AB, profiles: PROFILES, ...changes, rows: { a: [workflow('w', { state: 'draft' }), ...more], ...changes.rows } });
export const outside = [
  card('t1', 1), card('t2', 2, { swimlane_id: EXECUTING }), card('t3', 3, { swimlane_id: DONE }), card('t4', 4, { archived_at: 't' }),
  card('t5', 5, { workflow_id: 'other', workflow_project_id: 'a' }), workflow('other'),
];
const FULL = {
  description: 'Do it.', routeStart: 'planning', routeLast: ' Testing ', skip: ['Code Review', '', 'code review'], wait: ['Executing'], labels: ['ui', 'api'], priority: 2,
  baseBranch: ' develop ', useWorktree: false, runMode: 'agent_override', agentOverride: 'writer', modelOverride: 'big', effortOverride: 'high', permissionMode: 'acceptEdits',
};
const PLANS: Array<[World, Call[]]> = [
  [drafts(outside), [
    plan([entry(' x ', FULL), entry('y', { project: ' project B ', useWorktree: true }), entry('z', { existingTask: '1', wait: ['Testing'] })], [waits('y', 'x'), waits('y', 'x'), waits('z', 'y')], { title: 'A plan' }),
    ['sql', 'a', `UPDATE workflows SET draft_json = json_set(draft_json, '$.tasks[0].canvas_x', 5, '$.tasks[0].canvas_y', 6)`],
    plan([entry('y'), entry('x')], [], { revision: 1 }),
    plan([entry('x')], [], { revision: 1 }),
    plan([]),
  ]],
  [drafts(outside), [
    ['save', 'gone', { tasks: [], links: [] }], ['save', 'other', { tasks: [], links: [] }],
    ['save', 'w', { links: [] }], ['save', 'w', { tasks: [] }], plan(Array.from({ length: 101 }, () => ({}))),
    planned({ key: ' ' }), plan([{ title: 'No key' }]), planned({ title: ' ' }), plan([entry('x'), entry('y'), entry('x')]),
    planned({ project: 'C' }), planned({ project: 'b', existingTask: '#1' }),
    planned({ routeStart: 'Nowhere' }), planned({ routeStart: 'To Do' }), planned({ routeLast: 'Done' }), planned({ skip: ['Nowhere'] }), planned({ routeStart: 'Testing', routeLast: 'Planning' }),
    planned({ wait: ['Nowhere'] }), planned({ wait: ['Done'] }), planned({ wait: ['Testing'], skip: ['Testing'] }), planned({ wait: ['Testing'], routeLast: 'Executing' }),
    ...['#99', '#3', '4', 't5'].map((existingTask) => planned({ existingTask })),
    plan([entry('x', { existingTask: '1' }), entry('y', { existingTask: 't1' })]),
    planned({ existingTask: '1', baseBranch: 'main' }), planned({ existingTask: '1', profile: 'fast' }),
    planned({ existingTask: '2', skip: ['Executing'] }), plan([entry('x', { existingTask: '2', skip: ['Executing'] }), entry('y')], [waits('x', 'y')]), planned({ existingTask: '2' }),
    plan([entry('x')], [{}]), plan([entry('x')], [{ blocker: 'x' }]), plan([entry('x')], [waits('x', 'q')]), plan([entry('x')], [waits('x', 'x')]),
    plan([entry('x'), entry('y'), entry('z')], [waits('y', 'x'), waits('z', 'y'), waits('x', 'z')]),
  ]],
  [drafts(), [
    planned({ profile: ' FAST ' }), planned({ profile: 'deep work', runMode: 'column_settings' }), planned({ profile: 'slow' }), planned({ profile: 'fast', modelOverride: 'big' }), planned({ profile: 'fast', runMode: 'agent_override' }),
    planned({ runMode: 'column_settings', effortOverride: 'low' }), planned({ runMode: 'other' }), planned({ permissionMode: 'other' }), planned({ agentOverride: 'nobody' }), planned({ baseBranch: 'a..b' }), planned({ agentOverride: ' ', modelOverride: ' ' }),
    planned({ planApproval: 'manual' }), planned({ planApproval: 'automatic' }), planned({ planApproval: 'manual', agentOverride: 'writer' }), planned({ planApproval: 'automatic', skip: ['Planning'] }),
    planned({ wait: ['Planning'] }), planned({ wait: ['Planning', 'Testing'], planApproval: 'manual' }), planned({ wait: ['Planning'], planApproval: 'automatic' }),
  ]],
  [drafts([], { profiles: [] }), [planned({ profile: 'fast' }), ['sql', 'a', `UPDATE swimlanes SET plan_approval = 'automatic'`], planned({ planApproval: 'manual' }), planned({ planApproval: 'automatic' }), planned({ wait: ['Planning'] })]],
  [drafts([`UPDATE workflows SET plan_approval = 'manual', draft_json = '{"tasks":[],"links":[]}'`]), [plan([entry('x')])]],
  [drafts([`DELETE FROM swimlanes WHERE role = 'done'`, card('t1', 1)]), [planned({ existingTask: '1' }), planned()]],
  [drafts(), [
    ['createPlan', { title: ' New ', brief: 'Why.', tasks: [entry('x')], links: [] }], ['createPlan', { tasks: [entry('x', { project: 'C' })], links: [] }], ['createPlan', { tasks: [], links: [] }],
    ['create', 'a', {}], ['create', 'b', { title: 'Named', brief: 'Why.', sourceTaskId: 't1' }],
  ]],
  // The plan cannot be stored, and the workflow made for it goes too.
  [drafts([`CREATE TRIGGER stops_update BEFORE UPDATE ON workflows BEGIN SELECT RAISE(ABORT, 'It is locked.'); END`]), [['createPlan', { title: 'New', tasks: [entry('x')], links: [] }]]],
  // A plan that is refused makes no workflow.
  [drafts(), [
    ['createPlan', { title: 'Twice', tasks: [entry('x'), entry('x')], links: [] }], ['resolve', 'Twice'], ['createPlan', { title: 'Nothing', tasks: [entry('x')], links: [waits('x', 'q')] }], ['resolve', 'Nothing'],
  ]],
];

const DEFAULTS = { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null };
export const PINNED = { ...DEFAULTS, run_mode: 'agent_override', agent_override: 'writer', model_override: 'big', permission_mode: 'plan' };
const SETTINGS: Array<[World, Call[]]> = [
  [{ projects: AB, profiles: PROFILES }, [
    ['parse', {}], ['parse', { base_branch: ' main ', use_worktree: 1, run_mode: 'agent_override', profile_id: null, agent_override: 'planner', model_override: ' ', effort_override: 'low', permission_mode: 'plan' }],
    ['parse', { base_branch: 5 }], ['parse', { use_worktree: 2 }], ['parse', { use_worktree: 'yes' }], ['parse', { use_worktree: null, permission_mode: null }], ['parse', { run_mode: null }], ['parse', { run_mode: 'other' }],
    ['parse', { permission_mode: 'other' }], ['parse', { agent_override: 'nobody' }], ['parse', { base_branch: 'a b' }],
    ...[{ profile_id: 'fast' }, { model_override: 'small' }, { run_mode: 'column_settings' }, { base_branch: 'main', use_worktree: 0 }, { profile_id: null }, { agent_override: null, model_override: null, permission_mode: null }]
      .flatMap((input): Call[] => [DEFAULTS, PINNED, { ...DEFAULTS, profile_id: 'deep' }].map((now): Call => ['merge', now, input])),
    ['profile', 'a', null], ['profile', 'a', 'fast'], ['profile', 'a', 'slow'], ['profile', 'gone', 'slow'],
  ]],
  [{ projects: AB, config: { cliPaths: { writer: '/bin/writer' }, models: { planner: ['big', 'small'] } }, turns: { rejections: { huge: 'There is no model huge.' } }, rows: { b: [`UPDATE swimlanes SET agent_override = 'writer' WHERE id = '${B_TO_DO}'`] } }, [
    ['models', [entry('x'), entry('y', { modelOverride: ' big ' }), entry('z', { effortOverride: 'high', agentOverride: 'writer', project: 'b' })]],
    ['models', [entry('x', { modelOverride: 'big' }), entry('y', { modelOverride: 'huge' }), entry('z', { modelOverride: 'big' })]], ['models', [{ modelOverride: 'huge' }]], ['models', [entry('x', { modelOverride: 'big', project: 'C' })]],
  ]],
];

// Starts.
export const draftTask = (key: string, more: Record<string, unknown> = {}) => ({
  key, project_id: null, title: `Task ${key}`, description: '', existing_task_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [],
  labels: [], priority: 0, canvas_x: null, canvas_y: null, plan_approval: null, ...DEFAULTS, ...more,
});
export const taking = (key: string, taskId: string, more: Record<string, unknown> = {}) => draftTask(key, { existing_task_id: taskId, ...more });
export const ready = (tasks: unknown[], links: unknown[] = [], more: string[] = [], changes: World = {}, fields: Record<string, unknown> = {}): World => ({
  projects: AB, ...changes, rows: { a: [workflow('w', { state: 'draft', draft_json: JSON.stringify({ tasks, links }), ...fields }), ...more], ...changes.rows },
});
const START: Call[] = [['start', 'w']];
const RICH = draftTask('x', {
  description: 'Do it.', route_start_swimlane_id: PLANNING, route_last_swimlane_id: TESTING, skipped_swimlane_ids: [CODE_REVIEW], wait_swimlane_ids: [EXECUTING], labels: ['ui'], priority: 2, canvas_x: 5, canvas_y: 6,
  plan_approval: 'manual', base_branch: 'develop', use_worktree: 0, run_mode: 'agent_override', agent_override: 'writer', model_override: 'big', effort_override: 'high', permission_mode: 'acceptEdits',
});
export const inB = (key: string, more: Record<string, unknown> = {}) => draftTask(key, { project_id: 'b', ...more });
const STOPS_INSERT = `CREATE TRIGGER stops_insert BEFORE INSERT ON tasks BEGIN SELECT RAISE(ABORT, 'The disk is full.'); END`;
const STARTS: Array<[World, Call[]]> = [
  [ready([RICH, inB('y', { use_worktree: 1 }), draftTask('z')], [waits('y', 'x'), waits('z', 'y')]), [...START, ...START]],
  [ready([]), START],
  [ready([], [], [], {}, { draft_json: null }), [...START, ['start', 'gone']]],
  [ready([draftTask('x')], [], [], {}, { state: 'running' }), START],
  [ready([taking('x', 't1', { canvas_x: 1 }), taking('y', 't2'), taking('z', 't6', { project_id: 'b' }), draftTask('q')], [waits('q', 'y')], [card('t1', 1, { automations_disabled: 1 }), card('t2', 2, { swimlane_id: EXECUTING })], { rows: { b: [card('t6', 6, { swimlane_id: B_TO_DO })] } }), START],
  // Tasks that are done count as finished.
  [ready([taking('x', 't3'), taking('y', 't4'), draftTask('z'), draftTask('q')], [waits('x', 'z'), waits('q', 'x')], outside), START],
  [ready([taking('x', 't3')], [], outside), START],
  [ready([taking('x', 't3'), draftTask('y')], [], [...outside, `UPDATE tasks SET workflow_id = 'other', workflow_project_id = 'a' WHERE id = 't3'`]), START],
  [ready([taking('x', 't5')], [], outside), START],
  [ready([taking('x', 'gone')]), START],
  [ready([taking('x', 't2', { skipped_swimlane_ids: [EXECUTING] })], [], outside), START],
  [ready([draftTask('x', { project_id: 'gone' })]), START],
  [ready([inB('x')], [], [], { projects: [{ id: 'a' }, { id: 'b', at: 'gone' }] }), START],
  [ready([inB('x')], [], [], { projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }), START],
  [ready([inB('x')], [], [], { rows: { b: [`DELETE FROM swimlanes WHERE role = 'todo'`] } }), START],
  [ready([draftTask('x')], [], [], {}, { plan_approval: 'manual' }), START],
  // The task it was planned from.
  ...([{}, { swimlane_id: EXECUTING }, { archived_at: 't' }].map((fields): [World, Call[]] => [ready([draftTask('x')], [], [card('src', 9, fields)], {}, { source_task_id: 'src', title: 'Split it' }), START])),
  [ready([draftTask('x')], [], [card('src', 9)], { turns: { moveFails: 'The branch is busy.' } }, { source_task_id: 'src' }), START],
  [ready([taking('x', 'src')], [], [card('src', 9)], {}, { source_task_id: 'src' }), START],
  [ready([draftTask('x')], [], [], {}, { source_task_id: 'gone' }), START],
  // A write that fails after another board was written.
  [ready([draftTask('x'), taking('t', 't1'), inB('y')], [], [card('t1', 1)], { rows: { b: [STOPS_INSERT] } }), [...START, ['sql', 'b', 'DROP TRIGGER stops_insert'], ...START]],
  [ready([draftTask('x'), inB('y')], [], [`CREATE TRIGGER stops_delete BEFORE DELETE ON tasks BEGIN SELECT RAISE(ABORT, 'It is locked.'); END`], { rows: { b: [STOPS_INSERT] } }), START],
  [ready([draftTask('x'), draftTask('y')], [waits('y', 'x')], [`CREATE TRIGGER stops_link BEFORE INSERT ON task_links BEGIN SELECT RAISE(ABORT, 'No link.'); END`]), START],
];
const WAITERS = [taking('x', 't2'), taking('y', 't7', { project_id: 'b' }), draftTask('z'), taking('q', 't3'), taking('r', 't8')];
const resetting = (turns: Turns = {}, changes: World = {}): World => ready(WAITERS, [waits('x', 'z'), waits('y', 'x'), waits('r', 'q')], [...outside, card('t8', 8, { swimlane_id: TESTING })], {
  ...changes, turns, rows: { b: [card('t7', 7, { swimlane_id: B_EXECUTING }), ...(changes.rows?.b ?? [])] },
});
const RESETS: Array<[World, Call[]]> = [
  [resetting(), [['resets', 'w'], ['start', 'w'], ['start', 'w', ['t2']], ['start', 'w', ['t7', 't2']]]],
  [resetting({ moveFails: 'The branch is busy.' }), [['start', 'w', ['t2', 't7']]]],
  [resetting({}, { during: { move: [['set', { moveFails: null }]] } }), [['start', 'w', ['t2', 't7']]]],
  [resetting({ moveStays: true }), [['start', 'w', ['t2', 't7']]]],
  [resetting({}, { during: { move: [['sql', 'b', `UPDATE swimlanes SET role = NULL WHERE role = 'todo'`]] } }), [['start', 'w', ['t2', 't7']]]],
  [ready([taking('x', 't2', { skipped_swimlane_ids: [EXECUTING] }), draftTask('z')], [waits('x', 'z')], outside), [['start', 'w', ['t2']]]],
  [ready([taking('x', 't2'), taking('y', 'gone'), draftTask('z')], [waits('x', 'z')], outside), [['start', 'w', ['t2']]]],
  // A task that is gone, or done, or a wait for one that is not taken in.
  [ready([taking('x', 't2'), taking('y', 't1')], [waits('x', 'y')], outside), [['resets', 'w']]],
  [ready([taking('x', 't2'), taking('y', 't2')], [waits('x', 'nothing')], outside), [['resets', 'w']]],
];

// Pause and resume.
export const running = (more: string[], changes: World = {}, fields: Record<string, unknown> = {}): World => ({ projects: AB, ...changes, rows: { a: [workflow('w', fields), ...more], ...changes.rows } });
const TEAM = [
  inWorkflow('t1', 1, { swimlane_id: EXECUTING, session_id: 's1' }), inWorkflow('t2', 2, { swimlane_id: TESTING, session_id: 's2' }), inWorkflow('t3', 3), card('t4', 4, { swimlane_id: EXECUTING }),
];
const team = (changes: World = {}, more: string[] = [], fields: Record<string, unknown> = {}): World => running([...TEAM, ...more], {
  sessions: [liveSession('s1', 't1'), liveSession('s2', 't2'), liveSession('s4', 't4')], ...changes, rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_EXECUTING })] },
}, fields);
const byOwn: Call = ['pause', 'w', { callerSessionId: 's1' }];
const PAUSES: Array<[World, Call[]]> = [
  [team(), [['pause', 'w'], ['pause', 'w'], ['pause', 'gone']]],
  ...['draft', 'done'].map((state): [World, Call[]] => [team({}, [], { state }), [['pause', 'w'], ['resume', 'w']]]),
  [team({ turns: { pauseFails: { t2: 'It hangs.' } } }), [['pause', 'w']]],
  [team({ turns: { pauseFails: { t1: 'It hangs.', t6: 'The host is away.' } } }), [['pause', 'w']]],
  [team(), [['pause', 'w', { reopenedTasks: [{ taskId: 't2', reopenedAt: NOW }] }]]],
  [team(), [byOwn]],
  [team(), [['pause', 'w', { callerSessionId: 's4' }]]],
  [team(), [['pause', 'w', { callerSessionId: null }]]],
  [team({ during: { 'own-turn': [['sql', 'a', `UPDATE workflows SET state = 'running'`]] } }), [byOwn]],
  [team({ during: { 'own-turn': [['sql', 'a', `DELETE FROM workflows`]] } }), [byOwn]],
  [team({ turns: { ownTurnFails: 'The session is gone.' } }), [byOwn]],
  [team({ during: { 'own-turn': [['set', { pauseFails: { t1: 'It hangs.' } }]] } }), [byOwn]],
  [team({ sessions: [liveSession('new', 't1'), liveSession('s2', 't2')] }), [byOwn]],
];
const paused = (more: string[], changes: World = {}): World => running(more, changes, { state: 'paused' });
/** One task that may come back. */
const lone = (fields: Record<string, unknown> = {}, changes: World = {}, more: string[] = []): World => paused([inWorkflow('t1', 1, { swimlane_id: EXECUTING, ...fields }), ...more], changes);
const RESUME: Call[] = [['resume', 'w']];
const asleep = (by: string | null, startedAt = '2026-12-23T01:00:00.000Z') => session('r1', 't1', { status: 'suspended', suspended_by: by, started_at: startedAt });
const NO_AGENT = `UPDATE swimlanes SET auto_spawn = 0 WHERE id = '${EXECUTING}'`;
const resting = (suspendedBy: string | null | undefined) => [liveSession('p1', 't1', { status: 'suspended', suspendedBy: suspendedBy as never })];
const entered = visit('2026-12-23T02:00:00.000Z').replace("'t'", "'t1'");
const BLOCKED = { turns: { resumeFails: { t1: 'It was refused.' } } };
const RESUMES: Array<[World, Call[]]> = [
  [paused([...TEAM, inWorkflow('t5', 5, { swimlane_id: CODE_REVIEW }), inWorkflow('t7', 7, { archived_at: 't', swimlane_id: EXECUTING }), inWorkflow('t8', 8, { swimlane_id: DONE }), session('r2', 't2', { status: 'suspended' })], {
    sessions: [liveSession('s1', 't1')], turns: { workSerials: { s1: 2 } }, activity: { s1: 'idle' }, rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_EXECUTING }), inWorkflow('t9', 9, { swimlane_id: B_DONE })] },
  }), RESUME],
  ...['user', 'auto', 'low_memory', 'system', null].flatMap((by): Array<[World, Call[]]> => [[lone({}, {}, [asleep(by)]), RESUME], [lone({}, {}, [asleep(by), NO_AGENT]), RESUME]]),
  ...['user', 'auto', 'system', null, undefined].map((by): [World, Call[]] => [lone({}, { sessions: resting(by) }, [NO_AGENT]), RESUME]),
  [lone({}, { sessions: resting('user') }), RESUME],
  [lone({}, { sessions: resting('user') }, [NO_AGENT, session('r1', 't1', { status: 'exited', started_at: '2026-12-23T01:00:00.000Z' }), entered]), RESUME],
  [lone({}, { sessions: resting('user') }, [NO_AGENT, session('r1', 't1', { status: 'exited', started_at: '2026-12-23T03:00:00.000Z' }), entered]), RESUME],
  [lone({ profile_id: 'fast' }, { profiles: [{ id: 'fast', name: 'Fast', columns: { [EXECUTING]: { auto_spawn: false } } }] as never }), RESUME],
  [lone({ profile_id: 'fast' }, { profiles: [{ id: 'fast', name: 'Fast', columns: { [EXECUTING]: { auto_spawn: true } } }] as never }, [NO_AGENT]), RESUME],
  [lone({}, { turns: { startFails: 'There is no CLI.' } }), RESUME],
  [lone({}, { turns: { resumeCancelled: ['t1'] } }, [asleep('user')]), RESUME],
  [lone({}, BLOCKED, [asleep('user')]), RESUME],
  ...[`UPDATE tasks SET swimlane_id = '${TO_DO}'`, `UPDATE tasks SET swimlane_id = '${DONE}'`, `UPDATE tasks SET archived_at = 't'`, 'DELETE FROM sessions; DELETE FROM tasks', 'ALTER TABLE swimlanes RENAME TO old_swimlanes']
    .map((statement): [World, Call[]] => [lone({}, { ...BLOCKED, during: { 'resume-task': [['sql', 'a', statement]] } }, [asleep('user')]), RESUME]),
  // The task changes before its agent's turn to come back.
  ...[`UPDATE tasks SET swimlane_id = '${TO_DO}'`, `UPDATE tasks SET archived_at = 't'`, 'DELETE FROM tasks'].map((statement): [World, Call[]] => [lone({}, { during: { lock: [['sql', 'a', statement]] } }), RESUME]),
  // It runs, and is shown as paused because the user paused each of its agents.
  [running([inWorkflow('t1', 1, { swimlane_id: EXECUTING }), inWorkflow('t2', 2), asleep('user')], { sessions: resting('user') }), RESUME],
  [running([inWorkflow('t1', 1, { swimlane_id: EXECUTING }), inWorkflow('t2', 2, { swimlane_id: TESTING }), asleep('user')], { sessions: [...resting('user'), liveSession('s2', 't2')] }), RESUME],
  [running([inWorkflow('t1', 1, { swimlane_id: EXECUTING }), asleep('system')], { sessions: resting('system') }), RESUME],
  [paused([inWorkflow('t1', 1)], { projects: [{ id: 'a' }, { id: 'b', hidden: true }], rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_EXECUTING })] } }), RESUME],
  // A column that starts a new conversation each time, and one with its own.
  ...["session_spawn_strategy = 'always_spawn_new'", "session_target = 'isolated'"].map((values): [World, Call[]] => [lone({}, {}, [asleep('system'), `UPDATE swimlanes SET ${values} WHERE id = '${EXECUTING}'`]), RESUME]),
  // Pressed again while its agents still come back.
  [lone({}, { during: { 'resume-task': [['resumeAgain', 'w']] } }, [asleep('user')]), RESUME],
];

// Changes to a workflow that has started.
export const members = (more: string[] = [], changes: World = {}, fields: Record<string, unknown> = {}): World => running([
  inWorkflow('t1', 1), inWorkflow('t2', 2, { swimlane_id: EXECUTING }), inWorkflow('t3', 3, { swimlane_id: DONE }), inWorkflow('t4', 4), card('t5', 5), card('t10', 10, { swimlane_id: TESTING, automations_disabled: 1 }),
  card('t11', 11, { swimlane_id: DONE }), card('t12', 12, { archived_at: 't' }), workflow('other'), card('t13', 13, { workflow_id: 'other', workflow_project_id: 'a' }), ...more,
], { ...changes, rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_TO_DO }), card('t7', 7, { swimlane_id: B_EXECUTING }), card('b1', 1, { swimlane_id: B_TO_DO }), ...(changes.rows?.b ?? [])] } }, fields);
const linking = (blocker: string, blocked: string, more: Record<string, unknown> = {}): Call => ['link', 'w', { blocker, blocked, ...more }];
const unlinking = (blocker: string, blocked: string, more: Record<string, unknown> = {}): Call => ['unlink', 'w', { blocker, blocked, ...more }];
const STOPS_CHANGE = `CREATE TRIGGER stops_change BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'The disk is full.'); END`;
const LINKS: Array<[World, Call[]]> = [
  [members(), [
    linking('t2', '1'), linking('2', 't1'), linking('t1', 't4'), linking('t4', '1'), linking('1', '#1'), linking('1', '2'), linking('3', '1'), linking('99', '1'), linking('11', '1'), linking('12', '1'), linking('13', '1'), linking('1', '10'),
    linking('t6', '4'), linking('1', '6', { blockedProject: 'Project b' }), linking('1', '1', { blockerProject: 'b' }), linking('1', '4', { blockerProject: 'C' }), linking('6', '4', { blockerProject: '' }),
    unlinking('2', '1'), unlinking('2', '1'), unlinking('1', '6', { blockedProject: 'b' }), unlinking('5', '1'), unlinking('99', '1'), unlinking('t6', '4'),
  ]],
  [members(), [linking('10', '5'), linking(' t7 ', 't5')]],
  [members(), [linking('t7', '1'), ['link', 'gone', { blocker: '1', blocked: '4' }]]],
  [members([], { rows: { b: [`DELETE FROM swimlanes WHERE role = 'done'`] } }), [linking('t7', '1')]],
  [members([], {}, { state: 'draft' }), [linking('1', '4'), unlinking('1', '4'), ['route', 'w', { task: '1' }], ['waits', 'w', 'a', 't1', []], ['routeIds', 'w', 'a', 't1', null, null, []], ['add', 'w', entry('x')]]],
  [members([`UPDATE tasks SET plan_approval = 'automatic', agent_override = 'writer' WHERE id = 't5'`, `UPDATE tasks SET plan_approval = 'manual' WHERE id = 't10'`]), [linking('10', '5')]],
  // The card cannot be taken in: no link to it stays.
  [members([STOPS_CHANGE]), [linking('10', '1'), ['sql', 'a', 'DROP TRIGGER stops_change'], unlinking('10', '1')]],
  [members([], { rows: { b: [STOPS_CHANGE] } }), [linking('t7', '1'), ['sql', 'b', 'DROP TRIGGER stops_change'], unlinking('t7', '1')]],
];
const routing = (named: string, more: Record<string, unknown> = {}): Call => ['route', 'w', { task: named, ...more }];
const ROUTES: Array<[World, Call[]]> = [
  [members(), [
    routing('1', { routeStart: 'Executing', routeLast: 'Testing', skip: ['Code Review', 'code review', ' '], wait: ['Testing'] }), routing('1', { routeLast: 'Planning' }), routing('1', { skip: ['Testing'] }), routing('1', { routeStart: null, routeLast: null, skip: [], wait: [] }),
    routing('1', { routeStart: 'Testing', routeLast: 'Executing' }), routing('1', { skip: null, wait: null }), routing('1', { routeStart: 'Nowhere' }), routing('1', { wait: ['Nowhere'] }), routing('3', { skip: [] }), routing('5'), routing('6', { project: 'b', skip: ['Testing'] }),
    // A task in progress keeps the part it has done.
    routing('2', { skip: ['Planning'] }), routing('2', { wait: ['Executing'] }), routing('2', { skip: ['Testing'], wait: ['Merge'] }), routing('2', { routeStart: 'Testing' }), routing('2', { routeLast: 'Planning' }), routing('2', { routeLast: 'Executing' }),
  ]],
  [members(), [
    ['waits', 'w', 'a', 't1', [PLANNING]], ['waits', 'w', 'a', 't1', [PLANNING, TESTING, TESTING]], ['waits', 'w', 'a', 't1', []], ['waits', 'w', 'a', 't2', [PLANNING]], ['waits', 'w', 'a', 't2', [TESTING]], ['waits', 'w', 'a', 't2', [EXECUTING]], ['waits', 'w', 'a', 't3', [PLANNING]],
    ['waits', 'w', 'a', 't1', [DONE]], ['waits', 'w', 'a', 't1', ['nowhere']], ['waits', 'w', 'b', 't6', []], routing('4', { wait: ['Planning'], routeLast: 'Testing' }), routing('4', { routeLast: null }), ['sql', 'a', `UPDATE swimlanes SET plan_approval = 'automatic'`], ['waits', 'w', 'a', 't2', [PLANNING]],
    // The plans go on by themselves, so a wait at the plan makes the task's own approval manual. A task in Done is refused.
    ['waits', 'w', 'a', 't3', [PLANNING]], ['waits', 'w', 'a', 't1', [PLANNING, TESTING]], routing('4', { wait: ['Planning'] }),
  ]],
  [members(), [
    ['routeIds', 'w', 'a', 't1', EXECUTING, MERGE, [TESTING]], ['routeIds', 'w', 'a', 't1', MERGE, EXECUTING, []], ['routeIds', 'w', 'a', 't2', null, PLANNING, []], ['routeIds', 'w', 'a', 't2', null, TESTING, [MERGE]], ['routeIds', 'w', 'a', 't3', null, null, []], ['routeIds', 'w', 'b', 't6', null, null, []],
  ]],
  [members([`UPDATE tasks SET skipped_swimlane_ids = '["${PLANNING}"]', wait_swimlane_ids = '["${EXECUTING}"]' WHERE id = 't2'`]), [routing('2', { skip: [] }), routing('2', { skip: ['Planning', 'Testing'] }), routing('2', { wait: [] })]],
  [members([], {}, { plan_approval: 'manual' }), [['waits', 'w', 'a', 't2', [PLANNING]], ['waits', 'w', 'a', 't1', [PLANNING]]]],
];
const adding = (more: Record<string, unknown> = {}): Call => ['add', 'w', { title: ' New task ', ...more }];
const ADDS: Array<[World, Call[]]> = [
  [members([], { profiles: PROFILES }), [
    adding({ ...FULL, waitsFor: ['1', { task: 't1' }, '#2', 't3'] }), adding({ project: 'b', waitsFor: ['t6', '1', { task: '1', project: 'b' }] }), adding({ waitsFor: ['t7'] }), adding({ waitsFor: [{ task: '7', project: 'Project b' }] }),
    adding({ title: ' ' }), ['add', 'w', {}], adding({ project: 'C' }), adding({ routeStart: 'Testing', routeLast: 'Planning' }), adding({ skip: ['Nowhere'] }), adding({ wait: ['Nowhere'] }), adding({ agentOverride: 'nobody' }), adding({ profile: 'fast' }),
    adding({ waitsFor: ['11'] }), adding({ waitsFor: ['99'] }), adding({ wait: ['Planning', 'Merge'] }), adding({ wait: ['Planning'], planApproval: 'automatic' }), adding({ planApproval: 'manual' }), adding({ planApproval: 'automatic' }),
    adding({ agentOverride: 'nobody', runSettings: { ...PINNED, base_branch: 'main' } }),
  ]],
  [members([], { rows: { b: [`UPDATE swimlanes SET role = NULL WHERE role = 'todo'`] } }), [adding({ project: 'b' })]],
];

// Tasks that leave a workflow, and workflows that end.
const removing = (named: string, more: Record<string, unknown> = {}): Call => ['remove', 'w', { task: named, ...more }];
export const CHAIN = [link(['a', 't2'], ['a', 't1']), link(['a', 't2'], ['a', 't4']), link(['b', 't6'], ['a', 't4']), link(['a', 't3'], ['a', 't4']), link(['a', 't1'], ['b', 't6'])];
const sending = (named: string, more: Record<string, unknown> = {}): Call => ['sendBack', 'w', { task: named, ...more }];
/** One task's agent went idle, so recovery is about to help it. */
const helped = members(["UPDATE tasks SET session_id = 's2' WHERE id = 't2'"], { sessions: [liveSession('s2', 't2')], activity: { s2: 'idle' }, workSerials: { s2: 3 } });
const REMOVALS: Array<[World, Call[]]> = [
  [members(CHAIN), [removing('3'), removing('5'), removing('99'), removing('2'), removing('6', { project: 'b' }), removing('6')]],
  [members(CHAIN, {}, { state: 'paused' }), [sending('1'), sending('3'), sending('5'), sending('2'), ['sql', 'a', `UPDATE tasks SET swimlane_id = '${TESTING}' WHERE id = 't4'`], sending('4')]],
  [members(CHAIN), [sending('2')]],
  [members(CHAIN, {}, { state: 'draft' }), [sending('2')]],
  [members(CHAIN, {}, { state: 'done' }), [sending('2')]],
  [members(CHAIN, { turns: { moveFails: 'The branch is busy.' } }, { state: 'paused' }), [sending('2')]],
  [members([`UPDATE swimlanes SET role = NULL WHERE role = 'todo'`], {}, { state: 'paused' }), [sending('2')]],
  // Nobody helps a task that left.
  [helped, [['idle', 's2'], removing('2'), ['tick', 3_600_000]]],
  // The card cannot be let go: it is a member without links, and can be removed again.
  [members([...CHAIN, STOPS_CHANGE]), [removing('2'), unlinking('2', '1'), ['sql', 'a', 'DROP TRIGGER stops_change'], removing('2'), removing('2')]],
];
const ran = session('old', 't4', { status: 'exited' });
const DELETES: Array<[World, Call[]]> = [
  [members([...CHAIN, ran]), [['delete', 'w'], ['delete', 'w']]],
  [members([], {}, { state: 'draft', draft_json: '{"tasks":[],"links":[]}' }), [['delete', 'w']]],
  [members([], { projects: [{ id: 'a' }, { id: 'b', hidden: true }] }), [['delete', 'w']]],
  [members([...CHAIN, ran]), [['deleteAll', 'w']]],
  [members([], { turns: { deleteFails: { t1: 'The worktree is busy.' } } }), [['deleteAll', 'w']]],
  [members([], { during: { 'delete-task': [['sql', 'a', `UPDATE tasks SET swimlane_id = '${EXECUTING}' WHERE id = 't1'`, `UPDATE tasks SET workflow_id = 'other' WHERE id = 't4'`]] } }), [['deleteAll', 'w']]],
  [members([workflow('w2', { title: ' twice ' }), workflow('w3', { title: 'Twice' })]), [
    ['rename', 'w', ' Better name '], ['rename', 'w', ' '], ['rename', 'gone', 'x'], ['resolve', ' w '], ['resolve', ' BETTER name'], ['resolve', 'twice'], ['resolve', 'nothing'],
  ]],
  [members([], { sessions: [liveSession('agent', 'w', { workflowId: 'w', transient: true })], sessionAgents: { agent: 'planner' } }), [['delete', 'w']]],
  [helped, [['idle', 's2'], ['delete', 'w'], ['tick', 3_600_000]]],
];

// Done tasks that a person reopens.
const LATER = '2026-12-23T09:08:08.654Z';
const doneAt = (taskId: string, number: number, values: Record<string, unknown> = {}) => inWorkflow(taskId, number, { swimlane_id: DONE, archived_at: '2026-12-22T00:00:00.000Z', ...values });
const reopening = (changes: World = {}, fields: Record<string, unknown> = {}, more: string[] = []): World => running([doneAt('t1', 1), doneAt('t2', 2), inWorkflow('t4', 4, { swimlane_id: EXECUTING }), card('t5', 5), ...more], { sessions: [liveSession('s4', 't4')], ...changes }, fields);
const waitsOn = (...entries: Array<[string, string]>) => entries.map(([taskId, reopenedAt]) => ({ taskId, reopenedAt }));
const record = (...entries: Array<[string, string]>) => ({ homeProjectId: 'a', workflowId: 'w', entries: waitsOn(...entries) });
const stored = (...entries: Array<[string, string]>) => ({ state: 'paused', reopened_tasks: JSON.stringify(waitsOn(...entries)) });
const REOPENS: Array<[World, Call[]]> = [
  [reopening(), [['reopen', 'a', ['t1', 't5']], ['tick', 1000], ['reopen', 'a', ['t2']], ['reopen', 'a', ['t1']], ['undo', 'a', [record(['t1', NOW], ['t2', LATER])]], ['undo', 'a', [record(['t1', LATER])]], ['forgetWait', 'w']]],
  [reopening({}, {}, [workflow('w2'), doneAt('t6', 6, { workflow_id: 'w2' }), doneAt('t7', 7, { workflow_id: 'w2', workflow_project_id: null })]), [['reopen', 'a', ['t6', 't2', 't7', 't1']]]],
  [reopening({}, { state: 'paused' }), [['reopen', 'a', ['t1']], ['undo', 'a', [record(['t1', NOW])]], ['forgetWait', 'w']]],
  [reopening({}, { state: 'draft' }), [['reopen', 'a', ['t5']], ['reopen', 'a', ['t1']]]],
  [reopening({ projects: [{ id: 'a' }, { id: 'b', at: 'gone' }] }, {}, [doneAt('t6', 6, { workflow_project_id: 'b' }), doneAt('t7', 7, { workflow_id: 'gone' })]), [['reopen', 'a', ['t6', 't7']]]],
  [reopening({ projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }, {}, [doneAt('t6', 6, { workflow_project_id: 'b' })]), [['reopen', 'a', ['t1', 't6']]]],
  // The pause fails after it was written.
  [reopening({ during: { 'pause-task': [['sql', 'a', 'DROP TABLE task_links', 'DELETE FROM workflows']] } }), [['reopen', 'a', ['t1']]]],
  [reopening({}, stored(['t1', NOW], ['t2', NOW])), [['undo', 'a', [record(['t1', NOW]), record(['t2', NOW])]]]],
  [reopening({}, stored(['t1', NOW])), [['sql', 'a', `UPDATE tasks SET archived_at = NULL WHERE id = 't1'`], ['undo', 'a', [record(['t1', NOW])]], ['sql', 'a', `UPDATE tasks SET archived_at = '${LATER}' WHERE id = 't1'`], ['undo', 'a', [record(['t1', NOW])]]]],
  [reopening({ projects: [{ id: 'a' }, { id: 'b', at: 'gone' }, { id: 'c', at: 'closed' }] }, stored(['t1', NOW])), [['undo', 'b', [record(['t1', NOW])]], ['undo', 'c', [record(['t1', NOW])]]]],
  [reopening({}, stored(['t1', NOW], ['t2', LATER])), [
    ['redone', 'w', ['t2', 't1'], waitsOn(['t1', NOW])], ['redone', 'w', ['t2', 't1'], waitsOn(['t1', NOW], ['t2', NOW])], ['redone', 'w', ['t2', 't1', 'gone'], waitsOn(['t2', LATER], ['t1', NOW])], ['redone', 'w', ['t1'], waitsOn(['t1', NOW])], ['redone', 'gone', ['t1'], []],
  ]],
  [reopening({ projects: [{ id: 'a' }, { id: 'b', hidden: true }], rows: {} }, stored(['t1', NOW])), [['sql', 'b', inWorkflow('t6', 6, { swimlane_id: B_EXECUTING })], ['redone', 'w', ['t1'], waitsOn(['t1', NOW])]]],
  [reopening({}, stored(['t1', NOW]), [`CREATE TRIGGER stops_update BEFORE UPDATE ON workflows BEGIN SELECT RAISE(ABORT, 'It is locked.'); END`]), [['redone', 'w', ['t1'], waitsOn(['t1', NOW])]]],
];

// Projects that go.
const onB = (taskId: string, number: number, values: Record<string, unknown> = {}) => inWorkflow(taskId, number, { swimlane_id: B_TO_DO, ...values });
const PROJECTS: Array<[World, Call[]]> = [
  [running([inWorkflow('t1', 1, { swimlane_id: EXECUTING }), workflow('w2', { state: 'paused' }), inWorkflow('t2', 2, { workflow_id: 'w2' }), workflow('w4'), inWorkflow('t3', 3, { workflow_id: 'w4' })], {
    sessions: [liveSession('s6', 't6'), liveSession('s8', 't8')],
    rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_EXECUTING }), onB('t7', 7, { workflow_id: 'w2' }), workflow('w3'), card('t8', 8, { workflow_id: 'w3', workflow_project_id: null, swimlane_id: B_EXECUTING }), workflow('w5', { state: 'draft' }), onB('t9', 9, { workflow_id: 'gone', workflow_project_id: 'c' })] },
  }), [['hidden', 'c'], ['hidden', 'b']]],
  [running([], { projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }), [['hidden', 'b']]],
  [running([], { projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', at: 'closed' }], rows: { b: [onB('t6', 6, { workflow_id: 'w9', workflow_project_id: 'c' }), onB('t7', 7)] } }), [['hidden', 'b']]],
  ...([[], [`UPDATE workflows SET state = 'paused'`], [`UPDATE workflows SET state = 'draft'`], [`UPDATE workflows SET state = 'done'`], [inWorkflow('t1', 1)], [inWorkflow('t1', 1, { workflow_project_id: null, archived_at: 't' })]] as string[][])
    .map((more): [World, Call[]] => [running(more, { rows: { b: [inWorkflow('t6', 6, { swimlane_id: B_EXECUTING })] } }), [['detach', 'b']]]),
  [running([inWorkflow('t1', 1), inWorkflow('t2', 2, { workflow_id: 'w3', workflow_project_id: 'b', archived_at: 't' }), link(['b', 't6'], ['a', 't1'])], { rows: { b: [workflow('w3'), onB('t6', 6), onB('t7', 7, { workflow_id: 'w3', workflow_project_id: null })] } }), [['detach', 'b']]],
  ...(['closed', 'gone'] as const).map((at): [World, Call[]] => [running([], { projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', at }, { id: 'd', path: '/d' }], rows: { b: [onB('t6', 6)], d: [inWorkflow('t9', 9, { swimlane_id: id(at === 'gone' ? 15 : 22), workflow_id: 'w3', workflow_project_id: 'b' })] } }), [['detach', 'b']]]),
  [running([], { projects: [{ id: 'a' }, { id: 'c', at: 'gone' }, { id: 'b' }] }), [['detach', 'b']]],
  [running([inWorkflow('t1', 1)], { projects: [{ id: 'a' }, { id: 'b', at: 'closed' }] }), [['detach', 'b'], ['detach', 'gone']]],
  [running([], { projects: [{ id: 'a' }, { id: 'b' }, { id: 'c', hidden: true }], rows: { b: [onB('t6', 6)], c: [inWorkflow('t9', 9, { swimlane_id: id(15) }), inWorkflow('t10', 10, { swimlane_id: id(15), workflow_id: 'w3', workflow_project_id: 'b' })] } }), [['detach', 'b']]],
  [running([`CREATE TRIGGER stops_delete BEFORE DELETE ON workflows BEGIN SELECT RAISE(ABORT, 'It is locked.'); END`], { rows: { b: [onB('t6', 6)] } }), [['detach', 'b']]],
];

export default {
  'service-plans': scenarios(methods, PLANS),
  'service-settings': scenarios(methods, SETTINGS),
  'service-starts': scenarios(methods, STARTS),
  'service-resets': scenarios(methods, RESETS),
  'service-pauses': scenarios(methods, PAUSES),
  'service-resumes': scenarios(methods, RESUMES),
  'service-links': scenarios(methods, LINKS),
  'service-routes': scenarios(methods, ROUTES),
  'service-adds': scenarios(methods, ADDS),
  'service-removals': scenarios(methods, REMOVALS),
  'service-deletes': scenarios(methods, DELETES),
  reopens: scenarios(methods, REOPENS),
  'project-removals': scenarios(methods, PROJECTS),
};
