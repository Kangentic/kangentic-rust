// The usage totals that need no other crate.
import { mock } from 'node:test';
import { legDeltas, type LegReading } from '../../../../../src/main/usage-stats/leg-deltas';
import { computePeriodCutoff } from '../../../../../src/main/usage-stats/period-cutoff';
import { mergeToolBreakdowns, sumToolResultTokens } from '../../../../../src/main/usage-stats/tool-call-totals';
import type { PerToolStat, UsageTimePeriod } from '../../../../../src/shared/types';
import { rolled, type Dice } from '../../../activity-engine/tracking/fixtures/record/helpers';

const STARTS = ['2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.001Z', '2026-01-02T10:00:00.000Z', '2025-12-31T23:59:59.999Z'];

const reading = (dice: Dice, index: number): LegReading => ({
  recordId: dice.chance(0.05) ? 'record-0' : `record-${index}`,
  lineageId: dice.pick([null, 'first', 'first', 'second']),
  startedAt: dice.pick(STARTS),
  cumulativeCostUsd: dice.pick([null, 0, dice.next() * 10, dice.below(10)]),
  cumulativeDurationMs: dice.pick([null, 0, dice.below(100_000)]),
});

const toolStat = (dice: Dice): PerToolStat => ({
  toolName: dice.pick(['Bash', 'Read', 'read', 'Édit', 'mcp__b__x', 'Task', 'éclair']),
  callCount: dice.below(4),
  totalDurationMs: dice.next() * 1000,
  interruptedCount: dice.below(3),
  waitedCount: dice.pick([undefined, 0, 2]),
  costUsd: dice.pick([undefined, undefined, 0.1, 0.2]),
  inputTokens: dice.pick([undefined, 10]),
  outputTokens: dice.pick([undefined, 20]),
  resultTokens: dice.pick([undefined, 30]),
});

/** The original adds a missing sum at the end of the row. The port's rows have one fixed order. */
const ordered = (row: PerToolStat): PerToolStat => {
  const { toolName, callCount, totalDurationMs, interruptedCount, waitedCount, costUsd, inputTokens, outputTokens, resultTokens } = row;
  return { toolName, callCount, totalDurationMs, interruptedCount, waitedCount, costUsd, inputTokens, outputTokens, resultTokens };
};

const list = <T>(dice: Dice, most: number, make: (dice: Dice, index: number) => T) => (
  Array.from({ length: dice.below(most + 1) }, (_, index) => make(dice, index))
);

const PERIODS: UsageTimePeriod[] = ['live', 'today', 'week', 'month', 'all'];

/** Each of them in every zone: a Monday, a Sunday, the first of a month, and the days the clocks change. */
const MOMENTS = [
  '2026-01-01T00:30:00.000Z', '2026-03-08T06:59:59.999Z', '2026-03-08T07:00:00.000Z', '2026-03-29T01:00:00.000Z',
  '2026-04-05T14:00:00.000Z', '2026-06-15T12:00:00.000Z', '2026-06-21T23:59:59.999Z', '2026-06-22T00:00:00.000Z',
  '2026-09-06T04:30:00.000Z', '2026-11-01T05:30:00.000Z', '2026-11-01T06:30:00.000Z', '2028-02-29T18:29:00.000Z',
];

const ZONES = {
  utc: 'UTC', 'new-york': 'America/New_York', kolkata: 'Asia/Kolkata', 'lord-howe': 'Australia/Lord_Howe', santiago: 'America/Santiago', kathmandu: 'Asia/Kathmandu',
};

const cutoffAt = (_zone: string, now: number, period: UsageTimePeriod) => {
  mock.timers.enable({ apis: ['Date'], now });
  try {
    return computePeriodCutoff(period);
  } finally {
    mock.timers.reset();
  }
};

const periodCutoffs = Object.fromEntries(Object.entries(ZONES).map(([name, timeZone]) => [`period-cutoff-${name}`, {
  call: cutoffAt,
  inputs: MOMENTS.flatMap((now) => PERIODS.map((period) => [timeZone, Date.parse(now), period])),
  timeZone,
}]));

export default {
  ...periodCutoffs,
  'leg-deltas': {
    call: legDeltas,
    inputs: [[[]], ...rolled(60, (dice) => list(dice, 8, reading))],
  },
  'merge-tool-breakdowns': {
    call: (groups: PerToolStat[][]) => mergeToolBreakdowns(groups).map(ordered),
    inputs: [[[]], [[[]]], ...rolled(60, (dice) => list(dice, 4, () => list(dice, 5, toolStat)))],
  },
  'sum-tool-result-tokens': {
    call: sumToolResultTokens,
    inputs: [
      [[]], [[null]], [[null, null]], [[null, {}]], [[{ Bash: 1.5, Read: 2 }, null, { Read: 3, Édit: 0 }]],
    ],
  },
};
