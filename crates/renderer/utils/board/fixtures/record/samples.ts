/** Whole records for the inputs, with only the fields a case is about given by the case. */
import type { Session, Swimlane, Task } from '../../../../../../src/shared/types';

const created = '2026-01-01T00:00:00.000Z';

/** A running session of project `p1` and task `task-<id>`. */
export const session = (id: string, fields: Partial<Session> = {}): Session => ({
  id,
  taskId: `task-${id}`,
  projectId: 'p1',
  pid: null,
  status: 'running',
  shell: 'sh',
  cwd: '/work',
  startedAt: created,
  exitCode: null,
  resuming: false,
  agentSessionId: null,
  ...fields,
} as Session);

export const lane = (id: string, fields: Partial<Swimlane> = {}): Swimlane => ({
  id, name: id, description: null, role: null, position: 0, color: '#fff', icon: null, is_archived: false, is_ghost: false,
  permission_mode: null, auto_spawn: true, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: false,
  first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual',
  agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main',
  session_spawn_strategy: 'resume', max_agents: null, created_at: created,
  ...fields,
} as Swimlane);

export const task = (id: string, fields: Partial<Task> = {}): Task => ({
  id, display_id: 1, title: id, description: '', issue_links: [], artifacts: [], swimlane_id: 'l1', position: 0, agent: null,
  session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null,
  pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null,
  pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null,
  external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [],
  priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null,
  profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null,
  route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null,
  canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null,
  auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: created, updated_at: created,
  ...fields,
} as Task);
