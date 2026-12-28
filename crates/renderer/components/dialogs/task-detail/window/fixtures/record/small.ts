/** The small functions of a task's window. The cases of the originals' unit tests are among the inputs. */
import { adjacentSwimlane } from '../../../../../../../../src/renderer/components/dialogs/task-detail/adjacent-swimlane';
import { taskHasDescriptionContent } from '../../../../../../../../src/renderer/components/dialogs/task-detail/description-content';
import type { Swimlane, Task } from '../../../../../../../../src/shared/types';

export const lane = (id: string, position: number, change: Partial<Swimlane> = {}): Swimlane => ({
  id, name: id, description: null, role: null, position, color: '#000000', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null,
  auto_command_mode: 'immediate', plan_exit_target_id: null, agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main',
  session_spawn_strategy: 'create_or_resume', first_message_enabled: false, first_message: null, first_message_filter: null, first_message_condition: null, plan_approval: 'manual', max_agents: null, created_at: '2026-01-01T00:00:00.000Z', ...change,
} as Swimlane);

export const task = (change: Partial<Task> = {}): Task => ({
  id: 'task-1', display_id: 1, title: 'Untitled task', description: '', issue_links: [], artifacts: [], swimlane_id: 'executing', position: 0, agent: null, session_id: null, worktree_path: null,
  worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null,
  pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null,
  base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null,
  auto_command: null, profile_id: null, run_mode: 'column', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null,
  route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null,
  auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: '2026-01-01T00:00:00.000Z',
  updated_at: '2026-01-01T00:00:00.000Z', ...change,
} as Task);

const [todo, planning, executing, review] = [lane('todo', 0, { role: 'todo' }), lane('planning', 1), lane('executing', 2), lane('code-review', 3)];
const done = lane('done', 4, { is_archived: true, role: 'done' });
const board = [todo, planning, executing, review, done];
const shuffled = [review, todo, done, executing, planning];
const withGhost = [todo, planning, lane('ghost', 2, { is_ghost: true }), review];
type Step = [Swimlane[], string, 'left' | 'right'];
const steps: Step[] = [
  [board, 'executing', 'right'], [board, 'executing', 'left'], [board, 'todo', 'left'], [board, 'code-review', 'right'], [board, 'not-a-real-lane', 'right'], [board, 'done', 'left'],
  [[todo, planning, executing, review, lane('done', 4, { role: 'done' })], 'code-review', 'right'],
  [[...board.slice(0, 4), lane('archived-middle', 4, { is_archived: true }), lane('done', 5, { is_archived: true, role: 'done' })], 'code-review', 'right'],
  [[todo, planning, executing, lane('ghost', 3, { is_ghost: true }), lane('code-review', 4)], 'executing', 'right'],
  [withGhost, 'ghost', 'right'], [withGhost, 'ghost', 'left'], [shuffled, 'executing', 'right'], [shuffled, 'executing', 'left'], [[], 'todo', 'right'],
  // Two on the same place keep their order.
  [[lane('b', 1), lane('a', 1), lane('c', 0)], 'a', 'left'], [[lane('b', 1), lane('a', 1), lane('c', 0)], 'b', 'right'],
];

const contents: [Task, number][] = [
  [task(), 0], [task({ description: 'Fix the login redirect bug' }), 0], [task(), 1], [task({ priority: 1 }), 0], [task({ labels: ['bug'] }), 0], [task({ description: ' ' }), 0], [task({ priority: -1 }), 0],
];

export default {
  'adjacent-swimlane': { call: (...step: Step) => adjacentSwimlane(...step)?.id ?? null, inputs: steps },
  'description-content': { call: taskHasDescriptionContent, inputs: contents },
};
