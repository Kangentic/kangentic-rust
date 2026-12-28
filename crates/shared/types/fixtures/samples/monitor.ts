import type { MonitorGroupBy, MonitorLastEvent, MonitorLayout, MonitorRowTrack, MonitorRowWorkflow, MonitorSessionRow, MonitorSnapshot, MonitorSort, MonitorStateBucket, MonitorView, TaskDetailBundle, TaskDetailDestination, TaskDetailHost, TaskDetailOwner, TaskDetailRemoteOwner } from '../../../../../src/shared/types';

export const samples = {
  MonitorLastEvent: [
    { type: 'tool_approval_sent', detail: 'text 9' },
    { type: 'prompt', detail: null },
  ] satisfies MonitorLastEvent[],
  MonitorRowWorkflow: [
    { id: 'text 0', title: 'text 1', colorSlot: 1.5 },
    { id: 'text 2', title: 'text 3', colorSlot: 0 },
  ] satisfies MonitorRowWorkflow[],
  MonitorRowTrack: [
    { steps: [{ swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7', state: 'skipped', finishedAt: 'text 8', wait: 'board', plan: { canApprove: true, agentName: 'text 9' } }], ends: { todo: { swimlaneId: 'text 0', name: 'text 1', color: 'text 2', icon: 'text 3' }, done: { swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7' } }, place: 'done' },
    { steps: [], ends: null, place: 'planned' },
  ] satisfies MonitorRowTrack[],
  MonitorSessionRow: [
    { sessionId: 'text 8', projectId: 'text 9', projectName: 'text 0', taskId: 'text 1', taskTitle: 'text 2', outputPeek: ['text 3'], description: 'text 4', displayId: 1.5, columnName: 'text 5', commandTerminalBranch: 'text 6', automationsDisabled: true, workflow: { id: 'text 7', title: 'text 8', colorSlot: 1.5 }, track: { steps: [{ swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2', state: 'skipped', finishedAt: 'text 3', wait: 'board', plan: { canApprove: true, agentName: 'text 4' } }], ends: { todo: { swimlaneId: 'text 5', name: 'text 6', color: 'text 7', icon: 'text 8' }, done: { swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2' } }, place: 'done' }, modelReported: true, startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory', browserRunning: true, priority: 1.5, labels: ['text 3'], prUrl: 'text 4', prNumber: 1.5, prState: 'closed', prMergeReadiness: 'unknown', agentName: 'text 5', modelDisplayName: 'text 6', effort: 'text 7', permissionMode: 'text 8', startedAt: 'text 9', exitedAt: 'text 0', status: 'suspended', activity: 'permission', activityReason: { kind: 'turn-active' }, lastEvent: { type: 'tool_approval_sent', detail: 'text 1' }, contextPercent: 1.5, isolated: true, isCommandTerminal: true },
    { sessionId: 'text 2', projectId: 'text 3', projectName: 'text 4', taskId: 'text 5', taskTitle: 'text 6', outputPeek: [], description: null, displayId: null, columnName: 'text 7', commandTerminalBranch: null, automationsDisabled: false, workflow: null, track: null, modelReported: false, startBlockedReason: null, suspendedBy: null, browserRunning: false, priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, prMergeReadiness: null, agentName: null, modelDisplayName: null, effort: null, permissionMode: null, startedAt: 'text 8', exitedAt: null, status: 'running', activity: null, activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false },
  ] satisfies MonitorSessionRow[],
  MonitorSnapshot: [
    { rows: [{ sessionId: 'text 9', projectId: 'text 0', projectName: 'text 1', taskId: 'text 2', taskTitle: 'text 3', outputPeek: ['text 4'], description: 'text 5', displayId: 1.5, columnName: 'text 6', commandTerminalBranch: 'text 7', automationsDisabled: true, workflow: { id: 'text 8', title: 'text 9', colorSlot: 1.5 }, track: { steps: [{ swimlaneId: 'text 0', name: 'text 1', color: 'text 2', icon: 'text 3', state: 'skipped', finishedAt: 'text 4', wait: 'board', plan: { canApprove: false, agentName: 'text 5' } }], ends: { todo: { swimlaneId: 'text 6', name: 'text 7', color: 'text 8', icon: 'text 9' }, done: { swimlaneId: 'text 0', name: 'text 1', color: 'text 2', icon: 'text 3' } }, place: 'done' }, modelReported: true, startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory', browserRunning: true, priority: 1.5, labels: ['text 4'], prUrl: 'text 5', prNumber: 1.5, prState: 'closed', prMergeReadiness: 'unknown', agentName: 'text 6', modelDisplayName: 'text 7', effort: 'text 8', permissionMode: 'text 9', startedAt: 'text 0', exitedAt: 'text 1', status: 'suspended', activity: 'permission', activityReason: { kind: 'turn-active' }, lastEvent: { type: 'tool_approval_sent', detail: 'text 2' }, contextPercent: 1.5, isolated: true, isCommandTerminal: true }], generatedAt: 'text 3' },
    { rows: [], generatedAt: 'text 4' },
  ] satisfies MonitorSnapshot[],
  TaskDetailOwner: [
    { webContentsId: 1.5, host: 'task-pop-out' },
    { webContentsId: 0, host: 'board' },
  ] satisfies TaskDetailOwner[],
  TaskDetailDestination: [
    { kind: 'focused-existing', owner: { webContentsId: 1.5, host: 'task-pop-out' } },
    { kind: 'focused-existing', owner: { webContentsId: 0, host: 'board' } },
    { kind: 'open-here', owner: { webContentsId: 1.5, host: 'task-pop-out' }, closedElsewhere: { webContentsId: 1.5, host: 'task-pop-out' } },
    { kind: 'open-here', owner: { webContentsId: 0, host: 'board' }, closedElsewhere: null },
  ] satisfies TaskDetailDestination[],
  TaskDetailRemoteOwner: [
    { projectId: 'text 5', taskId: 'text 6' },
    { projectId: 'text 7', taskId: 'text 8' },
  ] satisfies TaskDetailRemoteOwner[],
  TaskDetailBundleShortcut: [
    { id: 'text 9', label: 'text 0', icon: 'text 1', command: 'text 2', source: 'local' },
    { label: 'text 3', command: 'text 4', source: 'team' },
  ] satisfies NonNullable<TaskDetailBundle['shortcuts']>[number][],
  TaskDetailBundleConfig: [
    { labelColors: { b: 'text 5', a: 'text 6' }, defaultBaseBranch: 'text 7', worktreesEnabled: true, agentExecution: { b: { mode: 'remote', workingDirectory: 'text 8' }, a: { mode: 'remote', workingDirectory: 'text 9' } }, browserEnabled: true },
    { labelColors: {}, defaultBaseBranch: 'text 0', worktreesEnabled: false, agentExecution: {}, browserEnabled: false },
  ] satisfies NonNullable<TaskDetailBundle['config']>[],
  TaskDetailBundle: [
    { task: { id: 'text 1', display_id: 1.5, title: 'text 2', description: 'text 3', issue_links: [{ url: 'text 4', tracker: 'bitbucket', issue_id: 'text 5', display_id: 'text 6', repository: 'text 7', title: 'text 8' }], artifacts: [{ url: 'text 9', name: 'text 0', name_from: 'link', source: 'detected', added_at: 'text 1', account_id: 'text 2' }], swimlane_id: 'text 3', position: 1.5, agent: 'text 4', session_id: 'text 5', worktree_path: 'text 6', worktree_folder: 'text 7', worktree_skip_reason: 'worktree-missing', branch_name: 'text 8', pr_number: 1.5, pr_url: 'text 9', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 0', pr_head_branch: 'text 1', pr_head_repository: 'text 2', pr_maintainer_can_push: true, pr_head_local_sha: 'text 3', head_sha: 'text 4', pushed_branch: 'text 5', external_id: 'text 6', external_source: 'text 7', external_url: 'text 8', base_branch: 'text 9', resolved_base_branch: 'text 0', use_worktree: 1.5, labels: ['text 1'], priority: 1.5, model_override: 'text 2', effort_override: 'text 3', agent_override: 'text 4', permission_mode: 'auto', auto_command: 'text 5', profile_id: 'text 6', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 7', workflow_project_id: 'text 8', route_start_swimlane_id: 'text 9', route_last_swimlane_id: 'text 0', skipped_swimlane_ids: ['text 1'], wait_swimlane_ids: ['text 2'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 3', auto_command_error: 'text 4', auto_command_at: 'text 5', detail_view_state: 'text 6', archived_at: 'text 7', created_at: 'text 8', updated_at: 'text 9', local_artifacts: [{ id: 'text 0', name: 'text 1', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 2', published: { url: 'text 3', version: 1.5, form: 'canvas', files: [], accountId: 'text 4', publishedAt: 'text 5' }, createdAt: 'text 6', updatedAt: 'text 7' }], external_repository: 'text 8' }, projectId: 'text 9', projectName: 'text 0', projectPath: 'text 1', defaultAgent: 'text 2', swimlanes: [{ id: 'text 3', name: 'text 4', description: 'text 5', role: 'done', position: 1.5, color: 'text 6', icon: 'text 7', is_archived: true, is_ghost: true, permission_mode: 'auto', auto_spawn: true, auto_command: 'text 8', auto_command_mode: 'deferred', first_message_enabled: true, first_message: 'text 9', first_message_filter: { priorities: { with: [1.5], without: [] }, labels: { with: ['text 0'], without: [] } }, first_message_condition: 'text 1', plan_exit_target_id: 'text 2', plan_approval: 'manual', agent_override: 'text 3', model_override: 'text 4', effort_override: 'text 5', handoff_context: true, session_target: 'isolated', session_spawn_strategy: 'always_spawn_new', max_agents: 1.5, created_at: 'text 6' }], shortcuts: [{ id: 'text 7', label: 'text 8', icon: 'text 9', command: 'text 0', source: 'local' }], config: { labelColors: { b: 'text 1', a: 'text 2' }, defaultBaseBranch: 'text 3', worktreesEnabled: true, agentExecution: { b: { mode: 'remote', workingDirectory: 'text 4' }, a: { mode: 'remote', workingDirectory: 'text 5' } }, browserEnabled: true } },
    { task: { id: 'text 6', display_id: 0, title: 'text 7', description: 'text 8', issue_links: [], artifacts: [], swimlane_id: 'text 9', position: 0, agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: 'text 0', updated_at: 'text 1' }, projectId: 'text 2', projectName: 'text 3', projectPath: 'text 4', defaultAgent: null, swimlanes: [], shortcuts: [], config: { labelColors: {}, defaultBaseBranch: 'text 5', worktreesEnabled: false, agentExecution: {}, browserEnabled: false } },
  ] satisfies TaskDetailBundle[],
  MonitorView: [
    { layout: 'list', groupBy: 'project', sort: 'recently-started', liveOnly: true, projectFilter: ['text 6'], stateFilter: ['finished'], textFilter: 'text 7' },
    { layout: 'cards', groupBy: 'state', sort: 'longest-running', liveOnly: false, projectFilter: [], stateFilter: [], textFilter: 'text 8' },
  ] satisfies MonitorView[],
};

export const values = {
  MonitorStateBucket: Object.keys({ 'needs-you': true, working: true, idle: true, finished: true } satisfies Record<MonitorStateBucket, true>),
  MonitorLayout: Object.keys({ cards: true, table: true, list: true } satisfies Record<MonitorLayout, true>),
  MonitorGroupBy: Object.keys({ state: true, project: true } satisfies Record<MonitorGroupBy, true>),
  MonitorSort: Object.keys({ 'longest-running': true, 'recently-started': true } satisfies Record<MonitorSort, true>),
  TaskDetailHost: Object.keys({ board: true, monitor: true, workflows: true, 'task-pop-out': true } satisfies Record<TaskDetailHost, true>),
  TaskDetailBundleShortcutSource: Object.keys({ team: true, local: true } satisfies Record<NonNullable<NonNullable<TaskDetailBundle['shortcuts']>[number]['source']>, true>),
};
