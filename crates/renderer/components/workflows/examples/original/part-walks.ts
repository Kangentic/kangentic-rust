/** The walks of the parts around the canvas: the list, the header, the dialogs, the panel beside it and the card's menu. */
import { AGENTS, LANES, ago, project, reasons, session, task } from '../../../board/fixtures/record/scenarios';
import type { Answers, State, Step, Walk } from '../../../../../../scripts/port-walk';
import type { Project, TaskPlanApproval, WorkflowDetail, WorkflowListEntry, WorkflowState, WorkflowSummary, WorkflowTaskPlace, WorkflowViewTask } from '../../../../../../src/shared/types';
import { detail, step, summary, viewTask } from '../../fixtures/record/data';

export const HOME = 'project-1';
export const HOUR = 3_600_000;
export const at = (hours: number) => new Date(ago(hours * HOUR)).toISOString();
const board = (id: string, name: string, openedHoursAgo: number): Project => project({ id, name, path: `C:\\Users\\dev\\${name}`, last_opened: at(openedHoursAgo) });
export const boards = [board(HOME, 'sample', 5), board('mobile', 'mobile', 1), board('website', 'a website with a long name', 30), board('protocol', 'protocol', 50)];
const projects = { projects: boards, currentProject: boards[0] };
export const config = (more: object = {}) => ({ agentList: AGENTS, config: more });

export const part = (draw: string) => (name: string, props: Record<string, unknown>, steps: Step[] = [], more: { state?: State; width?: number; answers?: Answers } = {}): Walk => ({
  name, draw, width: more.width ?? 900, props, steps, answers: more.answers, state: { projects, config: config(), ...more.state },
});

// What a workflow says of itself in the list and in the header.
const boardTasks = (ids: string[]) => Object.fromEntries(ids.map((id, index) => [id, { displayId: 41 + index, waitingFor: [], hasLinks: true, stallReason: null }]));
const own = (id: string, title: string, colorSlot: number, createdHoursAgo: number, more: object = {}) => ({
  id, title, color_slot: colorSlot, created_at: at(createdHoursAgo), started_at: at(createdHoursAgo - 1), ...more,
});
export const paused = (taskId: string, displayId: number, suspendedBy: string) => ({ taskId, displayId, columnName: 'Executing', suspendedBy, pausedAt: at(2) });
export const of = (state: WorkflowState, more: object = {}, fields: object = {}): WorkflowSummary => (
  summary(state, more as Partial<WorkflowSummary>, own('w', 'Usage budgets', 1, 30, fields))
);
export const entry = (homeProjectId: string, projectIds: string[], of: WorkflowSummary): WorkflowListEntry => ({ homeProjectId, projectIds, summary: of });
export const entries: WorkflowListEntry[] = [
  entry(HOME, [HOME, 'mobile'], summary('running', { boardTasks: boardTasks(['task-1', 'task-2', 'task-3']), inProgressCount: 3 }, own('w-run', 'Usage budgets', 1, 30))),
  entry('mobile', ['mobile'], summary('running', { taskCount: 120, doneCount: 45, inProgressCount: 1 }, own('w-many', 'A running workflow whose name does not fit in the column it has', 2, 3))),
  entry(HOME, [HOME, 'mobile', 'website', 'protocol'], summary('running', { inProgressCount: 1, pausedTasks: [paused('task-9', 49, 'auto')] as never }, own('w-idle', 'All of it idle', 3, 50))),
  entry('website', ['website', 'protocol', 'gone'], summary('paused', {}, own('w-paused', 'Site search', 4, 80, { paused_at: at(8) }))),
  entry(HOME, [HOME], summary('draft', { taskCount: 0, doneCount: 0 }, own('w-draft', 'Untitled workflow', 5, 2, { started_at: null }))),
  entry(HOME, [HOME], summary('draft', { doneCount: 0 }, own('w-plan', 'Token colors', 6, 6, { started_at: null }))),
  entry('protocol', ['protocol'], summary('done', { doneCount: 5 }, own('w-done', 'Handshake', 7, 400, { finished_at: at(100) }))),
];
export const twoRunning = {
  sessions: [session(), session({ id: 'session-2', taskId: 'task-2' }), session({ id: 'session-3', taskId: 'task-3' })],
  sessionActivity: { 'session-1': 'thinking', 'session-2': 'permission', 'session-3': 'idle' },
  sessionActivityReason: { 'session-1': reasons.tool, 'session-2': reasons.question, 'session-3': reasons.idle },
};
export const listed = (more: object = {}) => ({ entries, entriesLoaded: true, ...more });

