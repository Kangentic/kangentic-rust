// What the running agent has used, with one limit.
window.electronAPI.sessions.getUsage = async () => ({
  'session-one': {
    model: { id: 'claude-sonnet', displayName: 'Claude Sonnet' },
    contextWindow: {
      usedPercentage: 25, usedTokens: 1500, cacheTokens: 0, totalInputTokens: 1000, totalOutputTokens: 500, contextWindowSize: 200000,
    },
    cost: { totalCostUsd: 0.01, totalDurationMs: 5000 },
    rateLimits: [{
      id: 'seven-day', label: '7d weekly', iconKind: 'period', usedPercentage: 41,
      resetsAt: Math.floor(Date.now() / 1000) + 86400 * 5, windowDurationSeconds: 7 * 24 * 60 * 60,
    }],
  },
});
