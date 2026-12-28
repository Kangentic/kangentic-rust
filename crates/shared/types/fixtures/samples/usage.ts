import type { AgentUsageBreakdown, BackgroundCallTotals, BackgroundDayUsage, BackgroundJobUsage, BackgroundModelCount, BackgroundUsage, CostSeriesModelSlice, CostSeriesPoint, DesignAgentModelEffortUsage, DesignAgentUsage, DesignAgentUsageTotals, EffortUsageBreakdown, LiveSessionRow, ModelUsageBreakdown, ProjectUsageSummary, RateLimitWindow, SessionUsage, TokenSeriesPoint, TranscriptToolCounts, TranscriptUsage, UsageCustomWindow, UsageDashboardStats, UsageDayDrill, UsageKpis, UsageStatsScope, UsageStatsScopeKind, UsageTimePeriod } from '../../../../../src/shared/types';

export const samples = {
  RateLimitWindow: [
    { id: 'text 0', label: 'text 1', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 2', accountId: 'text 3', windowDurationSeconds: 1.5, generation: 1.5 },
    { id: 'text 4', label: 'text 5', iconKind: 'session', usedPercentage: 0, resetsAt: 0 },
  ] satisfies RateLimitWindow[],
  SessionUsageContextWindow: [
    { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 },
    { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 },
  ] satisfies NonNullable<SessionUsage['contextWindow']>[],
  SessionUsageCost: [
    { totalCostUsd: 1.5, totalDurationMs: 1.5 },
    { totalCostUsd: 0, totalDurationMs: 0 },
  ] satisfies NonNullable<SessionUsage['cost']>[],
  SessionUsageModel: [
    { id: 'text 6', displayName: 'text 7', effort: 'text 8', reportedByAgent: true },
    { id: 'text 9', displayName: 'text 0' },
  ] satisfies NonNullable<SessionUsage['model']>[],
  SessionUsage: [
    { contextWindow: { usedPercentage: 1.5, usedTokens: 1.5, cacheTokens: 1.5, totalInputTokens: 1.5, totalOutputTokens: 1.5, contextWindowSize: 1.5 }, cost: { totalCostUsd: 1.5, totalDurationMs: 1.5 }, model: { id: 'text 1', displayName: 'text 2', effort: 'text 3', reportedByAgent: true }, sessionId: 'text 4', transcriptPath: 'text 5', rateLimits: [{ id: 'text 6', label: 'text 7', iconKind: 'period', usedPercentage: 1.5, resetsAt: 1.5, agent: 'text 8', accountId: 'text 9', windowDurationSeconds: 1.5, generation: 1.5 }], toolCallCount: 1.5, firstCaptureSessionId: 'text 0' },
    { contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0 }, cost: { totalCostUsd: 0, totalDurationMs: 0 }, model: { id: 'text 1', displayName: 'text 2' } },
  ] satisfies SessionUsage[],
  TranscriptUsage: [
    { inputTokens: 1.5, outputTokens: 1.5 },
    { inputTokens: 0, outputTokens: 0 },
  ] satisfies TranscriptUsage[],
  TranscriptToolCounts: [
    { toolCallCount: 1.5, toolBreakdown: [{ toolName: 'text 3', callCount: 1.5, totalDurationMs: 1.5, interruptedCount: 1.5, waitedCount: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, resultTokens: 1.5 }] },
    { toolCallCount: 0, toolBreakdown: [] },
  ] satisfies TranscriptToolCounts[],
  UsageStatsScope: [
    { kind: 'project', projectId: 'text 4' },
    { kind: 'project', projectId: 'text 5' },
    { kind: 'all' },
  ] satisfies UsageStatsScope[],
  UsageDayDrill: [
    { dayStartMs: 1.5 },
    { dayStartMs: 0 },
  ] satisfies UsageDayDrill[],
  UsageCustomWindow: [
    { sinceMs: 1.5, untilMs: 1.5 },
    { sinceMs: 0, untilMs: 0 },
  ] satisfies UsageCustomWindow[],
  UsageKpis: [
    { totalCostUsd: 1.5, costKnown: true, totalInputTokens: 1.5, totalOutputTokens: 1.5, totalTokens: 1.5, sessionCount: 1.5, toolCallCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, compactionCount: 1.5, totalDurationMs: 1.5, activeMs: 1.5, waitingMs: 1.5, activeSessionsCovered: 1.5, turnInputTokens: 1.5, turnOutputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, subagentInputTokens: 1.5, subagentOutputTokens: 1.5, subagentCacheCreationTokens: 1.5, subagentCacheReadTokens: 1.5, subagentTurnCount: 1.5, subagentCount: 1.5, subagentNestedCount: 1.5, burnRateTokensPerHour: 1.5, burnRateUsdPerHour: 1.5 },
    { totalCostUsd: 0, costKnown: false, totalInputTokens: 0, totalOutputTokens: 0, totalTokens: 0, sessionCount: 0, toolCallCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, compactionCount: 0, totalDurationMs: 0, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0, turnInputTokens: 0, turnOutputTokens: 0, cacheCreationTokens: 0, cacheReadTokens: 0, subagentInputTokens: 0, subagentOutputTokens: 0, subagentCacheCreationTokens: 0, subagentCacheReadTokens: 0, subagentTurnCount: 0, subagentCount: 0, subagentNestedCount: 0, burnRateTokensPerHour: null, burnRateUsdPerHour: null },
  ] satisfies UsageKpis[],
  TokenSeriesPoint: [
    { bucketStartMs: 1.5, inputTokens: 1.5, outputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, allocatedCostUsd: 1.5, turnCount: 1.5 },
    { bucketStartMs: 0, inputTokens: 0, outputTokens: 0, cacheCreationTokens: 0, cacheReadTokens: 0, allocatedCostUsd: 0, turnCount: 0 },
  ] satisfies TokenSeriesPoint[],
  CostSeriesModelSlice: [
    { modelId: 'text 6', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 },
    { modelId: null, costUsd: 0, inputTokens: 0, outputTokens: 0 },
  ] satisfies CostSeriesModelSlice[],
  CostSeriesPoint: [
    { bucketStartMs: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5, byModel: [{ modelId: 'text 7', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 }] },
    { bucketStartMs: 0, costUsd: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0, byModel: [] },
  ] satisfies CostSeriesPoint[],
  ModelUsageBreakdown: [
    { modelId: 'text 8', modelDisplayName: 'text 9', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 },
    { modelId: null, modelDisplayName: null, inputTokens: 0, outputTokens: 0, costUsd: 0, sessionCount: 0 },
  ] satisfies ModelUsageBreakdown[],
  AgentUsageBreakdown: [
    { agent: 'text 0', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 },
    { agent: null, inputTokens: 0, outputTokens: 0, costUsd: 0, sessionCount: 0 },
  ] satisfies AgentUsageBreakdown[],
  EffortUsageBreakdown: [
    { effort: 'text 1', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 },
    { effort: null, inputTokens: 0, outputTokens: 0, costUsd: 0, sessionCount: 0 },
  ] satisfies EffortUsageBreakdown[],
  ProjectUsageSummary: [
    { projectId: 'text 2', projectName: 'text 3', inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, costUsd: 1.5, sessionCount: 1.5, toolCallCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, totalDurationMs: 1.5, activeMs: 1.5, waitingMs: 1.5, activeSessionsCovered: 1.5, lastActiveMs: 1.5, topAgent: 'text 4' },
    { projectId: 'text 5', projectName: 'text 6', inputTokens: 0, outputTokens: 0, costUsd: 0, sessionCount: 0, toolCallCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, totalDurationMs: 0, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0, lastActiveMs: null, topAgent: null },
  ] satisfies ProjectUsageSummary[],
  LiveSessionRow: [
    { sessionRecordId: 'text 7', projectId: 'text 8', startedAtIso: 'text 9', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, totalDurationMs: 1.5, toolCallCount: 1.5, modelId: 'text 0', modelDisplayName: 'text 1', agent: 'text 2', effort: 'text 3' },
    { sessionRecordId: 'text 4', projectId: 'text 5', startedAtIso: 'text 6', inputTokens: 0, outputTokens: 0, costUsd: 0, totalDurationMs: null, toolCallCount: 0, modelId: null, modelDisplayName: null, agent: null, effort: null },
  ] satisfies LiveSessionRow[],
  UsageDashboardStatsLiveLedgerBaseline: [
    { costUsd: 1.5 },
    { costUsd: 0 },
  ] satisfies NonNullable<UsageDashboardStats['liveLedgerBaseline']>[],
  UsageDashboardStatsSkippedProject: [
    { projectId: 'text 7', projectName: 'text 8' },
    { projectId: 'text 9', projectName: 'text 0' },
  ] satisfies NonNullable<UsageDashboardStats['skippedProjects']>[number][],
  UsageDashboardStats: [
    { scope: { kind: 'all' }, period: 'all', rangeStartMs: 1.5, rangeEndMs: 1.5, bucketSizeMs: 1.5, costBucketSizeMs: 1.5, generatedAtMs: 1.5, kpis: { totalCostUsd: 1.5, costKnown: true, totalInputTokens: 1.5, totalOutputTokens: 1.5, totalTokens: 1.5, sessionCount: 1.5, toolCallCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, compactionCount: 1.5, totalDurationMs: 1.5, activeMs: 1.5, waitingMs: 1.5, activeSessionsCovered: 1.5, turnInputTokens: 1.5, turnOutputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, subagentInputTokens: 1.5, subagentOutputTokens: 1.5, subagentCacheCreationTokens: 1.5, subagentCacheReadTokens: 1.5, subagentTurnCount: 1.5, subagentCount: 1.5, subagentNestedCount: 1.5, burnRateTokensPerHour: 1.5, burnRateUsdPerHour: 1.5 }, previousKpis: { totalCostUsd: 1.5, costKnown: true, totalInputTokens: 1.5, totalOutputTokens: 1.5, totalTokens: 1.5, sessionCount: 1.5, toolCallCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, compactionCount: 1.5, totalDurationMs: 1.5, activeMs: 1.5, waitingMs: 1.5, activeSessionsCovered: 1.5, turnInputTokens: 1.5, turnOutputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, subagentInputTokens: 1.5, subagentOutputTokens: 1.5, subagentCacheCreationTokens: 1.5, subagentCacheReadTokens: 1.5, subagentTurnCount: 1.5, subagentCount: 1.5, subagentNestedCount: 1.5, burnRateTokensPerHour: 1.5, burnRateUsdPerHour: 1.5 }, tokenSeries: [{ bucketStartMs: 1.5, inputTokens: 1.5, outputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, allocatedCostUsd: 1.5, turnCount: 1.5 }], costSeries: [{ bucketStartMs: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5, byModel: [{ modelId: 'text 1', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 }] }], tokenModelSeries: [{ bucketStartMs: 1.5, costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5, byModel: [{ modelId: 'text 2', costUsd: 1.5, inputTokens: 1.5, outputTokens: 1.5 }] }], byModel: [{ modelId: 'text 3', modelDisplayName: 'text 4', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 }], byAgent: [{ agent: 'text 5', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 }], byEffort: [{ effort: 'text 6', inputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, sessionCount: 1.5 }], bySubagentType: [{ agentType: 'text 7', inputTokens: 1.5, outputTokens: 1.5, cacheCreationTokens: 1.5, cacheReadTokens: 1.5, turnCount: 1.5, subagentCount: 1.5, nestedTurnCount: 1.5, nestedSubagentCount: 1.5, maxSpawnDepth: 1.5 }], subagentBlindAgents: ['text 8'], liveLedgerBaseline: { costUsd: 1.5 }, earliestTurnMs: 1.5, background: { totals: { calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5 }, byJob: [{ job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 9', modelId: 'text 0', calls: 1.5 }] }], byDay: [{ dayStartMs: 1.5, job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 1', modelId: 'text 2', calls: 1.5 }] }] }, designAgents: { totals: { costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 }, byModelEffort: [{ agent: 'text 3', modelId: 'text 4', modelDisplayName: 'text 5', effort: 'text 6', costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 }] }, perProject: [{ projectId: 'text 7', projectName: 'text 8', inputTokens: 1.5, outputTokens: 1.5, cacheReadTokens: 1.5, costUsd: 1.5, sessionCount: 1.5, toolCallCount: 1.5, linesAdded: 1.5, linesRemoved: 1.5, filesChanged: 1.5, totalDurationMs: 1.5, activeMs: 1.5, waitingMs: 1.5, activeSessionsCovered: 1.5, lastActiveMs: 1.5, topAgent: 'text 9' }], skippedProjects: [{ projectId: 'text 0', projectName: 'text 1' }], indexRestarting: true },
    { scope: { kind: 'project', projectId: 'text 2' }, period: 'live', rangeStartMs: 0, rangeEndMs: 0, bucketSizeMs: 0, costBucketSizeMs: 0, generatedAtMs: 0, kpis: { totalCostUsd: 0, costKnown: false, totalInputTokens: 0, totalOutputTokens: 0, totalTokens: 0, sessionCount: 0, toolCallCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, compactionCount: 0, totalDurationMs: 0, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0, turnInputTokens: 0, turnOutputTokens: 0, cacheCreationTokens: 0, cacheReadTokens: 0, subagentInputTokens: 0, subagentOutputTokens: 0, subagentCacheCreationTokens: 0, subagentCacheReadTokens: 0, subagentTurnCount: 0, subagentCount: 0, subagentNestedCount: 0, burnRateTokensPerHour: null, burnRateUsdPerHour: null }, previousKpis: null, tokenSeries: [], costSeries: [], byModel: [], byAgent: [], byEffort: [], bySubagentType: [], subagentBlindAgents: [], liveLedgerBaseline: { costUsd: 0 }, earliestTurnMs: null },
  ] satisfies UsageDashboardStats[],
  DesignAgentUsageTotals: [
    { costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 },
    { costUsd: 0, toolCallCount: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0 },
  ] satisfies DesignAgentUsageTotals[],
  DesignAgentModelEffortUsage: [
    { agent: 'text 3', modelId: 'text 4', modelDisplayName: 'text 5', effort: 'text 6', costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 },
    { agent: null, modelId: null, modelDisplayName: null, effort: null, costUsd: 0, toolCallCount: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0 },
  ] satisfies DesignAgentModelEffortUsage[],
  DesignAgentUsage: [
    { totals: { costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 }, byModelEffort: [{ agent: 'text 7', modelId: 'text 8', modelDisplayName: 'text 9', effort: 'text 0', costUsd: 1.5, toolCallCount: 1.5, inputTokens: 1.5, outputTokens: 1.5, sessionCount: 1.5 }] },
    { totals: { costUsd: 0, toolCallCount: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0 }, byModelEffort: [] },
  ] satisfies DesignAgentUsage[],
  BackgroundModelCount: [
    { agent: 'text 1', modelId: 'text 2', calls: 1.5 },
    { agent: 'text 3', modelId: null, calls: 0 },
  ] satisfies BackgroundModelCount[],
  BackgroundCallTotals: [
    { calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5 },
    { calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0 },
  ] satisfies BackgroundCallTotals[],
  BackgroundJobUsage: [
    { job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 4', modelId: 'text 5', calls: 1.5 }] },
    { job: 'condition_check', calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0, models: [] },
  ] satisfies BackgroundJobUsage[],
  BackgroundDayUsage: [
    { dayStartMs: 1.5, job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 6', modelId: 'text 7', calls: 1.5 }] },
    { dayStartMs: 0, job: 'condition_check', calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0, models: [] },
  ] satisfies BackgroundDayUsage[],
  BackgroundUsage: [
    { totals: { calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5 }, byJob: [{ job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 8', modelId: 'text 9', calls: 1.5 }] }], byDay: [{ dayStartMs: 1.5, job: 'git_draft', calls: 1.5, failedCalls: 1.5, reportedCalls: 1.5, inputTokens: 1.5, cacheCreationInputTokens: 1.5, cacheReadInputTokens: 1.5, outputTokens: 1.5, costUsd: 1.5, durationMs: 1.5, models: [{ agent: 'text 0', modelId: 'text 1', calls: 1.5 }] }] },
    { totals: { calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0 }, byJob: [], byDay: [] },
  ] satisfies BackgroundUsage[],
};

export const values = {
  RateLimitWindowIconKind: Object.keys({ session: true, period: true } satisfies Record<NonNullable<RateLimitWindow['iconKind']>, true>),
  UsageTimePeriod: Object.keys({ live: true, today: true, week: true, month: true, all: true } satisfies Record<UsageTimePeriod, true>),
  UsageStatsScopeKind: Object.keys({ project: true, all: true } satisfies Record<UsageStatsScopeKind, true>),
};
