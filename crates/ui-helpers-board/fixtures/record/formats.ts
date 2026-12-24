import * as session from '../../../../src/renderer/utils/format-session';
import { each, seeded } from './helpers';

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const next = seeded(11);
const durations = [
  0, -0, 1, 49, 50, 99, 499, 500, 1499, 1500, 2400, 2449.5, 2450, 5 * SECOND, 25_600, 45 * SECOND, 59_000, 59_499, 59_500, 59_940, 59_949, 59_950, 59_960, 59_999, 59_999.9,
  MINUTE, MINUTE + 3 * SECOND, MINUTE + 12 * SECOND, 90_000, 89_999, 23 * MINUTE + 43 * SECOND, 37 * MINUTE + 37 * SECOND, 58 * MINUTE + 29 * SECOND, 59 * MINUTE + 31 * SECOND, 3_599_000, 3_599_500,
  HOUR - 1, HOUR, HOUR + 5 * MINUTE + 40 * SECOND, HOUR + 59 * MINUTE + 30 * SECOND, 5_400_000, 7_261_000, 23 * HOUR + 59 * MINUTE + 31 * SECOND, DAY - 1, DAY, DAY + 29 * MINUTE, DAY + 31 * MINUTE,
  7 * DAY + 9 * HOUR + 42 * MINUTE, 9 * DAY + 9 * HOUR + 12 * MINUTE, 16 * DAY, 400 * DAY, 1e18, 1e25,
  -1, -400, -500, -501, -5 * SECOND, -90_000, -2 * DAY, NaN, Infinity, -Infinity,
  ...Array.from({ length: 60 }, () => next(3 * DAY)), ...Array.from({ length: 30 }, () => next(2 * MINUTE) + 0.5),
];
const costs = [
  0, -0, -5, -0.5, NaN, Infinity, -Infinity, 0.001, 0.009, 0.0099999, 0.01, 0.014, 0.015, 0.025, 0.125, 0.135, 0.994, 0.995, 0.996, 1.005, 1.5, 2.675, 42, 99.99, 99.995, 999.995, 999.999, 1495.17, 12345.6, 1_000_000,
  1e15, 1e21, 123456789.125,
  ...Array.from({ length: 40 }, () => next(5_000_000) / 1000),
];

export default {
  'format-duration': { call: session.formatDuration, inputs: each(durations) },
  'format-coarse-duration': { call: session.formatCoarseDuration, inputs: each(durations) },
  'format-span': { call: session.formatSpan, inputs: each(durations) },
  'format-span-compact': { call: session.formatSpanCompact, inputs: each(durations) },
  'format-call-duration': { call: session.formatCallDuration, inputs: each(durations) },
  'to-fixed-1': { call: (value: number) => value.toFixed(1), inputs: each([0, -0, 1.25, 1.75, -1.25, 0.25, 2.25, 0.05, 0.15, 0.35, 1.45, 8.25, 99.95, 999.95, 1234.75, -0.04, 1e20, 1e21, 1.5, 123456789012.25, ...durations.filter(Number.isFinite).map((value) => value / 1000)]) },
  'format-cost': { call: session.formatCost, inputs: each(costs) },
};
