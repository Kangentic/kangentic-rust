// The usage page: its buckets, its sums, and the whole answer over projects made of canned rows.
import { mock } from 'node:test';
import { foldBackgroundUsage } from '../../../../src/main/usage-stats/background-usage';
import {
  bucketStartFor, buildAgentBreakdown, buildBucketStarts, buildEffortBreakdown, buildModelBreakdown, computeKpis,
  foldCostSeries, foldTokenModelSeries, foldTokenSeries, mergeSubagentTotals, mergeUsageTotals, nextBucketStart,
  resolveAllTimeBucketKinds, resolveBucketing, resolvePreviousWindow, type ChartBucketKind,
} from '../../../../src/main/usage-stats/bucketing';
import { foldDesignAgentUsage } from '../../../../src/main/usage-stats/design-agent-usage-fold';
import type { AsyncProjectUsageReader } from '../../../../src/main/usage-stats/project-usage-reader';
import { createUsageStatsService } from '../../../../src/main/usage-stats/usage-stats-service';
import { RetrievalUnavailableError } from '../../../../src/main/retrieval/retrieval-client';
import type {
  BackgroundDayUsage, BackgroundJobUsage, BackgroundUsage, DesignAgentUsage, LiveSessionRow, SubagentUsageTotals,
  UsageDashboardStats, UsageStatsScope, UsageTimePeriod,
} from '../../../../src/shared/types';
import { rolled, type Dice } from './helpers';

const KINDS: ChartBucketKind[] = ['fiveMinutes', 'halfHour', 'hour', 'day', 'week'];
const PERIODS: UsageTimePeriod[] = ['live', 'today', 'week', 'month', 'all'];
const ZONES = {
  utc: 'UTC', 'new-york': 'America/New_York', kolkata: 'Asia/Kolkata', 'lord-howe': 'Australia/Lord_Howe',
  santiago: 'America/Santiago',
};
const HOUR = 3_600_000;

/** Ordinary days, and the days the clocks change in the zones above. */
const MOMENTS = [
  '2026-01-01T00:30:00.000Z', '2026-03-08T06:59:59.999Z', '2026-03-08T07:00:00.000Z', '2026-04-04T15:10:00.000Z',
  '2026-06-15T12:00:00.000Z', '2026-06-22T00:00:00.000Z', '2026-10-03T15:40:00.000Z', '2026-11-01T05:30:00.000Z',
  '2026-11-01T06:30:00.000Z', '2028-02-29T18:29:00.000Z',
].map((text) => Date.parse(text));

/** In Santiago the clocks change at midnight, so one day in September begins at 1:00. */
const ZONED_MOMENTS = [
  ...MOMENTS, ...['2026-04-05T03:30:00.000Z', '2026-09-06T03:30:00.000Z', '2026-09-06T12:00:00.000Z'].map((text) => Date.parse(text)),
];

const at = <T>(now: number, run: () => T): T => {
  mock.timers.enable({ apis: ['Date'], now });
  try {
    return run();
  } finally {
    mock.timers.reset();
  }
};

const range = (dice: Dice): [number, number] => {
  const start = dice.pick(MOMENTS) - dice.below(48) * HOUR;
  return [start, start + dice.pick([-HOUR, 0, 1, 6 * HOUR, 40 * HOUR, 30 * 24 * HOUR, 91 * 24 * HOUR, 500 * 24 * HOUR])];
};

const list = <T>(dice: Dice, most: number, make: (dice: Dice) => T): T[] => Array.from({ length: dice.below(most + 1) }, () => make(dice));

const MODELS = [null, '', 'claude-opus-4-8', 'claude-opus-4-8[1m]', 'claude-opus-4-8-20260401', 'gpt-6', 'claude-haiku-5'];
const AGENTS = [null, '', 'claude', 'codex', 'Codex', 'éclair', '🙂', '\uffee'];
const EFFORTS = [null, '', 'low', 'high'];

const tokens = (dice: Dice) => dice.pick([0, dice.below(5), dice.below(100_000)]);
const dollars = (dice: Dice) => dice.pick([0, 0.1, 0.2, dice.next() * 10]);

