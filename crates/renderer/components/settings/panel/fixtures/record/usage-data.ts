// Made-up answers of the usage read, for the functions and for the screens that draw them.
import type { BackgroundCallJob, BackgroundCallTotals, BackgroundUsage, UsageDashboardStats, UsageKpis } from '../../../../../../../src/shared/types';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/** Tuesday, 15:20 in UTC. */
export const NOW = Date.UTC(2026, 5, 9, 15, 20);

/** Numbers that look random and are the same on every run. */
const noise = (index: number, size: number): number => ((index * 7919 + 104729) % 1000) * size / 1000;

export const kpis = (changes: Partial<UsageKpis> = {}): UsageKpis => ({
  totalCostUsd: 184.327, costKnown: true, totalInputTokens: 900_000, totalOutputTokens: 120_000, totalTokens: 1_020_000,
  sessionCount: 42, toolCallCount: 3127, linesAdded: 5210, linesRemoved: 1834, filesChanged: 97, compactionCount: 3,
  totalDurationMs: 30 * HOUR, activeMs: 14.2 * HOUR, waitingMs: 3.1 * HOUR, activeSessionsCovered: 38,
  turnInputTokens: 812_345, turnOutputTokens: 401_222, cacheCreationTokens: 3_400_000, cacheReadTokens: 91_234_567,
  subagentInputTokens: 60_000, subagentOutputTokens: 42_000, subagentCacheCreationTokens: 300_000, subagentCacheReadTokens: 4_100_000,
  subagentTurnCount: 211, subagentCount: 17, subagentNestedCount: 2, burnRateTokensPerHour: 7222.4, burnRateUsdPerHour: 1.0972,
  ...changes,
});

const models: [string | null, string | null, number][] = [
  ['claude-opus-5-5', 'Opus 5.5', 6], ['claude-sonnet-5-5', 'Sonnet 5.5', 3], ['gpt-6-codex', null, 1.5], [null, null, 0.4],
];

const costSeries = (start: number, step: number, count: number): UsageDashboardStats['costSeries'] => Array.from({ length: count }, (_, index) => {
  const byModel = models.filter((_model, place) => (index + place) % 4 !== 3).map(([modelId, , weight], place) => ({
    modelId, costUsd: noise(index + place, weight), inputTokens: Math.round(noise(index * 2 + place, weight * 9000)), outputTokens: Math.round(noise(index + place * 3, weight * 3000)),
  }));
  const sum = (key: 'costUsd' | 'inputTokens' | 'outputTokens') => byModel.reduce((total, model) => total + model[key], 0);
  return { bucketStartMs: start + index * step, costUsd: sum('costUsd'), inputTokens: sum('inputTokens'), outputTokens: sum('outputTokens'), sessionCount: index % 5, byModel };
});

const tokenSeries = (start: number, step: number, count: number): UsageDashboardStats['tokenSeries'] => Array.from({ length: count }, (_, index) => {
  const quiet = index % 6 === 5;
  const of = (place: number, size: number) => (quiet ? 0 : Math.round(noise(index * 3 + place, size)));
  return {
    bucketStartMs: start + index * step, inputTokens: of(0, 41_000), outputTokens: of(1, 17_000), cacheCreationTokens: of(2, 160_000), cacheReadTokens: of(3, 5_000_000),
    allocatedCostUsd: quiet ? 0 : noise(index, 9.5), turnCount: index,
  };
});

export const callTotals = (changes: Partial<BackgroundCallTotals> = {}): BackgroundCallTotals => ({
  calls: 4, failedCalls: 0, reportedCalls: 4, inputTokens: 8000, cacheCreationInputTokens: 400, cacheReadInputTokens: 4000,
  outputTokens: 180, costUsd: 0.0125, durationMs: 7600, ...changes,
});

/** A set of calls whose agent reported nothing. */
export const UNREPORTED: Partial<BackgroundCallTotals> = {
  reportedCalls: 0, inputTokens: 0, outputTokens: 0, cacheCreationInputTokens: 0, cacheReadInputTokens: 0, costUsd: null,
};

const haiku = { agent: 'claude', modelId: 'claude-haiku-5-5' };
const sonnet = { agent: 'claude', modelId: 'claude-sonnet-5-5' };
const codex = { agent: 'codex', modelId: null };

const job = (name: BackgroundCallJob, changes: Partial<BackgroundCallTotals>, who = [haiku]) => {
  const totals = callTotals(changes);
  return { ...totals, job: name, models: totals.calls > 0 ? who.map((model, index) => ({ ...model, calls: totals.calls - index })) : [] };
};

