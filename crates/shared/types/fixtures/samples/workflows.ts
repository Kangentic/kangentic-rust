import type { PausedTasksByProject, ProjectPausedTask, TaskPlanApproval, Workflow, WorkflowAgentFailure, WorkflowAgentStatus, WorkflowAgentSummary, WorkflowBoardEnds, WorkflowBoardTask, WorkflowCanvasPosition, WorkflowChangedEvent, WorkflowColumnEnd, WorkflowCompletedEvent, WorkflowDeleteFailure, WorkflowDeleteOptions, WorkflowDeleteReport, WorkflowDetail, WorkflowDraft, WorkflowDraftLink, WorkflowDraftTask, WorkflowFinishedTakeIn, WorkflowJoinCandidate, WorkflowListEntry, WorkflowPauseReport, WorkflowPausedTask, WorkflowReopenNoticeEvent, WorkflowReopenedTask, WorkflowResumeReport, WorkflowRouteStep, WorkflowStalledEvent, WorkflowStalledTask, WorkflowStartReport, WorkflowStartedWaiter, WorkflowState, WorkflowStepPlan, WorkflowStepWait, WorkflowSummary, WorkflowSupersession, WorkflowTaskInput, WorkflowTaskPlace, WorkflowTaskRunSettings, WorkflowViewLink, WorkflowViewTask } from '../../../../../src/shared/types';