const turnGroup = (start: number, end: number) => (dice: Dice) => ({
  bucketStartMs: Math.floor((start + dice.next() * (end - start) * 1.1) / 300_000) * 300_000,
  modelId: dice.pick(MODELS),
  inputTokens: tokens(dice),
  outputTokens: tokens(dice),
  cacheCreationTokens: tokens(dice),
  cacheReadTokens: tokens(dice),
  turnCount: dice.below(9),
  allocatedCostUsd: dollars(dice),
});

const costGroup = (start: number, end: number) => (dice: Dice) => ({
  bucketStartMs: Math.floor((start + dice.next() * (end - start) * 1.1) / 900_000) * 900_000,
  modelId: dice.pick(MODELS),
  costUsd: dollars(dice),
  inputTokens: tokens(dice),
  outputTokens: tokens(dice),
  sessionCount: dice.below(4),
});

const rollupRow = (dice: Dice) => ({
  modelId: dice.pick(MODELS),
  modelDisplayName: dice.pick([null, '', 'Opus 4.8', 'Opus 4.8 (1M context)']),
  agent: dice.pick(AGENTS),
  effort: dice.pick(EFFORTS),
  inputTokens: tokens(dice),
  outputTokens: tokens(dice),
  costUsd: dollars(dice),
  sessionCount: dice.below(5),
});

const designRow = (dice: Dice) => ({ ...rollupRow(dice), toolCallCount: dice.below(50) });

const STARTED = [null, '2026-01-02T10:00:00.000Z', '2026-03-08T06:30:00.000Z', '2025-11-30T00:00:00.000Z', '2026-06-01T09:00:00.500Z'];

const totals = (dice: Dice) => ({
  sessionCount: dice.below(5),
  totalCostUsd: dollars(dice),
  totalInputTokens: tokens(dice),
  totalOutputTokens: tokens(dice),
  toolCallCount: dice.below(50),
  linesAdded: dice.below(500),
  linesRemoved: dice.below(500),
  filesChanged: dice.below(20),
  compactionCount: dice.below(3),
  totalDurationMs: dice.below(1_000_000),
  costKnownCount: dice.below(3),
  minSessionStartedAt: dice.pick(STARTED),
  maxSessionStartedAt: dice.pick(STARTED),
});

const subagentRow = (dice: Dice): SubagentUsageTotals => ({
  agentType: dice.pick([null, '', 'Explore', 'Plan', 'general-purpose']),
  inputTokens: tokens(dice),
  outputTokens: tokens(dice),
  cacheCreationTokens: tokens(dice),
  cacheReadTokens: dice.pick([0, 5, 5, tokens(dice)]),
  turnCount: dice.below(9),
  subagentCount: dice.below(4),
  nestedTurnCount: dice.below(4),
  nestedSubagentCount: dice.below(3),
  maxSpawnDepth: dice.pick([null, 1, 2, 3]),
});

const activity = (dice: Dice) => ({ activeMs: dice.below(HOUR), waitingMs: dice.below(HOUR), sessionsCovered: dice.below(4) });

const JOBS = ['condition_check', 'workflow_step', 'task_summary', 'task_title', 'terminal_name', 'git_draft', 'something_new'];

const backgroundRow = (start: number, end: number) => (dice: Dice) => ({
  bucketStartMs: Math.floor((start + dice.next() * (end - start)) / 900_000) * 900_000,
  job: dice.pick(JOBS),
  agent: dice.pick(['claude', 'codex']),
  modelId: dice.pick(MODELS),
  calls: dice.below(6),
  failedCalls: dice.below(2),
  reportedCalls: dice.below(4),
  inputTokens: tokens(dice),
  cacheCreationInputTokens: tokens(dice),
  cacheReadInputTokens: tokens(dice),
  outputTokens: tokens(dice),
  costUsd: dice.pick([null, null, 0, 0.1, 0.2]),
  durationMs: dice.below(10_000),
});

