// What each component of the board is drawn with.
import type { ActivityReason, Project, Session, SessionUsage, Swimlane, Task, Workflow } from '../../../../../../src/shared/types';
import type { Scenario } from './draw';

export const NOW = Date.UTC(2026, 0, 2, 12, 0, 0);
export const ago = (milliseconds: number) => NOW - milliseconds;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const at = (milliseconds: number) => new Date(ago(milliseconds)).toISOString();
export const PROJECT = 'project-1';
const flags = [false, true];

export const task = (changes: Partial<Task> = {}): Task => ({
  id: 'task-1', display_id: 41, title: 'Fix the resize race', description: 'The panel draws once with the old width.\n\nSee **the log**.',
  issue_links: [], artifacts: [], local_artifacts: [], swimlane_id: 'lane-code', position: 0, agent: 'claude', session_id: null,
  worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null,
  pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null,
  pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null,
  external_url: null, external_repository: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0,
  model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null,
  run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null,
  route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null,
  attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null,
  detail_view_state: null, archived_at: null, created_at: at(50 * HOUR), updated_at: at(3 * HOUR), ...changes,
}) as Task;
const lane = (id: string, name: string, changes: Partial<Swimlane> = {}): Swimlane => ({
  id, name, description: null, role: null, position: 0, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null,
  auto_spawn: true, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: true, first_message: null,
  first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null,
  model_override: null, effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume',
  max_agents: null, created_at: at(90 * HOUR), ...changes,
});
const TODO = lane('lane-todo', 'To Do', { role: 'todo', color: '#6b7280', icon: 'layers', auto_spawn: false });
const CODE = lane('lane-code', 'Executing', { position: 1, description: 'Write the change', icon: 'code' });
const REVIEW = lane('lane-review', 'Code Review', { position: 2, color: '#f59e0b', max_agents: 1 });
const DONE = lane('lane-done', 'Done', { role: 'done', position: 3, color: '#10b981', icon: 'circle-check-big', auto_spawn: false });
export const LANES = [TODO, CODE, REVIEW, DONE];
export const project = (changes: Partial<Project> = {}): Project => ({
  id: PROJECT, name: 'sample', path: 'C:\\Users\\dev\\sample', github_url: null, default_agent: 'claude', default_model: null, default_effort: null,
  group_id: null, position: 0, remote: null, last_opened: at(HOUR), created_at: at(900 * HOUR), ...changes,
});
export const session = (changes: Partial<Session> = {}): Session => ({
  id: 'session-1', taskId: 'task-1', projectId: PROJECT, pid: 4242, status: 'running', shell: 'pwsh', cwd: 'C:\\Users\\dev\\sample',
  startedAt: at(HOUR), exitCode: null, resuming: false, agentSessionId: null, ...changes,
}) as Session;
const usage = (percent: number, displayName = 'Opus 4.8', changes: Partial<SessionUsage> = {}): SessionUsage => ({
  contextWindow: { usedPercentage: percent, usedTokens: percent * 2000, cacheTokens: 0, totalInputTokens: percent * 2000, totalOutputTokens: 10, contextWindowSize: 200_000 },
  cost: { totalCostUsd: 1.5, totalDurationMs: 60_000 }, model: { id: 'claude-opus-4-8', displayName, reportedByAgent: true }, ...changes,
}) as SessionUsage;
export const AGENTS = [
  { name: 'claude', displayName: 'Claude Code', found: true, path: 'claude', version: '2.1.0', permissions: [], defaultPermission: 'default', reportsTurnEnd: true, reportsUserMessages: true },
  { name: 'aider', displayName: 'Aider', found: true, path: 'aider', version: '0.80', permissions: [], defaultPermission: 'default', liveTelemetryUnsupported: { unavailableLabel: 'No live data', unavailableTitle: 'Aider reports no usage while it runs.' } },
];
export const reasons: Record<string, ActivityReason> = {
  idle: { kind: 'idle', since: ago(3 * MINUTE) },
  stopped: { kind: 'idle', since: ago(9 * MINUTE), stopped: true },
  ownCall: { kind: 'idle', since: ago(5 * MINUTE), inOwnCall: true },
  permission: { kind: 'permission', since: ago(59_000) },
  question: { kind: 'permission', since: ago(4 * MINUTE), waitKind: 'question' },
  approval: { kind: 'permission', since: ago(2 * HOUR), waitKind: 'approval' },
  tool: { kind: 'tool', pendingCount: 1, currentTool: 'Bash' },
  tools: { kind: 'tool', pendingCount: 3, currentTool: null },
  subagent: { kind: 'subagent', depth: 2 },
  shell: { kind: 'background-shell', count: 2, ids: ['bash_1', 'bash_2'] },
  turn: { kind: 'turn-active' },
};
const trail = [
  { uuid: 'a', ts: ago(5 * MINUTE), text: 'I read the panel.' },
  { uuid: 'b', ts: ago(4 * MINUTE), text: 'The width is **stale** for one `frame`.\nI will measure it first.' },
  { uuid: 'c', ts: ago(MINUTE), text: 'Done <b>now</b> & tested.' },
];
export const base = (changes: Partial<Scenario> = {}): Scenario => ({
  component: 'TaskCard', ...changes,
  board: { swimlanes: LANES, hydrated: true, ...changes.board },
  projects: { projects: [project()], currentProject: project(), ...changes.projects },
  config: { agentList: AGENTS, ...changes.config },
});
/** The debug panel over a board with two cards. */
export const overlayCase = (changes: Partial<Scenario>): Scenario => ({ ...base({ component: 'ActivityDebugOverlay', board: { tasks: [task(), task({ id: 'task-2', display_id: 42, title: 'Second' })] } }), ...changes });
/** A card, with its session's state. */
const card = (taskChanges: Partial<Task>, config: object = {}, sessionFields: object = {}, more: Partial<Scenario> = {}): Scenario => {
  const { props, board, ...rest } = more;
  const shown = task(taskChanges);
  return base({ props: { task: shown, ...props }, board: { tasks: [shown], ...board }, session: sessionFields, config: { agentList: AGENTS, config: config as Record<string, unknown> }, ...rest });
};
export const running = (activity: string | null, reason?: ActivityReason, more: object = {}) => ({
  sessions: [session()], sessionUsage: { 'session-1': usage(42) },
  ...(activity ? { sessionActivity: { 'session-1': activity } } : {}), ...(reason ? { sessionActivityReason: { 'session-1': reason } } : {}), ...more,
});
const withTrail = (activity: string, reason: ActivityReason) => running(activity, reason, { sessionMessageTrails: { 'session-1': trail } });
const densities = ['compact', 'default', 'comfortable'];
const previews = ['description', 'agent-messages', 'agent-latest-message'];
const issue = { url: 'https://github.com/sample/app/issues/12', tracker: 'github', issue_id: '12', display_id: '#12', repository: 'sample/app', title: 'It resizes twice' };
const pullRequest = { pr_number: 77, pr_url: 'https://github.com/sample/app/pull/77' };
const artifact = (id: string, name: string) => ({
  id, name, kind: 'page', latestVersion: 1, originalKind: null, originalUrl: null, published: null, createdAt: at(HOUR), updatedAt: at(HOUR),
});
const queueTask = (taskId: string, title: string) => ({ sessionId: taskId.replace('task', 'session'), taskId, projectId: PROJECT, projectName: 'sample', title, displayId: 41 });
const blocked = ['never-started', 'folder-missing', 'worktree-missing', 'worktree-taken', 'spawn-failed', 'prompt-too-long', 'shim-unreadable', 'host-terminal-live'];

