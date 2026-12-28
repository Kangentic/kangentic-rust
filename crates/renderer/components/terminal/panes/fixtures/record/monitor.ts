// The rows of the monitor, and what its plain functions are asked. The cases are those of `tests/unit/monitor-*.test.ts`, and some at the edges.
import { NOW, PROJECT, ago, reasons } from '../../../../board/fixtures/record/scenarios';
import { activityLine } from '../../../../../../../src/renderer/components/board/activity-line';
import {
  applyProjectScope, bucketOf, filterRows, groupRows, isLiveBucket, monitorActivityMark, monitorActivitySortValue, monitorLineInput, monitorSlotKind,
  needsUser, sortRows, summarize, toRenderUnits,
} from '../../../../../../../src/renderer/components/monitor/monitor-view-model';
import { planMonitorWorkspaceRestore } from '../../../../../../../src/renderer/components/monitor/monitor-workspace-restore';
import { DEFAULT_CONFIG } from '../../../../../../../src/shared/types';
import type { MonitorSessionRow, MonitorView, SerializedWorkspace } from '../../../../../../../src/shared/types';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const at = (milliseconds: number) => new Date(ago(milliseconds)).toISOString();

export const row = (changes: Partial<MonitorSessionRow> = {}): MonitorSessionRow => ({
  sessionId: 'session-1', projectId: PROJECT, projectName: 'sample', taskId: 'task-1', taskTitle: 'Fix the resize race',
  outputPeek: ['npm run typecheck', 'no errors'], description: null, displayId: 41, columnName: 'Executing', commandTerminalBranch: null,
  automationsDisabled: false, workflow: null, track: null, modelReported: true, startBlockedReason: null, suspendedBy: null, browserRunning: false,
  priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, prMergeReadiness: null, agentName: 'claude', modelDisplayName: 'Opus 5.5',
  effort: 'xhigh', permissionMode: 'plan', startedAt: at(HOUR), exitedAt: null, status: 'running', activity: 'thinking', activityReason: null,
  lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false, ...changes,
}) as MonitorSessionRow;
export const finished = (since: number, changes: Partial<MonitorSessionRow> = {}) => row({ status: 'exited', activity: null, exitedAt: at(since), ...changes });
const activityOf = (kind: string) => (kind === 'idle' || kind === 'permission' ? kind : 'thinking');

/** One row in each state a row can have. */
const single: MonitorSessionRow[] = [
  ...(['running', 'suspended', 'queued', 'exited'] as const).flatMap((status) => (
    ['thinking', 'idle', 'permission', null].map((activity) => row({ status, activity } as Partial<MonitorSessionRow>))
  )),
  ...Object.values(reasons).flatMap((activityReason) => [false, true].map((isCommandTerminal) => (
    row({ activity: activityOf(activityReason.kind), activityReason, isCommandTerminal } as Partial<MonitorSessionRow>)
  ))),
  // The activity and its reason do not agree.
  row({ activity: 'thinking', activityReason: reasons.idle }), row({ activity: 'idle', activityReason: reasons.tool }),
  row({ activity: 'permission', activityReason: reasons.idle }), row({ status: 'exited', activity: 'idle', activityReason: reasons.ownCall }),
  ...['A task', '', '**  **'].flatMap((description) => (['running', 'suspended', 'exited'] as const).map((status) => row({ description, status }))),
  ...['user', 'system', 'auto', 'low_memory'].map((suspendedBy) => row({ status: 'suspended', suspendedBy } as Partial<MonitorSessionRow>)),
  finished(HOUR), finished(3 * MINUTE), finished(0, { exitedAt: 'not-a-date' }), finished(0, { exitedAt: null }),
];
const one = (each: MonitorSessionRow, reasonStartedAt: number | null, settled: boolean) => {
  const { state, tone, mark, text, tipText, waitSince } = activityLine(monitorLineInput(each, reasonStartedAt, settled), NOW);
  return {
    bucket: bucketOf(each), isLive: isLiveBucket(bucketOf(each)), marks: [false, true].map((needsYou) => monitorActivityMark(each, needsYou)),
    slots: (['lines', 'latest', null] as const).flatMap((mode) => [false, true].map((hasTrail) => monitorSlotKind(each, mode, hasTrail))),
    sortValue: monitorActivitySortValue(each), needsUser: needsUser(each), line: { state, tone, text, tipText, waitSince: waitSince ?? null, mark },
  };
};

