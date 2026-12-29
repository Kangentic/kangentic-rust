// The board: its plain functions, and what its components draw for the scenarios in `record/`.
import { draw } from './record/draw';
import type { Scenario } from './record/draw';
import { ages, clocks, panels, reasonPairs, snapshotPairs, snapshots, triggers } from './record/debug';
import { boards, cardParts, cards, lanes, menus, toolbars } from './record/scenarios';
import { activityLine, activityLineMarkClass, activityLineSortValue, activityLineTextClass, isLiveLine } from '../../../../../src/renderer/components/board/activity-line';
import type { ActivityLineInput } from '../../../../../src/renderer/components/board/activity-line';
import { formatActivityReasonText } from '../../../../../src/renderer/components/board/activity-reason-text';
import { agentActivityMark, agentWaitKind, cardTitleMark, isStallFlagged, isStoppedReason, titleRowMark, waitMarkForReason } from '../../../../../src/renderer/components/board/agent-wait';
import { placeContextMenu } from '../../../../../src/renderer/components/board/context-menu-placement';
import { laneFlexStyle, laneShape, laneShapesKey, laneWidthRange } from '../../../../../src/renderer/components/board/lane-widths';
import type { LaneShape, LaneShapeInput } from '../../../../../src/renderer/components/board/lane-widths';
import { RESTING_TRANSFORM } from '../../../../../src/renderer/components/board/resting-transform';
import { BACKLOG_TOOLBAR_COLLAPSE, TOOLBAR_COLLAPSE, TOOLBAR_ROW_CLASS, TOOLBAR_SEARCH_ROOM_PX, chooseCollapseStep, collapseStepAttributes } from '../../../../../src/renderer/components/board/toolbar-collapse';
import { prHostMarkId } from '../../../../../src/renderer/components/PrLink';
import { arrowheadLength, linkPaths, linkPorts } from '../../../../../src/renderer/components/board/workflow-links-geometry';
import {
  computeGridLayout, formatHHMMSS, formatPtyAge, formatSignalAge, reasonsEqual, snapshotsContentEqual, triggerExplanation,
} from '../../../../../src/renderer/components/debug/ActivityDebugOverlay';
import { pickWatchdog } from '../../../../../src/renderer/components/debug/ActivityTimeline';
import type { ActivityReason, ActivityState, ColumnWidth, SessionDisplayState } from '../../../../../src/shared/types';

const NOW = Date.UTC(2026, 0, 2, 12, 0, 0);
const ago = (milliseconds: number) => NOW - milliseconds;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

const reasons: ActivityReason[] = [
  { kind: 'idle', since: ago(0) },
  { kind: 'idle', since: ago(42_000) },
  { kind: 'idle', since: ago(3 * MINUTE + 5000), stopped: true },
  { kind: 'idle', since: ago(26 * HOUR), stopped: false },
  { kind: 'idle', since: ago(5 * MINUTE), inOwnCall: true },
  { kind: 'permission', since: ago(59_000) },
  { kind: 'permission', since: ago(4 * MINUTE), waitKind: 'question' },
  { kind: 'permission', since: ago(2 * HOUR + 7 * MINUTE), waitKind: 'approval' },
  { kind: 'permission', since: ago(-5000), waitKind: 'approval' },
  { kind: 'tool', pendingCount: 1, currentTool: 'Bash' },
  { kind: 'tool', pendingCount: 1, currentTool: null },
  { kind: 'tool', pendingCount: 1234, currentTool: '' },
  { kind: 'tool', pendingCount: 2, currentTool: 'mcp__café__🙂' },
  { kind: 'subagent', depth: 1 },
  { kind: 'subagent', depth: 3 },
  { kind: 'background-shell', count: 1, ids: [] },
  { kind: 'background-shell', count: 2, ids: [] },
  { kind: 'background-shell', count: 1, ids: ['bash_1'] },
  { kind: 'background-shell', count: 3, ids: ['bash_1', 'bash_2'] },
  { kind: 'turn-active' },
];
const activities: (ActivityState | null | undefined)[] = ['thinking', 'idle', 'permission', null, undefined];
const everyReason = [...reasons, null, undefined];