export const workflow = (changes: Partial<Workflow> = {}): Workflow => ({
  id: 'workflow-1', title: 'Port the panel', brief: null, source_task_id: null, state: 'running', draft: null, color_slot: 3, revision: 4,
  created_at: at(40 * HOUR), started_at: at(30 * HOUR), finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null,
  agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null, ...changes,
}) as Workflow;
const summaries = (state: string, facts: object = {}) => [{
  workflow: workflow({ state, ...(state === 'paused' ? { paused_at: at(HOUR) } : {}) } as Partial<Workflow>),
  taskCount: 2, doneCount: 0, inProgressCount: 1, queuedCount: 0, blockedCount: 1, neverStartedCount: 1,
  boardTasks: { 'task-1': { displayId: 41, waitingFor: [], hasLinks: false, stallReason: null, ...facts } },
  agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
}];
export const inWorkflow = { workflow_id: 'workflow-1', workflow_project_id: PROJECT };
export const flow = (state: string, facts: object = {}): Partial<Scenario> => ({ workflows: { projectId: PROJECT, summaries: summaries(state, facts) } });

export const cards: Scenario[] = [
  ...densities.flatMap((cardDensity) => previews.flatMap((cardPreview) => [
    card({}, { cardDensity, cardPreview }),
    card({ labels: ['bug', 'ui'], priority: 2 }, { cardDensity, cardPreview }, withTrail('thinking', reasons.tool)),
  ])),
  ...Object.values(reasons).map((reason) => card({}, {}, running(reason.kind === 'idle' ? 'idle' : reason.kind === 'permission' ? 'permission' : 'thinking', reason))),
  card({}, {}, running(null)),
  card({ description: '' }, {}, running('thinking', reasons.turn, { sessionUsage: {} })),
  card({ agent: 'aider' }, {}, running('thinking', reasons.turn, { sessionUsage: {} })),
  card({ agent: 'aider' }, {}, running('idle', reasons.idle, { sessionUsage: {}, sessions: [session({ resuming: true })] })),
  card({}, {}, running('thinking', reasons.turn, { sessionUsage: {}, sessions: [session({ resuming: true })] })),
  ...[0, 49, 50, 79.6, 80, 95, 100].map((percent) => card({}, {}, running('thinking', reasons.turn, { sessionUsage: { 'session-1': usage(percent) } }))),
  card({}, {}, running('thinking', reasons.turn, { sessionUsage: { 'session-1': usage(0, 'Sonnet 5', { contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 } }) } })),
  card({}, {}, running('thinking', reasons.turn, { activeSessionId: 'session-1' })),
  card({}, {}, { spawnProgress: { 'task-1': 'Creating worktree...' } }),
  card({}, {}, { sessions: [session({ status: 'suspended' })], spawnProgress: { 'task-1': 'Resuming agent...' } }),
  ...(['user', 'system', 'auto', 'low_memory', null] as const).map((suspendedBy) => card({}, {}, { sessions: [session({ status: 'suspended', suspendedBy })] })),
  ...blocked.map((startBlockedReason) => card({}, {}, { sessions: [session({ status: 'suspended', startBlockedReason } as Partial<Session>)] })),
  ...[0, 1, null].map((exitCode) => card({}, {}, { sessions: [session({ status: 'exited', exitCode })] })),
  card({}, {}, { sessions: [session({ status: 'exited', exitCode: 1, startBlockedReason: 'never-started' })] }),
  card({}, {}, { sessions: [session({ status: 'queued' })] }),
  card({}, {}, { sessions: [session({ status: 'queued' })], queueSnapshot: { columns: [], global: [queueTask('task-9', 'Other'), queueTask('task-1', 'Mine')] } }),
  card({}, {}, { sessions: [session({ status: 'queued' })], queueSnapshot: { columns: [{ projectId: PROJECT, swimlaneId: 'lane-review', columnName: 'Code Review', maxAgents: 1, holders: [queueTask('task-9', 'Other')], waiting: [queueTask('task-1', 'Mine')] }], global: [queueTask('task-1', 'Mine')] } }),
  ...['open', 'draft', 'merged', 'closed', null].map((pr_state) => card({ ...pullRequest, pr_state } as Partial<Task>)),
  ...['ready', 'failing', 'blocked', 'conflicting', 'queued', 'running', 'unknown'].map((pr_merge_readiness) => card({ ...pullRequest, pr_state: 'open', pr_merge_readiness } as Partial<Task>)),
  card({ issue_links: [issue] } as Partial<Task>),
  card({ issue_links: [issue, { ...issue, issue_id: '13', display_id: '#13', url: 'https://github.com/sample/app/issues/13', title: null }], ...pullRequest, pr_state: 'open', local_artifacts: [artifact('one', 'Report')] } as Partial<Task>),
  card({ local_artifacts: [artifact('one', 'Report'), artifact('two', 'Sketch')] } as Partial<Task>, { cardDensity: 'comfortable' }),
  card({ issue_links: [issue], ...pullRequest, pr_state: 'open', local_artifacts: [artifact('one', 'Report')] } as Partial<Task>, { showTaskArtifacts: false, showTaskIssues: false, showTaskPullRequests: false }),
  card({ issue_links: [issue], ...pullRequest, pr_state: 'merged' } as Partial<Task>, { cardDensity: 'compact' }),
  ...[1, 2, 3, 4].map((priority) => card({ priority, labels: ['bug'] }, { backlog: { labelColors: { bug: '#ef4444' } } })),
  card({ labels: ['Größe', '緊急 🔥', 'größe'] }, { backlog: { labelColors: { 'Größe': '#ef4444', '緊急 🔥': '#22c55e' } } }),
  card({ priority: 3, labels: ['bug', 'ui', 'a very long label that has to be cut short'] }, { showTaskPriority: false, showTaskNumbers: true }),
  card({ priority: 3, labels: ['bug'] }, { showTaskLabels: false, showTaskNumbers: false }),
  card({ attachment_count: 2 }),
  ...densities.map((cardDensity) => card({ automations_disabled: true }, { cardDensity })),
  card({}, {}, { browserGuestTasks: { 'task-1': 1 } }),
  card({}, {}, { ...running('idle', reasons.idle), browserOffscreenTasks: ['task-1'] }),
  ...['crashed', 'out-of-memory'].map((kind) => card({}, {}, { browserGuestTasks: { 'task-1': 1 }, browserCrashedTasks: { 'task-1': kind } })),
  card({}, {}, running('thinking', reasons.tool), { props: { isDragOverlay: true } }),
  card({ archived_at: at(26 * HOUR), swimlane_id: 'lane-done' }),
  card({ archived_at: at(26 * HOUR), swimlane_id: 'lane-done', ...pullRequest, pr_state: 'merged', labels: ['bug'], priority: 1 } as Partial<Task>, {}, {}, { props: { compact: true } }),
  card({ swimlane_id: 'lane-done', description: '' }, { showTaskNumbers: false }, {}, { props: { compact: true, isDragOverlay: true } }),
  card({}, {}, withTrail('thinking', reasons.tool), { props: { compact: true } }),
  ...['running', 'paused', 'done'].flatMap((state) => [
    card(inWorkflow, {}, {}, flow(state)),
    card({ ...inWorkflow, swimlane_id: 'lane-todo' }, {}, {}, flow(state, { waitingFor: ['#12', '#14'], hasLinks: true })),
    card(inWorkflow, {}, running('idle', reasons.idle), flow(state, { hasLinks: true, stallReason: 'It asked twice.' })),
  ]),
  card(inWorkflow, { cardDensity: 'compact' }, {}, flow('running', { waitingFor: ['#12'], hasLinks: true })),
  card(inWorkflow, {}, {}, flow('running', { stallReason: 'Its recovery ran out.' })),
  card(inWorkflow, {}, {}, { ...flow('running', { hasLinks: true }), props: { isDragOverlay: true } }),
  card({ ...inWorkflow, automations_disabled: true }, { cardDensity: 'comfortable' }, {}, {}),
  ...densities.map((cardDensity) => card({}, { cardDensity, cardPreview: 'agent-messages' }, withTrail('thinking', reasons.tool))),
  card({}, {}, running('thinking')),
  card({}, { cardDensity: 'compact' }, { sessions: [session({ status: 'queued' })] }),
  ...(['suspended', 'exited'] as const).map((status) => card({}, { cardDensity: 'compact' }, { sessions: [session({ status, startBlockedReason: 'never-started' } as Partial<Session>)] })),
  card({}, {}, { sessions: [session({ status: 'queued' })], queueSnapshot: { columns: [], global: [queueTask('task-8', 'First'), queueTask('task-9', 'Other'), queueTask('task-1', 'Mine')] } }),
  card({}, {}, {}, { popOut: { openInstanceKeys: { [`task-detail:${PROJECT}:task-1`]: true } } }),
  card({}, {}, {}, { popOut: { openInstanceKeys: { 'task-detail:project-2:task-1': true, [`changes:${PROJECT}:task-1`]: true } } }),
  ...['aider', 'claude'].map((default_agent) => card({ agent: null }, {}, running('thinking', reasons.turn, { sessionUsage: {} }), { projects: { projects: [project({ default_agent })], currentProject: project({ default_agent }) } })),
  ...['thinking', 'idle'].map((designing) => card({}, {}, {
    ...running('idle', reasons.idle), sessions: [session(), session({ id: 'session-9', taskId: 'design-1', transient: true, designAgentFor: 'task-1' } as Partial<Session>)],
    sessionActivity: { 'session-1': 'idle', 'session-9': designing },
  })),
  ...[{}, { waitingFor: ['#12'], hasLinks: true }].map((facts) => card({ ...inWorkflow, workflow_project_id: 'project-2' }, {}, {}, {
    workflows: { projectId: PROJECT, summaries: [], homeSummaries: { 'project-2': summaries('running', facts), 'project-3': summaries('paused') } },
  })),
  ...flags.map((interactive) => base({ component: 'WorkflowTaskCardBody', props: { task: task(inWorkflow), interactive }, ...flow('running', { waitingFor: ['#12'], hasLinks: true }) })),
  // One kind of link off at a time. The other two stay.
  ...['showTaskArtifacts', 'showTaskIssues', 'showTaskPullRequests'].map((off) => (
    card({ issue_links: [issue], ...pullRequest, pr_state: 'open', local_artifacts: [artifact('one', 'Report')] } as Partial<Task>, { [off]: false })
  )),
  // A size and a preview that only another version knows.
  card({}, { cardDensity: 'from-elsewhere', cardPreview: 'from-elsewhere' }, withTrail('thinking', reasons.tool)),
  // A finished card, while its session still ends and once it is paused.
  ...[running('thinking', reasons.tool), { sessions: [session({ status: 'suspended', suspendedBy: 'user' })] }].map((fields) => (
    card({ archived_at: at(26 * HOUR), swimlane_id: 'lane-done', labels: ['bug'] }, {}, fields, { props: { compact: true } })
  )),
];