// The original puts the names of a job, a day and a Design agent's group before the sums. The shared
// types of the port have them after. The renderer reads them by name.

const orderedJob = <Row extends BackgroundJobUsage | BackgroundDayUsage>({ job, models, ...rest }: Row) => {
  const { dayStartMs, ...sums } = rest as Omit<BackgroundDayUsage, 'job' | 'models'>;
  return { ...sums, dayStartMs, job, models };
};

const orderedBackground = ({ totals: sums, byJob, byDay }: BackgroundUsage) => (
  { totals: sums, byJob: byJob.map(orderedJob), byDay: byDay.map(orderedJob) }
);

const orderedDesign = ({ totals: sums, byModelEffort }: DesignAgentUsage) => ({
  totals: sums,
  byModelEffort: byModelEffort.map(({ agent, modelId, modelDisplayName, effort, ...rest }) => (
    { ...rest, agent, modelId, modelDisplayName, effort }
  )),
});

const orderedStats = ({ background, designAgents, ...stats }: UsageDashboardStats) => {
  const { perProject, skippedProjects, indexRestarting, ...first } = stats;
  return {
    ...first,
    background: background && orderedBackground(background),
    designAgents: designAgents && orderedDesign(designAgents),
    perProject, skippedProjects, indexRestarting,
  };
};

const bucketTimes = (moment: number, kind: ChartBucketKind) => {
  const start = bucketStartFor(moment, kind);
  return [start, nextBucketStart(start, kind)];
};

const series = (turns: Parameters<typeof foldTokenSeries>[0], costs: Parameters<typeof foldCostSeries>[0], start: number, end: number, kind: ChartBucketKind) => {
  const starts = buildBucketStarts(start, end, kind);
  return [foldTokenSeries(turns, starts, kind), foldCostSeries(costs, starts, kind), foldTokenModelSeries(turns, starts, kind)];
};

const seriesInput = (dice: Dice) => {
  const start = dice.pick(MOMENTS) - dice.below(48) * HOUR;
  const kind = dice.pick(KINDS);
  const length = { fiveMinutes: HOUR, halfHour: 6 * HOUR, hour: 12 * HOUR, day: 6 * 24 * HOUR, week: 40 * 24 * HOUR }[kind];
  return [Array.from({ length: 25 }, () => turnGroup(start, start + length)(dice)), Array.from({ length: 25 }, () => costGroup(start, start + length)(dice)), start, start + length, kind];
};

const kpis = (dice: Dice) => [
  totals(dice), list(dice, 5, turnGroup(0, HOUR)), dice.pick([0, -5, 60_001, 7 * HOUR, 90_000.5]), list(dice, 3, subagentRow), activity(dice),
];

/** One project's rows. Each read has a list of answers and gives the next one at each call. */
type Project = { id: string; name: string; missing?: boolean; fails?: { read: string; call: number; unavailable: boolean }; answers: Record<string, unknown[]> };

const project = (index: number, start: number, end: number) => (dice: Dice): Project => {
  const both = <T>(make: () => T) => [make(), make()];
  const reads = ['getUsageTotals', 'listTurnGroups', 'countSessionsRepresented', 'getEarliestTurnMs', 'open'];
  return {
    id: `p${index}`,
    name: `Project ${index}`,
    ...(dice.chance(0.1) ? { missing: true } : {}),
    ...(dice.chance(0.15) ? { fails: { read: dice.pick(reads), call: dice.below(2), unavailable: dice.chance(0.4) } } : {}),
    answers: {
      getUsageTotals: both(() => totals(dice)),
      listUsageRollup: [list(dice, 6, rollupRow)],
      listUsageCostGroups: [list(dice, 6, costGroup(start, end))],
      listTurnGroups: both(() => list(dice, 6, turnGroup(start, end))),
      countSessionsRepresented: [dice.below(2)],
      sumSessionsRepresented: [{ costUsd: dollars(dice), inputTokens: 1, outputTokens: 2 }],
      listSubagentTotals: both(() => list(dice, 3, subagentRow)),
      getEarliestTurnMs: [dice.pick([null, start, start + 5])],
      getActivityTotals: both(() => activity(dice)),
      listBackgroundCallGroups: [list(dice, 4, backgroundRow(start, end))],
      listDesignAgentGroups: [list(dice, 3, designRow)],
    },
  };
};

