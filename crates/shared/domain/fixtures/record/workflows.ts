import * as plans from '../../../../../src/shared/workflows/plan-approval';
import type { WorkflowPlanColumn } from '../../../../../src/shared/workflows/plan-approval';
import { workflowAgentChoice, workflowAgentSetupGap } from '../../../../../src/shared/workflows/workflow-agent-choice';
import type { WorkflowAgentChoice } from '../../../../../src/shared/workflows/workflow-agent-choice';
import { awaitsFirstAgent } from '../../../../../src/shared/workflows/workflow-agent-first-open';
import { DEFAULT_WORKFLOW_AGENT_PROMPT, workflowAgentPromptTemplate } from '../../../../../src/shared/workflows/workflow-agent-prompt';
import { isStoppedOnBoard, workflowMoveRefusal } from '../../../../../src/shared/workflows/workflow-lock';
import type { WorkflowMoveOrigin } from '../../../../../src/shared/workflows/workflow-lock';
import { WORKFLOW_REFUSALS, workflowTaskLabel } from '../../../../../src/shared/workflows/workflow-refusals';
import * as routes from '../../../../../src/shared/workflows/workflow-route';
import type { RouteFields } from '../../../../../src/shared/workflows/workflow-route';
import { WORKFLOW_ROUTE_RULE, WORKFLOW_ROUTE_RULE_FOR_TOOLS } from '../../../../../src/shared/workflows/workflow-route-rule';
import * as settings from '../../../../../src/shared/workflows/workflow-run-settings';
import { isShownPausedByTasks, resumeTipSubject, workflowShownState } from '../../../../../src/shared/workflows/workflow-shown-state';
import { UNNAMED_BLOCKER_LABEL, waitingLabel } from '../../../../../src/shared/workflows/workflow-waiting';
import { englishText } from '../../../../../src/shared/i18n/english';
import type { ActivityState, AgentDetectionInfo, AppConfig, PlanApproval, SessionStatus, Swimlane, SwimlaneRole, Task, TaskPlanApproval, Workflow, WorkflowPausedTask, WorkflowState, WorkflowSummary } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';
import { task } from './task';

const APPROVALS: PlanApproval[] = ['automatic', 'manual'];
const ROLES: (SwimlaneRole | null)[] = ['todo', 'done', null];
const STATES: WorkflowState[] = ['draft', 'running', 'paused', 'done'];
const BOOLEANS = [true, false];

const planColumn = (name: string, planApproval: PlanApproval, agentCanApprove: boolean, agentName = 'Claude'): WorkflowPlanColumn => ({ name, planApproval, agentCanApprove, agentName });
const planColumns: WorkflowPlanColumn[][] = [
  [],
  [planColumn('Planning', 'automatic', true)],
  [planColumn('Planning', 'manual', true)],
  [planColumn('Planning', 'automatic', false, 'Codex')],
  [planColumn('Planning', 'manual', false, '')],
  [planColumn('Planning', 'automatic', true), planColumn('Design', 'manual', true)],
  [planColumn('Planning', 'automatic', true), planColumn('Design', 'automatic', false, 'Codex')],
  [planColumn('Planning', 'manual', true), planColumn('Design', 'manual', false, '')],
  [planColumn('Planning', 'automatic', true), planColumn('Design', 'automatic', true)],
];
const planInputs = planColumns.flatMap((columns) => [null, ...APPROVALS].flatMap((set) => BOOLEANS.map((passed): [PlanApproval | null, WorkflowPlanColumn[], string, boolean] => [set, columns, 'Sample', passed])));

const agent = (name: string, more: Partial<AgentDetectionInfo>): AgentDetectionInfo => ({ name, displayName: name, found: true, path: null, version: null, permissions: [], defaultPermission: 'default', ...more });
const agents = [agent('claude', { supportsWorkflowAgent: true, capabilities: { supportsModelOverride: true } }), agent('codex', { supportsWorkflowAgent: true }), agent('aider', { supportsWorkflowAgent: false }), agent('gemini', {}), agent('', { supportsWorkflowAgent: true }), agent('plain', { supportsWorkflowAgent: true, capabilities: { supportsModelOverride: false } })];