const background = (): BackgroundUsage => ({
  totals: callTotals({ calls: 1251, failedCalls: 3, reportedCalls: 1249, inputTokens: 96_400, outputTokens: 5128, costUsd: 0.2675, durationMs: 1251 * 2150 }),
  byJob: [
    job('condition_check', { calls: 1200, failedCalls: 3, inputTokens: 44_000, outputTokens: 900, costUsd: 0.07 }),
    job('workflow_step', { inputTokens: 8000, costUsd: 0.0075 }, [haiku, { ...haiku, modelId: 'claude-haiku-5-5[1m]' }, sonnet]),
    job('task_summary', { calls: 9, inputTokens: 32_000, outputTokens: 3000, costUsd: 0.15, durationMs: 9 * 66_000 }, [sonnet]),
    job('task_title', { calls: 36, reportedCalls: 36, inputTokens: 12_400, outputTokens: 1048, costUsd: 0.04 }),
    job('terminal_name', { ...UNREPORTED, calls: 2 }, [codex]),
    job('git_draft', { ...UNREPORTED, calls: 0, costUsd: 0 }),
  ],
  byDay: [
    { ...job('condition_check', { calls: 700, failedCalls: 3, inputTokens: 24_000, costUsd: 0.04 }), dayStartMs: Date.UTC(2026, 5, 9) },
    { ...job('terminal_name', { ...UNREPORTED, calls: 2 }, [codex]), dayStartMs: Date.UTC(2026, 5, 9) },
    { ...job('condition_check', { calls: 1, costUsd: 0.004 }), dayStartMs: Date.UTC(2026, 5, 8) },
    { ...job('task_summary', { calls: 9, inputTokens: 32_000, outputTokens: 3000, costUsd: 0.15, durationMs: 9 * 66_000 }, [sonnet, haiku]), dayStartMs: Date.UTC(2026, 4, 30) },
  ],
});

const designModels: [string | null, string | null, string | null, string | null, number][] = [
  ['claude', 'claude-opus-5-5', 'Opus 5.5', 'high', 9.4], ['claude', 'claude-sonnet-5-5', 'Sonnet 5.5', null, 2.2], [null, null, null, null, 0.1],
];

const base = (): UsageDashboardStats => ({
  scope: { kind: 'project', projectId: 'one' }, period: 'week', rangeStartMs: Date.UTC(2026, 5, 8), rangeEndMs: NOW, bucketSizeMs: HOUR, costBucketSizeMs: DAY,
  generatedAtMs: NOW, kpis: kpis(), previousKpis: kpis({ totalCostUsd: 140.5, turnInputTokens: 1_000_000, sessionCount: 50, burnRateUsdPerHour: 1.0972, burnRateTokensPerHour: 0 }),
  tokenSeries: tokenSeries(Date.UTC(2026, 5, 8), HOUR, 26), costSeries: costSeries(Date.UTC(2026, 5, 3), DAY, 7), tokenModelSeries: costSeries(Date.UTC(2026, 5, 8), HOUR, 26),
  byModel: models.map(([modelId, modelDisplayName, weight], index) => ({
    modelId, modelDisplayName, inputTokens: Math.round(weight * 81_234), outputTokens: Math.round(weight * 20_111), costUsd: weight * 15.3, sessionCount: 9 - index,
  })),
  byAgent: [
    { agent: 'claude', inputTokens: 700_000, outputTokens: 350_000, costUsd: 170.1, sessionCount: 30 }, { agent: 'codex', inputTokens: 90_000, outputTokens: 41_000, costUsd: 14.2, sessionCount: 11 },
    { agent: null, inputTokens: 0, outputTokens: 0, costUsd: 0.03, sessionCount: 1 },
  ],
  byEffort: [
    { effort: null, inputTokens: 500_000, outputTokens: 250_000, costUsd: 90, sessionCount: 20 }, { effort: 'xhigh', inputTokens: 300_000, outputTokens: 150_000, costUsd: 94.3, sessionCount: 12 },
  ],
  bySubagentType: [
    { agentType: 'Explore', inputTokens: 40_000, outputTokens: 30_000, cacheCreationTokens: 200_000, cacheReadTokens: 3_000_000, turnCount: 150, subagentCount: 12, nestedTurnCount: 9, nestedSubagentCount: 2, maxSpawnDepth: 2 },
    { agentType: null, inputTokens: 20_000, outputTokens: 12_000, cacheCreationTokens: 100_000, cacheReadTokens: 1_100_000, turnCount: 61, subagentCount: 5, nestedTurnCount: 0, nestedSubagentCount: 0, maxSpawnDepth: null },
  ],
  subagentBlindAgents: ['codex'], liveLedgerBaseline: { costUsd: 2.5 }, earliestTurnMs: Date.UTC(2026, 3, 1), background: background(),
  designAgents: {
    totals: { costUsd: 11.7, toolCallCount: 240, inputTokens: 81_000, outputTokens: 40_500, sessionCount: 6 },
    byModelEffort: designModels.map(([agent, modelId, modelDisplayName, effort, costUsd], index) => ({
      agent, modelId, modelDisplayName, effort, costUsd, toolCallCount: 80 - index, inputTokens: Math.round(costUsd * 6000), outputTokens: Math.round(costUsd * 3000), sessionCount: 3 - index,
    })),
  },
});

