/**
 * The Usage page reads all its periods from one history.
 */
import { expect, type Page } from '@playwright/test';
import { PROJECT_CONTOSO } from '../captures/helpers/demo-dataset';
import { test, collectUnexpectedErrors, gotoScene } from './demo-frame';

// The site frame's size, which every terminal recording was made for (demo/README.md,
// geometry): the window geometry in the scenes and the state blobs below is fractional, so this
// is what gives a default-rect window its recorded 154 by 37 grid (a fitted floating window takes
// its recording's grid at any display scale), and it is wide enough for the Changes panel's file
// tree and split diff to lay out side by side.
test.use({ viewport: { width: 1600, height: 1000 } });

test('a usage still has its bars drawn at ready, since Animations off holds the chart tweens too', async ({ page }) => {
  // A still turns the Animations setting off, and the poster rig shoots at ready. The charts' tweens
  // are the chart library's own script, which the setting's `.no-motion` class never reached, so a
  // poster shot at ready caught every bar at its first frame, a pixel tall, and the axes over an
  // empty plot.
  await gotoScene(page, { view: 'usage', embed: '1', still: '1' });
  const tallestBar = await page.evaluate(() => Math.max(0, ...Array.from(document.querySelectorAll('.recharts-bar-rectangle path'))
    .map((bar) => bar.getBoundingClientRect().height)));
  expect(tallestBar, 'the tallest cost bar, in CSS pixels, the moment the frame is ready').toBeGreaterThan(20);
});

// ---- usage dashboard fixture ---------------------------------------------------------------------
// The sample install answers the dashboard from one seeded ninety-day history that every period
// reads a slice of, with the running sessions sitting in it once (tests/captures/helpers/demo-dataset.ts).
// These tests call that fixture directly and hold it against itself, so they hold on any weekday
// and at any hour: no total is a number written here.

type UsagePeriodName = 'today' | 'week' | 'month' | 'all';

const USAGE_PERIODS: UsagePeriodName[] = ['today', 'week', 'month', 'all'];

interface UsageScope { kind: 'all' | 'project'; projectId?: string }

/** The scopes the dashboard offers: every project, and one. The project scope is the branch that filters the running sessions. */
const USAGE_SCOPES: Array<[label: string, scope: UsageScope]> = [
  ['all projects', { kind: 'all' }],
  ['one project', { kind: 'project', projectId: PROJECT_CONTOSO }],
];

/** One bar of the cost chart: a local hour (Today) or a local day. */
interface UsageBar { bucketStartMs: number; costUsd: number; inputTokens: number; outputTokens: number; sessionCount: number }

/** The part of a dashboard payload these tests read. */
interface UsagePayload {
  rangeStartMs: number;
  rangeEndMs: number;
  kpis: { totalCostUsd: number; totalInputTokens: number; totalOutputTokens: number; sessionCount: number };
  costSeries: UsageBar[];
  liveLedgerBaseline: { costUsd: number };
}

/** A running session the Cost tile's live overlay layers on: when it started and the cost it reads. */
interface LiveReading { startMs: number; costUsd: number }

interface UsageRead { periods: Record<UsagePeriodName, UsagePayload>; live: LiveReading[] }

interface DemoUsageWindow {
  electronAPI: {
    usage: {
      __dashboardStatsFixture: (scope: UsageScope, period: UsagePeriodName, drill: null, customWindow: null) => UsagePayload;
    };
    sessions: {
      list: () => Promise<Array<{ id: string; projectId: string; status: string; transient?: boolean; workflowId?: string | null; startedAt: string }>>;
      getUsage: () => Promise<Record<string, { cost: { totalCostUsd: number } }>>;
    };
  };
}

/**
 * The fixture's answer for each period in one scope, with the running sessions the overlay would
 * layer on. That set is the renderer's own rule (selectLiveSessionIds in useStatsData.ts), built
 * from the bridge and not from the fixture: a live status, not a Command Terminal, in the viewed
 * project, each with the cost its usage reading carries.
 */