const list = part('WorkflowsListBody');
const loaded = (name: string, steps: Step[], width = 1000, more: State = {}, answers?: Answers) => (
  list(name, {}, steps, { width, answers, state: { flows: listed(), session: twoRunning, ...more } })
);
const lists: Walk[] = [
  ...[700, 1000, 1200, 1600].map((width) => loaded(`the list, ${width} wide`, [], width)),
  loaded('the list opens a workflow by its row and by its name', [{ click: 'workflows-row-activity-cell' }, { click: 'workflows-row-name@4' }]),
  loaded('the list tells what runs', [{ hover: 'workflows-row-activity' }, { wait: 500 }, { hover: 'workflows-row-name@1' }, { wait: 500 }]),
  loaded('the list hides project chips', [{ hover: 'workflows-row-projects-more' }, { wait: 500 }], 1200),
  loaded('the list folds its sections', [
    { click: 'workflows-running-toggle' }, { click: 'workflows-finished-toggle' }, { click: 'workflows-paused-toggle' }, { click: 'workflows-draft-toggle' }, { click: 'workflows-running-toggle' },
  ], 1000, {}, { 'config.set': { ok: { persisted: true } } }),
  loaded('the list searches through a fold', [
    { click: 'workflows-search' }, { type: 'usage' }, { type: ' nothing' }, { key: 'Mod+a' }, { type: 'HAND' },
  ], 1000, { config: config({ workflowsRunningFolded: true, workflowsFinishedFolded: true }) }),
  loaded('the list of some projects', [
    { click: 'workflows-projects' }, { wait: 50 }, { click: 'workflows-projects-row' }, { click: 'workflows-projects-row@1' }, { click: 'workflows-projects-none' }, { click: 'workflows-projects-all' }, { key: 'Escape' },
  ]),
  loaded('a project of the filter is removed', [
    { click: 'workflows-projects' }, { wait: 50 }, { click: 'workflows-projects-none' }, { click: 'workflows-projects-row' }, { click: 'workflows-projects-row@1' }, { key: 'Escape' },
    { set: { projects: { projects: [boards[0], ...boards.slice(2)] } } }, { wait: 50 }, { set: { projects: { projects: boards.slice(2) } } }, { wait: 50 },
  ]),
  loaded('the list follows the agents', [
    { set: { session: { ...twoRunning, sessionActivity: { 'session-1': 'thinking', 'session-2': 'thinking', 'session-3': 'thinking' }, sessionActivityReason: { 'session-1': reasons.tool, 'session-2': reasons.turn, 'session-3': reasons.subagent } } } }, { wait: 50 },
    { set: { session: { sessions: [], sessionActivity: {}, sessionActivityReason: {} } } }, { wait: 50 },
    { set: { flows: { entries: entries.slice(3) } } },
  ]),
  // The store reads once at a time, so a read with no answer would keep the later walks from asking.
  list('the list is read', {}, [{ wait: 150 }], { answers: { 'workflows.listAll': { ok: entries, after: 80 } } }),
  list('the list cannot be read', {}, [{ wait: 100 }, { answers: { 'workflows.listAll': { ok: entries.slice(0, 2), after: 50 } } }, { click: 'workflows-load-retry' }, { wait: 150 }], { answers: { 'workflows.listAll': { error: 'The disk is full' } } }),
  list('a list with nothing', {}, [{ click: 'workflows-create-first' }, { wait: 50 }, { key: 'Escape' }], { state: { flows: listed({ entries: [] }) } }),
];

