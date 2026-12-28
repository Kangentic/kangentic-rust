/**
 * Dates and times, and the texts that hold one. Each is recorded in two time zones.
 *
 * No Korean or Traditional Chinese: Node writes their times another way than Electron does (`crates/shared/i18n`).
 */
import * as datetime from '../../../../../src/renderer/lib/datetime';
import { describeAccountRefusedWaiting, describeAccountSwitchResult, describeAccountSwitched, describeAccountsAllFull, describeAccountsFollowing, describePlanStillRefused } from '../../../../../src/renderer/lib/account-toasts';
import { describeConversationExpired } from '../../../../../src/renderer/lib/conversation-expired';

type Value = string | number | null;
const DAY = 24 * 60 * 60 * 1000;
const NOW = '2026-10-04T12:00:00.000Z';
const now = Date.parse(NOW);

const formats: Record<string, (value: Value, now: Date) => string> = {
  dateTime: datetime.formatDateTime,
  shortDateTime: datetime.formatShortDateTime,
  monthDayTime: datetime.formatMonthDayTime,
  monthDay: datetime.formatMonthDay,
  date: datetime.formatDate,
  numericDate: datetime.formatNumericDate,
  time: datetime.formatTime,
  shortTime: datetime.formatShortTime,
  clockTime: datetime.formatClockTime,
  publishTime: datetime.formatPublishTime,
  relativeTime: datetime.formatRelativeTime,
  timeAgo: (value, moment) => datetime.formatTimeAgo(value, moment.getTime()),
  narrowTimeAgo: (value, moment) => datetime.formatTimeAgo(value, moment.getTime(), 'narrow'),
};

/** Everything one moment is shown as. `locale` is a language of the app. */
function shown(value: Value, locale: string, at: string): Record<string, string> {
  datetime.__setLocaleForTests(locale);
  const answers = Object.fromEntries(Object.entries(formats).map(([name, format]) => [name, format(value, new Date(at))]));
  datetime.__setLocaleForTests(undefined);
  return answers;
}

const ago = [
  0, 400, 499, 500, 10_000, 45_000, 59_000, 59_600, 59_999, 60_000, 37 * 60_000 + 59_000, 59.6 * 60_000, 3_600_000, 2.5 * 3_600_000, 11 * 3_600_000, 13 * 3_600_000, 23.6 * 3_600_000, DAY, 1.6 * DAY, 3 * DAY, 6 * DAY,
  6.6 * DAY, 7 * DAY, 29 * DAY, 30 * DAY, 200 * DAY, 277 * DAY, 364 * DAY, 365 * DAY, 548 * DAY, 99 * 365 * DAY,
];
const moments: Value[] = [
  ...ago.map((age) => now - age),
  ...[400, 10_000, 90_000, 2 * 3_600_000, 13 * 3_600_000, 3 * DAY, 400 * DAY].map((ahead) => now + ahead),
  '2026-10-04T00:00:00.000Z', '2026-10-03T23:59:59.999Z', '2026-10-02', '2026-10-03T18:20:00', '2026-10-04T01:30:00+09:00', '2026-01-01T03:00:00Z', '2025-12-31T23:30:00Z', '2024-02-29T12:00:00Z',
  'not a date', '', null, 0, 1.9, -1.9, 8.64e15 + 1, NaN,
];
const showInputs = [
  ...moments.map((moment) => [moment, 'en', NOW] as const),
  ...['de', 'es', 'ja'].flatMap((locale) => moments.slice(0, 40).map((moment) => [moment, locale, NOW] as const)),
  // The clocks change in New York on 1 November and on 8 March.
  ...['2026-10-31T16:00:00Z', '2026-11-01T04:30:00Z', '2026-11-01T06:30:00Z', '2026-11-01T17:00:00Z'].map((moment) => [moment, 'en', '2026-11-02T04:30:00.000Z'] as const),
  ...['2026-03-07T17:00:00Z', '2026-03-08T07:30:00Z'].map((moment) => [moment, 'en', '2026-03-09T04:30:00.000Z'] as const),
];

const pairs: [Value, Value][] = [
  ['2026-11-06T00:01:00', '2026-11-06T23:59:00'], ['2026-11-06T23:59:00', '2026-11-07T00:01:00'], ['2026-11-06T12:00:00', '2027-11-06T12:00:00'], ['2026-11-07T03:00:00Z', '2026-11-07T06:00:00Z'], [null, '2026-11-06'],
  ['2026-11-06', 'bogus'], ['2026-04-14T10:00:00Z', '2026-04-14T11:30:00Z'], ['2026-04-14T10:00:00Z', '2026-04-14T10:00:45Z'], [0, 90_000], [null, null], ['2026-04-14T10:00:00Z', null], ['2026-04-14T11:30:00Z', '2026-04-14T10:00:00Z'], [90_000, 0],
];

