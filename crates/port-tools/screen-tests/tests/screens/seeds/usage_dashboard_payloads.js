// Answers with one of these in place of the figures that the mock has. A field that one of them lacks is missing on purpose, as in an
// answer that has no such figures.
(() => {
  const HOUR = 3600000;
  const DAY = 24 * HOUR;

  // No agent has run.
  const nothing = {
    totalCostUsd: 0, costKnown: false, totalInputTokens: 0, totalOutputTokens: 0, totalTokens: 0,
    sessionCount: 0, toolCallCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0,
    compactionCount: 0, totalDurationMs: 0, turnInputTokens: 0, turnOutputTokens: 0,
    cacheCreationTokens: 0, cacheReadTokens: 0, burnRateTokensPerHour: null, burnRateUsdPerHour: null,
  };
  // One session that started no subagent.
  const oneSession = {
    totalCostUsd: 5, costKnown: true, totalInputTokens: 1000, totalOutputTokens: 200, totalTokens: 1200,
    sessionCount: 1, toolCallCount: 3, linesAdded: 0, linesRemoved: 0, filesChanged: 0,
    compactionCount: 0, totalDurationMs: 1000, turnInputTokens: 900, turnOutputTokens: 150,
    cacheCreationTokens: 10, cacheReadTokens: 50, subagentInputTokens: 0, subagentOutputTokens: 0,
    subagentCacheCreationTokens: 0, subagentCacheReadTokens: 0, subagentTurnCount: 0, subagentCount: 0,
    subagentNestedCount: 0, burnRateTokensPerHour: 100, burnRateUsdPerHour: 1,
  };
  const noSubagents = { bySubagentType: [], subagentBlindAgents: [] };

  const payloads = {
    // The range goes back 60 days, and the tokens of a turn are written down only since 10 days.
    tokensBeganLater: (now) => ({
      rangeStartMs: now - 60 * DAY,
      bucketSizeMs: DAY,
      kpis: {
        ...oneSession, totalCostUsd: 40, totalInputTokens: 5000, totalOutputTokens: 1000, totalTokens: 6000,
        sessionCount: 4, toolCallCount: 20, totalDurationMs: 100000, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0,
      },
      ...noSubagents,
      liveLedgerBaseline: { costUsd: 0 },
      earliestTurnMs: now - 10 * DAY,
    }),
    // A test writes other fields into `__activityFields`.
    activity: () => ({
      kpis: {
        ...oneSession, sessionCount: 6,
        ...(window.__activityFields ?? { activeMs: 3600000, waitingMs: 2400000, activeSessionsCovered: 4 }),
      },
      ...noSubagents,
    }),
    noSubagents: () => ({ kpis: oneSession, ...noSubagents }),
    // Cursor cannot say what its subagents use. In This Week another agent had one.
    blindAgent: (now, period) => ({
      kpis: period === 'week'
        ? { ...oneSession, subagentInputTokens: 4000, subagentOutputTokens: 1000, subagentTurnCount: 3, subagentCount: 1 }
        : oneSession,
      bySubagentType: [],
      subagentBlindAgents: ['cursor'],
    }),
    // The design agents have their figures, and spent nothing.
    empty: () => ({
      kpis: nothing,
      designAgents: {
        totals: { costUsd: 0, toolCallCount: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0 },
        byModelEffort: [],
      },
    }),
    emptyLive: (now) => ({ rangeStartMs: now - 2 * HOUR, kpis: nothing }),
    restarting: () => ({ kpis: nothing, indexRestarting: true }),
    // An agent that reports neither a cost nor a model.
    noCostNoModel: (now) => ({
      rangeStartMs: now - 3 * HOUR,
      kpis: {
        ...nothing, totalInputTokens: 5000, totalOutputTokens: 2000, totalTokens: 7000,
        sessionCount: 2, toolCallCount: 12, linesAdded: 10, linesRemoved: 2, filesChanged: 3, totalDurationMs: HOUR,
        turnInputTokens: 4000, turnOutputTokens: 1500, cacheCreationTokens: 100, cacheReadTokens: 900,
        burnRateTokensPerHour: 1800,
      },
      tokenSeries: [
        {
          bucketStartMs: now - 2 * HOUR, inputTokens: 2000, outputTokens: 800, cacheCreationTokens: 50, cacheReadTokens: 400,
          allocatedCostUsd: 0, turnCount: 3,
        },
        {
          bucketStartMs: now - HOUR, inputTokens: 2000, outputTokens: 700, cacheCreationTokens: 50, cacheReadTokens: 500,
          allocatedCostUsd: 0, turnCount: 4,
        },
      ],
      costSeries: [{
        bucketStartMs: now - DAY, costUsd: 0, inputTokens: 5000, outputTokens: 2000, sessionCount: 2,
        byModel: [{ modelId: null, costUsd: 0, inputTokens: 5000, outputTokens: 2000 }],
      }],
      byModel: [{ modelId: null, modelDisplayName: null, inputTokens: 5000, outputTokens: 2000, costUsd: 0, sessionCount: 2 }],
      byAgent: [{ agent: 'aider', inputTokens: 5000, outputTokens: 2000, costUsd: 0, sessionCount: 2 }],
      byEffort: [{ effort: null, inputTokens: 5000, outputTokens: 2000, costUsd: 0, sessionCount: 2 }],
    }),
  };

  // Kept here, so that a test which took the figures of the mock for a while can come back to these.
  window.__seededStats = (scope, period) => {
    const now = Date.now();
    return {
      scope, period, rangeStartMs: now - HOUR, rangeEndMs: now, bucketSizeMs: HOUR, costBucketSizeMs: DAY,
      generatedAtMs: now, previousKpis: null, tokenSeries: [], costSeries: [], byModel: [], byAgent: [], byEffort: [],
      ...payloads['${PAYLOAD}'](now, period),
    };
  };
  window.electronAPI.usage.__dashboardStatsFixture = window.__seededStats;
})();