const menus = (['toolbar', 'empty'] as const).map((variant) => part('NewWorkflowMenu')(`new workflow, ${variant}`, { variant }, [
  { click: variant === 'toolbar' ? 'workflows-new' : 'workflows-create-first' }, { wait: 50 }, { hover: 'workflows-new-menu-info' }, { wait: 500 }, { click: 'workflows-new-menu-project@1' }, { wait: 100 },
], { answers: { 'workflows.create': { ok: of('draft', {}, { id: 'w-new', title: 'Untitled workflow' }).workflow }, 'workflows.listAll': { ok: entries } } }));
const refusedMenu = part('NewWorkflowMenu')('a new workflow is refused', { variant: 'toolbar' }, [
  { click: 'workflows-new' }, { wait: 50 }, { press: 'page' }, { click: 'workflows-new' }, { wait: 50 }, { click: 'workflows-new-menu-project' }, { wait: 100 },
], { answers: { 'workflows.create': { error: 'The project is gone' } } });

const chips = (['draft', 'running', 'paused', 'done'] as const).map((state) => part('WorkflowStateChip')(`the state ${state}`, { state }));
const pills = [
  { total: 0, done: 0, working: 0, needsYou: 0 }, { total: 5, done: 1, working: 2, needsYou: 1 }, { total: 150, done: 120, working: 0, needsYou: 0 },
  { total: 5, done: 5, working: 0, needsYou: 0 }, { total: 4, done: 0, working: 0, needsYou: 4 }, { total: 3, done: 0, working: 3, needsYou: 0 },
].flatMap((counts, index) => [false, true].map((stretch) => (
  part('WorkflowProgressPill')(`progress ${index}${stretch ? ', stretched' : ''}`, { counts, stretch }, [{ hover: 'css:[data-walk] .\\@container > *' }, { wait: 500 }])
)));

const start = part('StartWorkflowDialog');
const remove = part('DeleteWorkflowDialog');
const rename = part('RenameWorkflowDialog');
const confirm: Step = { click: 'workflow-start-confirm-confirm' };
const never = { taskCount: 5, doneCount: 1, neverStartedCount: 4 };
const planned = viewTask('task-2', null, 'planned', { title: 'Token picker', projectId: HOME });
const dialogs: Walk[] = [
  start('start one task', { summary: of('draft', { taskCount: 1 }), startedWaiters: [], boardNames: {} }, [confirm]),
  start('start many, from a task', { summary: of('draft'), startedWaiters: [], boardNames: {}, sourceTaskLabel: '#409' }, [{ key: 'Escape' }]),
  start('start resets one', { summary: of('draft'), startedWaiters: [{ projectId: HOME, taskId: 'task-1', displayId: 212 }], boardNames: {} }, [{ key: 'Enter' }]),
  start('start resets two, one elsewhere', {
    summary: of('draft'), boardNames: { mobile: 'mobile' }, sourceTaskLabel: '#409',
    startedWaiters: [{ projectId: HOME, taskId: 'task-1', displayId: 212 }, { projectId: 'mobile', taskId: 'task-2', displayId: 212 }],
  }),
  ...([
    ['a draft', of('draft')], ['a draft with one task', of('draft', { taskCount: 1 })], ['an empty draft', of('draft', { taskCount: 0 })], ['one that runs', of('running')],
    ['one that is done', of('done', { doneCount: 5 })], ['a paused one', of('paused', { doneCount: 4 })], ['a paused one with more', of('paused', { doneCount: 2 })],
  ] as [string, WorkflowSummary][]).map(([name, shown]) => remove(`delete ${name}`, { summary: shown }, [{ key: 'Enter' }])),
  ...([['running', never], ['paused', { ...never, neverStartedCount: 3 }], ['running', { ...never, neverStartedCount: 1 }]] as [WorkflowState, object][]).map(([state, counts], index) => (
    remove(`delete with tasks that never started, ${index}`, { summary: of(state, counts) }, [{ click: 'workflow-delete-never-started' }, { click: 'workflow-delete-confirm-confirm' }])
  )),
  part('RemoveTaskDialog')('remove a planned task', { workflow: of('draft').workflow, task: planned }, [{ key: 'Enter' }]),
  part('RemoveTaskDialog')('remove a task on the board', { workflow: of('running').workflow, task: { ...planned, key: 'task-1', displayId: 41, place: 'todo' } }, [{ key: 'Escape' }]),
  rename('rename with the button', { name: 'Usage budgets' }, [{ wait: 50 }, { type: '  Spending  ' }, { click: 'workflow-rename-confirm' }]),
  rename('rename with Enter', { name: 'Usage budgets' }, [{ wait: 50 }, { type: 'Spending' }, { key: 'Enter' }]),
  rename('rename with Ctrl and S', { name: 'Usage budgets' }, [{ wait: 50 }, { type: 'Spending' }, { key: 'Mod+s' }]),
  rename('rename to the same name', { name: 'Usage budgets' }, [{ wait: 50 }, { key: 'Enter' }]),
  rename('rename to nothing', { name: 'Usage budgets' }, [{ wait: 50 }, { type: ' ' }, { key: 'Enter' }, { key: 'Mod+s' }, { click: 'workflow-rename-cancel' }]),
];