async function readUsage(page: Page, scope: UsageScope): Promise<UsageRead> {
  return page.evaluate(async ({ requested, periods }) => {
    const api = (window as unknown as DemoUsageWindow).electronAPI;
    const [sessions, readings] = await Promise.all([api.sessions.list(), api.sessions.getUsage()]);
    const live: LiveReading[] = [];
    for (const session of sessions) {
      const isLive = session.status === 'running' || session.status === 'queued';
      const isCommandTerminal = !!session.transient && !session.workflowId;
      const inScope = requested.kind === 'all' || session.projectId === requested.projectId;
      if (isLive && !isCommandTerminal && inScope && readings[session.id]) {
        live.push({ startMs: Date.parse(session.startedAt), costUsd: readings[session.id].cost.totalCostUsd });
      }
    }
    const read: Partial<Record<UsagePeriodName, UsagePayload>> = {};
    for (const period of periods) {
      const payload = api.usage.__dashboardStatsFixture(requested, period, null, null);
      read[period] = {
        rangeStartMs: payload.rangeStartMs,
        rangeEndMs: payload.rangeEndMs,
        kpis: {
          totalCostUsd: payload.kpis.totalCostUsd,
          totalInputTokens: payload.kpis.totalInputTokens,
          totalOutputTokens: payload.kpis.totalOutputTokens,
          sessionCount: payload.kpis.sessionCount,
        },
        costSeries: payload.costSeries.map((bar) => ({
          bucketStartMs: bar.bucketStartMs, costUsd: bar.costUsd, inputTokens: bar.inputTokens, outputTokens: bar.outputTokens, sessionCount: bar.sessionCount,
        })),
        liveLedgerBaseline: { costUsd: payload.liveLedgerBaseline.costUsd },
      };
    }
    return { periods: read as Record<UsagePeriodName, UsagePayload>, live };
  }, { requested: scope, periods: USAGE_PERIODS });
}

const sumOf = (values: number[]): number => values.reduce((total, value) => total + value, 0);

test('the usage fixture reads every period from one history: Today is the last bar of the longer periods', async ({ page }) => {
  // The fixture used to draw each period from a generator of its own, so Today's tiles and This
  // Week's last bar were two different days. They are one day now, and each longer period is a
  // slice of the same ninety.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'usage', embed: '1', still: '1' });
  for (const [label, scope] of USAGE_SCOPES) {
    const { periods } = await readUsage(page, scope);
    const today = periods.today;
    // Cost only: in the first minutes after local midnight Today's hour can round to no sessions.
    expect(today.kpis.totalCostUsd, `${label}: Today has spend, or the comparisons below prove nothing`).toBeGreaterThan(0);
    for (const period of ['week', 'month', 'all'] as const) {
      const bars = periods[period].costSeries;
      const lastBar = bars[bars.length - 1];
      expect(lastBar, `${label}: ${period} has a last bar`).toBeDefined();
      expect(lastBar.bucketStartMs, `${label}: ${period} ends on the day Today starts`).toBe(today.rangeStartMs);
      expect(lastBar.costUsd, `${label}: ${period}'s last bar costs what Today's tile reads`).toBeCloseTo(today.kpis.totalCostUsd, 6);
      expect(lastBar.inputTokens, `${label}: ${period}'s last bar input tokens`).toBe(today.kpis.totalInputTokens);
      expect(lastBar.outputTokens, `${label}: ${period}'s last bar output tokens`).toBe(today.kpis.totalOutputTokens);
      expect(lastBar.sessionCount, `${label}: ${period}'s last bar sessions`).toBe(today.kpis.sessionCount);
    }
    for (const period of USAGE_PERIODS) {
      const { costSeries, kpis } = periods[period];
      expect(sumOf(costSeries.map((bar) => bar.costUsd)), `${label}: ${period}'s bars add up to its cost tile`).toBeCloseTo(kpis.totalCostUsd, 6);
      expect(sumOf(costSeries.map((bar) => bar.sessionCount)), `${label}: ${period}'s bars add up to its session tile`).toBe(kpis.sessionCount);
    }
    // A period holds what the ones inside it hold. This Week is not compared with This Month: on
    // the first days of a month, that week's Monday falls in the month before.
    const nested: Array<[inner: UsagePeriodName, outer: UsagePeriodName]> = [['today', 'week'], ['today', 'month'], ['today', 'all'], ['week', 'all'], ['month', 'all']];
    for (const [inner, outer] of nested) {
      expect(periods[inner].kpis.totalCostUsd, `${label}: ${inner} costs no more than ${outer}`).toBeLessThanOrEqual(periods[outer].kpis.totalCostUsd + 1e-9);
      expect(periods[inner].kpis.sessionCount, `${label}: ${inner} has no more sessions than ${outer}`).toBeLessThanOrEqual(periods[outer].kpis.sessionCount);
    }
    expect(periods.all.kpis.totalCostUsd, `${label}: all time holds more than a week`).toBeGreaterThan(periods.week.kpis.totalCostUsd);
  }
  expect(getUnexpectedErrors()).toEqual([]);
});

