import { i18n } from '@lingui/core';
import { createElement } from 'react';
import { drawn } from '../../../../../../../scripts/port-record-page';
import {
  backgroundCallsTitle, backgroundJobTitle, backgroundMetricText, backgroundModelLabel, backgroundModelLine, formatAverageCallTime, formatCallCount,
  legendColumns, rankBackgroundJobs,
} from '../../../../../../../src/renderer/components/stats/background-display';
import { PERIOD_OPTIONS } from '../../../../../../../src/renderer/components/stats/period-options';
import { buildMonthOptions, customWindowLabel } from '../../../../../../../src/renderer/components/stats/StatsCustomRangePicker';
import {
  deltaPercent, deriveBurnRateSeries, deriveCacheHitRateSeries, deriveModelStack, fitRatioDomain, foldBreakdownForDonut, formatBucketLabel, isModelStackEmpty,
  rankSlicesByMetric, resolveCacheReadShare, resolveCoveredAverageMs, resolveDisplayCost, resolveTokenBuckets, selectLiveSessionIds, useStatsData, visibleSlices,
} from '../../../../../../../src/renderer/components/stats/useStatsData';
import type { BreakdownEntry, StatsDerivedData } from '../../../../../../../src/renderer/components/stats/useStatsData';
import { translateText } from '../../../../../../../src/renderer/i18n/translate';
import { useUsageDashboardStore } from '../../../../../../../src/renderer/stores/usage-dashboard-store';
import type { UsageMetricMode } from '../../../../../../../src/renderer/stores/usage-dashboard-store';
import type { BackgroundCallTotals, BackgroundJobUsage, BackgroundModelCount, CostSeriesPoint, UsageDashboardStats } from '../../../../../../../src/shared/types';
import { NOW, PAYLOADS, UNREPORTED, callTotals } from './usage-data';

const METRICS: UsageMetricMode[] = ['cost', 'tokens'];
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** What the hook hands to the screen that draws `payload`. */
const derived = (payload: UsageDashboardStats | null, metric: UsageMetricMode): Omit<StatsDerivedData, 'payload'> => {
  useUsageDashboardStore.setState(payload ? { activeKey: 'shown', cache: { shown: { payload, fetchedAt: 0 } } } : { activeKey: null, cache: {} });
  let data: StatsDerivedData | undefined;
  const Reader = () => {
    data = useStatsData(metric);
    return null;
  };
  drawn(createElement(Reader));
  const { payload: _, ...rest } = data as StatsDerivedData;
  return rest;
};

const inLanguage = <Result,>(locale: string, call: () => Result): Result => {
  i18n.loadAndActivate({ locale, messages: {} });
  try {
    return call();
  } finally {
    i18n.activate('en');
  }
};

const entry = (id: string | null, tokens: number, costUsd = 0, label: string | null = id): BreakdownEntry => ({ id, label, inputTokens: tokens, outputTokens: tokens / 4, costUsd });
const seven = Array.from({ length: 7 }, (_, index) => entry(`model-${index}`, 1000 - index, index));
const breakdowns: BreakdownEntry[][] = [
  [], [entry('empty', 0)], [entry('paid', 0, 2910)], [entry('one', 1, 0, null), entry(null, 5, 1, 'not shown'), entry('two', 0.5)],
  seven, [...seven, entry('eight', 3, 0.1), entry(null, 2)], [entry(null, 9), ...seven], [entry('minus', -5, 0), entry('paid back', -5, 1)],
  [entry('twice', 5), entry('twice', 4, 0, 'The second')],
];

const bucket = (byModel: [string | null, number, number][]): CostSeriesPoint => ({
  bucketStartMs: NOW, costUsd: 0, inputTokens: 0, outputTokens: 0, sessionCount: 0, byModel: byModel.map(([modelId, costUsd, tokens]) => ({ modelId, costUsd, inputTokens: tokens, outputTokens: 1 })),
});
const stacked: [CostSeriesPoint[], BreakdownEntry[], UsageMetricMode][] = METRICS.flatMap((metric): [CostSeriesPoint[], BreakdownEntry[], UsageMetricMode][] => [
  [[], [], metric], [[bucket([['one', 1, 2]])], [], metric], [[bucket([['model-6', 1.5, 30], ['model-0', 2, 9], ['gone', 0.25, 4]])], seven, metric],
  [[bucket([['one', 1, 900], ['switched', 0, 70], [null, 3, 5]]), bucket([])], [entry('one', 900)], metric],
  [[bucket([['one', 1, 900], [null, 3, 5], ['one', 1, 1]])], [entry('one', 900), entry(null, 5)], metric], [[bucket([['twice', 1, 2]])], [entry('twice', 5), entry('twice', 4)], metric],
]);