// The header.
const fromBoard = { kind: 'project', projectId: HOME, name: 'sample' };
const drawnTasks = [viewTask('task-1', 41, 'working', { projectId: HOME })];
const header = (name: string, props: Record<string, unknown>, steps: Step[] = [], width = 1000, state: State = {}) => part('WorkflowHeader')(name, {
  homeProjectId: HOME, workflowId: 'w', firstCrumb: fromBoard, detail: detail('draft', drawnTasks, []), ...props,
}, steps, { width, state });
const counted = { boardTasks: boardTasks(['task-1', 'task-2', 'task-3']) };
const waking = (...tasks: object[]) => of('running', { inProgressCount: 1, pausedTasks: tasks });
const headers: Walk[] = [
  header('the header of a draft', { summary: of('draft') }, [{ click: 'workflow-start' }, { click: 'workflow-crumb-origin' }, { click: 'workflows-back' }]),
  header('the header of an empty draft', { summary: of('draft'), detail: detail('draft', [], []) }, [{ hover: 'workflow-start' }, { wait: 500 }, { click: 'workflow-start' }]),
  header('the header while an agent plans', { summary: of('draft'), planHeld: true }, [{ hover: 'workflow-start' }, { wait: 500 }]),
  header('the header of one that runs', { summary: of('running', counted) }, [{ hover: 'workflow-pause' }, { wait: 500 }, { click: 'workflow-pause' }], 1000, { session: twoRunning }),
  header('the header of a paused one', { summary: of('paused') }, [{ hover: 'workflow-resume' }, { wait: 500 }, { click: 'workflow-resume' }]),
  header('the header of a finished one', { summary: of('done', { doneCount: 5 }) }),
  header('one idle task is paused', { summary: waking(paused('task-1', 41, 'auto')) }, [{ hover: 'workflow-resume' }, { wait: 500 }]),
  header('one task was paused by hand', { summary: waking(paused('task-1', 41, 'user')) }, [{ hover: 'workflow-resume' }, { wait: 500 }]),
  header('two tasks are paused', { summary: waking(paused('task-1', 41, 'user'), paused('task-2', 42, 'auto')) }, [{ hover: 'workflow-resume' }, { wait: 500 }]),
  header('the state changes under the focus', { summary: of('draft') }, [
    { focus: 'workflow-start' }, { set: { props: { summary: of('running', counted) } } }, { key: 'Enter' }, { set: { props: { summary: of('paused') } } }, { set: { props: { summary: of('running', counted) } } }, { set: { props: { summary: of('done', { doneCount: 5 }) } } },
  ], 1000, { session: twoRunning }),
  header('the state changes under the mouse', { summary: of('running', counted) }, [{ hover: 'workflow-pause' }, { wait: 500 }, { set: { props: { summary: of('paused') } } }, { wait: 50 }], 1000, { session: twoRunning }),
  header('the header with no workflow yet', { summary: null, detail: null }),
  header('the header from the monitor', { summary: of('running'), firstCrumb: { kind: 'monitor' } }, [{ click: 'workflow-crumb-origin' }]),
  header('the header in its own window', { summary: of('running'), firstCrumb: null }),
  header('the name opens a menu', { summary: of('draft', {}, { title: 'A workflow whose name goes on for longer than the box it stands in' }) }, [
    { hover: 'workflow-name' }, { wait: 500 }, { click: 'workflow-name' }, { wait: 50 }, { key: 'Escape' }, { click: 'workflow-name' }, { wait: 50 }, { click: 'workflow-rename' },
    { click: 'workflow-name' }, { wait: 50 }, { click: 'workflow-delete' }, { click: 'workflow-name' }, { wait: 50 }, { press: 'page' },
  ]),
  header('find in the header', { summary: of('draft') }, [{ click: 'workflow-find' }, { type: 'token' }, { click: 'workflow-find-clear' }]),
  ...[860, 780, 700, 620, 540, 460].map((width) => header(`the header, ${width} wide`, { summary: of('running', {}, { title: 'Budgets for every project' }) }, [{ hover: 'workflows-back' }, { wait: 500 }], width)),
];