const automation = (id: string, trigger: string, enabled = true) => ({
  id, swimlane_id: 'lane-code', name: id, type: 'notify', trigger, position: 0, enabled, config: { message: 'Done' }, condition: null, final_line: null,
  filter: null, text_match_source: 'agent', max_runs: null, created_at: at(HOUR), updated_at: at(HOUR),
});
export const some = [
  task(), task({ id: 'task-2', display_id: 42, title: 'Second', position: 1, priority: 2, labels: ['bug'] }),
  task({ id: 'task-3', display_id: 43, title: 'In review', swimlane_id: 'lane-review' }),
  task({ id: 'task-4', display_id: 44, title: 'Waiting', swimlane_id: 'lane-todo' }),
];
export const finished = (count: number) => Array.from({ length: count }, (_, index) => task({ id: `done-${index}`, display_id: 10 + index, title: `Finished ${index}`, swimlane_id: 'lane-done', archived_at: at((index + 1) * HOUR), position: index }));
const archived = finished(3);
const inLane = (id: string) => some.filter((each) => each.swimlane_id === id);
const laneCase = (component: string, swimlane: Swimlane, tasks: Task[], more: Partial<Scenario> = {}): Scenario => base({ component, props: { swimlane, tasks }, ...more, board: { tasks: some, swimlanes: LANES, ...more.board } });
export const busy = { sessions: [session(), session({ id: 'session-2', taskId: 'task-2', status: 'suspended', suspendedBy: 'user' })], sessionActivity: { 'session-1': 'thinking' }, sessionActivityReason: { 'session-1': reasons.tool }, sessionUsage: { 'session-1': usage(42) } };