const title = 'Fix login';
const switched = { projectId: 'project-1', taskId: 'task-1', agent: 'claude', accountName: 'two@example.com', reason: 'limit' as const };
const result = { ok: true, agent: 'claude', accountName: 'two@example.com', moved: 0, pending: 0, failed: 0 };
const seconds = (offset: number): number => (now + offset) / 1000;
const accountInputs = [
  ['switched', switched, title], ['switched', switched, null], ['switched', switched, ''], ['switched', { ...switched, accountName: null }, null], ['switched', { ...switched, reason: 'no-subscription' }, title], ['switched', { ...switched, agent: 'new-agent', accountName: null }, title],
  ['switched', { ...switched, accountName: '' }, title], ['following', { agent: 'claude', accountName: '' }, null], ['stillRefused', { outcome: 'refused', agent: 'claude', accountName: '' }, null], ['switchResult', { ...result, accountName: '' }, null],
  ['refusedWaiting', null, title], ['refusedWaiting', null, null],
  ...[{ agent: 'claude', accountName: 'a@example.com' }, { agent: 'claude', accountName: null }, { agent: null, accountName: null }, { agent: null, accountName: 'a@example.com' }].map((found) => ['stillRefused', { outcome: 'refused', ...found }, null]),
  ...[
    {}, { moved: 1 }, { moved: 1200 }, { pending: 1 }, { pending: 2 }, { moved: 1, pending: 2 }, { moved: 2, pending: 1200 }, { moved: 1, pending: 2, failed: 1 }, { failed: 3 }, { ok: false, agent: null, accountName: null },
    { accountName: null }, { agent: null, accountName: null }, { accountName: null, moved: 2 },
  ].map((change) => ['switchResult', { ...result, ...change }, null]),
  ['following', { agent: 'claude', accountName: 'two@example.com' }, null], ['following', { agent: 'codex', accountName: null }, null],
  ...[null, 0, seconds(0), seconds(-3_600_000), seconds(1_000), seconds(2 * 3_600_000 + 600_000), seconds(DAY - 1_000), seconds(DAY), seconds(3 * DAY), seconds(100 * DAY)].map((resetsAt) => ['allFull', { reason: 'limit', agent: 'claude', resetsAt }, null]),
  ['allFull', { reason: 'no-subscription', agent: 'claude', resetsAt: null, projectId: 'p', taskId: 't' }, null],
] as [string, never, string | null][];

const accountTexts: Record<string, (subject: never, taskTitle: string | null) => unknown> = {
  switched: describeAccountSwitched,
  refusedWaiting: (_subject, taskTitle) => describeAccountRefusedWaiting(taskTitle),
  stillRefused: describePlanStillRefused,
  switchResult: describeAccountSwitchResult,
  following: describeAccountsFollowing,
  allFull: (subject) => describeAccountsAllFull(subject, now),
};

const notice = { projectId: 'p', taskId: 't', taskTitle: title };

const inZone = (timeZone: string) => {
  const suffix = timeZone === 'UTC' ? '' : `-${timeZone.split('/')[1].toLowerCase().replace('_', '-')}`;
  return {
    [`times${suffix}`]: { call: shown, inputs: showInputs, now: NOW, timeZone },
    [`time-pairs${suffix}`]: { call: (first: Value, second: Value) => ({ sameDay: datetime.isSameLocalDay(first, second), between: datetime.formatDurationBetween(first, second) }), inputs: pairs, timeZone },
    [`account-toasts${suffix}`]: { call: (kind: string, subject: never, taskTitle: string | null) => accountTexts[kind](subject, taskTitle), inputs: accountInputs, now: NOW, timeZone },
    [`conversation-expired${suffix}`]: {
      call: (lastActiveAt: string | null) => describeConversationExpired({ ...notice, lastActiveAt }, new Date(NOW)),
      inputs: [[null], [''], ['bogus'], ['2026-09-30T02:00:00.000Z'], ['2025-09-30T12:00:00.000Z']],
      timeZone,
    },
  };
};

export default {
  ...inZone('UTC'),
  ...inZone('America/New_York'),
  'relative-time-samples': {
    call: (locale: string) => {
      datetime.__setLocaleForTests(locale);
      const samples = datetime.relativeTimeSamples();
      datetime.__setLocaleForTests(undefined);
      return samples;
    },
    inputs: [['en'], ['de'], ['ja'], ['pl']],
  },
};