// The panel beside the canvas.
const CLAUDE = { canApprove: true, agentName: 'Claude Code' };
export const approval = (more: Partial<TaskPlanApproval> = {}): TaskPlanApproval => ({
  set: null, value: 'manual', columnValue: 'manual', canApprove: true, column: { name: 'Planning', boardName: 'sample' }, agentName: null, waitingAgentName: null, passed: false, ...more,
});
const ahead = [step('Planning', 'ahead', { plan: CLAUDE, icon: 'map' }), step('Executing', 'ahead', { icon: 'code' }), step('Code Review', 'ahead', { color: '#f59e0b', wait: 'asked' }), step('Merge', 'ahead', { color: null, wait: 'board' })];
const underway = [step('Planning', 'done', { finishedAt: at(26) }), step('Executing', 'current', { icon: 'code' }), step('Code Review', 'skipped', { color: '#f59e0b' }), step('Merge', 'ahead', { color: null })];
const ends = {
  todo: { swimlaneId: 'lane-todo', name: 'To Do', color: '#6b7280', icon: 'layers' }, done: { swimlaneId: 'lane-done', name: 'Done', color: '#10b981', icon: 'circle-check-big' },
};
export const placed = (key: string, displayId: number | null, place: WorkflowTaskPlace, title: string, more: Partial<WorkflowViewTask> = {}) => (
  viewTask(key, displayId, place, { title, projectId: HOME, steps: place === 'working' ? underway : ahead, planApproval: approval(), ...more })
);
export const around = {
  homeProjectId: HOME, homeBoardId: HOME, projectNames: { [HOME]: 'sample', mobile: 'mobile' },
  boardEnds: { [HOME]: ends, mobile: { todo: null, done: { swimlaneId: 'm-done', name: 'Shipped', color: '#f59e0b', icon: 'flag' } } },
};
export const onBoard = task({ workflow_id: 'w', workflow_project_id: HOME });
export const members = [
  placed('done-1', 40, 'done', 'Budget table and repository', { steps: ahead.map((each) => ({ ...each, state: 'done' as const, finishedAt: at(3), wait: null })) }),
  placed('task-1', 41, 'working', 'Cost roll-up per task', { task: onBoard }),
  placed('todo-1', 43, 'todo', 'Budgets in the summary'), placed('todo-2', 44, 'todo', 'The badge on a card that passes its budget and says by how much'),
];
export const memberLinks: [string, string][] = [['done-1', 'task-1'], ['task-1', 'todo-1'], ['todo-1', 'todo-2']];
export const plan = (tasks = members, links = memberLinks, state: WorkflowState = 'running', more: Partial<WorkflowDetail> = {}) => detail(state, tasks, links, { ...around, ...more });
export const across = plan([...members, placed('far-1', 7, 'working', 'The phone shows it too', { projectId: 'mobile' })], [...memberLinks, ['far-1', 'todo-1']]);
export const drawn = (more: Partial<WorkflowViewTask> = {}) => plan([
  placed('task-a', null, 'planned', 'Token table', more), placed('task-b', null, 'planned', 'Token picker'), placed('task-c', null, 'planned', 'Token docs'),
], [['task-a', 'task-b']], 'draft');
const candidates = [
  { projectId: HOME, taskId: 'other-1', displayId: 88, title: 'A task of the board', place: 'todo', column: { name: 'To Do', color: '#6b7280', icon: 'layers' } },
  { projectId: HOME, taskId: 'other-2', displayId: 89, title: 'Another that works', place: 'working', column: { name: 'Executing', color: '#3b82f6', icon: 'code' } },
];
export const found: Answers = { 'workflows.listJoinCandidates': { ok: candidates } };
const panel = (name: string, props: Record<string, unknown>, steps: Step[] = [], more: { state?: State; answers?: Answers; width?: number } = {}) => part('WorkflowInspector')(name, props, steps, {
  answers: more.answers, width: more.width, state: { board: { tasks: [onBoard], swimlanes: LANES, hydrated: true }, session: twoRunning, ...more.state },
});
const wait = (name: string) => `workflow-route-wait-${name}`;
const flip = (name: string) => `workflow-route-switch-${name}`;
const panels: Walk[] = [
  panel('the run order', { detail: plan() }, [{ click: 'workflow-run-order-row@1' }]),
  panel('the run order says who waits', { detail: plan() }, [], { state: { session: { ...twoRunning, sessionActivity: { 'session-1': 'idle' }, sessionActivityReason: { 'session-1': reasons.idle } } } }),
  panel('the run order of nothing', { detail: plan([], []) }),
  panel('the run order when the find leaves some', { detail: plan(), visibleKeys: ['task-1', 'todo-2'] }, [{ set: { props: { visibleKeys: [] } } }]),
  ...members.map(({ key }) => panel(`the panel of ${key}`, { detail: plan(), selectedTaskKey: key }, [{ hover: 'workflow-remove-task' }, { wait: 500 }, { click: 'workflow-remove-task' }, { click: 'workflow-open-task' }])),
  panel('the panel says what a wait is for', { detail: plan(), selectedTaskKey: 'task-1' }, [], { state: { session: { ...twoRunning, sessionActivity: { 'session-1': 'permission' }, sessionActivityReason: { 'session-1': reasons.question } } } }),
  panel('the route of a planned task', { detail: drawn(), selectedTaskKey: 'task-a' }, [
    { click: flip('executing') }, { click: 'workflow-route-row@2' }, { click: wait('executing') }, { click: wait('code review') }, { hover: wait('merge') }, { wait: 500 }, { click: wait('merge') }, { hover: flip('merge') }, { wait: 500 },
  ]),
  panel('the route of a working task', { detail: plan(), selectedTaskKey: 'task-1' }, [{ hover: flip('planning') }, { wait: 500 }, { click: flip('executing') }, { click: flip('code review') }, { hover: wait('code review') }, { wait: 500 }]),
  panel('the last column cannot be skipped', { detail: drawn({ steps: [step('Planning', 'skipped', { plan: CLAUDE }), step('Executing', 'ahead')] }), selectedTaskKey: 'task-a' }, [{ hover: flip('executing') }, { wait: 500 }, { click: flip('executing') }, { click: flip('planning') }]),
  panel('plans are approved by hand', { detail: drawn(), selectedTaskKey: 'task-a' }, [{ hover: wait('planning') }, { wait: 500 }, { click: wait('planning') }]),
  panel('plans are approved by themselves', { detail: drawn({ planApproval: approval({ set: 'automatic', value: 'automatic' }) }), selectedTaskKey: 'task-a' }, [{ click: wait('planning') }]),
  panel('a plan approval that is what the column says already', { detail: drawn({ planApproval: approval({ columnValue: 'automatic' }) }), selectedTaskKey: 'task-a' }, [{ click: wait('planning') }]),
  panel('an agent whose plans cannot be approved', { detail: drawn({ planApproval: approval({ canApprove: false, agentName: 'Codex CLI' }) }), selectedTaskKey: 'task-a' }, [{ hover: wait('planning') }, { wait: 500 }, { click: wait('planning') }]),
  panel('plan approval that cannot be set', { detail: drawn(), selectedTaskKey: 'task-a', fixedPlanApproval: true }, [{ click: wait('planning') }]),
  panel('the panel while an agent plans', { detail: drawn(), selectedTaskKey: 'task-b', planHeld: true }, [
    { hover: flip('executing') }, { wait: 500 }, { click: flip('executing') }, { hover: 'workflow-unlink' }, { wait: 500 }, { hover: 'workflow-add-blocker' }, { wait: 500 }, { click: 'workflow-remove-task' },
  ]),
  panel('links are followed and taken away', { detail: drawn(), selectedTaskKey: 'task-b' }, [{ click: 'workflow-unlink' }, { click: 'css:[data-testid="workflow-link-row"] button' }, { click: 'workflow-unlink' }]),
  panel('a blocker of the workflow', { detail: plan(), selectedTaskKey: 'todo-2' }, [
    { click: 'workflow-add-blocker' }, { wait: 100 }, { type: '#4' }, { type: '1' }, { key: 'Mod+a' }, { type: 'nobody' }, { key: 'Mod+a' }, { type: 'cost' }, { click: 'workflow-add-blocker-option' },
  ], { answers: found }),
  panel('a blocker of the board', { detail: plan(), selectedTaskKey: 'todo-1' }, [{ click: 'workflow-add-blocker' }, { wait: 100 }, { click: 'workflow-add-blocker-board-task@1' }, { wait: 50 }], {
    answers: { ...found, 'workflows.addCardBlocker': { error: 'That task is gone' } },
  }),
  panel('the menu of blockers closes', { detail: plan(), selectedTaskKey: 'todo-2' }, [{ click: 'workflow-add-blocker' }, { wait: 50 }, { key: 'Escape' }, { click: 'workflow-add-blocker' }, { wait: 50 }, { press: 'page' }], { answers: found }),
  panel('nothing is left to wait for', { detail: plan([members[2]], []), selectedTaskKey: 'todo-1' }, [{ click: 'workflow-add-blocker' }, { wait: 100 }], { answers: { 'workflows.listJoinCandidates': { ok: [] } } }),
  panel('the panel across boards', { detail: across, selectedTaskKey: 'todo-1' }, [{ hover: 'workflow-route-board' }, { wait: 500 }, { click: 'workflow-add-blocker' }, { wait: 100 }], { answers: found }),
  panel('the panel of a task elsewhere', { detail: across, selectedTaskKey: 'far-1' }, [{ hover: 'workflow-open-task' }, { wait: 500 }]),
  panel('the panel of a task on a board with no name', { detail: { ...across, projectNames: { [HOME]: 'sample' }, boardEnds: {} }, selectedTaskKey: 'far-1' }, [{ hover: 'workflow-open-task' }, { wait: 500 }, { hover: 'workflow-route-board' }, { wait: 500 }]),
  panel('the panel in a task', { detail: plan(), selectedTaskKey: 'task-1', variant: 'taskDetail' }, [{ hover: 'workflow-open-task' }, { wait: 500 }, { click: 'workflow-open-task' }], { width: 400 }),
  panel('the panel in a task across boards', { detail: across, selectedTaskKey: 'far-1', variant: 'taskDetail' }, [], { width: 400 }),
  panel('the panel in a task of a finished workflow', { detail: plan(members, memberLinks, 'done'), selectedTaskKey: 'task-1', variant: 'taskDetail' }, [{ hover: 'workflow-open-task' }, { wait: 500 }], { width: 400 }),
  panel('the panel in a task whose workflow idles', { detail: plan(), selectedTaskKey: 'task-1', variant: 'taskDetail' }, [], {
    width: 400, state: { flows: listed({ entries: [entry(HOME, [HOME], waking(paused('task-1', 41, 'auto')))] }) },
  }),
];