const input = (changes: Partial<ActivityLineInput>): ActivityLineInput => ({
  status: 'running', activity: 'thinking', reason: null, suspendedBy: null, exitedAt: null,
  isCommandTerminal: false, reasonStartedAt: null, reasonSettled: false, ...changes,
});
const lines: ActivityLineInput[] = [
  ...activities.flatMap((activity) => everyReason.flatMap((reason) => [false, true].map((isCommandTerminal) => input({ activity, reason, isCommandTerminal, reasonSettled: true })))),
  ...reasons.flatMap((reason) => [
    input({ reason, reasonStartedAt: ago(5 * MINUTE) }),
    input({ reason, reasonStartedAt: ago(5 * MINUTE), reasonSettled: true }),
    input({ reason, reasonStartedAt: ago(20_000), reasonSettled: true }),
  ]),
  ...(['auto', 'user', 'system', 'low_memory', null, undefined] as const).map((suspendedBy) => input({ status: 'suspended', suspendedBy, activity: 'permission', reason: reasons[6] })),
  input({ status: 'queued', activity: 'idle', reason: reasons[1] }),
  ...[null, undefined, '', 'not a date', new Date(ago(1000)).toISOString(), new Date(ago(3 * MINUTE)).toISOString(), new Date(ago(5 * HOUR)).toISOString(), new Date(ago(50 * HOUR)).toISOString()]
    .map((exitedAt) => input({ status: 'exited', exitedAt })),
];

const displayStates: SessionDisplayState[] = [
  { kind: 'none' }, { kind: 'preparing', label: 'Preparing' }, { kind: 'initializing', label: 'Starting' }, { kind: 'queued' },
  ...(['thinking', 'idle', 'permission'] as const).map((activity) => ({ kind: 'running', activity, usage: null }) as SessionDisplayState),
  { kind: 'suspended' } as SessionDisplayState, { kind: 'exited', exitCode: 1 } as SessionDisplayState,
];
const flags = [false, true];
const shapes: LaneShape[] = ['shared', 'shrunk', 'collapsed'];
const widths: ColumnWidth[] = ['narrow', 'default', 'wide', 'fill'];
const card = (left: number, top: number, more: object = {}) => ({ left, right: left + 270, top, height: 96, ...more });
const links = [
  [],
  [{ key: 'a-b', fromId: 'a', from: card(10, 20, { portY: 40 }), toId: 'b', to: card(310, 220, { portY: 243.5 }) }],
  [
    { key: 'a-b', fromId: 'a', from: card(10, 20), toId: 'b', to: card(310, 220) },
    { key: 'a-c', fromId: 'a', from: card(10, 20), toId: 'c', to: card(610.25, -80.125) },
    { key: 'c-b', fromId: 'c', from: card(610.25, -80.125), toId: 'b', to: card(310, 220) },
    { key: 'b-d', fromId: 'b', from: card(310, 220), toId: 'd', to: card(320, 400, { height: 40 }) },
  ],
  [{ key: 'edge', fromId: 'x', from: card(0, 0), toId: 'y', to: card(24, 10) }],
  [{ key: 'near', fromId: 'x', from: card(-5, 0, { portY: 0 }), toId: 'y', to: card(18.9, 10) }],
];
const costs = [700, 560, 480, 400, 380];
const drawing = (scenarios: Scenario[]) => ({ call: draw, inputs: scenarios.map((scenario) => [scenario]), now: new Date(NOW).toISOString() });
const knownTriggers = [
  'force-thinking', 'force-idle', 'interrupted', 'timer:stability', 'timer:stale-thinking', 'timer:bg-shell-hatch', 'timer:stuck-pending-tools',
  'timer:stuck-subagent', 'event:bg-shells-adopted', 'event:bg-shell-service:mcp',
];