const moments: [number, number][] = [
  [Date.UTC(2026, 0, 31, 23, 5), HOUR], [Date.UTC(2026, 0, 31, 23, 5), DAY], [Date.UTC(2026, 6, 4, 12), 5 * 60_000], [Date.UTC(2026, 6, 4), 7 * DAY], [Date.UTC(2026, 10, 1, 4, 30), DAY - 1],
  [Date.UTC(2026, 2, 8, 7), DAY], [0, HOUR], [NOW + 0.9, HOUR], [-1.5, HOUR], [Date.UTC(9999, 10, 30), DAY], [8.64e15 + 1, DAY], [Number.NaN, HOUR],
];
const LANGUAGES = ['en', 'de', 'ja'];
const labelled = moments.flatMap(([start, size]) => LANGUAGES.map((locale): [number, number, string] => [start, size, locale]));

// The first of a month in New York and in UTC.
const firsts = (hour: number): number[][] => [
  [Date.UTC(2026, 4, 1, hour), Date.UTC(2026, 5, 1, hour)], [Date.UTC(2026, 4, 1, hour), Date.UTC(2026, 7, 1, hour)], [Date.UTC(2025, 10, 1, hour), Date.UTC(2026, 1, 1, hour + (hour ? 1 : 0))],
  [Date.UTC(2025, 11, 1, hour + (hour ? 1 : 0)), Date.UTC(2026, 0, 1, hour + (hour ? 1 : 0))], [Date.UTC(2026, 4, 15), Date.UTC(2026, 4, 20)],
];
const windows = (hour: number) => firsts(hour).flatMap(([sinceMs, untilMs]) => LANGUAGES.map((locale): [{ sinceMs: number; untilMs: number }, string] => [{ sinceMs, untilMs }, locale]));

const session = (id: string, status: string, more: Record<string, unknown> = {}) => ({ id, projectId: 'p1', status, ...more });
const sessions = [
  session('running', 'running'), session('queued', 'queued', { transient: false }), session('suspended', 'suspended'), session('exited', 'exited'), session('elsewhere', 'running', { projectId: 'p2' }),
  session('command-terminal', 'running', { transient: true }), session('workflow', 'running', { transient: true, workflowId: 'w' }), session('shell', 'running', { shellFor: { kind: 'task', taskId: 't' } }),
  session('design', 'running', { designAgentFor: 't' }), session('nobody', 'running', { workflowId: null, shellFor: null, designAgentFor: null }),
];

const calls = [
  callTotals(), callTotals(UNREPORTED), callTotals({ calls: 0 }), callTotals({ calls: 1, reportedCalls: 1 }), callTotals({ calls: 1234, failedCalls: 1050, reportedCalls: 1100, inputTokens: 1_234_567 }),
  callTotals({ calls: 1, failedCalls: 1, reportedCalls: 0, costUsd: null }), callTotals({ costUsd: 0 }), callTotals({ costUsd: null }), callTotals({ durationMs: 4 * 3_700_000 }),
];
const model = (agent: string, modelId: string | null, count = 1): BackgroundModelCount => ({ agent, modelId, calls: count });
const ranOn: BackgroundModelCount[][] = [
  [], [model('codex', null)], [model('claude', 'claude-sonnet-5-5', 9), model('claude', 'claude-haiku-5-5', 6), model('claude', 'claude-sonnet-5-5[1m]')],
  [model('codex', null), model('claude', null), model('codex', 'gpt-6-codex'), model('nobody', '')], [model('claude', 'claude-opus-4-1-20250805')],
];
const job = (name: string, changes: Partial<BackgroundCallTotals> = {}) => ({ job: name, models: [], ...callTotals(changes) }) as unknown as BackgroundJobUsage;
const jobs = [
  [], PAYLOADS.week().background?.byJob ?? [],
  [job('task_title', { costUsd: 0.05, calls: 3 }), job('workflow_step', { costUsd: 0.05, calls: 3 }), job('task_summary', { costUsd: 0.05, calls: 9 })],
  [job('terminal_name', { ...UNREPORTED, calls: 9 }), job('condition_check', { costUsd: 0, calls: 1 })],
  [job('git_draft', { ...UNREPORTED, calls: 2 }), job('terminal_name', { ...UNREPORTED, calls: 2 }), job('workflow_step', { ...UNREPORTED, calls: 2 }), job('task_title', { ...UNREPORTED, calls: 5 })],
  [job('task_summary', { costUsd: null, inputTokens: 900_000, calls: 20 }), job('task_title', { costUsd: 0.01, calls: 1 })], [job('condition_check'), job('of_a_later_version'), job('git_draft')],
];