const started = (sessionId: string, startedAt: string, changes: Partial<MonitorSessionRow> = {}) => row({ sessionId, startedAt, ...changes });
/** Rows of three projects in every state, out of order. */
export const many: MonitorSessionRow[] = [
  started('done', at(5 * HOUR), { status: 'exited', activity: null, exitedAt: at(HOUR), taskTitle: 'Landing copy', projectId: 'project-3', projectName: 'Zebra' }),
  started('works', at(2 * HOUR), { labels: ['crypto', 'Noise'], displayId: 999 }),
  started('waits', at(HOUR), { activity: 'idle', activityReason: reasons.idle, projectId: 'project-2', projectName: 'alpha' }),
  started('asks', at(4 * HOUR), { activity: 'permission', activityReason: reasons.approval, agentName: null, modelDisplayName: null, displayId: null }),
  started('paused', at(3 * HOUR), { status: 'suspended', activity: 'thinking', columnName: 'Code Review' }),
  started('queued', at(HOUR), { status: 'queued', activity: null, projectId: 'project-2', projectName: 'alpha' }),
  started('broken', 'not-a-date', { activity: 'thinking', projectId: 'project-3', projectName: 'Zebra' }),
  started('ends', at(HOUR), { activity: 'idle', activityReason: reasons.ownCall, taskTitle: 'ÉCOLE Straße' }),
];
const VIEW: MonitorView = DEFAULT_CONFIG.monitor;
const views: Partial<MonitorView>[] = [
  {}, { liveOnly: true }, { sort: 'recently-started' }, { groupBy: 'project' }, { groupBy: 'project', sort: 'recently-started' },
  { projectFilter: ['project-2'] }, { projectFilter: [PROJECT, 'project-3'] }, { projectFilter: ['project-9'] },
  { stateFilter: ['needs-you'] }, { stateFilter: ['idle', 'finished'] }, { stateFilter: ['idle'], liveOnly: true },
  ...['LANDING', ' crypto ', '#999', 'null', 'opus 5.5', 'code review', 'école', 'straße', 'alpha queued', 'claude opus', '\u00a0zebra\n', '   '].map((textFilter) => ({ textFilter })),
];
const ids = (rows: readonly MonitorSessionRow[]) => rows.map(({ sessionId }) => sessionId);
/** All that the page does with its rows, one step after the other. */
const lines = (rows: MonitorSessionRow[], changes: Partial<MonitorView>, columns: number) => {
  const view = { ...VIEW, ...changes };
  const left = filterRows(rows, view);
  const groups = groupRows(sortRows(left, view.sort), view.groupBy);
  return {
    left: ids(left), scope: ids(applyProjectScope(rows, view.projectFilter)), summary: summarize(applyProjectScope(rows, view.projectFilter)),
    groups: groups.map(({ key, label, rows: each }) => ({ key, label, rows: ids(each) })),
    units: toRenderUnits(groups, columns).map((unit) => (unit.kind === 'header' ? { key: unit.key, label: unit.label, count: unit.count } : { key: unit.key, rows: ids(unit.rows) })),
  };
};
const named = (names: string[]) => names.map((projectName, index) => row({ sessionId: `session-${index}`, projectId: `project-${index}`, projectName }));

type SavedWindow = SerializedWorkspace['windows'][number];
const saved = (anchor: string, changes: Partial<SavedWindow> = {}): SavedWindow => ({
  taskId: anchor, kind: 'task-detail', title: 'Task', geometry: { x: 0.1, y: 0.1, w: 0.4, h: 0.5 }, restoreGeometry: null, state: 'floating', ...changes,
});
const workspace = (windows: SavedWindow[]): SerializedWorkspace => ({ version: 1, windows, tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: null });
const restore = (windows: SavedWindow[] | null, ownedElsewhere: string[] = [], boardTaskIds: string[] = [], liveTaskIds: string[] = ['a', 'b']) => [
  { workspace: windows && workspace(windows), ownedElsewhere, boardTaskIds, liveTaskIds },
];
const both = [saved('project-1:a'), saved('project-1:b')];

export default {
  'monitor-row': {
    call: one,
    inputs: single.flatMap((each) => [[each, null, false], [each, ago(4 * MINUTE), false], [each, ago(4 * MINUTE), true]]),
    now: new Date(NOW).toISOString(),
  },
  'monitor-lines': {
    call: lines,
    inputs: [
      ...views.map((view) => [many, view, 2]), ...[0, 1, 3, 7].map((columns) => [many, {}, columns]), [[], {}, 2],
      [named(['zebra', 'Alpha', 'alpha', 'École', 'ecole', '_x', 'x-1', 'x10', 'x2', '', 'Zebra']), { groupBy: 'project' }, 1],
      // A project that was renamed while its rows were read keeps the name of its first row.
      [[row({ sessionId: 'a' }), row({ sessionId: 'b', projectName: 'renamed' })], { groupBy: 'project' }, 1],
    ],
  },
  'monitor-restore': {
    call: (input: Parameters<typeof planMonitorWorkspaceRestore>[0]) => {
      const { restorableAnchors, skippedAnchors } = planMonitorWorkspaceRestore(input);
      return { restorable: [...restorableAnchors].sort(), skipped: [...skippedAnchors] };
    },
    inputs: [
      restore(null), restore([]), restore(both), restore(both, ['b']), restore(both, [], ['a']), restore(both, [], [], ['b']), restore(both, [], [], []),
      restore([saved('project-9:a')], ['a']), restore([saved('not-an-anchor')]), restore([saved(':a')]), restore([saved('project-1:')], [], [], ['']),
      restore([saved('project-1:a:b')], [], [], ['a:b']), restore([saved('project-1:a', { kind: 'conversation' })]),
      restore([saved('project-1:a', { kind: undefined })]), restore([saved('project-1:a', { kind: 'other' as never })]),
      restore([saved('project-1:a'), saved('project-1:a')]),
    ],
  },
};
