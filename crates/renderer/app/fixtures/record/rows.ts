// Whole rows, as the main process sends them.
import wholeTask from '../../../window-manager/examples/pages/task.json';

type Data = Record<string, unknown>;

export const project = (id: string, more: Data = {}): Data => ({
  id, name: `Project ${id}`, path: `/work/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position: 0, last_opened: '2026-12-01T00:00:00.000Z', created_at: '2026-12-01T00:00:00.000Z', ...more,
});

export const task = (id: string, more: Data = {}): Data => ({ ...wholeTask, id, title: `Task ${id}`, swimlane_id: 'doing', ...more });

export const swimlane = (id: string, more: Data = {}): Data => ({
  id, name: `Column ${id}`, description: null, role: null, position: 0, color: '#888888', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null, auto_command_mode: 'queue', first_message: null, first_message_enabled: false, first_message_filter: null, first_message_condition: null, plan_approval: 'manual', plan_exit_target_id: null, agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'resume', max_agents: null, created_at: '2026-12-01T00:00:00.000Z', ...more,
});

export const session = (id: string, taskId: string, projectId: string, more: Data = {}): Data => ({
  id, taskId, projectId, pid: 1, status: 'running', shell: 'sh', cwd: `/work/${projectId}`, startedAt: '2026-12-21T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...more,
});