const column = (id: string, position: number, more: Partial<Swimlane> = {}): Swimlane => ({
  id, name: `Column ${id}`, description: null, role: null, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: true, auto_command: null, auto_command_mode: 'immediate',
  first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false,
  session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '2026-08-01T00:00:00.000Z', ...more,
});
const board = [column('todo', 0, { role: 'todo' }), column('review', 3, { icon: 'eye' }), column('plan', 1), column('work', 2), column('test', 4), column('old', 5, { is_archived: true }), column('ghost', 6, { is_ghost: true }), column('done', 7, { role: 'done', icon: 'check' })];
const odd = [column('ghost-todo', 0, { role: 'todo', is_ghost: true }), column('ghost-done', 0, { role: 'done', is_ghost: true }), column('b', 2), column('a', 2), column('done', 1, { role: 'done', is_archived: true })];
const boards: Swimlane[][] = [board, odd, [column('only', 0)], [column('todo', 0, { role: 'todo' }), column('done', 1, { role: 'done' })], []];
const route = (start: string | null, last: string | null, skipped: string[] = []): RouteFields => ({ route_start_swimlane_id: start, route_last_swimlane_id: last, skipped_swimlane_ids: skipped });
const routeList: RouteFields[] = [route(null, null), route('work', null), route(null, 'work'), route('work', 'review', ['review']), route('test', 'plan'), route('gone', 'gone'), route('', ''), route('a', null), route(null, null, ['plan', 'work', 'review', 'test', 'a', 'b', 'only']), route('test', 'test'), route('done', 'old')];
const waits = { asked: ['work', 'test', 'a'], board: ['test', 'review'] };
const stepWaits = { asked: waits.asked, board: new Set(waits.board) };
const finishedAt = { plan: '2026-08-01T01:00:00.000Z', review: '2026-08-01T02:00:00.000Z' };
const placed = (swimlane_id: string, fields: RouteFields, archived_at: string | null = null): Task => task({ swimlane_id, archived_at, ...fields });

const workflow = (state: WorkflowState, agent_name: string | null = null): Workflow => ({
  id: 'w1', title: 'Two boards', brief: null, source_task_id: null, state, draft: null, color_slot: 1, revision: 1, created_at: '2026-08-01T00:00:00.000Z', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name,
  agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
});
const pausedTask = (displayId: number, suspendedBy: 'user' | 'auto'): WorkflowPausedTask => ({ taskId: `t${displayId}`, displayId, columnName: 'Executing', suspendedBy, pausedAt: null });
const summary = (state: WorkflowState, inProgressCount: number, pausedTasks: WorkflowPausedTask[]): WorkflowSummary => ({
  workflow: workflow(state), taskCount: 5, doneCount: 0, inProgressCount, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks: {}, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks,
});
const pausedLists = [[], [pausedTask(3, 'auto')], [pausedTask(4, 'user')], [pausedTask(3, 'auto'), pausedTask(4, 'user')]];

const refusals = Object.entries(WORKFLOW_REFUSALS).flatMap(([key, entry]): [string, string][] => {
  if (typeof entry === 'string') return [[key, entry]];
  const build = entry as (...values: string[]) => string;
  if (key === 'unlinkChangesNothing') return [[key, build('One', 'is done')], [key, build('One', 'has started')]];
  return [[key, build('One', 'Two', 'Three', 'Four')]];
});

const moves = STATES.flatMap((state) => (['renderer', 'agent', 'mobile', 'auto-move', 'automation', 'workflow'] as WorkflowMoveOrigin[]).flatMap((origin) => pairs(ROLES, ROLES).flatMap(([fromRole, toRole]) => pairs(BOOLEANS, BOOLEANS).map(([moverIsTaskAgent, taskStopped]) => ({ state, origin, fromRole, toRole, moverIsTaskAgent, taskStopped })))));