// The menu of a card.
const cardMenu = (name: string, shown: object, steps: Step[] = [], more: { state?: State; answers?: Answers; props?: object } = {}) => part('WorkflowCardMenu')(name, {
  viewTask: { ...placed('task-1', 41, 'working', 'Cost roll-up per task', { task: onBoard }), ...shown }, position: { x: 120, y: 60 }, ...more.props,
}, steps, {
  answers: more.answers,
  state: { board: { tasks: [onBoard], swimlanes: LANES, hydrated: true }, flows: listed({ entries: [entry(HOME, [HOME], of('running', { inProgressCount: 1, ...counted }))] }), session: { sessions: [session()] }, ...more.state },
});
const far = { projectId: 'mobile', task: { ...onBoard, id: 'far-1', display_id: 7, title: 'The phone shows it too', workflow_project_id: 'mobile' }, key: 'far-1' };
const inWorktree = { ...onBoard, worktree_path: 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\41', worktree_folder: '41', branch_name: 'cost-roll-up' };
export const farDetail: Answers = { 'monitor.getTaskDetail': { ok: {
  task: far.task, projectId: 'mobile', projectName: 'Mobile', projectPath: 'C:\\Users\\dev\\mobile', defaultAgent: null, swimlanes: LANES, shortcuts: [],
  config: { labelColors: {}, defaultBaseBranch: 'main', worktreesEnabled: true, agentExecution: {}, browserEnabled: true },
} } };
const cardMenus: Walk[] = [
  cardMenu('the menu of a card', {}, [{ hover: 'context-send-to-backlog' }, { wait: 500 }, { click: 'workflow-card-menu-open-on-board' }]),
  cardMenu('the menu in its own window', {}, [{ key: 'Escape' }], { props: { detached: true } }),
  cardMenu('the menu moves a card', {}, [{ hover: 'context-move-to@1' }, { wait: 500 }, { click: 'context-move-to@1' }, { wait: 100 }], { answers: { 'tasks.move': { error: 'The column is gone' } }, state: { flows: listed({ entries: [] }) } }),
  cardMenu('the workflow keeps a card in its route', {}, [{ hover: 'context-move-to@1' }, { wait: 500 }, { click: 'context-move-to@1' }]),
  cardMenu('a move to To Do asks about its changes', { task: inWorktree }, [{ click: 'context-move-to' }, { wait: 100 }], {
    answers: { 'git.checkPendingChanges': { ok: { hasPendingChanges: true, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: 'cost-roll-up' } } },
    state: { board: { tasks: [inWorktree], swimlanes: LANES, hydrated: true }, flows: listed({ entries: [] }) },
  }),
  cardMenu('the menu edits a card', {}, [{ click: 'context-edit-task' }, { wait: 50 }]),
  cardMenu('the menu shows the changes', { task: inWorktree }, [{ click: 'context-show-changes' }, { wait: 50 }], { state: { board: { tasks: [inWorktree], swimlanes: LANES, hydrated: true } } }),
  cardMenu('the menu pauses a session', {}, [{ click: 'context-toggle-session' }, { wait: 100 }], { answers: { 'sessions.suspend': { ok: null } } }),
  cardMenu('the menu deletes a card', {}, [{ click: 'context-delete-task' }]),
  cardMenu('the menu of a stopped card', {}, [], { state: { session: { sessions: [session({ status: 'suspended', suspendedBy: 'user' })] } } }),
  cardMenu('the menu of a card elsewhere', far, [{ wait: 100 }, { click: 'context-move-to@1' }, { wait: 100 }], { answers: { ...farDetail, 'tasks.move': { ok: null } } }),
  cardMenu('a card elsewhere cannot move', far, [{ wait: 100 }, { click: 'context-move-to@1' }, { wait: 100 }], { answers: { ...farDetail, 'tasks.move': { error: 'The column is gone' } } }),
  cardMenu('a card elsewhere that is gone', far, [{ wait: 100 }], { answers: { 'monitor.getTaskDetail': { error: 'No such task' } } }),
];

export const partWalks: Walk[] = [...lists, ...menus, refusedMenu, ...chips, ...pills, ...dialogs, ...headers, ...panels, ...cardMenus];
