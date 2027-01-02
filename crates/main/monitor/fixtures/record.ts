// Records the Agent Monitor: src/main/monitor/*. The databases are empty ones in memory, and the reads the
// monitor makes answer from the input.
import { PATHS } from '../../../../src/main/config/paths';
import { closeAll, configureProjectDbAccess, getProjectDb } from '../../../../src/main/db/database';
import { SessionRepository } from '../../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../src/main/db/repositories/task-repository';
import { WorkflowRepository } from '../../../../src/main/db/repositories/workflow-repository';
import type { IpcContext } from '../../../../src/main/ipc/ipc-context';
import { buildMonitorSnapshot } from '../../../../src/main/monitor/monitor-aggregator';
import { monitorSnapshotSources } from '../../../../src/main/monitor/monitor-snapshot-sources';
import { buildTaskDetailBundle } from '../../../../src/main/monitor/task-detail-bundle';
import { DEFAULT_CONFIG } from '../../../../src/shared/types';

type Fields = Record<string, unknown>;
type ById = Record<string, Fields>;

export interface ProjectInput {
  /** The project row. Without one, only its database is left. */
  row?: Fields;
  /** Its database cannot be opened. */
  broken?: boolean;
  columns?: Fields[];
  tasks?: ById;
  records?: ById;
  workflows?: ById;
}

export interface World {
  projects: Record<string, ProjectInput>;
  sessions: Fields[];
  activity?: Record<string, unknown>;
  reasons?: Record<string, unknown>;
  events?: Record<string, unknown[]>;
  usage?: Record<string, unknown>;
  peeks?: Record<string, string[]>;
  browserOwners?: string[];
}

/** A row that cannot be read. */
const UNREADABLE = { unreadable: true };

function open(projects: Record<string, ProjectInput>): void {
  closeAll();
  configureProjectDbAccess({ projectsDir: null, migrate: false });
  PATHS.projectDb = (projectId: string): string => {
    if (projects[projectId]?.broken) throw new Error('the database is broken');
    return ':memory:';
  };
  const ids = Object.keys(projects).filter((projectId) => !projects[projectId].broken);
  for (const projectId of ids) getProjectDb(projectId);
  const projectOf = (repository: object): ProjectInput => {
    const { db } = repository as { db: unknown };
    return projects[ids.find((projectId) => getProjectDb(projectId) === db) ?? ''];
  };
  const read = (rows: ById | undefined, id: string): Fields | undefined => {
    if (rows?.[id]?.unreadable) throw new Error('the row is broken');
    return rows?.[id];
  };
  const answer = (repository: { prototype: object }, method: string, from: (project: ProjectInput, id: string) => unknown): void => {
    Object.assign(repository.prototype, { [method](this: object, id: string) { return from(projectOf(this), id); } });
  };
  answer(TaskRepository, 'getById', ({ tasks }, id) => read(tasks, id));
  answer(SessionRepository, 'findByAnyId', ({ records }, id) => read(records, id));
  answer(WorkflowRepository, 'getById', ({ workflows }, id) => read(workflows, id));
  // 0.74.0 asks for the one list, and the later version for the other.
  for (const list of ['list', 'listAll']) answer(SwimlaneRepository, list, ({ columns }) => columns ?? []);
}

const projectRepo = (projects: Record<string, ProjectInput>) => ({ getById: (id: string) => projects[id]?.row });

export async function snapshot(world: World): Promise<unknown> {
  open(world.projects);
  const context = {
    projectRepo: projectRepo(world.projects),
    sessionManager: {
      listManagedSummaries: () => world.sessions,
      getActivityCache: () => world.activity ?? {},
      getActivityReasonsCache: () => world.reasons ?? {},
      getEventsCache: () => world.events ?? {},
      getUsageCache: () => world.usage ?? {},
      getOutputPeek: async (id: string) => {
        if (!world.peeks?.[id]) throw new Error('no screen');
        return world.peeks[id];
      },
    },
  } as unknown as IpcContext;
  return buildMonitorSnapshot(context, {
    browserTaskIds: () => new Set(world.browserOwners ?? []),
    readWorkflow: monitorSnapshotSources.readWorkflow,
  });
}

export interface Settings {
  config: Record<string, Fields>;
  shortcuts: Fields[];
  teamBranch?: string;
}