export const lanes: Scenario[] = [
  ...LANES.slice(0, 3).flatMap((each) => [laneCase('Swimlane', each, inLane(each.id)), laneCase('Swimlane', each, [])]),
  laneCase('Swimlane', CODE, inLane('lane-code'), { session: busy }),
  laneCase('Swimlane', CODE, inLane('lane-code'), { board: { automations: [automation('one', 'enter')], automationsLoaded: true } }),
  laneCase('Swimlane', REVIEW, inLane('lane-review'), { config: { agentList: AGENTS, config: { columnWidth: 'wide', shrinkEmptyColumns: true, cardDensity: 'compact' } } }),
  laneCase('Swimlane', REVIEW, [], { config: { agentList: AGENTS, config: { shrinkEmptyColumns: true } } }),
  laneCase('Swimlane', lane('lane-code', 'A ghost column', { is_ghost: true }), inLane('lane-code')),
  laneCase('Swimlane', CODE, [], { board: { boardSearchQuery: 'nothing like it' } }),
  laneCase('DoneSwimlane', DONE, []),
  laneCase('DoneSwimlane', DONE, [], { board: { archivedTasks: archived, archivedTotalCount: 3 } }),
  laneCase('DoneSwimlane', DONE, [], { board: { archivedTasks: archived, archivedTotalCount: 1234, recentlyArchivedId: 'done-0' } }),
  laneCase('DoneSwimlane', DONE, [task({ id: 'task-8', swimlane_id: 'lane-done', title: 'Dropped' })], { board: { archivedTasks: archived, archivedTotalCount: 3, boardSearchQuery: 'Finished 1' } }),
  ...[0, 7, 120].map((count) => laneCase('CollapsedLane', CODE, [], { props: { swimlane: CODE, count } })),
  laneCase('CollapsedLane', DONE, [], { props: { swimlane: { ...DONE, description: 'Finished work' }, count: 3 } }),
  laneCase('CollapsedLane', CODE, [], { props: { swimlane: CODE, count: 2 }, session: busy, board: { automations: [automation('one', 'enter'), automation('two', 'turn_end')], automationsLoaded: true } }),
  base({ component: 'ColumnHeaderMenu', props: { swimlaneId: 'lane-code' } }),
  ...['The new task', 'Fix <b>bold</b><br/> text', '<0>first</0> & <strong>last</strong>'].map((title) => (
    laneCase('DoneSwimlane', DONE, [], { board: { archivedTasks: archived, archivedTotalCount: 3 }, workflows: { projectId: PROJECT, supersededBy: { 'done-1': { sourceTaskId: 'done-1', workflowId: 'workflow-1', title, colorSlot: 3 } } } })
  )),
  laneCase('DoneSwimlane', DONE, [], { board: { archivedTasks: finished(20), archivedTotalCount: 20 } }),
  laneCase('Swimlane', lane('lane-code', 'No color', { color: '' }), inLane('lane-code')),
  laneCase('Swimlane', { ...TODO, is_ghost: true }, inLane('lane-todo')),
  // Each set of moments, one automation and several, with the column's own words and without.
  ...[['enter'], ['turn_end'], ['exit'], ['enter', 'enter'], ['enter', 'turn_end'], ['enter', 'exit'], ['turn_end', 'exit'], ['enter', 'turn_end', 'exit'], ['exit', 'exit', 'exit']].flatMap((moments) => (
    [CODE, { ...CODE, description: null }].map((swimlane) => laneCase('CollapsedLane', swimlane, [], {
      props: { swimlane, count: 2 }, board: { automations: moments.map((moment, index) => automation(`automation-${index}`, moment)), automationsLoaded: true },
    }))
  )),
  laneCase('CollapsedLane', CODE, [], { props: { swimlane: CODE, count: 2 }, board: { swimlanes: [TODO, { ...CODE, agent_override: 'aider' }, REVIEW, DONE], automations: [automation('one', 'turn_end'), automation('two', 'enter')], automationsLoaded: true } }),
  laneCase('CollapsedLane', CODE, [], { props: { swimlane: CODE, count: 2 }, board: { automations: [automation('one', 'enter', false)], automationsLoaded: true } }),
];

