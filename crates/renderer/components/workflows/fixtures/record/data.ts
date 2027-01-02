// Workflows, tasks and layouts for the recordings.
import type {
  PlanApproval, TaskPlanApproval, WorkflowDetail, WorkflowPausedTask, WorkflowRouteStep, WorkflowState, WorkflowStepPlan, WorkflowSummary,
  WorkflowTaskPlace, WorkflowViewTask,
} from '../../../../../../src/shared/types';
import type { LayoutLink, LayoutTask } from '../../../../../../src/renderer/components/workflows/workflow-layout';

export const NOW = Date.UTC(2026, 11, 6, 5, 0, 0);
export const HOUR = 3_600_000;
export const isoAt = (hours: number) => new Date(NOW + hours * HOUR).toISOString();

export function step(name: string, state: WorkflowRouteStep['state'], more: Partial<WorkflowRouteStep> = {}): WorkflowRouteStep {
  return { swimlaneId: name.toLowerCase(), name, color: '#3b82f6', icon: null, state, finishedAt: null, wait: null, plan: null, ...more };
}

export function viewTask(key: string, displayId: number | null, place: WorkflowTaskPlace, more: Partial<WorkflowViewTask> = {}): WorkflowViewTask {
  return {
    // The first board of a project goes by the project's own id here. 0.74.0 knows no board, and finds the ends by that id.
    key, projectId: 'p', boardId: more.projectId ?? 'p', task: null, planned: null, title: `Task ${key}`, displayId, place, swimlaneId: null, steps: [],
    canvasX: null, canvasY: null, unnamedBlockerCount: 0, stallReason: null, planApproval: null, ...more,
  } as WorkflowViewTask;
}

export function workflow(state: WorkflowState, more: object = {}): WorkflowDetail['workflow'] {
  return {
    id: 'w', title: 'Usage budgets', brief: null, source_task_id: null, state, draft: null, color_slot: 1, revision: 1, created_at: isoAt(-9),
    started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null,
    agent_read_project_ids: [], plan_approval: null, ...more,
  } as unknown as WorkflowDetail['workflow'];
}

export function detail(state: WorkflowState, tasks: WorkflowViewTask[], links: [string, string][], more: Partial<WorkflowDetail> = {}): WorkflowDetail {
  return {
    workflow: workflow(state), homeProjectId: 'p', homeBoardId: 'p', boardNames: {}, tasks, links: links.map(([blockerKey, blockedKey]) => ({ blockerKey, blockedKey })),
    projectNames: { p: 'kangentic', q: 'mobile' },
    boardEnds: {
      p: { todo: { swimlaneId: 'p-todo', name: 'To Do', color: '#64748b', icon: null }, done: { swimlaneId: 'p-done', name: 'Done', color: '#10b981', icon: null } },
      q: { todo: null, done: { swimlaneId: 'q-done', name: 'Shipped', color: '#f59e0b', icon: 'flag' } },
      r: { todo: null, done: { swimlaneId: 'r-done', name: 'Done', color: null, icon: null } },
    },
    startedWaiters: [], ...more,
  } as WorkflowDetail;
}

export function summary(state: WorkflowState, more: Partial<WorkflowSummary> = {}, own: object = {}): WorkflowSummary {
  return {
    workflow: workflow(state, own), taskCount: 5, doneCount: 1, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks: {},
    agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [], ...more,
  } as WorkflowSummary;
}

export const pausedTask = (taskId: string, pausedAt: string | null): WorkflowPausedTask => (
  { taskId, displayId: 1, columnName: 'Executing', suspendedBy: 'auto', pausedAt });

const CLAUDE: WorkflowStepPlan = { canApprove: true, agentName: 'Claude Code' };
const CODEX: WorkflowStepPlan = { canApprove: false, agentName: 'Codex CLI' };
const approval = (value: PlanApproval): TaskPlanApproval => ({
  set: null, value, columnValue: value, canApprove: true, column: { name: 'Planning', boardName: 'kangentic' }, agentName: null, waitingAgentName: null, passed: false,
}) as TaskPlanApproval;

const routes = [
  [step('Planning', 'ahead', { plan: CLAUDE }), step('Executing', 'ahead'), step('Review', 'ahead', { plan: CLAUDE, wait: 'asked' })],
  [step('Planning', 'current', { plan: CLAUDE }), step('Executing', 'ahead', { wait: 'asked' })],
  [step('Planning', 'skipped', { plan: CLAUDE }), step('Second', 'ahead', { plan: CLAUDE }), step('Executing', 'skipped')],
  [step('Planning', 'ahead', { plan: CLAUDE, wait: 'board' }), step('Second', 'ahead', { plan: CLAUDE })],
  [step('Planning', 'ahead', { plan: CODEX }), step('Second', 'ahead', { plan: CLAUDE }), step('Third', 'ahead', { plan: CODEX })],
  [step('Planning', 'done', { plan: CLAUDE }), step('Second', 'current', { plan: CLAUDE }), step('Executing', 'ahead', { wait: 'board' })],
];
export const planTasks: WorkflowViewTask[] = routes.flatMap((steps) => [
  viewTask('t', 7, 'working', { steps }),
  viewTask('t', 7, 'todo', { steps, planApproval: approval('manual') }),
  viewTask('t', 7, 'working', { steps, planApproval: approval('automatic') }),
  viewTask('t', 7, 'done', { steps, planApproval: approval('automatic') }),
]);

