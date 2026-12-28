import { holdsPRIdentity, PR_IDENTITY_COLUMNS } from '../../../../src/main/pr/pr-identity';
import type { Task } from '../../../../src/shared/types';

/** A task with nothing on it. */
export const BARE_TASK = {
  id: 'task-1', display_id: 1, title: 'A task', description: '', issue_links: [], artifacts: [], swimlane_id: 'lane-1', position: 0,
  agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null,
  pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null,
  pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null,
  base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null,
  permission_mode: null, auto_command: null, profile_id: null, run_mode: 'default', automations_disabled: false, workflow_id: null, workflow_project_id: null,
  route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null,
  attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null,
  archived_at: null, created_at: '2026-01-01T00:00:00.000Z', updated_at: '2026-01-01T00:00:00.000Z',
} as unknown as Task;

const VALUES: Partial<Record<keyof Task, unknown[]>> = {
  pr_number: [7, 0],
  pr_state: ['open'],
  pr_merge_readiness: ['ready'],
  pr_maintainer_can_push: [true, false],
};

export default {
  'pr-identity-columns': { call: () => PR_IDENTITY_COLUMNS, inputs: [[]] },
  'holds-pr-identity': {
    call: holdsPRIdentity,
    inputs: [
      [BARE_TASK],
      [{ ...BARE_TASK, branch_name: 'work', worktree_path: '/w', base_branch: 'main' }],
      ...PR_IDENTITY_COLUMNS.flatMap((column) => (VALUES[column] ?? ['text', '']).map((value) => [{ ...BARE_TASK, [column]: value }])),
    ],
  },
};
