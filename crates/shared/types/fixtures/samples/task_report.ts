import type { ConversationTabRequest, TaskLastMessage, TaskReport, TaskReportActivity, TaskReportActivityBand, TaskReportActivityKind, TaskReportActivitySplit, TaskReportAgentKind, TaskReportAgentTokenSource, TaskReportAgentUsage, TaskReportAgentsTotal, TaskReportBackgroundCall, TaskReportBackgroundCallsTotal, TaskReportCallOutcome, TaskReportColumn, TaskReportConversation, TaskReportKnowledge, TaskReportRouteColumn, TaskReportRun, TaskReportRunsTotal, TaskReportSummaryState, TaskReportTotals, TaskReportVisit } from '../../../../../src/shared/types';

export const samples = {
  TaskReportColumn: [
    { swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7', role: 'done' },
    { swimlaneId: 'text 8', name: 'text 9', color: 'text 0', icon: null, role: null },
  ] satisfies TaskReportColumn[],
  TaskReportActivitySplit: [
    { activeMs: 1.5, waitingMs: 1.5 },
    { activeMs: null, waitingMs: null },
  ] satisfies TaskReportActivitySplit[],
  TaskReportVisit: [
    { activeMs: 1.5, waitingMs: 1.5, startedAt: 'text 1', durationMs: 1.5 },
    { activeMs: null, waitingMs: null, startedAt: 'text 2', durationMs: 0 },
  ] satisfies TaskReportVisit[],
  TaskReportRouteColumn: [
    { swimlaneId: 'text 3', name: 'text 4', color: 'text 5', icon: 'text 6', role: 'done', activeMs: 1.5, waitingMs: 1.5, totalMs: 1.5, visits: [{ activeMs: 1.5, waitingMs: 1.5, startedAt: 'text 7', durationMs: 1.5 }] },
    { swimlaneId: 'text 8', name: 'text 9', color: 'text 0', icon: null, role: null, activeMs: null, waitingMs: null, totalMs: 0, visits: [] },
  ] satisfies TaskReportRouteColumn[],
  TaskReportActivityBand: [
    { startedAt: 'text 1', durationMs: 1.5, kind: 'approval', swimlaneId: 'text 2' },
    { startedAt: 'text 3', durationMs: 0, kind: 'active', swimlaneId: null },
  ] satisfies TaskReportActivityBand[],
  TaskReportActivity: [
    { activeMs: 1.5, waitingMs: 1.5, approvalMs: 1.5, bands: [{ startedAt: 'text 4', durationMs: 1.5, kind: 'approval', swimlaneId: 'text 5' }] },
    { activeMs: 0, waitingMs: 0, approvalMs: 0, bands: [] },
  ] satisfies TaskReportActivity[],
  ConversationTabRequest: [
    { swimlaneId: 'text 6', visitStartedAt: 'text 7' },
    { swimlaneId: null },
  ] satisfies ConversationTabRequest[],
  TaskReportRun: [
    { activeMs: 1.5, waitingMs: 1.5, recordId: 'text 8', agent: 'text 9', startedAt: 'text 0', exitCode: 1.5, model: 'text 1', effort: 'text 2', permissionMode: 'text 3', costUsd: 1.5, runtimeMs: 1.5, toolCallCount: 1.5, compactionCount: 1.5, toolBreakdown: [{ toolName: 'text 4', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 }], columns: [{ swimlaneId: 'text 5', name: 'text 6', color: 'text 7', icon: 'text 8', role: 'done' }] },
    { activeMs: null, waitingMs: null, recordId: 'text 9', agent: 'text 0', startedAt: 'text 1', exitCode: null, model: null, effort: null, permissionMode: null, costUsd: null, runtimeMs: null, toolCallCount: 0, compactionCount: 0, toolBreakdown: [], columns: [] },
  ] satisfies TaskReportRun[],
  TaskReportConversation: [
    { conversationId: 'text 2', isolatedColumn: { swimlaneId: 'text 3', name: 'text 4', color: 'text 5', icon: 'text 6', role: 'done' }, runs: [{ activeMs: 1.5, waitingMs: 1.5, recordId: 'text 7', agent: 'text 8', startedAt: 'text 9', exitCode: 1.5, model: 'text 0', effort: 'text 1', permissionMode: 'text 2', costUsd: 1.5, runtimeMs: 1.5, toolCallCount: 1.5, compactionCount: 1.5, toolBreakdown: [{ toolName: 'text 3', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 }], columns: [{ swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7', role: 'done' }] }] },
    { conversationId: 'text 8', isolatedColumn: null, runs: [] },
  ] satisfies TaskReportConversation[],
  TaskReportAgentUsage: [
    { kind: 'design', model: 'text 9', effort: 'text 0', conversationCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, toolCallCount: 1.5, costUsd: 1.5 },
    { kind: 'main', model: null, effort: null, conversationCount: 0, inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null },
  ] satisfies TaskReportAgentUsage[],
  TaskReportBackgroundCall: [
    { callId: 'text 1', job: 'git_draft', column: { swimlaneId: 'text 2', name: 'text 3', color: 'text 4', icon: 'text 5', role: 'done' }, automationName: 'text 6', automationType: 'spawn_agent', condition: 'text 7', outcome: 'error', reason: 'text 8', startedAt: 'text 9', model: 'text 0', effort: 'text 1', durationMs: 1.5, costUsd: 1.5, tokens: 1.5 },
    { callId: null, job: 'condition_check', column: null, automationName: null, automationType: null, condition: null, outcome: null, reason: null, startedAt: 'text 2', model: null, effort: null, durationMs: null, costUsd: null, tokens: null },
  ] satisfies TaskReportBackgroundCall[],
  TaskReportRunsTotal: [
    { runCount: 1.5, runtimeMs: 1.5, activeMs: 1.5, waitingMs: 1.5, costUsd: 1.5, toolCallCount: 1.5, compactionCount: 1.5 },
    { runCount: 0, runtimeMs: null, activeMs: null, waitingMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 },
  ] satisfies TaskReportRunsTotal[],
  TaskReportAgentsTotal: [
    { inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, toolCallCount: 1.5, costUsd: 1.5 },
    { inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null },
  ] satisfies TaskReportAgentsTotal[],
  TaskReportBackgroundCallsTotal: [
    { durationMs: 1.5, costUsd: 1.5, tokens: 1.5 },
    { durationMs: null, costUsd: null, tokens: null },
  ] satisfies TaskReportBackgroundCallsTotal[],
  TaskReportTotals: [
    { runs: { runCount: 1.5, runtimeMs: 1.5, activeMs: 1.5, waitingMs: 1.5, costUsd: 1.5, toolCallCount: 1.5, compactionCount: 1.5 }, agents: { inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, toolCallCount: 1.5, costUsd: 1.5 }, backgroundCalls: { durationMs: 1.5, costUsd: 1.5, tokens: 1.5 } },
    { runs: { runCount: 0, runtimeMs: null, activeMs: null, waitingMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 }, agents: { inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null }, backgroundCalls: { durationMs: null, costUsd: null, tokens: null } },
  ] satisfies TaskReportTotals[],
  TaskReportSummaryState: [
    { kind: 'written', text: 'text 3' },
    { kind: 'written', text: 'text 4' },
    { kind: 'pending' },
    { kind: 'off' },
    { kind: 'indexing-off' },
  ] satisfies TaskReportSummaryState[],
  TaskReportKnowledgeCommit: [
    { sha: 'text 5', subject: 'text 6', committedAt: 'text 7' },
    { sha: 'text 8', subject: 'text 9', committedAt: 'text 0' },
  ] satisfies NonNullable<TaskReportKnowledge['commits']>[number][],
  TaskReportKnowledge: [
    { commits: [{ sha: 'text 1', subject: 'text 2', committedAt: 'text 3' }], commitCount: 1.5, changedFiles: ['text 4'], changedFileCount: 1.5 },
    { commits: [], commitCount: 0, changedFiles: [], changedFileCount: 0 },
  ] satisfies TaskReportKnowledge[],
  TaskLastMessage: [
    { text: 'text 5', writtenAt: 'text 6' },
    { text: 'text 7', writtenAt: null },
  ] satisfies TaskLastMessage[],
  TaskReport: [
    { summary: { sessionId: 'text 8', totalCostUsd: 1.5, designAgentCostUsd: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, modelDisplayName: 'text 9', durationMs: 1.5, toolCallCount: 1.5, compactionCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, taskCreatedAt: 'text 0', startedAt: 'text 1', exitedAt: 'text 2', exitCode: 1.5, toolBreakdown: [{ toolName: 'text 3', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 }] }, startedAt: 'text 4', endedAt: 'text 5', route: [{ swimlaneId: 'text 6', name: 'text 7', color: 'text 8', icon: 'text 9', role: 'done', activeMs: 1.5, waitingMs: 1.5, totalMs: 1.5, visits: [{ activeMs: 1.5, waitingMs: 1.5, startedAt: 'text 0', durationMs: 1.5 }] }], activity: { activeMs: 1.5, waitingMs: 1.5, approvalMs: 1.5, bands: [{ startedAt: 'text 1', durationMs: 1.5, kind: 'approval', swimlaneId: 'text 2' }] }, conversations: [{ conversationId: 'text 3', isolatedColumn: { swimlaneId: 'text 4', name: 'text 5', color: 'text 6', icon: 'text 7', role: 'done' }, runs: [{ activeMs: 1.5, waitingMs: 1.5, recordId: 'text 8', agent: 'text 9', startedAt: 'text 0', exitCode: 1.5, model: 'text 1', effort: 'text 2', permissionMode: 'text 3', costUsd: 1.5, runtimeMs: 1.5, toolCallCount: 1.5, compactionCount: 1.5, toolBreakdown: [], columns: [] }] }], agents: [{ kind: 'design', model: 'text 4', effort: 'text 5', conversationCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, toolCallCount: 1.5, costUsd: 1.5 }], agentTokenSource: 'sessions', backgroundCalls: [{ callId: 'text 6', job: 'git_draft', column: { swimlaneId: 'text 7', name: 'text 8', color: 'text 9', icon: 'text 0', role: 'done' }, automationName: 'text 1', automationType: 'spawn_agent', condition: 'text 2', outcome: 'error', reason: 'text 3', startedAt: 'text 4', model: 'text 5', effort: 'text 6', durationMs: 1.5, costUsd: 1.5, tokens: 1.5 }], totals: { runs: { runCount: 1.5, runtimeMs: 1.5, activeMs: 1.5, waitingMs: 1.5, costUsd: 1.5, toolCallCount: 1.5, compactionCount: 1.5 }, agents: { inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, toolCallCount: 1.5, costUsd: 1.5 }, backgroundCalls: { durationMs: 1.5, costUsd: 1.5, tokens: 1.5 } }, knowledge: { commits: [{ sha: 'text 7', subject: 'text 8', committedAt: 'text 9' }], commitCount: 1.5, changedFiles: ['text 0'], changedFileCount: 1.5 }, summaryState: { kind: 'indexing-off' } },
    { summary: null, startedAt: null, endedAt: null, route: [], activity: null, conversations: [], agents: [], agentTokenSource: 'ledger', backgroundCalls: [], totals: { runs: { runCount: 0, runtimeMs: null, activeMs: null, waitingMs: null, costUsd: null, toolCallCount: 0, compactionCount: 0 }, agents: { inputTokens: null, outputTokens: null, cacheReadTokens: null, toolCallCount: 0, costUsd: null }, backgroundCalls: { durationMs: null, costUsd: null, tokens: null } }, knowledge: null, summaryState: { kind: 'written', text: 'text 1' } },
  ] satisfies TaskReport[],
};

export const values = {
  TaskReportActivityKind: Object.keys({ active: true, waiting: true, approval: true } satisfies Record<TaskReportActivityKind, true>),
  TaskReportAgentKind: Object.keys({ main: true, isolated: true, design: true } satisfies Record<TaskReportAgentKind, true>),
  TaskReportAgentTokenSource: Object.keys({ ledger: true, sessions: true } satisfies Record<TaskReportAgentTokenSource, true>),
  TaskReportCallOutcome: Object.keys({ ran: true, skipped: true, error: true } satisfies Record<TaskReportCallOutcome, true>),
};
