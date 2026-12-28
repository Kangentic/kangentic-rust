// Rows as the tables hold them, each with every column.
import type {
  BacklogTask, Project, Session, SessionSummary, Swimlane, Task, Workflow, WorkflowBoardTask, WorkflowSummary,
} from '../../../../../../src/shared/types';

const AT = '2026-01-02T03:04:05.678Z';

export const project = (id: string, more: Partial<Project> = {}): Project => ({
  id, name: `Project ${id}`, path: `/work/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0,
  last_opened: AT, created_at: AT, ...more,
});

export const lane = (id: string, position: number, more: Partial<Swimlane> = {}): Swimlane => ({
  id, name: `Column ${id}`, description: null, role: null, position, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null,
  auto_spawn: true, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null,
  plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main',
  session_spawn_strategy: 'reuse', max_agents: null, created_at: AT, ...more,
} as Swimlane);

export const task = (id: string, more: Partial<Task> = {}): Task => ({
  id, display_id: 1, title: `Task ${id}`, description: '', issue_links: [], artifacts: [], swimlane_id: 'doing', position: 0, agent: null, session_id: null, worktree_path: null,
  worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null,
  pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null,
  base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null,
  auto_command: null, profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null,
  route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null,
  auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: AT, updated_at: AT, ...more,
} as Task);

export const archived = (id: string, more: Partial<Task> = {}): Task => task(id, { swimlane_id: 'done', archived_at: AT, ...more });

export const item = (id: string, more: Partial<BacklogTask> = {}): BacklogTask => ({
  id, title: `Item ${id}`, description: 'Later', priority: 1, labels: ['later'], position: 0, assignee: 'dev', due_date: null, item_type: null, external_id: null, external_source: null,
  external_url: null, sync_status: null, external_metadata: { secret: true }, attachment_count: 0, created_at: AT, updated_at: AT, ...more,
});

export const session = (id: string, taskId: string, more: Partial<Session> = {}): Session => ({
  id, taskId, projectId: 'p1', pid: 5, status: 'running', shell: 'bash', cwd: '/work', startedAt: AT, exitCode: null, resuming: false, agentSessionId: null, ...more,
});

export const terminal = (id: string, slot: string | null, more: Partial<Session> = {}): Session =>
  session(id, `terminal-${id}`, { transient: true, commandTerminalSlot: slot, ...more });

export const summary = (sessionId: string, more: Partial<SessionSummary> = {}): SessionSummary => ({
  sessionId, totalCostUsd: 1.25, designAgentCostUsd: 0.25, totalInputTokens: 1200, totalOutputTokens: 340, modelDisplayName: 'Opus', durationMs: 65_000, toolCallCount: 12, compactionCount: 1,
  linesAdded: 10, linesRemoved: 2, filesChanged: 3, taskCreatedAt: AT, startedAt: AT, exitedAt: AT, exitCode: 0, toolBreakdown: [], ...more,
});

export const workflow = (id: string, more: Partial<Workflow> = {}): Workflow => ({
  id, title: `Workflow ${id}`, brief: null, source_task_id: null, state: 'running', draft: null, color_slot: 2, revision: 1, created_at: AT, started_at: AT, finished_at: null, paused_at: null,
  reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null, ...more,
});

export const waiting = (...waitingFor: string[]): WorkflowBoardTask => ({ displayId: 1, waitingFor, hasLinks: true, stallReason: null });

export const workflowSummary = (of: Workflow, boardTasks: Record<string, WorkflowBoardTask> = {}): WorkflowSummary => ({
  workflow: of, taskCount: 3, doneCount: 0, inProgressCount: 1, queuedCount: 0, blockedCount: 2, neverStartedCount: 2, boardTasks, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
});
