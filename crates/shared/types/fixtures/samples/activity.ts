import type { Activity, ActivityReason, ActivityState, ActivityStatsSnapshot, AgentTool, EventType, IdleReason, PermissionWaitKind, PromptReason, SessionEvent } from '../../../../../src/shared/types';

export const samples = {
  ActivityReason: [
    { kind: 'idle', since: 1.5, inOwnCall: true, stopped: true },
    { kind: 'idle', since: 0 },
    { kind: 'permission', since: 1.5, waitKind: 'approval' },
    { kind: 'permission', since: 0 },
    { kind: 'tool', pendingCount: 1.5, currentTool: 'text 2' },
    { kind: 'tool', pendingCount: 0, currentTool: null },
    { kind: 'subagent', depth: 1.5 },
    { kind: 'subagent', depth: 0 },
    { kind: 'background-shell', count: 1.5, ids: ['text 3'] },
    { kind: 'background-shell', count: 0, ids: [] },
    { kind: 'turn-active' },
  ] satisfies ActivityReason[],
  ActivityStatsSnapshotRecentTransition: [
    { ts: 1.5, from: 'permission', to: 'permission', reasonKind: 'turn-active', trigger: 'text 4', counterDelta: 'text 5' },
    { ts: 0, from: 'thinking', to: 'thinking', reasonKind: 'idle', trigger: 'text 6' },
  ] satisfies NonNullable<ActivityStatsSnapshot['recentTransitions']>[number][],
  ActivityStatsSnapshotCompensationCounters: [
    { staleThinking: 1.5, bgShellHatch: 1.5, stuckPendingTools: 1.5, forceThinking: 1.5, forceIdle: 1.5, unmatchedBgShellEnd: 1.5, ignoredInnerSubagentStop: 1.5, duplicateSubagentStop: 1.5, duplicateSubagentStart: 1.5, internalAgentToolEvent: 1.5, stuckSubagent: 1.5 },
    { staleThinking: 0, bgShellHatch: 0, stuckPendingTools: 0, forceThinking: 0, forceIdle: 0, unmatchedBgShellEnd: 0, ignoredInnerSubagentStop: 0, duplicateSubagentStop: 0, duplicateSubagentStart: 0, internalAgentToolEvent: 0, stuckSubagent: 0 },
  ] satisfies NonNullable<ActivityStatsSnapshot['compensationCounters']>[],
  ActivityStatsSnapshotRecentPtyChunk: [
    { tsBucket: 1.5, count: 1.5 },
    { tsBucket: 0, count: 0 },
  ] satisfies NonNullable<ActivityStatsSnapshot['recentPtyChunks']>[number][],
  ActivityStatsSnapshot: [
    { sessionId: 'text 7', activity: 'permission', reason: { kind: 'turn-active' }, pendingToolCount: 1.5, subagentDepth: 1.5, backgroundShellIds: ['text 8'], anonymousBackgroundShellCount: 1.5, exemptBackgroundShellIds: ['text 9'], turnActive: true, permissionPending: true, permissionAwaitedToolId: 'text 0', permissionWaitKind: 'approval', msSinceLastSignal: 1.5, lastSignalAt: 1.5, lastPtyOutputAt: 1.5, msSincePtyOutput: 1.5, pendingIdleArmed: true, needsUserSince: 1.5, idleHintPending: true, retryFailurePending: true, recentTransitions: [{ ts: 1.5, from: 'permission', to: 'permission', reasonKind: 'turn-active', trigger: 'text 1', counterDelta: 'text 2' }], compensationCounters: { staleThinking: 1.5, bgShellHatch: 1.5, stuckPendingTools: 1.5, forceThinking: 1.5, forceIdle: 1.5, unmatchedBgShellEnd: 1.5, ignoredInnerSubagentStop: 1.5, duplicateSubagentStop: 1.5, duplicateSubagentStart: 1.5, internalAgentToolEvent: 1.5, stuckSubagent: 1.5 }, recentPtyChunks: [{ tsBucket: 1.5, count: 1.5 }] },
    { sessionId: 'text 3', activity: 'thinking', reason: { kind: 'idle', since: 0 }, pendingToolCount: 0, subagentDepth: 0, backgroundShellIds: [], anonymousBackgroundShellCount: 0, exemptBackgroundShellIds: [], turnActive: false, permissionPending: false, permissionAwaitedToolId: null, permissionWaitKind: null, msSinceLastSignal: null, lastSignalAt: null, lastPtyOutputAt: null, msSincePtyOutput: null, pendingIdleArmed: false, needsUserSince: null, idleHintPending: false, retryFailurePending: false, recentTransitions: [], compensationCounters: { staleThinking: 0, bgShellHatch: 0, stuckPendingTools: 0, forceThinking: 0, forceIdle: 0, unmatchedBgShellEnd: 0, ignoredInnerSubagentStop: 0, duplicateSubagentStop: 0, duplicateSubagentStart: 0, internalAgentToolEvent: 0, stuckSubagent: 0 }, recentPtyChunks: [] },
  ] satisfies ActivityStatsSnapshot[],
  SessionEvent: [
    { ts: 1.5, type: 'tool_approval_sent', tool: 'text 4', detail: 'text 5', toolId: 'text 6', subagentId: 'text 7', planMode: true, noActivityHold: true, expiresAfterMs: 1.5, urls: ['text 8'], urlsTitle: 'text 9', urlsMissing: true, launchesSubagent: true, waitKind: 'approval', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 },
    { ts: 0, type: 'prompt' },
  ] satisfies SessionEvent[],
};

export const values = {
  ActivityState: Object.keys({ thinking: true, idle: true, permission: true } satisfies Record<ActivityState, true>),
  PermissionWaitKind: Object.keys({ question: true, approval: true } satisfies Record<PermissionWaitKind, true>),
  ActivityStatsSnapshotRecentTransitionReasonKind: Object.keys({ idle: true, permission: true, tool: true, subagent: true, 'background-shell': true, 'turn-active': true } satisfies Record<NonNullable<NonNullable<ActivityStatsSnapshot['recentTransitions']>[number]['reasonKind']>, true>),
  EventType: Object.keys({ prompt: true, tool_start: true, tool_end: true, idle: true, interrupted: true, turn_failed: true, turn_retrying: true, session_start: true, session_end: true, subagent_start: true, subagent_stop: true, notification: true, idle_hint: true, compact: true, teammate_idle: true, task_completed: true, config_change: true, worktree_create: true, worktree_remove: true, background_shell_start: true, background_shell_end: true, model_start: true, model_end: true, tool_selection_start: true, plan_approval_sent: true, plan_auto_approved: true, tool_approval_sent: true } satisfies Record<EventType, true>),
  AgentTool: Object.keys({ Bash: true, ExitPlanMode: true } satisfies Record<AgentTool, true>),
  IdleReason: Object.keys({ permission: true, timeout: true, prompt: true, silence: true, 'natural-exit': true } satisfies Record<IdleReason, true>),
  PromptReason: Object.keys({ 'pty-activity': true } satisfies Record<PromptReason, true>),
  Activity: Object.keys({ thinking: true, idle: true } satisfies Record<Activity, true>),
};
