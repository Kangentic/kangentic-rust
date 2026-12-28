import type { Action, ActionConfig, ActionCreateInput, ActionType, ActionUpdateInput, AutoCommandMode, AutoCommandResultNotice, AutoCommandState, PlanApproval, SessionSpawnStrategy, SessionTarget, Swimlane, SwimlaneCreateInput, SwimlaneRole, SwimlaneTransition, SwimlaneUpdateInput } from '../../../../../src/shared/types';

export const samples = {
  Swimlane: [
    { id: 'text 4', name: 'text 5', description: 'text 6', role: 'done', position: 1.5, color: 'text 7', icon: 'text 8', is_archived: true, is_ghost: true, permission_mode: 'auto', auto_spawn: true, auto_command: 'text 9', auto_command_mode: 'deferred', first_message_enabled: true, first_message: 'text 0', first_message_filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 1'], without: [] } }, first_message_condition: 'text 2', plan_exit_target_id: 'text 3', plan_approval: 'manual', agent_override: 'text 4', model_override: 'text 5', effort_override: 'text 6', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 1.5, created_at: 'text 7' },
    { id: 'text 8', name: 'text 9', description: null, role: null, position: 0, color: 'text 0', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: false, auto_command: null, auto_command_mode: 'immediate', first_message_enabled: false, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'automatic', agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: 'text 1' },
  ] satisfies Swimlane[],
  AutoCommandResultNotice: [
    { taskId: 'text 2', taskTitle: 'text 3', projectId: 'text 4', state: 'cancelled', command: 'text 5', reason: 'text 6', discardedDraft: 'text 7', interruptedTurn: true, escalated: true },
    { taskId: 'text 8', taskTitle: 'text 9', state: 'confirmed', command: 'text 0', interruptedTurn: false, escalated: false },
  ] satisfies AutoCommandResultNotice[],
  Action: [
    { id: 'text 1', name: 'text 2', type: 'webhook', config_json: 'text 3', created_at: 'text 4' },
    { id: 'text 5', name: 'text 6', type: 'create_worktree', config_json: 'text 7', created_at: 'text 8' },
  ] satisfies Action[],
  ActionConfig: [
    { baseBranch: 'text 9', copyFiles: ['text 0'], agent: 'text 1', promptTemplate: 'text 2', nonInteractive: true, command: 'text 3', script: 'text 4', workingDir: 'project', url: 'text 5', method: 'PUT', body: 'text 6', headers: { b: 'text 7', a: 'text 8' } },
    {  },
  ] satisfies ActionConfig[],
  SwimlaneTransition: [
    { id: 'text 9', from_swimlane_id: 'text 0', to_swimlane_id: 'text 1', action_id: 'text 2', execution_order: 1.5 },
    { id: 'text 3', from_swimlane_id: 'text 4', to_swimlane_id: 'text 5', action_id: 'text 6', execution_order: 0 },
  ] satisfies SwimlaneTransition[],
  SwimlaneCreateInput: [
    { name: 'text 7', description: 'text 8', color: 'text 9', icon: 'text 0', permission_mode: 'auto', auto_spawn: true, auto_command: 'text 1', auto_command_mode: 'deferred', first_message_enabled: true, first_message: 'text 2', first_message_filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 3'], without: [] } }, first_message_condition: 'text 4', plan_exit_target_id: 'text 5', plan_approval: 'manual', agent_override: 'text 6', model_override: 'text 7', effort_override: 'text 8', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 1.5, is_archived: true },
    { name: 'text 9' },
    { name: 'text 9', description: null, icon: null, permission_mode: null, auto_command: null, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, agent_override: null, model_override: null, effort_override: null, max_agents: null },
  ] satisfies SwimlaneCreateInput[],
  SwimlaneUpdateInput: [
    { id: 'text 0', plan_exit_target_id: 'text 1', name: 'text 2', description: 'text 3', color: 'text 4', icon: 'text 5', position: 1.5, is_archived: true, is_ghost: true, permission_mode: 'auto', auto_spawn: true, auto_command: 'text 6', auto_command_mode: 'deferred', first_message_enabled: true, first_message: 'text 7', first_message_filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 8'], without: [] } }, first_message_condition: 'text 9', plan_approval: 'manual', agent_override: 'text 0', model_override: 'text 1', effort_override: 'text 2', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 1.5 },
    { id: 'text 3' },
    { id: 'text 3', plan_exit_target_id: null, description: null, icon: null, permission_mode: null, auto_command: null, first_message: null, first_message_filter: null, first_message_condition: null, agent_override: null, model_override: null, effort_override: null, max_agents: null },
  ] satisfies SwimlaneUpdateInput[],
  ActionCreateInput: [
    { name: 'text 4', type: 'webhook', config_json: 'text 5' },
    { name: 'text 6', type: 'create_worktree', config_json: 'text 7' },
  ] satisfies ActionCreateInput[],
  ActionUpdateInput: [
    { id: 'text 8', name: 'text 9', type: 'webhook', config_json: 'text 0' },
    { id: 'text 1' },
  ] satisfies ActionUpdateInput[],
};

export const values = {
  SwimlaneRole: Object.keys({ todo: true, done: true } satisfies Record<SwimlaneRole, true>),
  SessionTarget: Object.keys({ main: true, isolated: true } satisfies Record<SessionTarget, true>),
  SessionSpawnStrategy: Object.keys({ create_or_resume: true, always_spawn_new: true } satisfies Record<SessionSpawnStrategy, true>),
  PlanApproval: Object.keys({ automatic: true, manual: true } satisfies Record<PlanApproval, true>),
  AutoCommandMode: Object.keys({ immediate: true, deferred: true } satisfies Record<AutoCommandMode, true>),
  AutoCommandState: Object.keys({ confirmed: true, unconfirmed: true, escalated: true, failed: true, cancelled: true } satisfies Record<AutoCommandState, true>),
  ActionType: Object.keys({ create_worktree: true, spawn_agent: true, send_command: true, create_pr: true, run_script: true, cleanup_worktree: true, kill_session: true, webhook: true } satisfies Record<ActionType, true>),
  ActionConfigWorkingDir: Object.keys({ worktree: true, project: true } satisfies Record<NonNullable<ActionConfig['workingDir']>, true>),
  ActionConfigMethod: Object.keys({ GET: true, POST: true, PUT: true } satisfies Record<NonNullable<ActionConfig['method']>, true>),
};