// A move the core has not answered yet. The list still has the card where it came from.
const pinTo = (laneId: string) => ({ laneId, fromLaneId: 'lane-code', fromUpdatedAt: at(HOUR) });
// The column that runs one agent, with its running card behind two that wait.
const waiting = ['queued', 'queued', 'running', 'suspended'].map((status, index) => session({ id: `session-${index + 1}`, taskId: `task-${index + 1}`, status, suspendedBy: status === 'suspended' ? 'user' : null } as Partial<Session>));
const line = some.map((each, position) => ({ ...each, swimlane_id: 'lane-review', position }));

const remote = project({ remote: { hostId: 'host-1', path: '/home/dev/sample' } });
const host = (state: string, detail: string | null = null) => ({
  host: { id: 'host-1', name: 'build box', destination: 'dev@build', key_path: null, key_created: false, created_at: at(HOUR), removed_at: null, reveal_pending: false },
  state, detail, since: at(MINUTE), projectCount: 1,
});
// Texts with tags of their own.
const tagged = ['Fix <b>bold</b><br/> text', 'a <0>first</0> & <strong>last</strong> <1/>'];
const placed = (each: Task): object => ({
  key: `${PROJECT}:${each.id}`, projectId: PROJECT, task: each, planned: null, title: each.title, displayId: each.display_id, place: 'working', swimlaneId: each.swimlane_id,
  steps: [], canvasX: null, canvasY: null, unnamedBlockerCount: 0, stallReason: null, planApproval: null,
});
export const linked = {
  workflow: workflow(), homeProjectId: PROJECT, tasks: some.slice(0, 3).map(placed), projectNames: { [PROJECT]: 'sample' }, startedWaiters: [], boardEnds: {},
  links: [{ blockerKey: `${PROJECT}:task-1`, blockedKey: `${PROJECT}:task-3` }, { blockerKey: `${PROJECT}:task-2`, blockedKey: `${PROJECT}:task-1` }],
};
export const boards: Scenario[] = [
  base({ component: 'KanbanBoard', board: { tasks: some, archivedTasks: archived, archivedTotalCount: 3 }, session: busy }),
  base({ component: 'KanbanBoard', board: { tasks: some, loading: true, hydrated: false } }),
  base({ component: 'KanbanBoard', board: { tasks: [], swimlanes: [] } }),
  base({ component: 'KanbanBoard', board: { tasks: some, completingTaskIds: ['task-1'], boardSearchQuery: 'second' } }),
  base({ component: 'KanbanBoard', board: { tasks: some, completingTaskIds: ['task-1', 'task-3'] }, config: { agentList: AGENTS, config: { shrinkEmptyColumns: true } } }),
  base({ component: 'KanbanBoard', board: { tasks: some, lanePins: { 'task-1': pinTo('lane-todo'), 'task-2': pinTo('lane-gone') } } }),
  base({ component: 'KanbanBoard', board: { tasks: some, lanePins: { 'task-1': pinTo('lane-review'), 'task-2': pinTo('lane-review') }, completingTaskIds: ['task-2'] }, session: busy }),
  base({ component: 'KanbanBoard', board: { tasks: line }, session: { sessions: waiting } }),
  base({ component: 'KanbanBoard', board: { tasks: some, lanePins: { 'task-1': pinTo('lane-review'), 'task-2': pinTo('lane-review') } }, session: { sessions: waiting } }),
  base({ component: 'KanbanBoard', board: { tasks: some, priorityFilters: [2], labelFilters: ['bug'] } }),
  base({ component: 'KanbanBoard', board: { tasks: some, configWarnings: ['Column "Ship" names an agent that is not installed.'] } }),
  base({ component: 'KanbanBoard', board: { tasks: some }, config: { agentList: AGENTS, config: { collapsedColumnsByProject: { [PROJECT]: ['lane-code', 'lane-done'] }, columnWidth: 'fill', shrinkEmptyColumns: true, cardDensity: 'comfortable' } } }),
  base({ component: 'KanbanBoard', board: { tasks: some }, projects: { projects: [remote], currentProject: remote }, ssh: { hosts: [host('reconnecting')], hostsLoaded: true } }),
  base({ component: 'BoardDialogs' }),
  ...[PROJECT, 'project-2', 'project-gone'].map((pendingConfigChange) => base({
    component: 'BoardDialogs', board: { pendingConfigChange }, projects: { projects: [project(), project({ id: 'project-2', name: 'other "one"' })], currentProject: project() },
  })),
  ...[[0, 0, true], [1, 0, false], [0, 1, true], [1234, 5, true]].map(([uncommittedFileCount, unpushedCommitCount, hasWorktree]) => base({
    component: 'BoardDialogs',
    board: { pendingMoveConfirm: { input: { taskId: 'task-1', targetSwimlaneId: 'lane-todo', targetPosition: 0 }, uncommittedFileCount, unpushedCommitCount, hasWorktree, taskTitle: 'Fix the "race"' } },
  })),
  ...[[0, 0, true, null], [1, 0, true, 'renamed'], [0, 1, true, null], [1234, 5, true, null], [0, 0, false, null]].flatMap(([uncommittedFileCount, unpushedCommitCount, hasPendingChanges, currentBranch]) => (
    [null, 'fix-it'].map((branch_name) => base({
      component: 'BoardDialogs',
      board: { pendingDoneConfirm: { task: task({ branch_name }), uncommittedFileCount, unpushedCommitCount, hasPendingChanges, currentBranch } },
    }))
  )),
  ...[null, 'lane-code'].map((boardManagerInitialId) => base({ component: 'BoardDialogs', board: { boardManagerOpen: true, boardManagerInitialId } })),
  ...['connecting', 'connected', 'reconnecting', 'unreachable', 'stopped'].flatMap((state) => [null, 'Connection timed out'].map((detail) => (
    base({ component: 'HostDegradedStrip', props: { project: remote }, projects: { projects: [remote], currentProject: remote }, ssh: { hosts: [host(state, detail)], hostsLoaded: true } })
  ))),
  base({ component: 'HostDegradedStrip', props: { project: remote } }),
  base({ component: 'HostDegradedStrip', props: { project: project() } }),
  ...['unreachable', 'reconnecting'].flatMap((state) => ['build box', 'build <b>box</b><br/>'].flatMap((name) => [null, 'This host is in use by another Kangentic installation (laptop).'].map((detail) => {
    const known = host(state, detail);
    return base({ component: 'HostDegradedStrip', props: { project: remote }, projects: { projects: [remote], currentProject: remote }, ssh: { hosts: [{ ...known, host: { ...known.host, name } }], hostsLoaded: true } });
  }))),
  ...tagged.flatMap((title) => [
    base({ component: 'BoardDialogs', board: { pendingMoveConfirm: { input: { taskId: 'task-1', targetSwimlaneId: 'lane-todo', targetPosition: 0 }, uncommittedFileCount: 1, unpushedCommitCount: 0, hasWorktree: true, taskTitle: title } } }),
    base({ component: 'BoardDialogs', board: { pendingDoneConfirm: { task: task({ title }), uncommittedFileCount: 1, unpushedCommitCount: 0, hasPendingChanges: true, currentBranch: 'fix-it' } } }),
    base({ component: 'BoardDialogs', board: { pendingDoneConfirm: { task: task({ branch_name: title }), uncommittedFileCount: 0, unpushedCommitCount: 2, hasPendingChanges: true, currentBranch: null } } }),
  ]),
  base({ component: 'BoardDialogs', board: { pendingDoneConfirm: { task: task({ branch_name: 'fix-it' }), uncommittedFileCount: 1, unpushedCommitCount: 0, hasPendingChanges: true, currentBranch: '' } } }),
  // The column a new task goes to.
  ...[LANES, [CODE, REVIEW, TODO, DONE], [CODE, REVIEW, DONE], [DONE, REVIEW], [DONE], []].map((swimlanes) => (
    base({ component: 'KanbanBoard', board: { tasks: [], swimlanes, newTaskRequestNonce: 1, newTaskDismissNonce: 0 } })
  )),
  base({ component: 'KanbanBoard', board: { tasks: [], newTaskRequestNonce: 1, newTaskDismissNonce: 1 } }),
  base({ component: 'KanbanBoard', board: { tasks: some, swimlanes: [TODO, CODE, lane('lane-old', 'Old column', { position: 2, is_ghost: true }), DONE] } }),
  // A card on its way to Done.
  base({ component: 'KanbanBoard', session: busy, board: {
    tasks: some.slice(1), completingTaskIds: ['task-1'],
    completingTask: { taskId: 'task-1', targetSwimlaneId: 'lane-done', targetPosition: 0, originSwimlaneId: 'lane-code', task: some[0], startRect: { left: 320, top: 180.5, width: 270, height: 96 }, projectId: PROJECT },
  } }),
  // The lines from a card, before the page is measured.
  ...['task-1', 'task-2', 'task-4'].map((taskId) => base({ component: 'KanbanBoard', board: { tasks: some }, workflows: { projectId: PROJECT, summaries: summaries('running'), linkFocus: { taskId, homeProjectId: PROJECT, detail: linked, kept: false } } })),
  // The banner has one line, however many there are.
  base({ component: 'KanbanBoard', board: { tasks: some, configWarnings: Array.from({ length: 12 }, (_, index) => `Column "Step ${index}" names an agent that is not installed.`) } }),
  // A card that came back stands last in the list. Its lane shows it at its own place.
  base({ component: 'KanbanBoard', board: { tasks: [some[1], some[2], some[3], some[0]] } }),
];

