/** What the toasts of accounts, expired conversations and Stop scripts say. The ones that hold a time are recorded in two time zones. */
import { play, type Step } from '../../../hooks/fixtures/record/page';
import { noteToasts, setProject } from './auto-names';
import * as datetime from '../../../../../src/renderer/lib/datetime';
import { describeAccountRefusedWaiting, describeAccountSwitchResult, describeAccountSwitched, describeAccountsAllFull, describeAccountsFollowing, describePlanStillRefused } from '../../../../../src/renderer/lib/account-toasts';
import { describeConversationExpired } from '../../../../../src/renderer/lib/conversation-expired';
import { showConversationExpiredNotices } from '../../../../../src/renderer/lib/conversation-expired-toast';
import { stopScriptFailureBody } from '../../../../../src/renderer/lib/stop-script-toast';

const DAY = 24 * 60 * 60 * 1000;
const NOW = '2026-10-04T12:00:00.000Z';
const now = Date.parse(NOW);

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

const expired = { projectId: 'p', taskId: 't', taskTitle: title };

/** The original keeps its formats, with the time zone they were made in. This makes it forget them. */
const forgetZone = (): void => datetime.__setLocaleForTests(undefined);

const inZone = (timeZone: string) => {
  const suffix = timeZone === 'UTC' ? '' : `-${timeZone.split('/')[1].toLowerCase().replace('_', '-')}`;
  return {
    [`account-toasts${suffix}`]: { call: (kind: string, subject: never, taskTitle: string | null) => { forgetZone(); return accountTexts[kind](subject, taskTitle); }, inputs: accountInputs, now: NOW, timeZone },
    [`conversation-expired${suffix}`]: {
      call: (lastActiveAt: string | null) => { forgetZone(); return describeConversationExpired({ ...expired, lastActiveAt }, new Date(NOW)); },
      inputs: [[null], [''], ['bogus'], ['2026-09-30T02:00:00.000Z'], ['2025-09-30T12:00:00.000Z']],
      timeZone,
    },
  };
};

const TAKE = 'tasks.takeConversationExpired';
const notice = (change: object = {}) => ({ projectId: 'project-1', taskId: 'task-1', taskTitle: 'Resume me', lastActiveAt: null, ...change });

const failures = [
  { kind: 'exit-code', exitCode: 2, detail: 'compose: no such service' },
  { kind: 'exit-code', exitCode: 1, detail: 'Could not reach the daemon.' },
  { kind: 'exit-code', exitCode: 127, detail: '' },
  { kind: 'exit-code', exitCode: 3221225786, detail: '  ' },
  ...[30_000, 1_000, 60_000, 120_000, 59_499, 59_500, 89_000, 90_000, 0, 2_500, 90_000_000].map((timeoutMs) => ({ kind: 'timeout', timeoutMs })),
  { kind: 'error', detail: 'spawn failed' },
  { kind: 'error', detail: '' },
] as Parameters<typeof stopScriptFailureBody>[0]['failure'][];

export default {
  ...inZone('UTC'),
  ...inZone('America/New_York'),
  'conversation-expired-notices': {
    call: (steps: Step[]) => play(steps, ({ note }) => {
      setProject('project-1');
      noteToasts(note);
      return { show: (projectId: string) => { void showConversationExpiredNotices(projectId).then(() => note('over')); }, project: setProject };
    }),
    now: '2026-10-04T12:00:00.000Z',
    inputs: ([
      [['show', 'project-1'], ['answer', TAKE, []]],
      [['show', 'project-1'], ['answer', TAKE, [notice(), notice({ taskId: 'task-2', taskTitle: 'Another', lastActiveAt: '2026-08-16T14:00:00.000Z' }), notice({ taskId: 'task-3', lastActiveAt: '2025-08-16T14:00:00.000Z' })]]],
      [['show', 'project-1'], ['answer', TAKE, [notice({ projectId: 'project-2' })]]],
      [['show', 'project-1'], ['fail', TAKE, 'ipc closed']],
      [['show', 'project-1'], ['project', 'project-2'], ['answer', TAKE, [notice()]]],
      [['show', 'project-1'], ['project', null], ['answer', TAKE, [notice()]]],
      [['show', 'project-1'], ['project', 'project-2'], ['project', 'project-1'], ['answer', TAKE, [notice()]]],
    ] as Step[][]).map((steps) => [steps]),
  },
  'stop-script-failure-body': {
    call: (taskTitle: string, failure: (typeof failures)[number]) => stopScriptFailureBody({ taskTitle, failure }),
    inputs: [...failures.map((failure) => ['Fix login', failure] as const), ['Añadir 😀 {x}', failures[0]] as const],
  },
};
