// The rows, columns and tasks that the recordings share.
import type { ColumnAutomation, Swimlane, Task } from '../../../../../src/shared/types';

/** An automation row with these fields changed. */
export const row = (changes: Partial<ColumnAutomation> = {}): ColumnAutomation => ({
  id: 'row', swimlane_id: 'review', name: 'Row', type: 'send_message', trigger: 'enter', position: 0, enabled: true, config: { message: 'Go' },
  condition: null, final_line: null, text_match_source: 'agent', filter: null, max_runs: null, created_at: 't', updated_at: 't', ...changes,
});

/** A column with these fields changed. */
export const column = (id: string, position: number, changes: Partial<Swimlane> = {}): Swimlane => ({
  id, name: id, description: null, role: null, position, color: '#123456', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: true,
  auto_command: null, auto_command_mode: 'immediate', first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null,
  plan_exit_target_id: null, plan_approval: 'manual', agent_override: null, model_override: null, effort_override: null, handoff_context: false,
  session_target: 'shared', session_spawn_strategy: 'reuse', max_agents: null, created_at: 't', ...changes,
} as Swimlane);

/** A task with these fields changed. */
export const task = (id: string, changes: Partial<Task> = {}): Task => ({
  id, display_id: 7, title: `Task ${id}`, description: 'What to do', issue_links: [], artifacts: [], swimlane_id: 'review', position: 0, agent: null, session_id: null,
  worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null,
  pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null,
  external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0,
  model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'default', automations_disabled: false,
  workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null,
  plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null,
  archived_at: null, created_at: 't', updated_at: 't', ...changes,
} as Task);

/** The board most recordings use. Triage is a ghost, Parked was archived by a user, and Done is stored as archived. */
export const board = [
  column('done', 9, { name: 'Done', role: 'done', is_archived: true }),
  column('todo', 0, { name: 'To Do', role: 'todo' }),
  column('triage', 1, { name: 'Triage', is_ghost: true }),
  column('planning', 2, { name: 'Planning' }),
  column('executing', 3, { name: 'Executing' }),
  column('parked', 4, { name: 'Parked', is_archived: true }),
  column('review', 5, { name: ' Code Review ' }),
  column('testing', 6, { name: 'Testing' }),
];