const prompts = [
  { id: 'starter:review-board', icon: 'stethoscope', name: 'Review my board', body: 'Review it.', tag: 'built-in', file: null },
  { id: 'own', icon: 'message-square-text', name: 'Mine & yours', body: 'Do it.', tag: 'team', file: 'team' },
];
const terminals = (activity: string) => ({
  sessions: [session({ id: 'terminal-1', taskId: 'terminal-task', transient: true, commandTerminalSlot: 'slot-1' })], sessionActivity: { 'terminal-1': activity },
});
const backlogItems = ['bug', 'Äpfel'].map((label, position) => ({
  id: `item-${position}`, title: `Item ${position}`, description: '', priority: position + 1, labels: [label, 'ui'], position, assignee: null, due_date: null, item_type: null,
  external_id: null, external_source: null, external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: at(HOUR), updated_at: at(HOUR),
}));
const popover = { open: true, menuId: 'menu', projectPath: 'C:\\Users\\dev\\sample', testId: 'prompts-menu', optionTestIdPrefix: 'prompt' };
export const toolbars: Scenario[] = [
  ...['board', 'backlog'].flatMap((activeView) => flags.map((commandTerminalOpen) => base({ component: 'ViewToggle', props: { commandTerminalOpen }, board: { tasks: some, activeView } }))),
  ...['thinking', 'idle', 'permission'].map((activity) => base({ component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { tasks: some, activeView: 'board' }, session: terminals(activity) })),
  base({ component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { tasks: some, activeView: 'board', boardSearchQuery: 'race', priorityFilters: [1, 2], labelFilters: ['bug'] } }),
  base({ component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { activeView: 'board' }, session: { commandBarOpening: true } }),
  base({ component: 'ViewToggle', props: { commandTerminalOpen: false }, projects: { projects: [], currentProject: null } }),
  ...['board', 'backlog'].flatMap((activeView) => [1, 2].map((count) => base({
    component: 'ViewToggle', props: { commandTerminalOpen: false }, board: { tasks: some, activeView }, backlog: { items: backlogItems.slice(0, count), hydrated: true },
  }))),
  ...flags.flatMap((labelHidden) => flags.map((panelOpen) => base({ component: 'CommandTerminalButton', props: { collapse: { button: 'px-3', label: 'inline' }, labelHidden, panelOpen }, session: terminals('thinking') }))),
  base({ component: 'PromptsPopover', props: popover, prompts }),
  base({ component: 'PromptsPopover', props: { ...popover, projectPath: '' }, prompts }),
  base({ component: 'PromptsFlyout', props: { projectPath: '', testIdPrefix: 'task-prompt' }, prompts }),
  base({ component: 'PromptsPopover', props: { ...popover, showHeading: true, align: 'left' }, prompts }),
  base({ component: 'PromptsPopover', props: { ...popover, open: false }, prompts }),
  base({ component: 'PromptsPopover', props: { ...popover, projectPath: null }, prompts }),
  base({ component: 'PromptsPopover', props: popover, prompts: [] }),
  base({ component: 'PromptsFlyout', props: { projectPath: 'C:\\Users\\dev\\sample', testIdPrefix: 'task-prompt' }, prompts }),
  base({ component: 'PromptsFlyout', props: { projectPath: null, testIdPrefix: 'task-prompt' } }),
];

