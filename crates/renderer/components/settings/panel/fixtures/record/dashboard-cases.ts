// What the usage dashboard shows, case by case. The page of the port reads it too, so it imports only data.
import type { UsageMetricMode } from '../../../../../../../src/renderer/stores/usage-dashboard-store';
import type { Project, Session, SessionUsage, UsageCustomWindow, UsageDashboardStats, UsageDayDrill, UsageStatsScopeKind, UsageTimePeriod } from '../../../../../../../src/shared/types';
import { callTotals, kpis, PAYLOADS, UNREPORTED } from './usage-data';

/** What the stores hold when the dashboard draws. */
export interface DashboardCase {
  name: string;
  payload: UsageDashboardStats | null;
  metric: UsageMetricMode;
  period: UsageTimePeriod;
  scopeKind: UsageStatsScopeKind;
  viewedProjectId: string | null;
  drill: UsageDayDrill | null;
  customWindow: UsageCustomWindow | null;
  error: string | null;
  indexRestarting: boolean;
  projects: Project[];
  currentProjectId: string | null;
  sessions: Session[];
  sessionUsage: Record<string, SessionUsage>;
}

const project = (id: string, name: string, position: number): Project => ({
  id, name, path: `C:\\Users\\dev\\${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null, position,
  last_opened: '2026-06-09T12:00:00.000Z', created_at: '2026-01-05T12:00:00.000Z',
});
const projects = [project('one', 'Alpha', 0), project('two', 'Beta', 1), project('five', 'Empty', 2)];

export const session = (id: string, projectId: string): Session => ({
  id, taskId: `task-${id}`, projectId, pid: null, status: 'running', shell: 'pwsh', cwd: `C:\\Users\\dev\\${projectId}`, startedAt: '2026-06-09T15:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null,
});
export const usage = (totalCostUsd: number): SessionUsage => ({
  contextWindow: { usedPercentage: 10, usedTokens: 20_000, cacheTokens: 15_000, totalInputTokens: 40_000, totalOutputTokens: 5000, contextWindowSize: 200_000 },
  cost: { totalCostUsd, totalDurationMs: 60_000 },
  model: { id: 'claude-opus-5-5', displayName: 'Opus 5.5' },
});

// Noon in UTC is the same day in every zone this can run in, and the middle of a month is in that month.
const noon = (year: number, month: number, day: number) => Date.UTC(year, month, day, 12);

/** With days that every zone calls the same, and no project whose last use is told from now. */
const steady = (payload: UsageDashboardStats): UsageDashboardStats => ({
  ...payload,
  background: payload.background && { ...payload.background, byDay: payload.background.byDay.map((day) => ({ ...day, dayStartMs: day.dayStartMs + 12 * 3_600_000 })) },
  perProject: payload.perProject?.map((row) => ({ ...row, lastActiveMs: null })),
});

const base: Omit<DashboardCase, 'name' | 'payload'> = {
  metric: 'cost', period: 'week', scopeKind: 'project', viewedProjectId: null, drill: null, customWindow: null, error: null, indexRestarting: false,
  projects, currentProjectId: 'one', sessions: [], sessionUsage: {},
};
const running = { sessions: [session('first', 'one'), session('second', 'two')], sessionUsage: { first: usage(4.75), second: usage(1.5), gone: usage(9) } };
const make = (name: string, payload: UsageDashboardStats | null, changes: Partial<DashboardCase> = {}): DashboardCase => ({ ...base, name, payload: payload && steady(payload), ...changes });

const DAY = 86_400_000;
const FIVE_MINUTES = 300_000;
/** A week with nothing to draw but its tiles. */
const tiles = (changes: Partial<UsageDashboardStats>): UsageDashboardStats => ({
  ...PAYLOADS.week(), tokenSeries: [], costSeries: [], tokenModelSeries: [], byModel: [], byAgent: [], byEffort: [], bySubagentType: [], background: undefined, designAgents: undefined, ...changes,
});
const unreported: UsageDashboardStats['background'] = {
  totals: callTotals({ ...UNREPORTED, calls: 2 }),
  byJob: [{ ...callTotals({ ...UNREPORTED, calls: 2 }), job: 'terminal_name', models: [{ agent: 'codex', modelId: null, calls: 2 }] }],
  byDay: [],
};
/** Two that spent nothing, one more than there are colors for the rest, and one tool call. */
const designers = (): NonNullable<UsageDashboardStats['designAgents']> => ({
  totals: { costUsd: 28, toolCallCount: 1, inputTokens: 28_000, outputTokens: 2800, sessionCount: 9 },
  byModelEffort: [0, 1, 2, 3, 4, 5, 6, 7, 0].map((weight, index) => ({
    agent: 'claude', modelId: `model-${index}`, modelDisplayName: `Model ${index}`, effort: 'low', costUsd: weight, toolCallCount: weight, inputTokens: weight * 1000, outputTokens: weight * 100, sessionCount: 1,
  })),
});
const withoutCost = (series: UsageDashboardStats['costSeries']): UsageDashboardStats['costSeries'] => series.map((point) => ({
  ...point, costUsd: 0, byModel: point.byModel.map((model) => ({ ...model, costUsd: 0 })),
}));
const lastUsed = (): UsageDashboardStats['perProject'] => PAYLOADS.all().perProject?.map((row, index) => ({
  ...row, sessionCount: row.sessionCount * 1234, topAgent: ['codex', 'gone', null][index] ?? null,
}));

export const DASHBOARDS: DashboardCase[] = [
  make('a week by cost', PAYLOADS.week()),
  make('a week by tokens', PAYLOADS.week(), { metric: 'tokens' }),
  make('live by cost', PAYLOADS.live(), { period: 'live', ...running }),
  make('live by tokens', PAYLOADS.live(), { period: 'live', metric: 'tokens', ...running }),
  make('every project by cost', PAYLOADS.all(), { period: 'all', scopeKind: 'all', indexRestarting: true, ...running }),
  make('every project by tokens', PAYLOADS.all(), { period: 'all', scopeKind: 'all', metric: 'tokens' }),
  make('no cost reported', PAYLOADS.tokensOnly()),
  make('nothing ran', PAYLOADS.empty(), { period: 'live' }),
  make('one skipped project', { ...PAYLOADS.all(), skippedProjects: [{ projectId: 'four', projectName: '' }] }, { period: 'all', scopeKind: 'all' }),
  make('one day', { ...PAYLOADS.week(), bucketSizeMs: 3_600_000, costBucketSizeMs: 3_600_000 }, { drill: { dayStartMs: noon(2026, 5, 3) }, viewedProjectId: 'two' }),
  make('a range of months', { ...PAYLOADS.week(), bucketSizeMs: 7 * 86_400_000 }, { period: 'month', customWindow: { sinceMs: noon(2026, 2, 15), untilMs: noon(2026, 4, 15) }, metric: 'tokens' }),
  make('one month', PAYLOADS.week(), { customWindow: { sinceMs: noon(2026, 2, 10), untilMs: noon(2026, 2, 20) }, currentProjectId: null }),
  make('yesterday', PAYLOADS.week(), { period: 'today' }),
  make('waiting', null, { period: 'live' }),
  make('waiting for a project that is gone', null, { viewedProjectId: 'nine', currentProjectId: null, projects: [] }),
  make('failed', null, { error: 'the index is locked' }),
  make('failed after it was read', PAYLOADS.week(), { error: 'the index is locked' }),
  // The tiles.
  make('turns kept since later', tiles({ earliestTurnMs: noon(2026, 5, 9), kpis: kpis({ subagentTurnCount: 0, activeSessionsCovered: 0 }) })),
  make('two agents say nothing of subagents', tiles({ kpis: kpis({ subagentTurnCount: 0, compactionCount: 0 }), subagentBlindAgents: ['codex', 'gemini'] })),
  make('one subagent of another', tiles({ kpis: kpis({ subagentCount: 1, subagentNestedCount: 1 }), subagentBlindAgents: ['codex', 'gemini', 'aider'] })),
  make('thousands', tiles({ kpis: kpis({ sessionCount: 1234, subagentTurnCount: 12_345, subagentCount: 5845, subagentNestedCount: 0, activeSessionsCovered: 1234 }), subagentBlindAgents: [] })),
  make('a rate of a cost nobody knows', tiles({ kpis: kpis({ costKnown: false }) })),
  make('a session tells the first cost', tiles({ kpis: kpis({ totalCostUsd: 0, costKnown: false }), liveLedgerBaseline: { costUsd: 0 } }), running),
  make('no rate of tokens', tiles({ kpis: kpis({ burnRateTokensPerHour: null }) })),
  make('no rate at all', tiles({ kpis: kpis({ burnRateTokensPerHour: null, burnRateUsdPerHour: null }) }), { metric: 'tokens' }),
  make('live beside the hours before', tiles({ period: 'live', previousKpis: kpis({ totalCostUsd: 3 }) }), { period: 'live', ...running }),
  make('a month beside the last', tiles({ previousKpis: kpis({ burnRateTokensPerHour: 5000, turnOutputTokens: 900_000 }) }), { period: 'month', metric: 'tokens' }),
  make('all time beside the time before', tiles({}), { period: 'all' }),
  // The charts.
  make('a month of days', { ...PAYLOADS.week(), bucketSizeMs: DAY }, { period: 'month', metric: 'tokens' }),
  make('one day in days', { ...PAYLOADS.week(), bucketSizeMs: DAY }, { metric: 'tokens', drill: { dayStartMs: noon(2026, 5, 3) } }),
  make('five minutes by cost', { ...PAYLOADS.week(), bucketSizeMs: FIVE_MINUTES, costBucketSizeMs: FIVE_MINUTES }),
  make('five minutes by tokens', { ...PAYLOADS.week(), bucketSizeMs: FIVE_MINUTES, costBucketSizeMs: FIVE_MINUTES }, { metric: 'tokens' }),
  make('live without a cost', { ...PAYLOADS.live(), tokenSeries: PAYLOADS.live().tokenSeries.map((point) => ({ ...point, allocatedCostUsd: 0 })) }, { period: 'live' }),
  make('a week without a cost', { ...PAYLOADS.week(), costSeries: withoutCost(PAYLOADS.week().costSeries) }),
  make('one day in live', PAYLOADS.live(), { period: 'live', drill: { dayStartMs: noon(2026, 5, 3) }, ...running }),
  make('a range in live', PAYLOADS.live(), { period: 'live', customWindow: { sinceMs: noon(2026, 2, 10), untilMs: noon(2026, 2, 20) }, ...running }),
  make('one model', {
    ...PAYLOADS.week(), byModel: PAYLOADS.week().byModel.slice(0, 1),
    costSeries: PAYLOADS.week().costSeries.map((point) => ({ ...point, byModel: point.byModel.filter((model) => model.modelId === 'claude-opus-5-5') })),
  }),
  make('as much of each agent', tiles({ byAgent: ['codex', 'claude', 'gemini'].map((agent) => ({ agent, inputTokens: 500, outputTokens: 500, costUsd: 2, sessionCount: 1 })) })),
  // The cards and the table.
  make('calls nobody reported by cost', tiles({ background: unreported })),
  make('calls nobody reported by tokens', tiles({ background: unreported }), { metric: 'tokens' }),
  make('designers by cost', tiles({ designAgents: designers() })),
  make('designers by tokens', tiles({ designAgents: designers() }), { metric: 'tokens' }),
  make('designers that cost nothing', tiles({ designAgents: { ...designers(), totals: { ...designers().totals, costUsd: 0 } } })),
  make('one project of a read of all', tiles({ perProject: lastUsed() }), { period: 'all' }),
  // With when each was used last, which `steady` takes away.
  { ...make('every project and its last use', null, { period: 'all', scopeKind: 'all' }), payload: tiles({ perProject: lastUsed() }) },
];
