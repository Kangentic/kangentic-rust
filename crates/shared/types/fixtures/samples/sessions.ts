import type { ConversationExpiredNotice, HandoffRecord, HostFile, PerToolStat, PtyResizeOrigin, QueueColumnLine, QueueSnapshot, QueueTask, SentSessionMessage, SentSessionMessageAgent, SentSessionMessageStatus, Session, SessionDisplayState, SessionInjectSettingsInput, SessionInjectSettingsResult, SessionRecord, SessionRecordStatus, SessionResizeResult, SessionStatus, SessionSummary, ShellPaneOwner, SpawnRemote, SpawnTransientSessionInput, SpawnTransientSessionResult, SpawnWarningKind, StartBlockedReason, SuspendedBy } from '../../../../../src/shared/types';

export const samples = {
  ConversationExpiredNotice: [
    { projectId: 'text 8', taskId: 'text 9', taskTitle: 'text 0', lastActiveAt: 'text 1' },
    { projectId: 'text 2', taskId: 'text 3', taskTitle: 'text 4', lastActiveAt: null },
  ] satisfies ConversationExpiredNotice[],
  ShellPaneOwner: [
    { kind: 'task', taskId: 'text 5' },
    { kind: 'task', taskId: 'text 6' },
    { kind: 'command-terminal', slot: 'text 7' },
    { kind: 'command-terminal', slot: 'text 8' },
  ] satisfies ShellPaneOwner[],
  Session: [
    { id: 'text 9', taskId: 'text 0', projectId: 'text 1', pid: 1.5, status: 'suspended', shell: 'text 2', cwd: 'text 3', startedAt: 'text 4', exitCode: 1.5, resuming: true, transient: true, workflowId: 'text 5', shellFor: { kind: 'command-terminal', slot: 'text 6' }, designAgentFor: 'text 7', commandTerminalSlot: 'text 8', commandTerminalBranch: 'text 9', commandTerminalLabel: 'text 0', commandTerminalNamedByUser: true, commandTerminalRespawn: true, hasUserInput: true, startStalled: true, designAgentName: 'text 1', designAgentTurnStartedAt: 'text 2', designAgentLastTurnMs: 1.5, permissionMode: 'auto', startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory', isolatedSwimlaneId: 'text 3', agentSessionId: 'text 4', accountId: 'text 5' },
    { id: 'text 6', taskId: 'text 7', projectId: 'text 8', pid: null, status: 'running', shell: 'text 9', cwd: 'text 0', startedAt: 'text 1', exitCode: null, resuming: false, agentSessionId: null },
    { id: 'text 6', taskId: 'text 7', projectId: 'text 8', pid: null, status: 'running', shell: 'text 9', cwd: 'text 0', startedAt: 'text 1', exitCode: null, resuming: false, workflowId: null, shellFor: null, designAgentFor: null, commandTerminalSlot: null, commandTerminalBranch: null, commandTerminalLabel: null, designAgentName: null, permissionMode: null, startBlockedReason: null, suspendedBy: null, isolatedSwimlaneId: null, agentSessionId: null },
  ] satisfies Session[],
  SessionRecord: [
    { id: 'text 2', task_id: 'text 3', session_type: 'text 4', isolated_swimlane_id: 'text 5', start_head_sha: 'text 6', agent_session_id: 'text 7', command: 'text 8', cwd: 'text 9', permission_mode: 'text 0', prompt: 'text 1', status: 'orphaned', exit_code: 1.5, started_at: 'text 2', suspended_at: 'text 3', exited_at: 'text 4', suspended_by: 'low_memory', launch_failed_at: 'text 5', agent_never_ran_at: 'text 6', conversation_missing_at: 'text 7', prompt_owed_swimlane_id: 'text 8', owed_messages: 'text 9', queued_at: 'text 0', start_blocked_reason: 'host-terminal-live', total_cost_usd: 1.5, total_input_tokens: 1.5, total_output_tokens: 1.5, model_id: 'text 1', model_display_name: 'text 2', used_percentage: 1.5, applied_model: 'text 3', applied_effort: 'text 4', total_duration_ms: 1.5, tool_call_count: 1.5, lines_added: 1.5, lines_removed: 1.5, files_changed: 1.5, tool_breakdown: 'text 5', compaction_count: 1.5, last_pty_cols: 1.5, last_pty_rows: 1.5, result_tokens_read_at: 'text 6', transcript_path: 'text 7', cli_target: 'text 8', account_id: 'text 9', open_turn: 'text 0', carried_owner_turn: 'text 1' },
    { id: 'text 2', task_id: 'text 3', session_type: 'text 4', isolated_swimlane_id: null, start_head_sha: null, agent_session_id: null, command: 'text 5', cwd: 'text 6', permission_mode: null, prompt: null, status: 'running', exit_code: null, started_at: 'text 7', suspended_at: null, exited_at: null, suspended_by: null, launch_failed_at: null, agent_never_ran_at: null, conversation_missing_at: null, prompt_owed_swimlane_id: null, owed_messages: null, queued_at: null, start_blocked_reason: null, total_cost_usd: null, total_input_tokens: null, total_output_tokens: null, model_id: null, model_display_name: null, used_percentage: null, applied_model: null, applied_effort: null, total_duration_ms: null, tool_call_count: null, lines_added: null, lines_removed: null, files_changed: null, tool_breakdown: null, compaction_count: 0, last_pty_cols: null, last_pty_rows: null, result_tokens_read_at: null, transcript_path: null, cli_target: null },
    { id: 'text 2', task_id: 'text 3', session_type: 'text 4', isolated_swimlane_id: null, start_head_sha: null, agent_session_id: null, command: 'text 5', cwd: 'text 6', permission_mode: null, prompt: null, status: 'running', exit_code: null, started_at: 'text 7', suspended_at: null, exited_at: null, suspended_by: null, launch_failed_at: null, agent_never_ran_at: null, conversation_missing_at: null, prompt_owed_swimlane_id: null, owed_messages: null, queued_at: null, start_blocked_reason: null, total_cost_usd: null, total_input_tokens: null, total_output_tokens: null, model_id: null, model_display_name: null, used_percentage: null, applied_model: null, applied_effort: null, total_duration_ms: null, tool_call_count: null, lines_added: null, lines_removed: null, files_changed: null, tool_breakdown: null, compaction_count: 0, last_pty_cols: null, last_pty_rows: null, result_tokens_read_at: null, transcript_path: null, cli_target: null, account_id: null, open_turn: null, carried_owner_turn: null },
  ] satisfies SessionRecord[],
  PerToolStat: [
    { toolName: 'text 8', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 },
    { toolName: 'text 9', callCount: 0, totalDurationMs: 0, interruptedCount: 0 },
  ] satisfies PerToolStat[],
  HandoffRecord: [
    { id: 'text 0', task_id: 'text 1', from_session_id: 'text 2', to_session_id: 'text 3', from_agent: 'text 4', to_agent: 'text 5', trigger: 'text 6', session_history_path: 'text 7', created_at: 'text 8' },
    { id: 'text 9', task_id: 'text 0', from_session_id: null, to_session_id: null, from_agent: 'text 1', to_agent: 'text 2', trigger: 'text 3', session_history_path: null, created_at: 'text 4' },
  ] satisfies HandoffRecord[],
  SessionResizeResultHeld: [
    { cols: 1.5, rows: 1.5 },
    { cols: 0, rows: 0 },
  ] satisfies NonNullable<SessionResizeResult['held']>[],
  SessionResizeResult: [
    { colsChanged: true, refused: true, held: { cols: 1.5, rows: 1.5 } },
    { colsChanged: false },
  ] satisfies SessionResizeResult[],
  SentSessionMessage: [
    { id: 'text 5', session_id: 'text 6', task_id: 'text 7', agent: 'design', caller_session_id: 'text 8', caller_task_id: 'text 9', caller_project_id: 'text 0', message: 'text 1', status: 'cleared', error: 'text 2', created_at: 'text 3' },
    { id: 'text 4', session_id: null, task_id: 'text 5', agent: 'task', caller_session_id: null, caller_task_id: null, caller_project_id: null, message: 'text 6', status: 'delivered', error: null, created_at: 'text 7' },
  ] satisfies SentSessionMessage[],
  SessionSummary: [
    { sessionId: 'text 8', totalCostUsd: 1.5, designAgentCostUsd: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, modelDisplayName: 'text 9', durationMs: 1.5, toolCallCount: 1.5, compactionCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, taskCreatedAt: 'text 0', startedAt: 'text 1', exitedAt: 'text 2', exitCode: 1.5, toolBreakdown: [{ toolName: 'text 3', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 }] },
    { sessionId: 'text 4', totalCostUsd: 0, designAgentCostUsd: 0, totalInputTokens: 0, totalOutputTokens: 0, modelDisplayName: 'text 5', durationMs: 0, toolCallCount: 0, compactionCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, taskCreatedAt: 'text 6', startedAt: 'text 7', exitedAt: null, exitCode: null, toolBreakdown: [] },
  ] satisfies SessionSummary[],
  SessionDisplayState: [
    { kind: 'none' },
    { kind: 'preparing', label: 'text 8' },
    { kind: 'preparing', label: 'text 9' },
    { kind: 'initializing', label: 'text 0' },
    { kind: 'initializing', label: 'text 1' },
    { kind: 'queued' },
    { kind: 'running', activity: 'permission', usage: { contextWindow: { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 }, cost: { totalCostUsd: 1.5, totalDurationMs: 1.5 }, model: { id: 'text 2', displayName: 'text 3', effort: 'text 4', reportedByAgent: true }, sessionId: 'text 5', transcriptPath: 'text 6', rateLimits: [{ id: 'text 7', label: 'text 8', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 9', accountId: 'text 0', windowDurationSeconds: 1.5, generation: 1.5 }], toolCallCount: 1.5, firstCaptureSessionId: 'text 1' } },
    { kind: 'running', activity: 'thinking', usage: null },
    { kind: 'suspended', startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory' },
    { kind: 'suspended' },
    { kind: 'exited', exitCode: 1.5, startBlockedReason: 'host-terminal-live' },
    { kind: 'exited', exitCode: 0 },
  ] satisfies SessionDisplayState[],
  QueueTask: [
    { sessionId: 'text 2', taskId: 'text 3', projectId: 'text 4', projectName: 'text 5', title: 'text 6', displayId: 1.5 },
    { sessionId: null, taskId: 'text 7', projectId: 'text 8', projectName: 'text 9', title: null, displayId: null },
  ] satisfies QueueTask[],
  QueueColumnLine: [
    { projectId: 'text 0', swimlaneId: 'text 1', columnName: 'text 2', maxAgents: 1.5, holders: [{ sessionId: 'text 3', taskId: 'text 4', projectId: 'text 5', projectName: 'text 6', title: 'text 7', displayId: 1.5 }], waiting: [{ sessionId: 'text 8', taskId: 'text 9', projectId: 'text 0', projectName: 'text 1', title: 'text 2', displayId: 1.5 }] },
    { projectId: 'text 3', swimlaneId: 'text 4', columnName: 'text 5', maxAgents: 0, holders: [], waiting: [] },
  ] satisfies QueueColumnLine[],
  QueueSnapshot: [
    { columns: [{ projectId: 'text 6', swimlaneId: 'text 7', columnName: 'text 8', maxAgents: 1.5, holders: [{ sessionId: 'text 9', taskId: 'text 0', projectId: 'text 1', projectName: 'text 2', title: 'text 3', displayId: 1.5 }], waiting: [{ sessionId: 'text 4', taskId: 'text 5', projectId: 'text 6', projectName: 'text 7', title: 'text 8', displayId: 1.5 }] }], global: [{ sessionId: 'text 9', taskId: 'text 0', projectId: 'text 1', projectName: 'text 2', title: 'text 3', displayId: 1.5 }] },
    { columns: [], global: [] },
  ] satisfies QueueSnapshot[],
  SpawnRemote: [
    { hostId: 'text 4', cwd: 'text 5', shellName: 'text 6' },
    { hostId: 'text 7', cwd: 'text 8', shellName: 'text 9' },
  ] satisfies SpawnRemote[],
  SpawnTransientSessionInput: [
    { projectId: 'text 0', boardPromptId: 'text 1', slot: 'text 2', branch: 'text 3', cols: 1.5, rows: 1.5, resumeAgentSessionId: 'text 4' },
    { projectId: 'text 5' },
  ] satisfies SpawnTransientSessionInput[],
  SpawnTransientSessionResult: [
    { session: { id: 'text 6', taskId: 'text 7', projectId: 'text 8', pid: 1.5, status: 'suspended', shell: 'text 9', cwd: 'text 0', startedAt: 'text 1', exitCode: 1.5, resuming: true, transient: true, workflowId: 'text 2', shellFor: { kind: 'command-terminal', slot: 'text 3' }, designAgentFor: 'text 4', commandTerminalSlot: 'text 5', commandTerminalBranch: 'text 6', commandTerminalLabel: 'text 7', commandTerminalNamedByUser: true, commandTerminalRespawn: true, hasUserInput: true, startStalled: true, designAgentName: 'text 8', designAgentTurnStartedAt: 'text 9', designAgentLastTurnMs: 1.5, permissionMode: 'auto', startBlockedReason: 'host-terminal-live', suspendedBy: 'low_memory', isolatedSwimlaneId: 'text 0', agentSessionId: 'text 1', accountId: 'text 2' }, slot: 'text 3', branch: 'text 4', checkoutError: 'text 5', promptDeliveryError: true },
    { session: { id: 'text 6', taskId: 'text 7', projectId: 'text 8', pid: null, status: 'running', shell: 'text 9', cwd: 'text 0', startedAt: 'text 1', exitCode: null, resuming: false, agentSessionId: null }, slot: 'text 2', branch: 'text 3' },
  ] satisfies SpawnTransientSessionResult[],
  HostFile: [
    { path: 'text 6', shellName: 'text 7' },
    { path: 'text 8', shellName: 'text 9' },
  ] satisfies HostFile[],
  SessionInjectSettingsInput: [
    { sessionId: 'text 7', agent: 'text 8', model: 'text 9', effort: 'text 0', currentModel: 'text 1', currentEffort: 'text 2' },
    { sessionId: 'text 3', agent: 'text 4' },
    { sessionId: 'text 3', agent: 'text 4', model: null, effort: null, currentModel: null, currentEffort: null },
  ] satisfies SessionInjectSettingsInput[],
  SessionInjectSettingsResult: [
    { ok: true, injected: true },
    { ok: true, injected: false },
    { ok: false, reason: 'text 5' },
    { ok: false, reason: 'text 6' },
  ] satisfies SessionInjectSettingsResult[],
};

export const values = {
  SessionStatus: Object.keys({ running: true, queued: true, exited: true, suspended: true } satisfies Record<SessionStatus, true>),
  PtyResizeOrigin: Object.keys({ desktop: true, mobile: true, park: true, spawn: true } satisfies Record<PtyResizeOrigin, true>),
  SessionRecordStatus: Object.keys({ running: true, queued: true, suspended: true, exited: true, orphaned: true } satisfies Record<SessionRecordStatus, true>),
  SuspendedBy: Object.keys({ user: true, system: true, auto: true, low_memory: true } satisfies Record<SuspendedBy, true>),
  StartBlockedReason: Object.keys({ 'never-started': true, 'folder-missing': true, 'worktree-missing': true, 'worktree-taken': true, 'spawn-failed': true, 'prompt-too-long': true, 'shim-unreadable': true, 'host-terminal-live': true } satisfies Record<StartBlockedReason, true>),
  SentSessionMessageStatus: Object.keys({ delivered: true, queued: true, refused: true, failed: true, held: true, delivered_from_hold: true, cleared: true } satisfies Record<SentSessionMessageStatus, true>),
  SentSessionMessageAgent: Object.keys({ task: true, design: true } satisfies Record<SentSessionMessageAgent, true>),
  SpawnWarningKind: Object.keys({ 'base-not-refreshed': true, 'setup-script-failed': true } satisfies Record<SpawnWarningKind, true>),
};