export const samples = {
  WorkflowTaskRunSettings: [
    { base_branch: 'text 9', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 0', agent_override: 'text 1', model_override: 'text 2', effort_override: 'text 3', permission_mode: 'auto' },
    { base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null },
  ] satisfies WorkflowTaskRunSettings[],
  WorkflowDraftTask: [
    { key: 'text 9', title: 'text 0', description: 'text 1', project_id: 'text 2', existing_task_id: 'text 3', route_start_swimlane_id: 'text 4', route_last_swimlane_id: 'text 5', skipped_swimlane_ids: ['text 6'], wait_swimlane_ids: ['text 7'], labels: ['text 8'], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 4', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 5', agent_override: 'text 6', model_override: 'text 7', effort_override: 'text 8', permission_mode: 'auto' },
    { key: 'text 9', title: 'text 0', description: 'text 1', project_id: null, existing_task_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 0, canvas_x: null, canvas_y: null, plan_approval: null, base_branch: null, use_worktree: null, run_mode: 'column_settings', profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null },
  ] satisfies WorkflowDraftTask[],
  WorkflowDraftLink: [
    { blocker: 'text 2', blocked: 'text 3' },
    { blocker: 'text 4', blocked: 'text 5' },
  ] satisfies WorkflowDraftLink[],
  WorkflowDraft: [
    { tasks: [{ key: 'text 1', title: 'text 2', description: 'text 3', project_id: 'text 4', existing_task_id: 'text 5', route_start_swimlane_id: 'text 6', route_last_swimlane_id: 'text 7', skipped_swimlane_ids: ['text 8'], wait_swimlane_ids: ['text 9'], labels: ['text 0'], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 6', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 7', agent_override: 'text 8', model_override: 'text 9', effort_override: 'text 0', permission_mode: 'auto' }], links: [{ blocker: 'text 1', blocked: 'text 2' }] },
    { tasks: [], links: [] },
  ] satisfies WorkflowDraft[],
  Workflow: [
    { id: 'text 3', title: 'text 4', brief: 'text 5', source_task_id: 'text 6', state: 'done', draft: { tasks: [{ key: 'text 2', title: 'text 3', description: 'text 4', project_id: 'text 5', existing_task_id: 'text 6', route_start_swimlane_id: 'text 7', route_last_swimlane_id: 'text 8', skipped_swimlane_ids: ['text 9'], wait_swimlane_ids: ['text 0'], labels: ['text 1'], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 7', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 8', agent_override: 'text 9', model_override: 'text 0', effort_override: 'text 1', permission_mode: 'auto' }], links: [{ blocker: 'text 2', blocked: 'text 3' }] }, color_slot: 1.5, revision: 1.5, created_at: 'text 4', started_at: 'text 5', finished_at: 'text 6', paused_at: 'text 7', reopened_tasks: [{ taskId: 'text 8', reopenedAt: 'text 9' }], agent_name: 'text 0', agent_session_id: 'text 1', agent_cwd: 'text 2', agent_cli_target: 'text 3', agent_read_project_ids: ['text 4'], plan_approval: 'manual' },
    { id: 'text 5', title: 'text 6', brief: null, source_task_id: null, state: 'draft', draft: null, color_slot: 0, revision: 0, created_at: 'text 7', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null },
  ] satisfies Workflow[],
  WorkflowReopenedTask: [
    { taskId: 'text 8', reopenedAt: 'text 9' },
    { taskId: 'text 0', reopenedAt: 'text 1' },
  ] satisfies WorkflowReopenedTask[],
  WorkflowReopenNoticeEvent: [
    { projectId: 'text 2', workflowId: 'text 3', kind: 'resumed', taskDisplayIds: [1.5] },
    { projectId: 'text 4', workflowId: 'text 5', kind: 'paused', taskDisplayIds: [] },
  ] satisfies WorkflowReopenNoticeEvent[],
  WorkflowAgentFailure: [
    { projectId: 'text 6', taskId: 'text 7', displayId: 1.5 },
    { projectId: 'text 8', taskId: 'text 9', displayId: 0 },
  ] satisfies WorkflowAgentFailure[],
  WorkflowFinishedTakeIn: [
    { projectId: 'text 0', taskId: 'text 1', displayId: 1.5 },
    { projectId: 'text 2', taskId: 'text 3', displayId: 0 },
  ] satisfies WorkflowFinishedTakeIn[],
  WorkflowStartReport: [
    { countedFinished: [{ projectId: 'text 4', taskId: 'text 5', displayId: 1.5 }] },
    { countedFinished: [] },
  ] satisfies WorkflowStartReport[],
  WorkflowPauseReport: [
    { paused: 1.5, notLive: 1.5, failed: [{ projectId: 'text 6', taskId: 'text 7', displayId: 1.5 }] },
    { paused: 0, notLive: 0, failed: [] },
  ] satisfies WorkflowPauseReport[],
  WorkflowResumeReport: [
    { resumed: 1.5, started: 1.5, alreadyRunning: 1.5, failed: [{ projectId: 'text 8', taskId: 'text 9', displayId: 1.5 }] },
    { resumed: 0, started: 0, alreadyRunning: 0, failed: [] },
  ] satisfies WorkflowResumeReport[],
  WorkflowDeleteOptions: [
    { deleteNeverStarted: true },
    {  },
  ] satisfies WorkflowDeleteOptions[],
  WorkflowDeleteFailure: [
    { projectId: 'text 0', taskId: 'text 1', displayId: 1.5, reason: 'text 2' },
    { projectId: 'text 3', taskId: 'text 4', displayId: 0, reason: 'text 5' },
  ] satisfies WorkflowDeleteFailure[],
  WorkflowDeleteReport: [
    { deleted: 1.5, failed: [{ projectId: 'text 6', taskId: 'text 7', displayId: 1.5, reason: 'text 8' }] },
    { deleted: 0, failed: [] },
  ] satisfies WorkflowDeleteReport[],
  WorkflowRouteStep: [
    { swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2', state: 'skipped', finishedAt: 'text 3', wait: 'board', plan: { canApprove: true, agentName: 'text 4' } },
    { swimlaneId: 'text 5', name: 'text 6', color: null, icon: null, state: 'done', finishedAt: null, wait: null },
    { swimlaneId: 'text 5', name: 'text 6', color: null, icon: null, state: 'done', finishedAt: null, wait: null, plan: null },
  ] satisfies WorkflowRouteStep[],
  WorkflowStepWait: [
    'board',
    null,
  ] satisfies WorkflowStepWait[],
  WorkflowStepPlan: [
    { canApprove: true, agentName: 'text 7' },
    { canApprove: false, agentName: 'text 8' },
  ] satisfies WorkflowStepPlan[],
  WorkflowColumnEnd: [
    { swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2' },
    { swimlaneId: 'text 3', name: 'text 4', color: null, icon: null },
  ] satisfies WorkflowColumnEnd[],
  WorkflowBoardEnds: [
    { todo: { swimlaneId: 'text 5', name: 'text 6', color: 'text 7', icon: 'text 8' }, done: { swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2' } },
    { todo: null, done: null },
  ] satisfies WorkflowBoardEnds[],
  WorkflowJoinCandidateColumn: [
    { name: 'text 3', color: 'text 4', icon: 'text 5' },
    { name: 'text 6', color: null, icon: null },
  ] satisfies NonNullable<WorkflowJoinCandidate['column']>[],
  WorkflowJoinCandidate: [
    { projectId: 'text 7', taskId: 'text 8', displayId: 1.5, title: 'text 9', place: 'working', column: { name: 'text 0', color: 'text 1', icon: 'text 2' } },
    { projectId: 'text 3', taskId: 'text 4', displayId: 0, title: 'text 5', place: 'todo', column: { name: 'text 6', color: null, icon: null } },
  ] satisfies WorkflowJoinCandidate[],
  WorkflowViewTask: [
    { key: 'text 7', projectId: 'text 8', task: { id: 'text 9', display_id: 1.5, title: 'text 0', description: 'text 1', issue_links: [{ url: 'text 2', tracker: 'bitbucket', issue_id: 'text 3', display_id: 'text 4', repository: 'text 5', title: 'text 6' }], artifacts: [{ url: 'text 7', name: 'text 8', name_from: 'link', source: 'detected', added_at: 'text 9', account_id: 'text 0' }], swimlane_id: 'text 1', position: 1.5, agent: 'text 2', session_id: 'text 3', worktree_path: 'text 4', worktree_folder: 'text 5', worktree_skip_reason: 'worktree-missing', branch_name: 'text 6', pr_number: 1.5, pr_url: 'text 7', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 8', pr_head_branch: 'text 9', pr_head_repository: 'text 0', pr_maintainer_can_push: true, pr_head_local_sha: 'text 1', head_sha: 'text 2', pushed_branch: 'text 3', external_id: 'text 4', external_source: 'text 5', external_url: 'text 6', base_branch: 'text 7', resolved_base_branch: 'text 8', use_worktree: 1.5, labels: ['text 9'], priority: 1.5, model_override: 'text 0', effort_override: 'text 1', agent_override: 'text 2', permission_mode: 'auto', auto_command: 'text 3', profile_id: 'text 4', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 5', workflow_project_id: 'text 6', route_start_swimlane_id: 'text 7', route_last_swimlane_id: 'text 8', skipped_swimlane_ids: ['text 9'], wait_swimlane_ids: ['text 0'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 1', auto_command_error: 'text 2', auto_command_at: 'text 3', detail_view_state: 'text 4', archived_at: 'text 5', created_at: 'text 6', updated_at: 'text 7', local_artifacts: [{ id: 'text 8', name: 'text 9', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 0', published: { url: 'text 1', version: 1.5, form: 'canvas', files: [], accountId: 'text 2', publishedAt: 'text 3' }, createdAt: 'text 4', updatedAt: 'text 5' }], external_repository: 'text 6' }, planned: { key: 'text 2', title: 'text 3', description: 'text 4', project_id: 'text 5', existing_task_id: 'text 6', route_start_swimlane_id: 'text 7', route_last_swimlane_id: 'text 8', skipped_swimlane_ids: ['text 9'], wait_swimlane_ids: ['text 0'], labels: ['text 1'], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 7', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 8', agent_override: 'text 9', model_override: 'text 0', effort_override: 'text 1', permission_mode: 'auto' }, title: 'text 2', displayId: 1.5, place: 'done', swimlaneId: 'text 3', steps: [{ swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7', state: 'skipped', finishedAt: 'text 8', wait: 'board', plan: { canApprove: true, agentName: 'text 9' } }], canvasX: 1.5, canvasY: 1.5, unnamedBlockerCount: 1.5, stallReason: 'text 0', planApproval: { set: 'manual', value: 'manual', columnValue: 'manual', canApprove: true, column: { name: 'text 1', boardName: 'text 2' }, agentName: 'text 3', waitingAgentName: 'text 4', passed: true } },
    { key: 'text 5', projectId: 'text 6', task: null, planned: null, title: 'text 7', displayId: null, place: 'planned', swimlaneId: null, steps: [], canvasX: null, canvasY: null, unnamedBlockerCount: 0, stallReason: null, planApproval: null },
  ] satisfies WorkflowViewTask[],
  TaskPlanApprovalColumn: [
    { name: 'text 8', boardName: 'text 9' },
    { name: 'text 0', boardName: 'text 1' },
  ] satisfies NonNullable<TaskPlanApproval['column']>[],
  TaskPlanApproval: [
    { set: 'manual', value: 'manual', columnValue: 'manual', canApprove: true, column: { name: 'text 2', boardName: 'text 3' }, agentName: 'text 4', waitingAgentName: 'text 5', passed: true },
    { set: null, value: 'automatic', columnValue: 'automatic', canApprove: false, column: { name: 'text 6', boardName: 'text 7' }, agentName: null, waitingAgentName: null, passed: false },
  ] satisfies TaskPlanApproval[],
  WorkflowViewLink: [
    { blockerKey: 'text 8', blockedKey: 'text 9' },
    { blockerKey: 'text 0', blockedKey: 'text 1' },
  ] satisfies WorkflowViewLink[],
  WorkflowStartedWaiter: [
    { projectId: 'text 2', taskId: 'text 3', displayId: 1.5 },
    { projectId: 'text 4', taskId: 'text 5', displayId: 0 },
  ] satisfies WorkflowStartedWaiter[],
  WorkflowDetail: [
    { workflow: { id: 'text 6', title: 'text 7', brief: 'text 8', source_task_id: 'text 9', state: 'done', draft: { tasks: [{ key: 'text 5', title: 'text 6', description: 'text 7', project_id: 'text 8', existing_task_id: 'text 9', route_start_swimlane_id: 'text 0', route_last_swimlane_id: 'text 1', skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 0', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 1', agent_override: 'text 2', model_override: 'text 3', effort_override: 'text 4', permission_mode: 'auto' }], links: [{ blocker: 'text 2', blocked: 'text 3' }] }, color_slot: 1.5, revision: 1.5, created_at: 'text 4', started_at: 'text 5', finished_at: 'text 6', paused_at: 'text 7', reopened_tasks: [{ taskId: 'text 8', reopenedAt: 'text 9' }], agent_name: 'text 0', agent_session_id: 'text 1', agent_cwd: 'text 2', agent_cli_target: 'text 3', agent_read_project_ids: ['text 4'], plan_approval: 'manual' }, homeProjectId: 'text 5', tasks: [{ key: 'text 6', projectId: 'text 7', task: { id: 'text 8', display_id: 1.5, title: 'text 9', description: 'text 0', issue_links: [{ url: 'text 1', tracker: 'bitbucket', issue_id: 'text 2', display_id: 'text 3', repository: 'text 4', title: 'text 5' }], artifacts: [{ url: 'text 6', name: 'text 7', name_from: 'link', source: 'detected', added_at: 'text 8', account_id: 'text 9' }], swimlane_id: 'text 0', position: 1.5, agent: 'text 1', session_id: 'text 2', worktree_path: 'text 3', worktree_folder: 'text 4', worktree_skip_reason: 'worktree-missing', branch_name: 'text 5', pr_number: 1.5, pr_url: 'text 6', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 7', pr_head_branch: 'text 8', pr_head_repository: 'text 9', pr_maintainer_can_push: true, pr_head_local_sha: 'text 0', head_sha: 'text 1', pushed_branch: 'text 2', external_id: 'text 3', external_source: 'text 4', external_url: 'text 5', base_branch: 'text 6', resolved_base_branch: 'text 7', use_worktree: 1.5, labels: ['text 8'], priority: 1.5, model_override: 'text 9', effort_override: 'text 0', agent_override: 'text 1', permission_mode: 'auto', auto_command: 'text 2', profile_id: 'text 3', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 4', workflow_project_id: 'text 5', route_start_swimlane_id: 'text 6', route_last_swimlane_id: 'text 7', skipped_swimlane_ids: ['text 8'], wait_swimlane_ids: ['text 9'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 0', auto_command_error: 'text 1', auto_command_at: 'text 2', detail_view_state: 'text 3', archived_at: 'text 4', created_at: 'text 5', updated_at: 'text 6', local_artifacts: [{ id: 'text 7', name: 'text 8', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 9', published: { url: 'text 0', version: 0, publishedAt: 'text 1' }, createdAt: 'text 2', updatedAt: 'text 3' }], external_repository: 'text 4' }, planned: { key: 'text 0', title: 'text 1', description: 'text 2', project_id: 'text 3', existing_task_id: 'text 4', route_start_swimlane_id: 'text 5', route_last_swimlane_id: 'text 6', skipped_swimlane_ids: ['text 7'], wait_swimlane_ids: ['text 8'], labels: ['text 9'], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 5', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 6', agent_override: 'text 7', model_override: 'text 8', effort_override: 'text 9', permission_mode: 'auto' }, title: 'text 0', displayId: 1.5, place: 'done', swimlaneId: 'text 1', steps: [{ swimlaneId: 'text 2', name: 'text 3', color: 'text 4', icon: 'text 5', state: 'skipped', finishedAt: 'text 6', wait: 'board', plan: { canApprove: true, agentName: 'text 7' } }], canvasX: 1.5, canvasY: 1.5, unnamedBlockerCount: 1.5, stallReason: 'text 8', planApproval: { set: 'manual', value: 'manual', columnValue: 'manual', canApprove: true, column: { name: 'text 9', boardName: 'text 0' }, agentName: 'text 1', waitingAgentName: 'text 2', passed: true } }], links: [{ blockerKey: 'text 3', blockedKey: 'text 4' }], projectNames: { b: 'text 5', a: 'text 6' }, boardEnds: { b: { todo: { swimlaneId: 'text 7', name: 'text 8', color: 'text 9', icon: 'text 0' }, done: { swimlaneId: 'text 1', name: 'text 2', color: 'text 3', icon: 'text 4' } }, a: { todo: { swimlaneId: 'text 5', name: 'text 6', color: 'text 7', icon: 'text 8' }, done: { swimlaneId: 'text 9', name: 'text 0', color: 'text 1', icon: 'text 2' } } }, startedWaiters: [{ projectId: 'text 3', taskId: 'text 4', displayId: 1.5 }] },
    { workflow: { id: 'text 5', title: 'text 6', brief: null, source_task_id: null, state: 'draft', draft: null, color_slot: 0, revision: 0, created_at: 'text 7', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null }, homeProjectId: 'text 8', tasks: [], links: [], projectNames: {}, boardEnds: {}, startedWaiters: [] },
  ] satisfies WorkflowDetail[],
  WorkflowAgentStatus: [
    { session: { id: 'text 9', taskId: 'text 0', projectId: 'text 1', pid: 1.5, status: 'suspended', shell: 'text 2', cwd: 'text 3', startedAt: 'text 4', exitCode: 1.5, resuming: true, transient: true, workflowId: 'text 5', shellFor: { kind: 'command-terminal', slot: 'text 6' }, designAgentFor: 'text 7', commandTerminalSlot: 'text 8', commandTerminalBranch: 'text 9', commandTerminalLabel: 'text 0', commandTerminalNamedByUser: true, commandTerminalRespawn: true, hasUserInput: true, startStalled: true, designAgentName: 'text 1', designAgentTurnStartedAt: 'text 2', designAgentLastTurnMs: 1.5, permissionMode: 'auto', startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory', isolatedSwimlaneId: 'text 3', agentSessionId: 'text 4', accountId: 'text 5' }, unavailable: 'text 6', setupNeeded: true, startsOnRequest: true },
    { session: null, unavailable: null, setupNeeded: false, startsOnRequest: false },
  ] satisfies WorkflowAgentStatus[],
  WorkflowSummary: [
    { workflow: { id: 'text 7', title: 'text 8', brief: 'text 9', source_task_id: 'text 0', state: 'done', draft: { tasks: [{ key: 'text 6', title: 'text 7', description: 'text 8', project_id: 'text 9', existing_task_id: 'text 0', route_start_swimlane_id: 'text 1', route_last_swimlane_id: 'text 2', skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 1', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 2', agent_override: 'text 3', model_override: 'text 4', effort_override: 'text 5', permission_mode: 'auto' }], links: [{ blocker: 'text 3', blocked: 'text 4' }] }, color_slot: 1.5, revision: 1.5, created_at: 'text 5', started_at: 'text 6', finished_at: 'text 7', paused_at: 'text 8', reopened_tasks: [{ taskId: 'text 9', reopenedAt: 'text 0' }], agent_name: 'text 1', agent_session_id: 'text 2', agent_cwd: 'text 3', agent_cli_target: 'text 4', agent_read_project_ids: ['text 5'], plan_approval: 'manual' }, taskCount: 1.5, doneCount: 1.5, inProgressCount: 1.5, queuedCount: 1.5, blockedCount: 1.5, neverStartedCount: 1.5, boardTasks: { b: { displayId: 1.5, waitingFor: ['text 6'], hasLinks: true, stallReason: 'text 7' }, a: { displayId: 1.5, waitingFor: ['text 8'], hasLinks: true, stallReason: 'text 9' } }, agent: { state: 'paused', lastReplyAt: 'text 0', startedOverSessionId: 'text 1' }, stalledTasks: [{ taskId: 'text 2', displayId: 1.5, reason: 'text 3' }], hiddenBoards: ['text 4'], pausedTasks: [{ taskId: 'text 5', displayId: 1.5, columnName: 'text 6', suspendedBy: 'auto', pausedAt: 'text 7' }] },
    { workflow: { id: 'text 8', title: 'text 9', brief: null, source_task_id: null, state: 'draft', draft: null, color_slot: 0, revision: 0, created_at: 'text 0', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null }, taskCount: 0, doneCount: 0, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks: {}, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [] },
  ] satisfies WorkflowSummary[],
  WorkflowPausedTask: [
    { taskId: 'text 1', displayId: 1.5, columnName: 'text 2', suspendedBy: 'auto', pausedAt: 'text 3' },
    { taskId: 'text 4', displayId: 0, columnName: 'text 5', suspendedBy: 'user', pausedAt: null },
  ] satisfies WorkflowPausedTask[],
  ProjectPausedTask: [
    { taskId: 'text 6', displayId: 1.5, title: 'text 7', columnName: 'text 8', suspendedBy: 'low_memory' },
    { taskId: 'text 9', displayId: 0, title: 'text 0', columnName: 'text 1', suspendedBy: null },
  ] satisfies ProjectPausedTask[],
  PausedTasksByProject: [
    { b: [{ taskId: 'text 2', displayId: 1.5, title: 'text 3', columnName: 'text 4', suspendedBy: 'low_memory' }], a: [{ taskId: 'text 5', displayId: 1.5, title: 'text 6', columnName: 'text 7', suspendedBy: 'low_memory' }] },
    {},
  ] satisfies PausedTasksByProject[],
  WorkflowListEntry: [
    { homeProjectId: 'text 8', projectIds: ['text 9'], summary: { workflow: { id: 'text 0', title: 'text 1', brief: 'text 2', source_task_id: 'text 3', state: 'done', draft: { tasks: [{ key: 'text 9', title: 'text 0', description: 'text 1', project_id: 'text 2', existing_task_id: 'text 3', route_start_swimlane_id: 'text 4', route_last_swimlane_id: 'text 5', skipped_swimlane_ids: [], wait_swimlane_ids: [], labels: [], priority: 1.5, canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', base_branch: 'text 4', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 5', agent_override: 'text 6', model_override: 'text 7', effort_override: 'text 8', permission_mode: 'auto' }], links: [{ blocker: 'text 6', blocked: 'text 7' }] }, color_slot: 1.5, revision: 1.5, created_at: 'text 8', started_at: 'text 9', finished_at: 'text 0', paused_at: 'text 1', reopened_tasks: [{ taskId: 'text 2', reopenedAt: 'text 3' }], agent_name: 'text 4', agent_session_id: 'text 5', agent_cwd: 'text 6', agent_cli_target: 'text 7', agent_read_project_ids: ['text 8'], plan_approval: 'manual' }, taskCount: 1.5, doneCount: 1.5, inProgressCount: 1.5, queuedCount: 1.5, blockedCount: 1.5, neverStartedCount: 1.5, boardTasks: { b: { displayId: 1.5, waitingFor: ['text 9'], hasLinks: true, stallReason: 'text 0' }, a: { displayId: 1.5, waitingFor: ['text 1'], hasLinks: true, stallReason: 'text 2' } }, agent: { state: 'paused', lastReplyAt: 'text 3', startedOverSessionId: 'text 4' }, stalledTasks: [{ taskId: 'text 5', displayId: 1.5, reason: 'text 6' }], hiddenBoards: ['text 7'], pausedTasks: [{ taskId: 'text 8', displayId: 1.5, columnName: 'text 9', suspendedBy: 'auto', pausedAt: 'text 0' }] } },
    { homeProjectId: 'text 1', projectIds: [], summary: { workflow: { id: 'text 2', title: 'text 3', brief: null, source_task_id: null, state: 'draft', draft: null, color_slot: 0, revision: 0, created_at: 'text 4', started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null }, taskCount: 0, doneCount: 0, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0, boardTasks: {}, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [] } },
  ] satisfies WorkflowListEntry[],
  WorkflowStalledTask: [
    { taskId: 'text 5', displayId: 1.5, reason: 'text 6' },
    { taskId: 'text 7', displayId: 0, reason: 'text 8' },
  ] satisfies WorkflowStalledTask[],
  WorkflowAgentSummary: [
    { state: 'paused', lastReplyAt: 'text 9', startedOverSessionId: 'text 0' },
    { state: 'active', lastReplyAt: null, startedOverSessionId: null },
  ] satisfies WorkflowAgentSummary[],
  WorkflowBoardTask: [
    { displayId: 1.5, waitingFor: ['text 1'], hasLinks: true, stallReason: 'text 2' },
    { displayId: 0, waitingFor: [], hasLinks: false, stallReason: null },
  ] satisfies WorkflowBoardTask[],
  WorkflowTaskInput: [
    { base_branch: 'text 3', use_worktree: 1.5, run_mode: 'agent_override', profile_id: 'text 4', agent_override: 'text 5', model_override: 'text 6', effort_override: 'text 7', permission_mode: 'auto', title: 'text 8', description: 'text 9', labels: ['text 0'], priority: 1.5, projectId: 'text 1' },
    { title: 'text 2' },
    { base_branch: null, use_worktree: null, profile_id: null, agent_override: null, model_override: null, effort_override: null, permission_mode: null, title: 'text 2', projectId: null },
  ] satisfies WorkflowTaskInput[],
  WorkflowCanvasPosition: [
    { key: 'text 3', x: 1.5, y: 1.5 },
    { key: 'text 4', x: 0, y: 0 },
  ] satisfies WorkflowCanvasPosition[],
  WorkflowSupersession: [
    { sourceTaskId: 'text 5', workflowId: 'text 6', title: 'text 7', colorSlot: 1.5 },
    { sourceTaskId: 'text 8', workflowId: 'text 9', title: 'text 0', colorSlot: 0 },
  ] satisfies WorkflowSupersession[],
  WorkflowChangedEvent: [
    { projectId: 'text 1', workflowId: 'text 2' },
    { projectId: 'text 3', workflowId: 'text 4' },
  ] satisfies WorkflowChangedEvent[],
  WorkflowCompletedEvent: [
    { workflowId: 'text 5', title: 'text 6', taskCount: 1.5, projectId: 'text 7' },
    { workflowId: 'text 8', title: 'text 9', taskCount: 0, projectId: 'text 0' },
  ] satisfies WorkflowCompletedEvent[],
  WorkflowStalledEvent: [
    { workflowId: 'text 1', projectId: 'text 2', taskId: 'text 3', taskTitle: 'text 4', reason: 'text 5' },
    { workflowId: 'text 6', projectId: 'text 7', taskId: 'text 8', taskTitle: 'text 9', reason: 'text 0' },
  ] satisfies WorkflowStalledEvent[],
};

export const values = {
  WorkflowState: Object.keys({ draft: true, running: true, paused: true, done: true } satisfies Record<WorkflowState, true>),
  WorkflowReopenNoticeEventKind: Object.keys({ paused: true, resumed: true } satisfies Record<NonNullable<WorkflowReopenNoticeEvent['kind']>, true>),
  WorkflowRouteStepState: Object.keys({ done: true, current: true, ahead: true, skipped: true } satisfies Record<NonNullable<WorkflowRouteStep['state']>, true>),
  WorkflowStepWaitValue: Object.keys({ asked: true, board: true } satisfies Record<NonNullable<WorkflowStepWait>, true>),
  WorkflowTaskPlace: Object.keys({ planned: true, todo: true, working: true, done: true } satisfies Record<WorkflowTaskPlace, true>),
  WorkflowJoinCandidatePlace: Object.keys({ todo: true, working: true } satisfies Record<NonNullable<WorkflowJoinCandidate['place']>, true>),
  WorkflowPausedTaskSuspendedBy: Object.keys({ user: true, auto: true } satisfies Record<NonNullable<WorkflowPausedTask['suspendedBy']>, true>),
  WorkflowAgentSummaryState: Object.keys({ active: true, idle: true, paused: true } satisfies Record<NonNullable<WorkflowAgentSummary['state']>, true>),
};