const legends: [number[], number, number][] = [
  [[140, 130, 150, 130], 650, 20], [[], 100, 20], [[150, 140, 150, 140], 574, 20], [[130, 120, 135, 135, 120, 135], 650, 20], [[400, 100, 100], 380, 20], [[100], 99, 20], [[100], 100, 20], [[0, 0], 0, 0], [[50, 50], 0, 20],
  ...[2, 3, 5, 7].flatMap((count) => [100, 211, 322, 470, 618, 803].map((available): [number[], number, number] => [Array.from({ length: count }, () => 140.5), available, 20])),
];

const payloads = Object.values(PAYLOADS).map((make) => make());

export const stats = {
  'stats-derived': { call: derived, inputs: [...payloads, null].flatMap((payload) => METRICS.map((metric): [UsageDashboardStats | null, UsageMetricMode] => [payload, metric])) },
  'stats-derived-new-york': { call: derived, timeZone: 'America/New_York', inputs: [[PAYLOADS.live(), 'cost'], [PAYLOADS.week(), 'tokens']] as [UsageDashboardStats, UsageMetricMode][] },
  'stats-fold': { call: foldBreakdownForDonut, inputs: breakdowns.map((entries): [BreakdownEntry[]] => [entries]) },
  'stats-slices': {
    call: (entries: BreakdownEntry[], byCost: boolean) => {
      const slices = foldBreakdownForDonut(entries);
      return [visibleSlices(slices, byCost), rankSlicesByMetric(slices, byCost)].map((shown) => shown.map((slice) => slice.id));
    },
    inputs: breakdowns.flatMap((entries) => [true, false].map((byCost): [BreakdownEntry[], boolean] => [entries, byCost])),
  },
  'stats-model-stack': {
    call: (series: CostSeriesPoint[], entries: BreakdownEntry[], metric: UsageMetricMode) => {
      const stack = deriveModelStack(series, foldBreakdownForDonut(entries), metric, (start) => `at ${start}`);
      return [stack, isModelStackEmpty(stack)];
    },
    inputs: stacked,
  },
  'stats-burn-rate': {
    call: (size: number) => deriveBurnRateSeries(PAYLOADS.live().tokenSeries.slice(0, 2), size, 'tokens').map((point) => point.y),
    inputs: [[HOUR], [300_000], [0], [0.5], [-3], [7 * DAY]] as [number][],
  },
  'stats-ratio-domain': {
    call: (rates: number[]) => fitRatioDomain(rates.map((y, x) => ({ x, y }))),
    inputs: [[], [0.96, 0.99], [1], [0], [0, 1], [0.5, 0.5], [0.002, 0.004], [0.3, 0.9, 0.4]].map((rates): [number[]] => [rates]),
  },
  'stats-hit-rate': {
    call: (counts: [number, number, number][]) => deriveCacheHitRateSeries(counts.map(([cacheReadTokens, cacheCreationTokens, inputTokens], bucketStartMs) => (
      { bucketStartMs, inputTokens, outputTokens: 7, cacheCreationTokens, cacheReadTokens, allocatedCostUsd: 0, turnCount: 1 }))),
    inputs: [[[]], [[[90, 5, 5], [0, 0, 0], [0, 3, 0], [7, 0, 0]]]] as [[number, number, number][]][],
  },
  'stats-delta': {
    call: deltaPercent,
    inputs: [[5, 4], [5, null], [5, undefined], [5, 0], [5, -2], [0, 4], [1, 3]] as [number, number | null | undefined][],
  },
  'stats-bucket-label': { call: (start: number, size: number, locale: string) => inLanguage(locale, () => formatBucketLabel(start, size)), inputs: labelled },
  'stats-bucket-label-new-york': { call: (start: number, size: number, locale: string) => inLanguage(locale, () => formatBucketLabel(start, size)), timeZone: 'America/New_York', inputs: labelled },
  'stats-window-label': { call: (window: { sinceMs: number; untilMs: number }, locale: string) => inLanguage(locale, () => customWindowLabel(window)), inputs: windows(0) },
  'stats-window-label-new-york': { call: (window: { sinceMs: number; untilMs: number }, locale: string) => inLanguage(locale, () => customWindowLabel(window)), timeZone: 'America/New_York', inputs: windows(4) },
  'stats-months': { call: buildMonthOptions, now: '2026-03-31T23:30:00.000Z', inputs: [[]] },
  'stats-months-new-york': { call: buildMonthOptions, now: '2026-03-01T03:30:00.000Z', timeZone: 'America/New_York', inputs: [[]] },
  'stats-cost': {
    call: resolveDisplayCost,
    inputs: [[false, 3044.96, 1016.67, 1020.1], [false, 12.5, 0, 0], [true, 500, 20, 3.25], [false, 0.1, 0.3, 0.2]].map(([isLivePeriod, ledgerCostUsd, liveLedgerBaselineCostUsd, liveOverlayCostUsd]) => (
      [{ isLivePeriod, ledgerCostUsd, liveLedgerBaselineCostUsd, liveOverlayCostUsd }] as Parameters<typeof resolveDisplayCost>)),
  },
  'stats-token-buckets': {
    call: (kpis: UsageDashboardStats['kpis'] | null) => {
      const buckets = resolveTokenBuckets(kpis);
      return [buckets, resolveCacheReadShare(buckets)];
    },
    inputs: [[null], ...[PAYLOADS.week().kpis, PAYLOADS.empty().kpis, { ...PAYLOADS.empty().kpis, cacheReadTokens: 5 }, { ...PAYLOADS.empty().kpis, turnOutputTokens: 5 }].map((kpis) => [kpis])] as [UsageDashboardStats['kpis'] | null][],
  },
  'stats-average': { call: resolveCoveredAverageMs, inputs: [[3000, 2], [3000, 0], [0, 5], [10, 3]] as [number, number][] },
  'stats-live-sessions': {
    call: (rows: unknown, options: Parameters<typeof selectLiveSessionIds>[1]) => [...selectLiveSessionIds(rows as Parameters<typeof selectLiveSessionIds>[0], options)],
    inputs: ([[true, 'all', null], [true, 'all', 'p1'], [true, 'project', 'p1'], [true, 'project', 'p2'], [true, 'project', null], [false, 'all', null]] as [boolean, 'all' | 'project', string | null][])
      .map(([includeLive, scopeKind, effectiveProjectId]) => [sessions, { includeLive, scopeKind, effectiveProjectId }] as [unknown, Parameters<typeof selectLiveSessionIds>[1]]),
  },
  'stats-periods': { call: () => PERIOD_OPTIONS.map(({ value, label }) => [value, translateText(label)]), inputs: [[]] },
  'background-metric': { call: backgroundMetricText, inputs: calls.flatMap((totals) => METRICS.map((metric): [BackgroundCallTotals, UsageMetricMode] => [totals, metric])) },
  'background-models': { call: (models: BackgroundModelCount[]) => [models.map(backgroundModelLabel), backgroundModelLine(models)], inputs: ranOn.map((models): [BackgroundModelCount[]] => [models]) },
  'background-count': { call: formatCallCount, inputs: [[0], [1], [2], [1234], [1_000_000]] as [number][] },
  'background-average': { call: formatAverageCallTime, inputs: [[7600, 4], [150_000, 1], [0, 0], [59_999, 1], [60_000, 1], [59_960, 1], [250, 1], [350, 1], [0, 3]] as [number, number][] },
  'background-title': { call: backgroundCallsTitle, inputs: calls.flatMap((totals) => ranOn.map((models): [BackgroundCallTotals, BackgroundModelCount[]] => [totals, models])) },
  'background-job-title': { call: backgroundJobTitle, inputs: ranOn.map((models): [string, BackgroundCallTotals, BackgroundModelCount[]] => ['Task summaries', callTotals(), models]) },
  'background-rank': {
    call: (byJob: BackgroundJobUsage[], metric: UsageMetricMode) => rankBackgroundJobs(byJob, metric).map(({ usage, value }) => [usage.job, value]),
    inputs: jobs.flatMap((byJob) => METRICS.map((metric): [BackgroundJobUsage[], UsageMetricMode] => [byJob, metric])),
  },
  'background-legend': { call: legendColumns, inputs: legends },
};
