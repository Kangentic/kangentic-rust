/** What the app says about programs that ran on after their task ended. */
import {
  describeLeftoverReport, groupByTask, recheckDelayMs, reportAgeOf, reportHasSettled, reportTitleOf, rowDetailOf, rowStateOf, rowsToRecheck, sectionsOf, splitProcessLabel,
  type LeftoverRowState, type LeftoverStopState,
} from '../../../../../src/renderer/lib/leftover-processes';
import type { LeftoverProcess, LeftoverProcessReport } from '../../../../../src/shared/types';

let nextId = 0;
function row(change: Partial<LeftoverProcess> = {}): LeftoverProcess {
  nextId += 1;
  return { id: `process-${nextId}`, taskId: 'task-a', taskTitle: 'Fix login', pid: 40000 + nextId, label: 'node (vite)', outcome: 'stopped', reason: null, place: 'worktree', ...change };
}
const REPORTED_AT = '2026-10-06T19:59:13.000Z';
const report = (processes: LeftoverProcess[], stoppingEnabled = true, reportedAt = REPORTED_AT): LeftoverProcessReport => ({ id: 'report-1', stoppingEnabled, processes, reportedAt });
const other = { taskId: 'task-b', taskTitle: 'Update deps' };
const kept = (change: Partial<LeftoverProcess> = {}) => row({ outcome: 'kept', ...change });
const failed = (change: Partial<LeftoverProcess> = {}) => row({ outcome: 'failed', ...change });

const reports = [
  report([]),
  report([row()]), report([row(), row()]), report([row(), row(other)]), report([row(), row(), row(other)]),
  report([row(), kept({ reason: 'window' }), kept({ reason: 'multiplexer' })]), report([kept()]), report([kept(), row(other)]), report([kept(), kept(other)]),
  report([failed()]), report([row(), failed()]), report([failed(), kept()]), report([failed(), failed(), kept(), kept()]), report([failed(), failed()]),
  report([failed(), row(other)]), report([failed(), failed(other)]), report([failed(), kept(other)]), report([failed(), failed(other), kept(), kept()]),
  report([kept()], false), report([kept(), kept(), kept()], false), report([kept(), kept(other)], false), report([kept(), kept(), kept(other)], false), report([kept(), row(other)], false),
];

const rowStates: LeftoverRowState[] = ['running', 'stopping', 'stopped', 'ended', 'failed'];
const stopStates: (LeftoverStopState | undefined)[] = [undefined, 'stopping', 'stopped', 'ended', 'failed'];
const everyRow = [row(), kept(), failed(), kept({ place: 'project' }), ...(['window', 'multiplexer', 'shared', 'outside'] as const).flatMap((reason) => [kept({ reason }), kept({ reason, place: 'project' })])];

const toastRow = kept({ reason: 'window' });
const openRow = failed();
const hiddenRow = kept({ reason: 'shared' });
const endedRow = kept({ reason: 'shared' });
const input = {
  reports: {
    'report-toast': report([toastRow, row(), endedRow], true, '2026-10-06T19:59:00.000Z'),
    'report-open': report([openRow], true, '2026-10-06T19:58:00.000Z'),
    'report-hidden': report([hiddenRow], true, '2026-10-06T20:00:00.000Z'),
  },
  reportToasts: { 'report-toast': 'toast-1', 'report-hidden': 'toast-closed' },
  openReportId: 'report-open' as string | null,
  stopStates: { [endedRow.id]: 'ended' } as Record<string, LeftoverStopState>,
  visibleToastIds: ['toast-1'],
};
const reportedAtMs = Date.parse(REPORTED_AT);

export default {
  'describe-leftover-report': { call: describeLeftoverReport, inputs: reports.map((subject) => [subject]) },
  'leftover-report-title': { call: reportTitleOf, inputs: reports.map((subject) => [subject]) },
  'leftover-report-age': {
    call: (reportedAt: string, now: number) => reportAgeOf(report([], true, reportedAt), now),
    inputs: [...[12_000, 60_000, 37 * 60_000 + 50_000, 3 * 3_600_000 - 60_000].map((age) => [REPORTED_AT, reportedAtMs + age] as const), ['not a time', reportedAtMs] as const],
  },
  'split-process-label': { call: splitProcessLabel, inputs: ['node (vite)', 'python3 (http.server)', 'Google Chrome', 'a (b) (c)', 'a ()', ' (b)', 'a(b)', 'a (b', '', 'a (b)\n', 'a\u2028 (b)', 'a\u0085 (b)', 'é (😀)'].map((label) => [label]) },
  'leftover-row-state': { call: rowStateOf, inputs: [row(), kept(), failed()].flatMap((entry) => stopStates.map((state) => [entry, state] as const)) },
  'leftover-row-detail': { call: rowDetailOf, inputs: everyRow.flatMap((entry) => rowStates.map((state) => [entry, state] as const)) },
  'leftover-report-settled': {
    call: reportHasSettled,
    inputs: (() => {
      const [stopped, window, broken] = [row(), kept(), failed()];
      const subject = report([stopped, window, broken]);
      const states: Record<string, LeftoverStopState>[] = [{}, { [window.id]: 'ended' }, { [window.id]: 'ended', [broken.id]: 'stopping' }, { [window.id]: 'ended', [broken.id]: 'stopped' }, { [window.id]: 'stopped', [broken.id]: 'failed' }];
      return [...states.map((state) => [subject, state] as const), [report([row(), row()]), {}] as const, [report([]), {}] as const];
    })(),
  },
  'recheck-delay': { call: recheckDelayMs, inputs: [[REPORTED_AT, reportedAtMs + 10_000], [REPORTED_AT, reportedAtMs + 59_999], [REPORTED_AT, reportedAtMs + 60_000], [REPORTED_AT, reportedAtMs - 5_000], ['not a time', reportedAtMs]] },
  'rows-to-recheck': {
    call: ({ visibleToastIds, ...rest }: typeof input) => rowsToRecheck({ ...rest, visibleToastIds: new Set(visibleToastIds) }),
    inputs: [
      {}, { openReportId: null }, { openReportId: null, visibleToastIds: [] }, { openReportId: 'report-hidden' }, { visibleToastIds: ['toast-1', 'toast-closed'] }, { stopStates: { [openRow.id]: 'stopping' as const, [toastRow.id]: 'failed' as const } },
      { stopStates: { [toastRow.id]: 'ended' as const, [endedRow.id]: 'ended' as const } }, { reports: { a: report([kept()], true, 'not a time'), 'report-open': report([openRow]) }, reportToasts: { a: 'toast-1' } },
    ].map((change) => [{ ...input, ...change }]),
  },
  'leftover-sections': { call: sectionsOf, inputs: reports.slice(0, 12).map((subject) => [subject]) },
  'leftover-groups': { call: groupByTask, inputs: [...reports.slice(0, 8).map((subject) => [subject.processes]), [[row(), row(other), row({ taskTitle: 'Renamed since' })]]] },
};