export default {
  'activity-line': {
    call: (line: ActivityLineInput) => {
      const shown = activityLine(line, NOW);
      return { ...shown, textClass: activityLineTextClass(shown.tone), markClass: activityLineMarkClass(shown.tone), isLive: isLiveLine(shown), sortValue: activityLineSortValue(line) };
    },
    inputs: lines.map((line) => [line]),
    now: new Date(NOW).toISOString(),
  },
  'activity-reason-text': { call: (reason: ActivityReason) => formatActivityReasonText(reason, NOW), inputs: reasons.map((reason) => [reason]) },
  'agent-wait': {
    call: (activity: ActivityState | null | undefined, reason: ActivityReason | null | undefined) => ({
      kind: agentWaitKind(activity, reason), stopped: isStoppedReason(reason), mark: agentActivityMark(activity, reason),
      reasonMark: reason?.kind === 'permission' ? waitMarkForReason(reason) : null,
    }),
    inputs: activities.flatMap((activity) => everyReason.map((reason) => [activity, reason])),
  },
  'title-marks': {
    call: (state: SessionDisplayState, reason: ActivityReason | null, isOn: boolean) => {
      const row = titleRowMark(state, reason, isOn);
      return { row, stalled: isStallFlagged(state, isOn), card: cardTitleMark(state, isOn, { shown: row.isIdle, mark: row.mark, reason: reason ?? undefined }) };
    },
    inputs: displayStates.flatMap((state) => [null, reasons[1], reasons[2], reasons[6]].flatMap((reason) => flags.map((isOn) => [state, reason, isOn]))),
  },
  'context-menu-placement': {
    call: placeContextMenu,
    inputs: [[100, 100, 200, 300], [1190, 100, 200, 300], [100, 790, 200, 300], [100, 400, 200, 900], [-20, -20, 200, 300], [500, 500, 2000, 784], [500, 500, 200, 785]]
      .map(([x, y, width, height]) => [{ x, y }, { width, height }, { width: 1200, height: 800 }]).concat([[{ x: 5, y: 5 }, { width: 300, height: 300 }, { width: 100, height: 100 }]]),
  },
  'lane-shape': {
    call: laneShape,
    inputs: flags.flatMap((collapsed) => flags.flatMap((occupied) => flags.flatMap((isDone) => flags.map((shrinkEmpty) => [{ collapsed, occupied, isDone, shrinkEmpty } satisfies LaneShapeInput])))),
  },
  'lane-flex-style': {
    call: (shape: LaneShape, width: ColumnWidth) => ({ range: laneWidthRange(width), style: laneFlexStyle(shape, laneWidthRange(width)) }),
    inputs: shapes.flatMap((shape) => widths.map((width) => [shape, width])),
  },
  'lane-shapes-key': { call: laneShapesKey, inputs: [[[]], [[{ id: 'a', shape: 'shared' }]], [[{ id: 'a', shape: 'shrunk' }, { id: 'b', shape: 'collapsed' }]]] },
  'resting-transform': { call: () => RESTING_TRANSFORM, inputs: [[]] },
  'choose-collapse-step': {
    call: (stepCosts: number[], available: number, room: number | null) => chooseCollapseStep(stepCosts, available, room ?? undefined),
    inputs: [[costs, 1000, null], [costs, 852, null], [costs, 851.9, null], [costs, 640, null], [costs, 552, null], [costs, 500, null], [costs, 0, null], [[], 500, null], [costs, 700, 0], [[0, 0, 0, 0, 0], 100, null]],
  },
  'collapse-step-attributes': { call: collapseStepAttributes, inputs: [0, 1, 2, 3, 4].map((step) => [step]) },
  'toolbar-classes': { call: () => ({ row: TOOLBAR_ROW_CLASS, room: TOOLBAR_SEARCH_ROOM_PX, board: TOOLBAR_COLLAPSE, backlog: BACKLOG_TOOLBAR_COLLAPSE }), inputs: [[]] },
  'link-paths': { call: linkPaths, inputs: links.flatMap((some) => [[some, 0], [some, arrowheadLength(1.5)], [some, arrowheadLength(2)]]) },
  'link-ports': { call: linkPorts, inputs: links.map((some) => [some]) },
  'grid-layout': { call: computeGridLayout, inputs: [0, 1, 2, 3, 4, 5, 9, 10, 50].map((count) => [count]) },
  'reasons-equal': { call: reasonsEqual, inputs: reasonPairs },
  'snapshots-equal': { call: snapshotsContentEqual, inputs: snapshotPairs },
  'trigger-explanation': { call: triggerExplanation, inputs: triggers(knownTriggers) },
  'signal-age': { call: (age: number | null) => [formatSignalAge(age), formatPtyAge(age)], inputs: ages },
  'clock': { call: (time: number) => formatHHMMSS(new Date(time)), inputs: clocks, timeZone: 'America/New_York' },
  'watchdog': { call: pickWatchdog, inputs: snapshots.map((snapshot) => [snapshot]) },
  // The host decides the mark. A company's own server and a host with no mark have none.
  'pr-host-mark': {
    call: prHostMarkId,
    inputs: [
      'https://github.com/sample/app/pull/12', 'https://www.github.com/sample/app/pull/12', 'https://github.example.com/sample/app/pull/12',
      'https://github.com.example.com/sample/app/pull/12', 'https://gitlab.com/sample/app/-/merge_requests/12', 'https://gitlab.example.com/sample/app/-/merge_requests/12',
      'https://bitbucket.org/sample/app/pull-requests/12', 'https://bitbucket.example.com/projects/SAMPLE/repos/app/pull-requests/12',
      'https://dev.azure.com/sample/app/_git/app/pullrequest/12', 'https://sample.visualstudio.com/app/_git/app/pullrequest/12',
      'https://example.com/github.com/sample/app/pull/12', 'not a link', '',
    ].map((url): [string] => [url]),
  },
  'draw-cards': drawing(cards),
  'draw-card-parts': drawing(cardParts(lines.filter((_, index) => index % 17 === 0).map((line) => activityLine(line, NOW)))),
  'draw-lanes': drawing(lanes),
  'draw-boards': drawing(boards),
  'draw-toolbars': drawing(toolbars),
  'draw-menus': drawing(menus),
  'draw-debug': drawing(panels),
};