const position = { x: 100, y: 120 };
const others = [...LANES, lane('lane-old', 'Old column', { is_ghost: true }), lane('lane-gone', 'Put away', { is_archived: true }), lane('lane-qa', 'QA')];
const menuCase = (taskChanges: Partial<Task>, props: object = {}): Scenario => base({ component: 'TaskContextMenu', props: { position, task: task(taskChanges), swimlanes: LANES, boards: [], ...props } });
/** Since 0.74.0 the rows of "Move to" are drawn in another way: `../newer` records these. */
export const taskMenus: Scenario[] = [
  menuCase({}),
  menuCase({ swimlane_id: 'lane-todo' }, { offers: ['workflow', 'automations'], testId: 'other-menu' }),
  menuCase({ automations_disabled: true }, { offers: ['automations'], toggles: { direction: 'pause', sessionState: 'active', refusal: null } }),
  menuCase({ worktree_path: 'C:\\Users\\dev\\sample\\.kangentic\\worktrees\\41', branch_name: 'fix-it' }, { toggles: { direction: 'pause', sessionState: 'queued', refusal: null } }),
  menuCase({}, { toggles: { direction: 'resume', sessionState: 'suspended', refusal: null } }),
  menuCase({}, { toggles: { direction: 'resume', sessionState: 'suspended', refusal: 'It is in Done.' }, refuses: { 'lane-review': 'Its workflow runs.', 'lane-done': 'Not yet.' }, sendAwayRefusal: 'Its workflow runs.' }),
  // Which columns it offers.
  ...[others, [CODE], [DONE], [CODE, DONE], []].map((swimlanes) => menuCase({}, { swimlanes })),
  menuCase({ worktree_path: '', branch_name: 'fix-it' }),
  menuCase({}, { refuses: { 'lane-review': '', 'lane-done': 'Not yet.' }, sendAwayRefusal: '' }),
  menuCase({}, { toggles: { direction: 'pause', sessionState: 'active', refusal: '' } }),
];
const on = (board: string, ...lanes: Swimlane[]) => lanes.map((each) => ({ ...each, board_id: board, id: board === 'home' ? each.id : `${board}-${each.id}` }));
const putAway = { is_archived: true };
/** A project with several boards. */
export const taskMenusOfBoards: Scenario[] = [
  [...on('home', ...LANES), ...on('bugs', ...LANES)],
  // Each Done is stored as put away. That of the task's own board has the row Archive.
  [...on('home', TODO, CODE, { ...DONE, ...putAway }), ...on('bugs', TODO, { ...DONE, ...putAway }, { ...REVIEW, ...putAway }), ...on('docs', { ...CODE, is_ghost: true })],
  // No other column on its own board.
  [...on('home', CODE), ...on('docs', TODO), ...on('bugs', TODO)],
  [...on('home', CODE), ...on('bugs', { ...REVIEW, ...putAway })],
].map((swimlanes) => menuCase({}, { swimlanes, boards: [{ id: 'docs', name: 'Docs' }, { id: 'home', name: null }, { id: 'bugs', name: 'Bugfix' }], refuses: { 'bugs-lane-todo': 'Its workflow runs.' } }));
const boardWorkflow = { workflowId: 'workflow-1', homeProjectId: PROJECT, title: 'Port the panel', colorSlot: 3, state: 'running', waitingFor: [], hasLinks: true, stallReason: null };
export const menus: Scenario[] = [
  ...[false, true].map((withBranch) => base({ component: 'ArchivedTaskContextMenu', props: { position, task: task({ archived_at: at(HOUR), swimlane_id: 'lane-done', ...(withBranch ? { branch_name: 'fix-it', head_sha: 'abc' } : {}) }), swimlanes: LANES } })),
  base({ component: 'OpenWorkflowMenuItem', props: { workflow: boardWorkflow } }),
  base({ component: 'DeleteTaskDialog', props: { title: 'Fix the "race"' } }),
  base({ component: 'SendToBacklogDialog', props: { title: 'Fix the "race"' } }),
  ...tagged.flatMap((title) => ['DeleteTaskDialog', 'SendToBacklogDialog'].map((component) => base({ component, props: { title } }))),
  // Which columns a menu offers.
  ...[others, [CODE], [DONE], [CODE, DONE], []].map((swimlanes) => base({ component: 'ArchivedTaskContextMenu', props: { position, task: task({ archived_at: at(HOUR), swimlane_id: 'lane-done' }), swimlanes } })),
];