/** One answer of the core for each way the dashboard can look. */
export const PAYLOADS = {
  week: (): UsageDashboardStats => base(),
  live: (): UsageDashboardStats => ({
    ...base(), period: 'live', rangeStartMs: NOW - 2 * HOUR, bucketSizeMs: 5 * MINUTE, costBucketSizeMs: 5 * MINUTE, tokenSeries: tokenSeries(NOW - 2 * HOUR, 5 * MINUTE, 24),
    costSeries: [], tokenModelSeries: costSeries(NOW - 2 * HOUR, 5 * MINUTE, 24), previousKpis: null, liveLedgerBaseline: { costUsd: 0 },
  }),
  /** Every project over a year, with more models than colors. */
  all: (): UsageDashboardStats => ({
    ...base(), scope: { kind: 'all' }, period: 'all', rangeStartMs: Date.UTC(2026, 2, 16), bucketSizeMs: 7 * DAY, costBucketSizeMs: 7 * DAY, previousKpis: null,
    tokenSeries: tokenSeries(Date.UTC(2026, 2, 16), 7 * DAY, 13), costSeries: costSeries(Date.UTC(2026, 2, 16), 7 * DAY, 13), tokenModelSeries: undefined,
    byModel: Array.from({ length: 9 }, (_, index) => ({ modelId: `model-${index}`, modelDisplayName: `Model ${index}`, inputTokens: (9 - index) * 1000, outputTokens: 500, costUsd: index * 1.5, sessionCount: 1 })),
    bySubagentType: [], subagentBlindAgents: ['codex', 'gemini'], designAgents: undefined, background: undefined, earliestTurnMs: Date.UTC(2026, 0, 5), indexRestarting: true,
    skippedProjects: [{ projectId: 'three', projectName: 'Gone' }, { projectId: 'four', projectName: 'Away' }],
    perProject: [
      { projectId: 'one', projectName: 'Alpha', inputTokens: 700_000, outputTokens: 300_000, cacheReadTokens: 80_000_000, costUsd: 150.5, sessionCount: 30, toolCallCount: 2100, linesAdded: 5000, linesRemoved: 1800, filesChanged: 80, totalDurationMs: 20 * HOUR, activeMs: 11 * HOUR, waitingMs: 2 * HOUR, activeSessionsCovered: 28, lastActiveMs: NOW - 5 * MINUTE, topAgent: 'claude' },
      { projectId: 'two', projectName: 'Beta', inputTokens: 112_000, outputTokens: 101_000, cacheReadTokens: 11_000_000, costUsd: 33.8, sessionCount: 12, toolCallCount: 1027, linesAdded: 210, linesRemoved: 34, filesChanged: 17, totalDurationMs: 10 * HOUR, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0, lastActiveMs: NOW - 50 * DAY, topAgent: null },
      { projectId: 'five', projectName: 'Empty', inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, costUsd: 0, sessionCount: 0, toolCallCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, totalDurationMs: 0, activeMs: 0, waitingMs: 0, activeSessionsCovered: 0, lastActiveMs: null, topAgent: null },
    ],
  }),
  /** Tokens, and an agent that reports no cost. */
  tokensOnly: (): UsageDashboardStats => ({
    ...base(), kpis: kpis({ totalCostUsd: 0, costKnown: false, burnRateUsdPerHour: null }), costSeries: costSeries(Date.UTC(2026, 5, 3), DAY, 7).map((point) => ({
      ...point, costUsd: 0, byModel: point.byModel.map((model) => ({ ...model, costUsd: 0 })),
    })), byModel: base().byModel.map((model) => ({ ...model, costUsd: 0 })), subagentBlindAgents: [],
  }),
  /** A project where nothing ran. */
  empty: (): UsageDashboardStats => ({
    ...base(), kpis: Object.fromEntries(Object.entries(kpis()).map(([name, value]) => [name, name.startsWith('burnRate') ? null : typeof value === 'number' ? 0 : false])) as unknown as UsageKpis,
    previousKpis: null, tokenSeries: [], costSeries: [], tokenModelSeries: [], byModel: [], byAgent: [], byEffort: [], bySubagentType: [], subagentBlindAgents: [], liveLedgerBaseline: { costUsd: 0 },
    earliestTurnMs: null, background: { totals: callTotals({ ...UNREPORTED, calls: 0, durationMs: 0 }), byJob: [], byDay: [] }, designAgents: undefined,
  }),
};

export type PayloadName = keyof typeof PAYLOADS;
