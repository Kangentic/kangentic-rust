(jobs) => {
  // Puts these jobs in place of the background calls of the mock. All its other figures stay.
  const usage = window.electronAPI.usage;
  const original = usage.getDashboardStats.bind(usage);
  const now = new Date();
  const dayStartMs = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  usage.getDashboardStats = async (...given) => {
    const stats = await original(...given);
    const byJob = jobs.map((job) => ({
      ...job,
      models: [{ agent: 'claude', modelId: 'claude-haiku-5-5', calls: job.calls }],
      failedCalls: 0,
      cacheCreationInputTokens: 0,
      cacheReadInputTokens: 0,
      durationMs: 1000,
    }));
    const totals = {
      calls: 0, failedCalls: 0, reportedCalls: 0, inputTokens: 0, cacheCreationInputTokens: 0,
      cacheReadInputTokens: 0, outputTokens: 0, costUsd: null, durationMs: 0,
    };
    for (const job of byJob) {
      for (const name of ['calls', 'reportedCalls', 'inputTokens', 'outputTokens', 'durationMs']) totals[name] += job[name];
      if (job.costUsd !== null) totals.costUsd = (totals.costUsd ?? 0) + job.costUsd;
    }
    stats.background = { totals, byJob, byDay: byJob.map((job) => ({ dayStartMs, ...job })) };
    return stats;
  };
}