export function detail(projects: Record<string, ProjectInput>, settings: Settings, projectId: string, taskId: string): unknown {
  open(projects);
  const defaults = DEFAULT_CONFIG as unknown as Record<string, Fields>;
  const config = Object.fromEntries(Object.entries(settings.config).map(([key, value]) => [key, { ...defaults[key], ...value }]));
  const ofProject = <T>(value: T) => (projectPath: string): T => {
    if (projectPath !== projects[projectId].row?.path) throw new Error('asked for another project');
    return value;
  };
  return buildTaskDetailBundle({
    projectRepo: projectRepo(projects),
    configManager: { getEffectiveConfig: ofProject({ ...DEFAULT_CONFIG, ...config }) },
    boardConfigManager: { getShortcutsForPath: ofProject(settings.shortcuts), getDefaultBaseBranchForPath: ofProject(settings.teamBranch) },
  } as unknown as IpcContext, projectId, taskId);
}

export const NOW = '2026-11-17T12:00:00.000Z';
const before = (seconds: number): string => new Date(Date.parse(NOW) - seconds * 1000).toISOString();
const created = '2026-01-01T00:00:00.000Z';

export const project = (id: string, more: Fields = {}): Fields => ({
  id, name: `Project ${id}`, path: `/mock/projects/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: created, created_at: created, ...more,
});
export const column = (id: string, name: string, position: number, role: string | null = null): Fields => ({
  id, name, description: null, role, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null, auto_command_mode: 'every_entry', first_message_enabled: false, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'resume', max_agents: null, created_at: created,
});
export const columns = [column('todo', 'To Do', 0, 'todo'), column('planning', 'Planning', 1), column('executing', 'Executing', 2), column('review', 'Code Review', 3), column('done', 'Done', 4, 'done')];
export const task = (id: string, more: Fields = {}): Fields => ({
  id, display_id: 1, title: `Task ${id}`, description: '', issue_links: [], artifacts: [], swimlane_id: 'todo', position: 0, agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: created, updated_at: created, ...more,
});
const record = (more: Fields = {}): Fields => ({
  id: 'record', task_id: 't', session_type: 'claude_agent', isolated_swimlane_id: null, start_head_sha: null, agent_session_id: null, command: 'claude', cwd: '/mock', permission_mode: null, prompt: null, status: 'running', exit_code: null, started_at: created, suspended_at: null, exited_at: null, suspended_by: null, launch_failed_at: null, agent_never_ran_at: null, conversation_missing_at: null, prompt_owed_swimlane_id: null, owed_messages: null, queued_at: null, start_blocked_reason: null, total_cost_usd: null, total_input_tokens: null, total_output_tokens: null, model_id: null, model_display_name: null, used_percentage: null, applied_model: null, applied_effort: null, total_duration_ms: null, tool_call_count: null, lines_added: null, lines_removed: null, files_changed: null, tool_breakdown: null, compaction_count: 0, last_pty_cols: null, last_pty_rows: null, result_tokens_read_at: null, transcript_path: null, cli_target: null, ...more,
});
const workflow = (id: string, more: Fields = {}): Fields => ({
  id, title: `Workflow ${id}`, brief: null, source_task_id: null, state: 'running', draft: null, color_slot: 3, revision: 1, created_at: created, started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null, ...more,
});
export const session = (id: string, taskId: string, more: Fields = {}): Fields => ({
  id, taskId, projectId: 'a', status: 'running', startedAt: created, exitCode: null, startBlockedReason: null, suspendedBy: null, agentName: 'claude', isolatedSwimlaneId: null, transient: false, workflowId: null, shellFor: null, designAgentFor: null, commandTerminalSlot: null, commandTerminalBranch: null, commandTerminalLabel: null, ...more,
});
const terminal = (id: string, slot: string | null, more: Fields = {}): Fields => session(id, `made-up-${id}`, { transient: true, commandTerminalSlot: slot, ...more });
const usage = (window: Fields, model: Fields = {}): Fields => ({
  contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0, ...window }, cost: { totalCostUsd: 0, totalDurationMs: 0 }, model: { id: '', displayName: '', ...model },
});
const byId = (rows: Fields[]): ById => Object.fromEntries(rows.map((row) => [row.id as string, row]));
/** One task for each session, whose names tell them apart. */
const tasksOnly = (facts: Fields[], more: Partial<World> = {}): World => ({
  projects: { a: { row: project('a'), columns, tasks: byId(facts.map((fact, index) => task(`t${index}`, fact))) } }, sessions: facts.map((_, index) => session(`s${index}`, `t${index}`)), ...more,
});

const windows = [{ usedPercentage: 7.8 }, {}, { contextWindowSize: 1_000_000 }, { contextWindowSize: 200_000, usedPercentage: 61.6 }, { contextWindowSize: 200_000, usedPercentage: 62.5 }, { contextWindowSize: 200_000, usedPercentage: 143.2 }, { contextWindowSize: 200_000, usedPercentage: -4 }, { contextWindowSize: 200_000, usedPercentage: -0.3 }, { usedTokens: 5 }];

const worlds: World[] = [
  { projects: {}, sessions: [] },
  {
    projects: {
      a: {
        row: project('a'), columns, records: { full: record({ exited_at: null, applied_model: 'claude-opus-4-8', applied_effort: 'high', permission_mode: 'plan' }) },
        tasks: byId([task('t', { display_id: 42, title: 'Fix it', description: 'Why and how.', swimlane_id: 'executing', priority: 2, labels: ['bug', 'ui'], pr_url: 'https://github.com/owner/repo/pull/7', pr_number: 7, pr_state: 'open', pr_merge_readiness: 'ready', automations_disabled: true })]),
      },
    },
    sessions: [session('full', 't', { isolatedSwimlaneId: 'review', agentName: 'codex' }), session('bare', 't', { agentName: null })],
    activity: { full: 'thinking' }, reasons: { full: { kind: 'tool', pendingCount: 1, currentTool: 'Read' } }, usage: { full: usage({ contextWindowSize: 200_000, usedPercentage: 12 }, { id: 'claude-haiku-4-5', displayName: 'Haiku 4.5', effort: 'low' }) },
    events: { full: [{ ts: 1, type: 'tool_start', tool: 'Read', detail: 'first' }, { ts: 2, type: 'tool_end', tool: 'Read', toolId: 'x', costUsd: 0.5, detail: 'Read file.ts' }] }, peeks: { full: ['running tests', 'all green'] }, browserOwners: ['t'],
  },
  {
    projects: { a: { row: project('a'), columns }, broken: { row: project('broken'), broken: true }, gone: {} },
    sessions: [
      terminal('named', 'slot-2', { commandTerminalLabel: 'Audit Unused Feature Flags', commandTerminalBranch: 'feature/peek' }), terminal('numbered', 'slot-2'), terminal('first', 'slot-1'), terminal('no-slot', null), terminal('empty-slot', ''), terminal('shell', null, { shellFor: { kind: 'command-terminal', slot: 'slot-1' } }), terminal('design', null, { designAgentFor: 't' }), terminal('workflow', null, { workflowId: 'w' }), terminal('no-workflow', null, { workflowId: '' }),
      session('no-task', 'gone'), session('of-broken', 't', { projectId: 'broken' }), session('of-broken-2', 't', { projectId: 'broken' }), session('of-gone', 't', { projectId: 'gone' }), session('of-nobody', 't', { projectId: 'nobody' }),
    ],
    browserOwners: ['command-terminal:a:slot-1', 'made-up-numbered', 'command-terminal:a:'],
  },
  {
    projects: { a: { row: project('a'), columns, tasks: { t: task('t'), bad: UNREADABLE }, records: { old: record({ exited_at: before(1801) }), edge: record({ exited_at: before(1800) }), recent: record({ exited_at: before(1500) }), undated: record({ exited_at: 'soon' }), empty: record({ exited_at: '' }), running: record({ exited_at: before(9999) }), 'bad-record': UNREADABLE } } },
    sessions: [...['old', 'edge', 'recent', 'undated', 'empty', 'no-record'].map((id) => session(id, 't', { status: 'exited' })), session('running', 't'), session('bad-task', 'bad'), session('bad-record', 't'), session('blocked', 't', { status: 'suspended', suspendedBy: 'auto', startBlockedReason: 'never-started' })],
  },
  {
    projects: { a: { row: project('a'), tasks: { t: task('t') }, records: Object.fromEntries(Array.from({ length: 54 }, (_, index) => [`s${index}`, record({ exited_at: index === 9 ? null : before((index * 7) % 54) })])) } },
    sessions: [session('live', 't'), ...Array.from({ length: 54 }, (_, index) => session(`s${index}`, 't', { status: 'exited' }))],
  },
  tasksOnly(windows.map(() => ({})), { usage: Object.fromEntries(windows.map((window, index) => [`s${index}`, usage(window)])), events: { s0: [], s1: [{ ts: 1, type: 'idle' }], s2: [{ ts: 1, type: 'something_new', detail: '' }] } }),
  tasksOnly([{ description: 'x'.repeat(601) }, { description: 'x'.repeat(600) }, { description: `${'\u{1F600}'.repeat(300)}y` }, { swimlane_id: 'no-such-column' }, { swimlane_id: 'done' }, { swimlane_id: 'review', workflow_id: '' }]),
  {
    projects: {
      a: {
        row: project('a'), columns, workflows: { own: workflow('own', { color_slot: 1 }) },
        tasks: byId([['home', 'w'], ['home', 'w'], ['home', 'finished'], ['home', 'missing'], ['home', 'bad'], ['deleted', 'w'], [null, 'own'], ['', 'w']].map(([home, id], index) => task(`t${index}`, { workflow_id: id, workflow_project_id: home, swimlane_id: 'executing', route_start_swimlane_id: 'executing', route_last_swimlane_id: index === 1 ? 'executing' : null, skipped_swimlane_ids: index === 2 ? ['review'] : [] }))),
      },
      home: { workflows: { w: workflow('w', { state: 'paused' }), finished: workflow('finished', { state: 'done' }), bad: UNREADABLE } },
    },
    sessions: Array.from({ length: 8 }, (_, index) => session(`s${index}`, `t${index}`)),
  },
  {
    projects: { a: { row: project('a'), columns, tasks: { t: task('t') }, records: Object.fromEntries(['no-usage', 'unnamed', 'named', 'effort'].map((id) => [id, record({ applied_model: 'claude-opus-4-8', applied_effort: 'high' })])) } },
    sessions: ['no-usage', 'unnamed', 'named', 'effort', 'neither'].map((id) => session(id, 't')),
    usage: { unnamed: usage({}, { id: 'm' }), named: usage({}, { displayName: 'Opus' }), effort: usage({}, { effort: 'low' }), neither: usage({}, { id: 'm' }) },
  },
];

export const target = { target: { row: project('target', { default_agent: 'codex' }), columns, tasks: { t: task('t', { title: 'Fix it' }) } }, broken: { row: project('broken'), broken: true } };
export const settings = (config: Settings['config'] = {}, more: Partial<Settings> = {}): Settings => ({ config, shortcuts: [], ...more });

const recordings = {
  'monitor-snapshot': { call: snapshot, now: NOW, files: {}, inputs: worlds.map((world) => [world] as [World]) },
  'task-detail-bundle': {
    call: detail,
    files: {},
    inputs: [
      [target, settings({ backlog: { labelColors: { bug: '#f00' } }, git: { defaultBaseBranch: 'develop', worktreesEnabled: false }, browser: { enabled: false } }, { teamBranch: 'team-branch', shortcuts: [{ id: 'one', label: 'Echo', command: 'echo target', source: 'team' }, { label: 'Two', icon: 'zap', command: 'two', source: 'local' }] }), 'target', 't'],
      [target, settings({ git: { defaultBaseBranch: 'develop' }, agent: { execution: { opencode: { mode: 'remote', workingDirectory: null }, codex: { mode: 'local', workingDirectory: '/x' } } } }, { teamBranch: '' }), 'target', 't'],
      [target, settings({ browser: { enabled: true } }), 'target', 't'],
      [target, settings({ browser: { defaultUrl: 'http://localhost:3000' } }), 'target', 't'],
      [target, settings(), 'nobody', 't'], [target, settings(), 'target', 'gone'], [target, settings(), 'broken', 't'],
    ] as Array<[Record<string, ProjectInput>, Settings, string, string]>,
  },
};

export default recordings;