type PageRequest = {
  scope: UsageStatsScope; period: UsageTimePeriod; drill: { dayStartMs: number } | null;
  customWindow: { sinceMs: number; untilMs: number } | null; liveSessions: LiveSessionRow[];
};

const liveSession = (dice: Dice): LiveSessionRow => ({
  sessionRecordId: `record-${dice.below(5)}`,
  projectId: `p${dice.below(3)}`,
  startedAtIso: '2026-01-01T00:00:00.000Z',
  inputTokens: 1,
  outputTokens: 1,
  costUsd: 1,
  totalDurationMs: null,
  toolCallCount: 0,
  modelId: null,
  modelDisplayName: null,
  agent: null,
  effort: null,
});

const page = (dice: Dice): [number, Project[], PageRequest] => {
  const now = dice.pick(MOMENTS) + dice.below(HOUR);
  const since = now - dice.pick([3, 30, 100]) * 24 * HOUR;
  const request: PageRequest = {
    scope: dice.chance(0.7) ? { kind: 'all' } : { kind: 'project', projectId: 'p0' },
    period: dice.pick(PERIODS),
    drill: dice.chance(0.2) ? { dayStartMs: now - dice.below(72) * HOUR } : null,
    customWindow: dice.chance(0.2) ? { sinceMs: since, untilMs: since + dice.pick([5, 200]) * 24 * HOUR } : null,
    liveSessions: list(dice, 4, liveSession),
  };
  const length = request.period === 'live' ? 2 * HOUR : dice.pick([10 * HOUR, 5 * 24 * HOUR, 120 * 24 * HOUR]);
  return [now, Array.from({ length: 3 }, (_, index) => project(index, now - length, now)(dice)), request];
};

/** A page of all time over projects that change as `change` says. */
const oddPage = (change: (target: Project) => void) => (dice: Dice): [number, Project[], PageRequest] => {
  const [now, projects, request] = page(dice);
  for (const target of projects) {
    delete target.missing;
    delete target.fails;
    change(target);
  }
  const liveSessions = projects.map(({ id }): LiveSessionRow => ({ ...liveSession(dice), projectId: id }));
  return [now, projects, { ...request, scope: { kind: 'all' }, period: 'all', drill: null, customWindow: null, liveSessions }];
};

const startedAt = (text: string) => oddPage(({ answers }) => {
  for (const sums of answers.getUsageTotals) Object.assign(sums as object, { minSessionStartedAt: text, maxSessionStartedAt: text });
  answers.listTurnGroups = [[], []];
});

const failingSums = (unavailable: boolean) => oddPage((target) => {
  target.answers.countSessionsRepresented = [1];
  if (target.id !== 'p2') target.fails = { read: 'sumSessionsRepresented', call: 0, unavailable };
});

const readPage = async (now: number, projects: Project[], request: PageRequest) => {
  mock.timers.enable({ apis: ['Date'], now });
  const calls: unknown[] = [];
  const openReader = (projectId: string) => {
    const target = projects.find(({ id }) => id === projectId)!;
    const made: Record<string, number> = {};
    const answer = (read: string, values: unknown[]) => {
      calls.push([projectId, read, values]);
      const call = made[read] ?? 0;
      made[read] = call + 1;
      if (target.fails?.read === read && target.fails.call === call) {
        throw target.fails.unavailable ? new RetrievalUnavailableError('gone') : new Error('locked');
      }
      return target.answers[read]?.[call];
    };
    answer('open', []);
    return new Proxy({}, { get: (_target, read: string) => async (...values: unknown[]) => answer(read, values) }) as AsyncProjectUsageReader;
  };
  try {
    const service = createUsageStatsService({
      openReader,
      listProjects: () => projects.map(({ id, name }) => ({ id, name })),
      projectDbExists: (projectId) => !projects.find(({ id }) => id === projectId)?.missing,
      reportsSubagentUsage: (agent) => agent === 'claude',
    });
    const stats = await service.getDashboardStats(request.scope, request.period, request.drill, request.customWindow, request.liveSessions);
    return [orderedStats(stats), calls];
  } finally {
    mock.timers.reset();
  }
};

