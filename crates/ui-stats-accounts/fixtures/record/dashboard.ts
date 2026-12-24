// The usage dashboard as a whole. `examples/original/dashboard.tsx` shows the same cases in a browser.
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { StatsDashboardSkeleton } from '../../../../src/renderer/components/stats/LazyStatsDashboard';
import { StatsDashboardBody } from '../../../../src/renderer/components/stats/StatsDashboardBody';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useUsageDashboardStore } from '../../../../src/renderer/stores/usage-dashboard-store';
import type { UsageMetricMode } from '../../../../src/renderer/stores/usage-dashboard-store';
import type { Project, Session, SessionUsage, UsageCustomWindow, UsageDashboardStats, UsageDayDrill, UsageStatsScopeKind, UsageTimePeriod } from '../../../../src/shared/types';
import { PAYLOADS } from './usage-data';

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

const session = (id: string, projectId: string): Session => ({
  id, taskId: `task-${id}`, projectId, pid: null, status: 'running', shell: 'pwsh', cwd: `C:\\Users\\dev\\${projectId}`, startedAt: '2026-06-09T15:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null,
});
const usage = (totalCostUsd: number): SessionUsage => ({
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
];

/** Puts a case into the stores. The first state of a store is under what a case does not name. */
export const fill = (shown: DashboardCase): void => {
  const { name: _, payload, projects: rows, currentProjectId, sessions, sessionUsage, ...page } = shown;
  useUsageDashboardStore.setState({
    ...page, statsOpen: true, loading: false, refreshing: false, userTouched: true, activeKey: payload ? 'shown' : null, cache: payload ? { shown: { payload, fetchedAt: 0 } } : {},
  });
  useProjectStore.setState({ projects: rows, currentProject: rows.find((row) => row.id === currentProjectId) ?? null });
  useSessionStore.setState({ sessions, sessionUsage });
};

export const dashboard = (drawn: (element: ReactElement) => string) => ({
  'dashboard-body': {
    call: (shown: DashboardCase) => {
      // With its motion off, as the port draws it where there is no page. The browser comparison has it on.
      Object.assign(document.documentElement.classList, { contains: (name: string) => name === 'no-motion' });
      fill(shown);
      return drawn(createElement(StatsDashboardBody));
    },
    inputs: DASHBOARDS.map((shown): [DashboardCase] => [shown]),
  },
  'dashboard-skeleton': { call: () => drawn(createElement(StatsDashboardSkeleton)), inputs: [[]] },
});
