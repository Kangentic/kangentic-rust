import type { IssueTracker } from '../../../../../src/shared/issue-links/issue-reference';
import type { ArchivedTasksPreview, BoardArchivedPreview, IssueLinkRefusal, ResolveIssueLinkResult, Task, TaskAttachment, TaskBulkDeleteFailure, TaskBulkDeleteProgress, TaskBulkDeleteResult, TaskCreateInput, TaskDetailViewState, TaskIssueLink, TaskIssueLinkChanges, TaskLink, TaskMoveInput, TaskMoveProvenance, TaskMoveRecord, TaskMoveRecordOrigin, TaskResolvePrResult, TaskRunMode, TaskSetRuntimeOverrideInput, TaskSetRuntimeOverrideResult, TaskSwitchBranchInput, TaskUnarchiveInput, TaskUpdateFromBaseInput, TaskUpdateFromBaseResult, TaskUpdateInput, TaskWorkflowMembership, WorktreeSkipReason } from '../../../../../src/shared/types';

export const samples = {
  TaskIssueLink: [
    { url: 'text 8', tracker: 'bitbucket', issue_id: 'text 9', display_id: 'text 0', repository: 'text 1', title: 'text 2' },
    { url: 'text 3', tracker: 'github', issue_id: 'text 4', display_id: 'text 5', repository: null, title: null },
  ] satisfies TaskIssueLink[],
  TaskIssueLinkChanges: [
    { add: [{ url: 'text 6', tracker: 'bitbucket', issue_id: 'text 7', display_id: 'text 8', repository: 'text 9', title: 'text 0' }], remove: ['text 1'] },
    {  },
  ] satisfies TaskIssueLinkChanges[],
  Task: [
    { id: 'text 2', display_id: 1.5, title: 'text 3', description: 'text 4', issue_links: [{ url: 'text 5', tracker: 'bitbucket', issue_id: 'text 6', display_id: 'text 7', repository: 'text 8', title: 'text 9' }], artifacts: [{ url: 'text 0', name: 'text 1', name_from: 'link', source: 'detected', added_at: 'text 2', account_id: 'text 3' }], swimlane_id: 'text 4', position: 1.5, agent: 'text 5', session_id: 'text 6', worktree_path: 'text 7', worktree_folder: 'text 8', worktree_skip_reason: 'worktree-missing', branch_name: 'text 9', pr_number: 1.5, pr_url: 'text 0', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 1', pr_head_branch: 'text 2', pr_head_repository: 'text 3', pr_maintainer_can_push: true, pr_head_local_sha: 'text 4', head_sha: 'text 5', pushed_branch: 'text 6', external_id: 'text 7', external_source: 'text 8', external_url: 'text 9', base_branch: 'text 0', resolved_base_branch: 'text 1', use_worktree: 1.5, labels: ['text 2'], priority: 1.5, model_override: 'text 3', effort_override: 'text 4', agent_override: 'text 5', permission_mode: 'auto', auto_command: 'text 6', profile_id: 'text 7', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 8', workflow_project_id: 'text 9', route_start_swimlane_id: 'text 0', route_last_swimlane_id: 'text 1', skipped_swimlane_ids: ['text 2'], wait_swimlane_ids: ['text 3'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 4', auto_command_error: 'text 5', auto_command_at: 'text 6', detail_view_state: 'text 7', archived_at: 'text 8', created_at: 'text 9', updated_at: 'text 0', local_artifacts: [{ id: 'text 1', name: 'text 2', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 3', published: { url: 'text 4', version: 1.5, form: 'canvas', files: ['text 5'], accountId: 'text 6', publishedAt: 'text 7' }, createdAt: 'text 8', updatedAt: 'text 9' }], external_repository: 'text 0' },
    { id: 'text 1', display_id: 0, title: 'text 2', description: 'text 3', issue_links: [], artifacts: [], swimlane_id: 'text 4', position: 0, agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: 'text 5', updated_at: 'text 6' },
    { id: 'text 1', display_id: 0, title: 'text 2', description: 'text 3', issue_links: [], artifacts: [], swimlane_id: 'text 4', position: 0, agent: null, session_id: null, worktree_path: null, worktree_folder: null, worktree_skip_reason: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, external_id: null, external_source: null, external_url: null, base_branch: null, resolved_base_branch: null, use_worktree: null, labels: [], priority: 0, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null, run_mode: 'column_settings', automations_disabled: false, workflow_id: null, workflow_project_id: null, route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null, attachment_count: 0, auto_command_state: null, auto_command_text: null, auto_command_error: null, auto_command_at: null, detail_view_state: null, archived_at: null, created_at: 'text 5', updated_at: 'text 6', external_repository: null },
  ] satisfies Task[],
  TaskDetailViewState: [
    { dividerRatio: 1.5, changesOpen: true, browserOpen: true, artifactsOpen: true, artifactsSelected: 'text 7', artifactsPlace: { artifactId: 'text 8', x: 1.5, y: 1.5, zoom: 1.5, fit: 'view' }, artifactsNotes: { b: { any: [1, null] }, a: { any: [1, null] } }, artifactsTyped: { b: { any: [1, null] }, a: { any: [1, null] } }, changesSelectedCommit: 'text 1', changesHistoryHeight: 1.5, changesViewMode: 'expanded', changesSelectedFile: 'text 9', changesSelectedGroup: 'changes', changesViewedFiles: ['text 0'], changesScope: 'branch', changesFileTreeWidth: 1.5 },
    {  },
  ] satisfies TaskDetailViewState[],
  TaskAttachment: [
    { id: 'text 2', task_id: 'text 3', filename: 'text 4', file_path: 'text 5', media_type: 'text 6', size_bytes: 1.5, created_at: 'text 7' },
    { id: 'text 8', task_id: 'text 9', filename: 'text 0', file_path: 'text 1', media_type: 'text 2', size_bytes: 0, created_at: 'text 3' },
  ] satisfies TaskAttachment[],
  TaskCreateInputPendingAttachment: [
    { filename: 'text 6', data: 'text 7', media_type: 'text 8' },
    { filename: 'text 9', data: 'text 0', media_type: 'text 1' },
  ] satisfies NonNullable<TaskCreateInput['pendingAttachments']>[number][],
  TaskCreateInput: [
    { title: 'text 2', description: 'text 3', swimlane_id: 'text 4', labels: ['text 5'], priority: 1.5, externalId: 'text 6', externalSource: 'text 7', externalRepository: 'text 8', externalUrl: 'text 9', issueLinks: [{ url: 'text 0', tracker: 'bitbucket', issue_id: 'text 1', display_id: 'text 2', repository: 'text 3', title: 'text 4' }], baseBranch: 'text 5', useWorktree: true, customBranchName: 'text 6', model_override: 'text 7', effort_override: 'text 8', agent_override: 'text 9', permission_mode: 'auto', auto_command: 'text 0', profile_id: 'text 1', run_mode: 'agent_override', automations_disabled: true, pendingAttachments: [{ filename: 'text 2', data: 'text 3', media_type: 'text 4' }], artifacts: [{ url: 'text 5', name: 'text 6', nameFrom: 'link', accountId: 'text 7' }], artifactSource: 'detected', dismissedArtifacts: ['text 8'], createdAt: 'text 9', workflow: { workflow_id: 'text 0', workflow_project_id: 'text 1', route_start_swimlane_id: 'text 2', route_last_swimlane_id: 'text 3', skipped_swimlane_ids: ['text 4'], wait_swimlane_ids: ['text 5'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual' } },
    { title: 'text 6', description: 'text 7', swimlane_id: 'text 8' },
    { title: 'text 6', description: 'text 7', swimlane_id: 'text 8', useWorktree: null, model_override: null, effort_override: null, agent_override: null, permission_mode: null, auto_command: null, profile_id: null },
  ] satisfies TaskCreateInput[],
  TaskWorkflowMembership: [
    { workflow_id: 'text 9', workflow_project_id: 'text 0', route_start_swimlane_id: 'text 1', route_last_swimlane_id: 'text 2', skipped_swimlane_ids: ['text 3'], wait_swimlane_ids: ['text 4'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual' },
    { workflow_id: 'text 5', workflow_project_id: 'text 6', route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], wait_swimlane_ids: [], canvas_x: null, canvas_y: null, plan_approval: null },
  ] satisfies TaskWorkflowMembership[],
  TaskUpdateInput: [
    { id: 'text 7', agent_override: 'text 8', model_override: 'text 9', effort_override: 'text 0', permission_mode: 'auto', title: 'text 1', description: 'text 2', swimlane_id: 'text 3', position: 1.5, agent: 'text 4', session_id: 'text 5', worktree_path: 'text 6', branch_name: 'text 7', pr_number: 1.5, pr_url: 'text 8', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 9', pr_head_branch: 'text 0', pr_head_repository: 'text 1', pr_maintainer_can_push: true, pr_head_local_sha: 'text 2', head_sha: 'text 3', pushed_branch: 'text 4', base_branch: 'text 5', resolved_base_branch: 'text 6', use_worktree: 1.5, labels: ['text 7'], priority: 1.5, profile_id: 'text 8', run_mode: 'agent_override', automations_disabled: true, artifactChanges: { add: [{ url: 'text 9', name: 'text 0', nameFrom: 'link', accountId: 'text 1' }], source: 'detected', remove: ['text 2'], rename: [{ url: 'text 3', name: 'text 4' }] }, issueLinkChanges: { add: [{ url: 'text 5', tracker: 'bitbucket', issue_id: 'text 6', display_id: 'text 7', repository: 'text 8', title: 'text 9' }], remove: ['text 0'] } },
    { id: 'text 1' },
    { id: 'text 1', agent_override: null, model_override: null, effort_override: null, permission_mode: null, agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, pr_merge_readiness: null, pr_head_sha: null, pr_head_branch: null, pr_head_repository: null, pr_maintainer_can_push: null, pr_head_local_sha: null, head_sha: null, pushed_branch: null, base_branch: null, resolved_base_branch: null, use_worktree: null, profile_id: null },
  ] satisfies TaskUpdateInput[],
  ResolveIssueLinkResult: [
    { ok: true, link: { url: 'text 2', tracker: 'bitbucket', issue_id: 'text 3', display_id: 'text 4', repository: 'text 5', title: 'text 6' } },
    { ok: true, link: { url: 'text 7', tracker: 'github', issue_id: 'text 8', display_id: 'text 9', repository: null, title: null } },
    { ok: false, refusal: 'not-found', message: 'text 0' },
    { ok: false, refusal: 'empty', message: 'text 1' },
  ] satisfies ResolveIssueLinkResult[],
  TaskResolvePrResult: [
    { task: { id: 'text 2', display_id: 1.5, title: 'text 3', description: 'text 4', issue_links: [{ url: 'text 5', tracker: 'bitbucket', issue_id: 'text 6', display_id: 'text 7', repository: 'text 8', title: 'text 9' }], artifacts: [{ url: 'text 0', name: 'text 1', name_from: 'link', source: 'detected', added_at: 'text 2', account_id: 'text 3' }], swimlane_id: 'text 4', position: 1.5, agent: 'text 5', session_id: 'text 6', worktree_path: 'text 7', worktree_folder: 'text 8', worktree_skip_reason: 'worktree-missing', branch_name: 'text 9', pr_number: 1.5, pr_url: 'text 0', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 1', pr_head_branch: 'text 2', pr_head_repository: 'text 3', pr_maintainer_can_push: true, pr_head_local_sha: 'text 4', head_sha: 'text 5', pushed_branch: 'text 6', external_id: 'text 7', external_source: 'text 8', external_url: 'text 9', base_branch: 'text 0', resolved_base_branch: 'text 1', use_worktree: 1.5, labels: ['text 2'], priority: 1.5, model_override: 'text 3', effort_override: 'text 4', agent_override: 'text 5', permission_mode: 'auto', auto_command: 'text 6', profile_id: 'text 7', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 8', workflow_project_id: 'text 9', route_start_swimlane_id: 'text 0', route_last_swimlane_id: 'text 1', skipped_swimlane_ids: ['text 2'], wait_swimlane_ids: ['text 3'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 4', auto_command_error: 'text 5', auto_command_at: 'text 6', detail_view_state: 'text 7', archived_at: 'text 8', created_at: 'text 9', updated_at: 'text 0', local_artifacts: [{ id: 'text 1', name: 'text 2', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 3', published: { url: 'text 4', version: 1.5, form: 'canvas', files: [], accountId: 'text 5', publishedAt: 'text 6' }, createdAt: 'text 7', updatedAt: 'text 8' }], external_repository: 'text 9' }, linked: true, reason: 'transient-error', message: 'text 0' },
    { task: null, linked: false, reason: 'linked' },
  ] satisfies TaskResolvePrResult[],
  TaskSetRuntimeOverrideInput: [
    { taskId: 'text 1', model: 'text 2', effort: 'text 3' },
    { taskId: 'text 4' },
    { taskId: 'text 4', model: null, effort: null },
  ] satisfies TaskSetRuntimeOverrideInput[],
  TaskSetRuntimeOverrideResult: [
    { ok: true, mode: 'persisted' },
    { ok: true, mode: 'restart' },
    { ok: false, reason: 'text 5' },
    { ok: false, reason: 'text 6' },
  ] satisfies TaskSetRuntimeOverrideResult[],
  TaskSwitchBranchInput: [
    { taskId: 'text 7', newBaseBranch: 'text 8', enableWorktree: true },
    { taskId: 'text 9', newBaseBranch: 'text 0' },
  ] satisfies TaskSwitchBranchInput[],
  TaskUpdateFromBaseInput: [
    { taskId: 'text 1' },
    { taskId: 'text 2' },
  ] satisfies TaskUpdateFromBaseInput[],
  TaskUpdateFromBaseResult: [
    { status: 'fixed-base', baseBranch: 'text 3', baseKind: 'commit' },
    { status: 'fixed-base', baseBranch: 'text 4', baseKind: 'tag' },
    { status: 'updated', baseBranch: 'text 5', commitCount: 1.5 },
    { status: 'updated', baseBranch: 'text 6', commitCount: 0 },
    { status: 'already-up-to-date', baseBranch: 'text 7' },
    { status: 'already-up-to-date', baseBranch: 'text 8' },
    { status: 'cannot-ff', baseBranch: 'text 9', ahead: 1.5, behind: 1.5 },
    { status: 'cannot-ff', baseBranch: 'text 0', ahead: 0, behind: 0 },
    { status: 'dirty-tree', baseBranch: 'text 1' },
    { status: 'dirty-tree', baseBranch: 'text 2' },
    { status: 'fetch-failed', baseBranch: 'text 3', reason: 'text 4' },
    { status: 'fetch-failed', baseBranch: 'text 5', reason: 'text 6' },
    { status: 'no-remote', baseBranch: 'text 7' },
    { status: 'no-remote', baseBranch: 'text 8' },
  ] satisfies TaskUpdateFromBaseResult[],
  TaskMoveInput: [
    { taskId: 'text 9', targetSwimlaneId: 'text 0', targetPosition: 1.5 },
    { taskId: 'text 1', targetSwimlaneId: 'text 2' },
  ] satisfies TaskMoveInput[],
  TaskMoveProvenance: [
    { origin: 'create', reason: 'text 3', ownerRequested: true },
    { origin: 'renderer' },
    { origin: 'renderer', reason: null },
  ] satisfies TaskMoveProvenance[],
  TaskLink: [
    { id: 'text 4', workflow_id: 'text 5', blocker_project_id: 'text 6', blocker_task_id: 'text 7', blocked_project_id: 'text 8', blocked_task_id: 'text 9', created_at: 'text 0' },
    { id: 'text 1', workflow_id: 'text 2', blocker_project_id: 'text 3', blocker_task_id: 'text 4', blocked_project_id: 'text 5', blocked_task_id: 'text 6', created_at: 'text 7' },
  ] satisfies TaskLink[],
  TaskMoveRecord: [
    { id: 'text 8', task_id: 'text 9', from_swimlane_id: 'text 0', to_swimlane_id: 'text 1', origin: 'create', reason: 'text 2', at: 'text 3' },
    { id: 'text 4', task_id: 'text 5', from_swimlane_id: null, to_swimlane_id: 'text 6', origin: 'renderer', reason: null, at: 'text 7' },
  ] satisfies TaskMoveRecord[],
  TaskUnarchiveInput: [
    { id: 'text 8', targetSwimlaneId: 'text 9', position: 1.5 },
    { id: 'text 0', targetSwimlaneId: 'text 1' },
  ] satisfies TaskUnarchiveInput[],
  ArchivedTasksPreview: [
    { totalCount: 1.5, tasks: [{ id: 'text 2', display_id: 1.5, title: 'text 3', description: 'text 4', issue_links: [{ url: 'text 5', tracker: 'bitbucket', issue_id: 'text 6', display_id: 'text 7', repository: 'text 8', title: 'text 9' }], artifacts: [{ url: 'text 0', name: 'text 1', name_from: 'link', source: 'detected', added_at: 'text 2', account_id: 'text 3' }], swimlane_id: 'text 4', position: 1.5, agent: 'text 5', session_id: 'text 6', worktree_path: 'text 7', worktree_folder: 'text 8', worktree_skip_reason: 'worktree-missing', branch_name: 'text 9', pr_number: 1.5, pr_url: 'text 0', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 1', pr_head_branch: 'text 2', pr_head_repository: 'text 3', pr_maintainer_can_push: true, pr_head_local_sha: 'text 4', head_sha: 'text 5', pushed_branch: 'text 6', external_id: 'text 7', external_source: 'text 8', external_url: 'text 9', base_branch: 'text 0', resolved_base_branch: 'text 1', use_worktree: 1.5, labels: ['text 2'], priority: 1.5, model_override: 'text 3', effort_override: 'text 4', agent_override: 'text 5', permission_mode: 'auto', auto_command: 'text 6', profile_id: 'text 7', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 8', workflow_project_id: 'text 9', route_start_swimlane_id: 'text 0', route_last_swimlane_id: 'text 1', skipped_swimlane_ids: ['text 2'], wait_swimlane_ids: ['text 3'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 4', auto_command_error: 'text 5', auto_command_at: 'text 6', detail_view_state: 'text 7', archived_at: 'text 8', created_at: 'text 9', updated_at: 'text 0', local_artifacts: [{ id: 'text 1', name: 'text 2', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 3', published: { url: 'text 4', version: 1.5, form: 'canvas', files: [], accountId: 'text 5', publishedAt: 'text 6' }, createdAt: 'text 7', updatedAt: 'text 8' }], external_repository: 'text 9' }] },
    { totalCount: 0, tasks: [] },
  ] satisfies ArchivedTasksPreview[],
  BoardArchivedPreview: [
    { totalCount: 1.5, tasks: [{ id: 'text 0', display_id: 1.5, title: 'text 1', description: 'text 2', issue_links: [{ url: 'text 3', tracker: 'bitbucket', issue_id: 'text 4', display_id: 'text 5', repository: 'text 6', title: 'text 7' }], artifacts: [{ url: 'text 8', name: 'text 9', name_from: 'link', source: 'detected', added_at: 'text 0', account_id: 'text 1' }], swimlane_id: 'text 2', position: 1.5, agent: 'text 3', session_id: 'text 4', worktree_path: 'text 5', worktree_folder: 'text 6', worktree_skip_reason: 'worktree-missing', branch_name: 'text 7', pr_number: 1.5, pr_url: 'text 8', pr_state: 'closed', pr_merge_readiness: 'unknown', pr_head_sha: 'text 9', pr_head_branch: 'text 0', pr_head_repository: 'text 1', pr_maintainer_can_push: true, pr_head_local_sha: 'text 2', head_sha: 'text 3', pushed_branch: 'text 4', external_id: 'text 5', external_source: 'text 6', external_url: 'text 7', base_branch: 'text 8', resolved_base_branch: 'text 9', use_worktree: 1.5, labels: ['text 0'], priority: 1.5, model_override: 'text 1', effort_override: 'text 2', agent_override: 'text 3', permission_mode: 'auto', auto_command: 'text 4', profile_id: 'text 5', run_mode: 'agent_override', automations_disabled: true, workflow_id: 'text 6', workflow_project_id: 'text 7', route_start_swimlane_id: 'text 8', route_last_swimlane_id: 'text 9', skipped_swimlane_ids: ['text 0'], wait_swimlane_ids: ['text 1'], canvas_x: 1.5, canvas_y: 1.5, plan_approval: 'manual', attachment_count: 1.5, auto_command_state: 'cancelled', auto_command_text: 'text 2', auto_command_error: 'text 3', auto_command_at: 'text 4', detail_view_state: 'text 5', archived_at: 'text 6', created_at: 'text 7', updated_at: 'text 8', local_artifacts: [{ id: 'text 9', name: 'text 0', kind: 'canvas', latestVersion: 1.5, originalKind: 'file', originalUrl: 'text 1', published: { url: 'text 2', version: 1.5, form: 'canvas', files: [], accountId: 'text 3', publishedAt: 'text 4' }, createdAt: 'text 5', updatedAt: 'text 6' }], external_repository: 'text 7' }], olderLabelCounts: [['text 8', 1.5]] },
    { totalCount: 0, tasks: [], olderLabelCounts: [] },
  ] satisfies BoardArchivedPreview[],
  TaskBulkDeleteFailure: [
    { id: 'text 9', error: 'text 0' },
    { id: 'text 1', error: 'text 2' },
  ] satisfies TaskBulkDeleteFailure[],
  TaskBulkDeleteResult: [
    { deleted: 1.5, failures: [{ id: 'text 3', error: 'text 4' }] },
    { deleted: 0, failures: [] },
  ] satisfies TaskBulkDeleteResult[],
  TaskBulkDeleteProgress: [
    { completed: 1.5, total: 1.5, failures: [{ id: 'text 5', error: 'text 6' }] },
    { completed: 0, total: 0, failures: [] },
  ] satisfies TaskBulkDeleteProgress[],
};

export const values = {
  TaskRunMode: Object.keys({ column_settings: true, agent_override: true } satisfies Record<TaskRunMode, true>),
  WorktreeSkipReason: Object.keys({ disabled: true, 'not-a-repo': true, 'nested-worktree': true, 'no-commits': true, 'remote-agent': true, 'worktree-missing': true } satisfies Record<WorktreeSkipReason, true>),
  TaskDetailViewStateChangesViewMode: Object.keys({ split: true, expanded: true } satisfies Record<NonNullable<TaskDetailViewState['changesViewMode']>, true>),
  IssueLinkRefusal: Object.keys({ empty: true, 'own-pull-request': true, 'not-an-issue': true, 'no-remote': true, 'not-found': true } satisfies Record<IssueLinkRefusal, true>),
  TaskSetRuntimeOverrideResultOkMode: Object.keys({ restart: true, persisted: true } satisfies Record<NonNullable<Extract<TaskSetRuntimeOverrideResult, { "ok": true }>['mode']>, true>),
  TaskUpdateFromBaseResultFixedBaseBaseKind: Object.keys({ tag: true, commit: true } satisfies Record<NonNullable<Extract<TaskUpdateFromBaseResult, { "status": 'fixed-base' }>['baseKind']>, true>),
  TaskMoveRecordOrigin: Object.keys({ renderer: true, agent: true, mobile: true, 'auto-move': true, workflow: true, automation: true, rollback: true, unarchive: true, create: true } satisfies Record<TaskMoveRecordOrigin, true>),
  IssueTracker: Object.keys({ github: true, azuredevops: true, jira: true, linear: true, gitlab: true, trello: true, bitbucket: true } satisfies Record<IssueTracker, true>),
};