test('the usage fixture counts each running session once: the baseline is what the ledger holds of them', async ({ page }) => {
  // The Cost tile is the ledger total, minus liveLedgerBaseline, plus each running session's
  // cumulative reading (resolveDisplayCost). The fixture once held the running sessions out of
  // its history and sent a baseline of 0, so every period but Live added the overlay on top of
  // bars that never showed it, and Today's tile read three times its bars. Now the sessions sit
  // in the history under the hour or day they started, and the baseline is exactly the ones
  // that started inside the window.
  const getUnexpectedErrors = collectUnexpectedErrors(page);
  await gotoScene(page, { view: 'usage', embed: '1', still: '1' });
  for (const [scopeLabel, scope] of USAGE_SCOPES) {
    const { periods, live } = await readUsage(page, scope);
    expect(live.length, `${scopeLabel}: the sample install has running sessions to count`).toBeGreaterThan(0);
    const overlayCostUsd = sumOf(live.map((reading) => reading.costUsd));
    for (const period of USAGE_PERIODS) {
      const label = `${scopeLabel}, ${period}`;
      const payload = periods[period];
      const inside = live.filter((reading) => reading.startMs >= payload.rangeStartMs && reading.startMs < payload.rangeEndMs);
      const insideCostUsd = sumOf(inside.map((reading) => reading.costUsd));
      const barsCostUsd = sumOf(payload.costSeries.map((bar) => bar.costUsd));
      const baselineCostUsd = payload.liveLedgerBaseline.costUsd;
      expect(baselineCostUsd, `${label}: the baseline is the cost of the running sessions that started inside the window`).toBeCloseTo(insideCostUsd, 6);
      // Each running session sits in the history under the hour or day it started, so that bar
      // holds at least its cost and one session. The baseline alone would pass with the sessions
      // missing from the bars, which is the other half of the fix.
      payload.costSeries.forEach((bar, index) => {
        const bucketEndMs = index + 1 < payload.costSeries.length ? payload.costSeries[index + 1].bucketStartMs : payload.rangeEndMs;
        const started = live.filter((reading) => reading.startMs >= bar.bucketStartMs && reading.startMs < bucketEndMs);
        const barLabel = `${label}, the bar at ${new Date(bar.bucketStartMs).toISOString()}`;
        expect(bar.costUsd, `${barLabel}: holds the cost of the running sessions that started in it`).toBeGreaterThanOrEqual(sumOf(started.map((reading) => reading.costUsd)) - 1e-9);
        expect(bar.sessionCount, `${barLabel}: counts the running sessions that started in it`).toBeGreaterThanOrEqual(started.length);
      });
      expect(payload.kpis.totalCostUsd, `${label}: the ledger holds at least what the baseline takes off`).toBeGreaterThanOrEqual(baselineCostUsd - 1e-9);
      expect(payload.kpis.sessionCount, `${label}: the session tile counts each of them`).toBeGreaterThanOrEqual(inside.length);
      // What the tile shows, against the bars drawn from the same ledger: they differ only by a
      // session that started before the window, whose cost the ledger holds under an earlier day.
      const tileCostUsd = payload.kpis.totalCostUsd - baselineCostUsd + overlayCostUsd;
      expect(tileCostUsd, `${label}: the tile reads its bars plus the sessions that started before the window`).toBeCloseTo(barsCostUsd + (overlayCostUsd - insideCostUsd), 6);
    }
    // Every running session started inside the ninety days, so All Time's tile IS its bars.
    const all = periods.all;
    const allTileCostUsd = all.kpis.totalCostUsd - all.liveLedgerBaseline.costUsd + overlayCostUsd;
    expect(allTileCostUsd, `${scopeLabel}: All Time's tile reads its bars, each running session once`).toBeCloseTo(sumOf(all.costSeries.map((bar) => bar.costUsd)), 6);
  }
  expect(getUnexpectedErrors()).toEqual([]);
});