const route = [step('Planning', 'done'), step('Executing', 'current'), step('Review', 'skipped'), step('Merge', 'ahead')];
export const details: WorkflowDetail[] = [
  detail('draft', [], []),
  ...(['draft', 'running', 'paused', 'done'] as const).map((state) => detail(state, [
    viewTask('a', 411, 'done', { steps: route }),
    viewTask('b', 412, 'working', { steps: route }),
    viewTask('c', 413, 'todo', { steps: route, unnamedBlockerCount: 2 }),
    viewTask('d', null, 'planned', { title: 'Café 🙂 "quoted"', projectId: 'q' }),
    viewTask('e', 0, 'todo', { projectId: 'r' }),
    viewTask('f', 416, 'working', { projectId: 'gone', steps: [step('Merge', 'ahead')] }),
  ], [['a', 'b'], ['b', 'c'], ['c', 'd'], ['a', 'c'], ['b', 'gone'], ['gone', 'e']])),
  detail('running', [viewTask('x', 1, 'todo'), viewTask('y', 2, 'todo'), viewTask('z', 3, 'todo')], [['x', 'y'], ['y', 'z'], ['z', 'x']]),
  detail('running', [viewTask('z', 3, 'todo'), viewTask('y', 2, 'todo'), viewTask('x', 1, 'todo')], [['x', 'y'], ['y', 'z'], ['x', 'z']]),
];

export const layoutTask = (key: string, more: Partial<LayoutTask> = {}): LayoutTask => ({ key, height: 200, canvasX: null, canvasY: null, ...more });
const link = (blockerKey: string, blockedKey: string): LayoutLink => ({ blockerKey, blockedKey });

function seededRandom(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

function generated(seed: number, size: number, share: number, placed: number): [LayoutTask[], LayoutLink[]] {
  const random = seededRandom(seed);
  const tasks = Array.from({ length: size }, (_, index) => layoutTask(`g${index}`, {
    height: [100, 132, 150.5, 204, 224][Math.floor(random() * 5)],
    ...(random() < placed ? { canvasX: Math.round(random() * 900), canvasY: random() * 700 } : {}),
  }));
  const links: LayoutLink[] = [];
  for (let from = 0; from < size; from++) for (let to = from + 1; to < size; to++) if (random() < share) links.push(link(`g${from}`, `g${to}`));
  // The order of the links and of the tasks is not that of the run.
  if (seed % 2 === 0) { links.reverse(); tasks.reverse(); }
  return [tasks, links];
}

const board = [411, 412, 413, 414, 419, 415, 416, 417, 418].map((number) => layoutTask(`t${number}`, { height: number < 413 ? 132 : 204 }));
const boardLinks = ([[411, 413], [412, 414], [413, 415], [413, 416], [414, 417], [415, 418], [416, 418], [417, 418], [419, 418]] as const).map(([from, to]) => link(`t${from}`, `t${to}`));
export const layouts: [LayoutTask[], LayoutLink[]][] = [
  [[], []],
  [[layoutTask('a')], []],
  [[layoutTask('a'), layoutTask('b', { canvasX: 40, canvasY: null }), layoutTask('c', { canvasX: -30.5, canvasY: 12 })], [link('a', 'b'), link('b', 'c'), link('a', 'c')]],
  [board, boardLinks],
  [[layoutTask('a'), layoutTask('b'), layoutTask('c'), layoutTask('d'), layoutTask('late')], [link('a', 'b'), link('b', 'c'), link('c', 'd'), link('late', 'd'), link('a', 'd')]],
  // A loop, a link to itself, one twice, and one to a task that is not there.
  [[layoutTask('a'), layoutTask('b'), layoutTask('c')], [link('a', 'b'), link('b', 'a'), link('c', 'c'), link('b', 'c'), link('b', 'c'), link('gone', 'c'), link('a', 'gone')]],
  ...[1, 2, 3, 4, 5, 6, 7, 8].map((seed) => generated(seed, 12, 0.22, seed > 6 ? 0.3 : 0)),
  generated(9, 30, 0.08, 0),
  generated(10, 100, 0.02, 0.1),
];