export default {
  'task-plan-approval': {
    call: (set: PlanApproval | null, columns: WorkflowPlanColumn[], boardName: string, passed: boolean) => {
      const view = plans.taskPlanApproval(set, columns, boardName, passed);
      return [view, plans.taskPlanApprovalSentence(view)];
    },
    inputs: planInputs,
  },
  'plan-approval-sentence': {
    call: plans.taskPlanApprovalSentence,
    inputs: each([{ agentName: '' }, { agentName: null }, { canApprove: true, value: 'automatic', waitingAgentName: 'Codex' }, { canApprove: true, value: 'automatic', waitingAgentName: '' }].map((more): TaskPlanApproval => ({ set: 'manual', value: 'manual', columnValue: 'automatic', canApprove: false, column: { name: 'Planning', boardName: 'Sample' }, agentName: 'Codex', waitingAgentName: null, passed: false, ...more } as TaskPlanApproval))),
  },
  'normalize-plan-approval': { call: plans.normalizeTaskPlanApproval, inputs: pairs([null, ...APPROVALS], APPROVALS) },
  'plan-steps': {
    call: (value: PlanApproval, canApprove: boolean) => [englishText(plans.planStepWaitTip(value)), plans.planStepWaitsForPerson({ canApprove, agentName: 'Codex' }, value), englishText(plans.agentCannotApprovePlans('Codex'))],
    inputs: pairs(APPROVALS, BOOLEANS),
  },
  'plan-approval-values': constant(plans.PLAN_APPROVALS),
  'workflow-agent-choice': { call: workflowAgentChoice, inputs: each<AppConfig['workflows']>([undefined, {}, { agent: 'claude' }, { agent: null, model: 'opus', effort: '' }, { agent: 'codex', model: null, effort: 'high' }]) },
  'workflow-agent-setup-gap': {
    call: (choice: WorkflowAgentChoice, list: AgentDetectionInfo[]) => workflowAgentSetupGap({ agents: list, choice }),
    inputs: pairs([null, '', 'claude', 'codex', 'aider', 'gemini', 'gone', 'plain'], [null, '', 'opus']).map(([name, model]): [WorkflowAgentChoice, AgentDetectionInfo[]] => [{ agent: name, model, effort: null }, agents]),
  },
  'awaits-first-agent': { call: awaitsFirstAgent, inputs: pairs([...STATES.map((state) => workflow(state)), workflow('draft', 'claude'), workflow('draft', '')], [0, 1]) },
  'workflow-prompts': constant([DEFAULT_WORKFLOW_AGENT_PROMPT, WORKFLOW_ROUTE_RULE, WORKFLOW_ROUTE_RULE_FOR_TOOLS]),
  'workflow-prompt-template': { call: workflowAgentPromptTemplate, inputs: each([null, undefined, '', ' \n\uFEFF', 'Plan it.', ' x ']) },
  'workflow-move-refusal': {
    call: (move: (typeof moves)[number], toSwimlaneId: string) => workflowMoveRefusal({ displayId: 12, workflowTitle: 'Two boards', workflowState: move.state, origin: move.origin, fromSwimlaneId: 'a', fromRole: move.fromRole, toSwimlaneId, toRole: move.toRole, moverIsTaskAgent: move.moverIsTaskAgent, taskStopped: move.taskStopped }),
    inputs: [...moves.map((move): [(typeof moves)[number], string] => [move, 'b']), [moves.find((move) => move.state === 'running' && move.origin === 'agent' && move.fromRole === 'todo' && move.toRole === 'todo'), 'a']] as [(typeof moves)[number], string][],
  },
  'stopped-on-board': {
    call: (columnRole: SwimlaneRole | null, sessionStatus: SessionStatus | null, activity: ActivityState | null, starting: boolean) => isStoppedOnBoard({ columnRole, sessionStatus, activity: activity ?? undefined, starting }),
    inputs: ROLES.flatMap((role) => (['running', 'queued', 'exited', 'suspended', null] as (SessionStatus | null)[]).flatMap((status) => (['idle', 'permission', 'thinking', null] as (ActivityState | null)[]).flatMap((activity) => BOOLEANS.map((starting): [SwimlaneRole | null, SessionStatus | null, ActivityState | null, boolean] => [role, status, activity, starting])))),
  },
  'workflow-refusals': constant(refusals),
  'workflow-task-label': { call: workflowTaskLabel, inputs: pairs([null, undefined, 0, 12], ['A "task"', '']) },
  'route-columns': {
    call: (columns: Swimlane[], fields: RouteFields) => ({
      columns: routes.routeColumns(columns, fields).map((entry) => entry.id),
      start: routes.startColumn(columns, fields)?.id ?? null,
      next: [...columns.map((entry) => entry.id), 'gone'].map((id) => routes.nextOnRoute(columns, fields, id)?.id ?? null),
      on: columns.map((entry) => routes.isOnRoute(columns, fields, entry.id)),
      planned: routes.plannedRouteSteps(columns, fields),
      waiting: routes.plannedRouteSteps(columns, fields, stepWaits),
    }),
    inputs: pairs(boards, routeList),
  },
  'board-columns': {
    call: (columns: Swimlane[]) => ({
      candidates: routes.routeCandidates(columns).map((entry) => entry.id),
      ends: routes.boardEnds(columns),
      forward: columns.map((target) => columns.map((from) => routes.isForwardOf(target, from))),
    }),
    inputs: each(boards),
  },
  'route-steps': {
    call: (columns: Swimlane[], row: Task) => ({ place: routes.taskPlace(columns, row), bare: routes.routeSteps(columns, row), steps: routes.routeSteps(columns, row, new Map(Object.entries(finishedAt)), stepWaits) }),
    inputs: [
      ...['todo', 'plan', 'work', 'test', 'old', 'done', 'gone'].flatMap((id) => [routeList[0], routeList[1], routeList[3], routeList[8]].map((fields): [Swimlane[], Task] => [board, placed(id, fields)])),
      [board, placed('work', routeList[0], '2026-08-02T00:00:00.000Z')], [board, placed('work', routeList[0], '')], [board, placed('todo', routeList[0], '2026-08-02T00:00:00.000Z')], [odd, placed('a', routeList[0])], [odd, placed('b', routeList[0])], [[], placed('a', routeList[0])],
    ] as [Swimlane[], Task][],
  },
  'route-from-columns': { call: routes.routeFromColumns, inputs: pairs([board, odd, []], [[], ['plan'], ['test', 'plan'], ['work', 'test'], ['plan', 'work', 'review', 'test'], ['done', 'old', 'todo'], ['b'], ['a', 'work', 'work']]) },
  'run-setting-lists': constant([settings.RUN_MODES, settings.PERMISSION_MODES, settings.DEFAULT_RUN_SETTINGS]),
  'read-run-settings': {
    call: (entry: Record<string, unknown>) => {
      const read = settings.readRunSettings(entry);
      return [read, settings.hasRunSettings(read)];
    },
    inputs: each([
      {}, { base_branch: ' ', profile_id: '\uFEFF', agent_override: '', model_override: 3, effort_override: null }, { base_branch: ' main ', profile_id: 'p', agent_override: 'claude', model_override: 'opus', effort_override: 'high', permission_mode: 'plan', run_mode: 'agent_override', use_worktree: 1 },
      { use_worktree: 0 }, { use_worktree: true }, { use_worktree: 2 }, { use_worktree: '1' }, { run_mode: 'later' }, { run_mode: 'column_settings' }, { permission_mode: 'later' }, { permission_mode: 'dontAsk' }, { base_branch: 'x' },
      { run_mode: 'agent_override' }, { profile_id: 'p' }, { agent_override: 'claude' }, { model_override: 'opus' }, { effort_override: 'high' },
    ] as Record<string, unknown>[]),
  },
  'workflow-shown-state': {
    call: (row: WorkflowSummary) => [workflowShownState(row), isShownPausedByTasks(row), resumeTipSubject(row)],
    inputs: STATES.flatMap((state) => [0, 1, 2, 3].flatMap((count) => pausedLists.map((list): [WorkflowSummary] => [summary(state, count, list)]))),
  },
  'waiting-label': {
    call: (pending: string[], paused: boolean) => {
      const waiting = waitingLabel(pending, paused);
      return [englishText(waiting.label), waiting.paused];
    },
    inputs: pairs([[], [UNNAMED_BLOCKER_LABEL], ['#12'], ['#12', UNNAMED_BLOCKER_LABEL], ['#1', '#2', '#3']], BOOLEANS),
  },
};
