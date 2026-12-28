/**
 * Tasks, columns, sessions and automations have up to 60 fields, so a recording writes only what differs
 * from the plain row here: `{ "$row": "task", "id": "t1", "position": 2 }`. `$missing` lists the
 * fields the plain row has and this one does not. The Rust tests read the plain rows from the recording `bases`, and their keys come in the order the Rust types write them.
 */
import type { ColumnAutomation, Session, Swimlane, Task } from '../../../../../../src/shared/types';

const task: Task = {
  id: '',
  display_id: 1,
  title: 'A task',
  description: '',
  issue_links: [],
  artifacts: [],
  swimlane_id: 'todo',
  position: 0,
  agent: null,
  session_id: null,
  worktree_path: null,
  worktree_folder: null,
  worktree_skip_reason: null,
  branch_name: null,
  pr_number: null,
  pr_url: null,
  pr_state: null,
  pr_merge_readiness: null,
  pr_head_sha: null,
  pr_head_branch: null,
  pr_head_repository: null,
  pr_maintainer_can_push: null,
  pr_head_local_sha: null,
  head_sha: null,
  pushed_branch: null,
  external_id: null,
  external_source: null,
  external_url: null,
  base_branch: null,
  resolved_base_branch: null,
  use_worktree: null,
  labels: [],
  priority: 0,
  model_override: null,
  effort_override: null,
  agent_override: null,
  permission_mode: null,
  auto_command: null,
  profile_id: null,
  run_mode: 'agent',
  automations_disabled: false,
  workflow_id: null,
  workflow_project_id: null,
  route_start_swimlane_id: null,
  route_last_swimlane_id: null,
  skipped_swimlane_ids: [],
  wait_swimlane_ids: [],
  canvas_x: null,
  canvas_y: null,
  plan_approval: null,
  attachment_count: 0,
  auto_command_state: null,
  auto_command_text: null,
  auto_command_error: null,
  auto_command_at: null,
  detail_view_state: null,
  archived_at: null,
  created_at: '2026-01-01T00:00:00.000Z',
  updated_at: '2026-01-01T00:00:00.000Z',
} as Task;

const lane: Swimlane = {
  id: '',
  name: 'A column',
  description: null,
  role: null,
  position: 0,
  color: '#3b82f6',
  icon: null,
  is_archived: false,
  is_ghost: false,
  permission_mode: null,
  auto_spawn: false,
  auto_command: null,
  auto_command_mode: 'on_enter',
  first_message_enabled: false,
  first_message: null,
  first_message_filter: null,
  first_message_condition: null,
  plan_exit_target_id: null,
  plan_approval: 'person',
  agent_override: null,
  model_override: null,
  effort_override: null,
  handoff_context: false,
  session_target: 'main',
  session_spawn_strategy: 'resume',
  max_agents: null,
  created_at: '2026-01-01T00:00:00.000Z',
} as unknown as Swimlane;

const session: Session = {
  id: '',
  taskId: '',
  projectId: 'project-1',
  pid: 1,
  status: 'running',
  shell: 'pwsh',
  cwd: '/repo',
  startedAt: '2026-01-01T00:00:00.000Z',
  exitCode: null,
  resuming: false,
  agentSessionId: null,
};

const automation: ColumnAutomation = {
  id: '',
  swimlane_id: 'review',
  name: 'An automation',
  type: 'notify',
  trigger: 'enter',
  position: 0,
  enabled: true,
  config: {},
  condition: null,
  final_line: null,
  text_match_source: 'agent',
  filter: null,
  max_runs: null,
  created_at: '2026-01-01T00:00:00.000Z',
  updated_at: '2026-01-01T00:00:00.000Z',
} as unknown as ColumnAutomation;

type Data = Record<string, unknown>;
export const BASES = { task, lane, session, automation } as unknown as Record<string, Data>;

type Fields<Row> = { id: string } & { [Key in keyof Row]?: unknown };
/** A row as a scenario writes it. */
export const taskRow = (fields: Fields<Task>): Task => ({ $row: 'task', ...fields }) as unknown as Task;
export const laneRow = (fields: Fields<Swimlane>): Swimlane => ({ $row: 'lane', ...fields }) as unknown as Swimlane;
export const sessionRow = (fields: Fields<Session>): Session => ({ $row: 'session', ...fields }) as unknown as Session;
export const automationRow = (fields: Fields<ColumnAutomation>): ColumnAutomation => ({ $row: 'automation', ...fields }) as unknown as ColumnAutomation;

const kindOf = (value: Data): string | null => {
  if ('worktree_path' in value && 'display_id' in value) return 'task';
  if ('auto_spawn' in value && 'is_ghost' in value) return 'lane';
  if ('startedAt' in value && 'cwd' in value) return 'session';
  if ('text_match_source' in value && 'swimlane_id' in value) return 'automation';
  return null;
};

export function isRow(value: unknown): boolean {
  return typeof value === 'object' && value !== null && kindOf(value as Data) !== null;
}

export function grow(written: Data): Data {
  const { $row, $missing, ...fields } = written;
  const row = { ...BASES[$row as string], ...fields };
  for (const key of ($missing ?? []) as string[]) delete row[key];
  return row;
}

export function shrink(row: Data): Data {
  const kind = kindOf(row) as string;
  const base = BASES[kind];
  const different = Object.entries(row).filter(([key, value]) => key !== 'id' && JSON.stringify(value) !== JSON.stringify(base[key]));
  const missing = Object.keys(base).filter((key) => row[key] === undefined);
  return { $row: kind, id: row.id, ...(missing.length > 0 ? { $missing: missing } : {}), ...Object.fromEntries(different) };
}