const footer = { modelName: 'Opus 4.8', percent: 42 };
export const cardParts = (lines: object[]): Scenario[] => [
  ...lines.map((each, index) => base({ component: 'ActivityCellContent', props: { line: each, now: NOW, ...(index % 2 ? { testId: 'cell' } : {}), ...(index % 5 === 4 ? { showMark: false } : {}) } })),
  ...lines.slice(0, 3).map((each) => base({ component: 'ActivityCellContent', props: { line: each, now: NOW, tip: { label: 'Running', rows: [{ label: 'Open it', keys: ['Enter'] }] } } })),
  ...Object.values(reasons).flatMap((reason) => [
    base({ component: 'ActivityReasonTooltip', props: { reason, now: NOW } }),
    base({ component: 'ActivityReasonIcon', props: { reason } }),
  ]),
  base({ component: 'AutomationsDisabledCardStrip', props: { testId: 'strip' } }),
  base({ component: 'AutomationsDisabledGlyph' }),
  ...densities.map((density) => base({ component: 'AutomationsDisabledStrip', props: { density } })),
  ...['lines', 'latest'].flatMap((mode) => [1, 2, 3, 4, 5].flatMap((lineCount) => [
    base({ component: 'CardMessageTrail', props: { entries: trail, lines: lineCount, mode, lineClass: 'text-fg-muted' } }),
    base({ component: 'CardMessageTrail', props: { entries: trail.slice(0, 1), lines: lineCount, mode, lineClass: 'text-fg-faint', terminal: true, testId: 'other' } }),
  ])),
  base({ component: 'CardMessageTrail', props: { entries: [], lines: 3, mode: 'lines', lineClass: 'text-fg-muted' } }),
  ...[0, 42, 49.5, 60, 80, 99.9, 130, -4].map((percent) => base({ component: 'ContextUsageFooter', props: { ...footer, percent } })),
  base({ component: 'ContextUsageFooter', props: { ...footer, occupancyKnown: false } }),
  base({ component: 'ContextUsageFooter', props: { ...footer, occupancyKnown: false, unknownLabel: 'Unknown size', testId: 'bar', className: 'px-2', divider: false } }),
  base({ component: 'ContextUsageFooter', props: { ...footer, unknownLabel: 'Unknown size' } }),
  base({ component: 'CardStatusBar', props: { text: 'Waiting', testId: 'bar' } }),
  base({ component: 'CardStatusBar', props: { text: 'Waiting', testId: 'bar', tip: 'For a slot', divider: false, toneClass: 'text-attention' } }),
  ...flags.map((paused) => base({ component: 'WorkflowWaitingBar', props: { label: 'Waits for #12', paused } })),
  base({ component: 'TicketNumber', props: { displayId: 1234, testId: 'number' } }),
  base({ component: 'TicketNumber', props: { displayId: 5, testId: 'number', className: 'ml-1' } }),
  ...['task', 'terminal'].flatMap((where) => [undefined, 'crashed', 'out-of-memory'].map((crash) => base({ component: 'BrowserAliveGlobe', props: { testId: 'globe', host: where, ...(crash ? { crash } : {}) } }))),
  base({ component: 'BrowserAliveGlobe', props: { testId: 'globe', tip: 'Its own tip' } }),
  ...flags.flatMap((divider) => [
    ...['starting', 'resuming', 'queued', 'paused'].map((state) => base({ component: 'PendingFooter', props: { state, divider, testId: 'pending' } })),
    ...[false, true].flatMap((resuming) => [
      base({ component: 'NoModelFooter', props: { resuming, divider } }),
      base({ component: 'NoModelFooter', props: { liveTelemetryUnsupported: AGENTS[1].liveTelemetryUnsupported, resuming, divider, testId: 'none' } }),
    ]),
  ]),
  ...blocked.map((startBlockedReason) => base({ component: 'PendingFooter', props: { state: 'paused', divider: true, startBlockedReason, suspendedBy: 'user' } })),
  ...['user', 'system', 'auto', 'low_memory'].map((suspendedBy) => base({ component: 'PendingFooter', props: { state: 'paused', divider: true, suspendedBy } })),
];
