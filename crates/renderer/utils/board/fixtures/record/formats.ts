import * as session from '../../../../../../src/renderer/utils/format-session';
import * as tokens from '../../../../../../src/renderer/utils/format-tokens';
import type { ModelDisplayGroup } from '../../../../../../src/shared/agent/model-id';
import type { ModelAliasOption } from '../../../../../../src/shared/types';
import { constant, each, seeded } from './helpers';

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

const counts = [
  0, -0, -5, 0.5, 850, 999, 999.95, 1000, 1049, 1050, 1149, 1200, 1250, 9950, 99_950, 999_949, 999_950, 999_960, 1e6, 1_050_000, 1_250_000, 999_949_999, 999_950_000, 1e9, 87_378_754_432, 999_950_000_000, 1e12, 1.25e12, 9.9995e14, 1e15, 1e34, NaN, Infinity, -Infinity,
  ...Array.from({ length: 60 }, () => next(2_000_000)), ...Array.from({ length: 30 }, () => next(2_000_000_000) * 700),
];
const windows = [0, -1, NaN, Infinity, 1, 40, 50, 500, 1000, 1500, 8192, 128_000, 200_000, 400_000, 999_999, 1e6, 1_050_000, 1_048_576, 2_000_000];
const names = {
  opus: 'Opus', 'claude-opus-5-5': 'Opus 5.5', 'claude-opus-5-5-20251101': ' opus 5.5 ', 'claude-sonnet-5-20250929': 'Sonnet 5', 'claude-sonnet-5-20250929[1m]': 'Sonnet 5 (1M)', unnamed: '', 'gpt-6-codex': 'GPT-6 Codex',
  'claude-haiku-5-20251001': 'Haiku 5', 'claude-haiku-5-20250101': 'Haiku 5',
};
const ids = [...Object.keys(names), 'nobody-names-this', ''];
const aliases: ModelAliasOption[] = [{ id: 'opus', resolvesTo: 'claude-opus-5-5' }, { id: 'sonnet' }, { id: 'best', resolvesTo: '' }, { id: 'opus', resolvesTo: 'gpt-6-codex' }, { id: 'haiku', resolvesTo: 'claude-haiku-5-20251001' }];
const group = (primaryId: string, oneMillionId: string | null, primaryIsOneMillion: boolean) => ({ primaryId, oneMillionId, primaryIsOneMillion, pinnedBuildIds: [], isSuperseded: false }) as ModelDisplayGroup;
const reported = { 'claude-opus-5-5': 200_000, 'claude-sonnet-5': 400_000, 'gpt-6-codex': 0 };
const occupancy = [0, 200_000, -1].flatMap((size) => [0, 50_000, 200_000, 200_001].flatMap((used) => [0, 0.4, 0.5, 42.5, 99.6, 100, 135, -3].map((percentage): [number, number, number] => [size, used, percentage])));

export default {
  'format-duration': { call: session.formatDuration, inputs: each(durations) },
  'format-coarse-duration': { call: session.formatCoarseDuration, inputs: each(durations) },
  'format-span': { call: session.formatSpan, inputs: each(durations) },
  'format-span-compact': { call: session.formatSpanCompact, inputs: each(durations) },
  'format-call-duration': { call: session.formatCallDuration, inputs: each(durations) },
  'format-token-count': { call: tokens.formatTokenCount, inputs: each(counts) },
  'format-context-window': { call: tokens.formatContextWindow, inputs: each(windows) },
  'model-context-badge': {
    call: (row: ModelDisplayGroup) => tokens.modelContextBadgeLabel(row, reported),
    inputs: each([...ids.map((id) => group(id, null, false)), group('claude-opus-5-5', 'claude-opus-5-5[1m]', false), group('claude-opus-5-5[1m]', null, true)]),
  },
  /** What the cases around it read, as arguments. */
  'model-names': { call: () => null, inputs: [[names, aliases, reported]] as never },
  'model-row-label': { call: (id: string) => tokens.modelRowLabel(id, names), inputs: each(ids) },
  'alias-row-view': { call: (alias: ModelAliasOption) => tokens.aliasRowView(alias, aliases, names), inputs: each([...aliases, { id: 'not offered', resolvesTo: 'opus' }]) },
  'model-headings': constant([tokens.modelAliasGroupHeading(), tokens.modelVersionSectionLabel(true), tokens.modelVersionSectionLabel(false)]),
  'offered-ids-by-name': { call: (offered: string[]) => Array.from(tokens.buildOfferedIdsByDisplayName(offered, names), ([name, id]) => `${name}: ${id}`).sort(), inputs: each([[], ids, [...ids].reverse()]) },
  'model-alias-title': { call: (id: string) => tokens.modelAliasTitle(id, aliases, names), inputs: each(['opus', 'sonnet', 'best', 'haiku', 'claude-opus-5-5', '']) },
  'context-percent': { call: (size: number, used: number, percentage: number) => [tokens.contextWindowDisplayPercent(size, used, percentage), tokens.isContextWindowOverBudget(size, used)], inputs: occupancy },
  'format-cost': { call: session.formatCost, inputs: each(costs) },
};