const zoned = <Input extends unknown[]>(name: string, call: (...input: Input) => unknown, inputs: Input[]) => Object.fromEntries(
  Object.entries(ZONES).map(([label, timeZone]) => [`${name}-${label}`, { call, timeZone, inputs }]),
);

/** `rolled` for a call with several arguments. */
const several = <Input>(count: number, make: (dice: Dice) => Input): Input[] => rolled(count, make).map(([input]) => input);

const oddPages = [startedAt('soon'), startedAt('2026-01-02T10:00:00'), failingSums(false), failingSums(true)].flatMap((make) => several(1, make));

const SPANS: Array<[number, number]> = [0, 1, 90, 90.0001, 91].map((days) => [0, days * 24 * HOUR]);

export default {
  ...zoned('bucketing', (now: number, period: UsageTimePeriod) => at(now, () => resolveBucketing(period, now)), ZONED_MOMENTS.flatMap((now) => PERIODS.map((period): [number, UsageTimePeriod] => [now, period]))),
  ...zoned('previous-window', resolvePreviousWindow, ZONED_MOMENTS.flatMap((now) => PERIODS.flatMap((period) => [false, true].map((drill): [UsageTimePeriod, number, boolean] => [period, now, drill])))),
  ...zoned('bucket-times', bucketTimes, ZONED_MOMENTS.flatMap((moment) => KINDS.flatMap((kind) => [0, HOUR].map((after): [number, ChartBucketKind] => [moment + after, kind])))),
  ...zoned('bucket-starts', buildBucketStarts, [
    ...several(25, (dice): [number, number, ChartBucketKind] => [...range(dice), dice.pick(KINDS)]),
    ...KINDS.map((kind): [number, number, ChartBucketKind] => [Date.parse('2026-09-05T12:00:00.000Z'), Date.parse('2026-09-07T12:00:00.000Z'), kind]),
  ]),
  'all-time-buckets': { call: resolveAllTimeBucketKinds, inputs: [...SPANS, [5, 0]] },
  'usage-series': { call: series, timeZone: 'America/New_York', inputs: several(20, seriesInput) },
  'usage-window-totals': { call: mergeUsageTotals, inputs: [[[]], ...rolled(15, (dice) => list(dice, 4, totals))] },
  'usage-kpis': { call: computeKpis, inputs: several(30, kpis) },
  'subagent-totals': { call: mergeSubagentTotals, inputs: rolled(20, (dice) => list(dice, 3, (inner) => list(inner, 5, subagentRow))) },
  'usage-breakdowns': {
    call: (rows: Parameters<typeof buildModelBreakdown>[0]) => [buildModelBreakdown(rows), buildAgentBreakdown(rows), buildEffortBreakdown(rows)],
    inputs: rolled(25, (dice) => list(dice, 14, rollupRow)),
  },
  'background-usage': {
    call: (rows: Parameters<typeof foldBackgroundUsage>[0]) => orderedBackground(foldBackgroundUsage(rows)),
    timeZone: 'America/New_York',
    inputs: rolled(20, (dice) => { const start = dice.pick(MOMENTS); return list(dice, 20, backgroundRow(start, start + 72 * HOUR)); }),
  },
  'design-agent-usage': {
    call: (rows: Parameters<typeof foldDesignAgentUsage>[0]) => orderedDesign(foldDesignAgentUsage(rows)),
    inputs: rolled(20, (dice) => list(dice, 14, designRow)),
  },
  'usage-page-utc': { call: readPage, inputs: [...several(80, page), ...oddPages] },
  'usage-page-new-york': { call: readPage, timeZone: 'America/New_York', inputs: [...several(40, page), ...oddPages] },
};
