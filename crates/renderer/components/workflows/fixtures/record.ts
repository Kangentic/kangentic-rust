// The Workflows page, the update notes and the search palette: the plain functions of the originals.
import '../../../../../scripts/port-record-page';
import { HOUR, NOW, details, isoAt, layouts, pausedTask, planTasks, step, summary } from './record/data';
import { flow } from './record/flow';
import { parts } from './record/parts';
import { parseReleaseSections, releaseSectionCounts, sectionKeyForHeading } from '../../../../../src/renderer/components/updates/release-notes-sections';
import { arrangeChange, arrangeStart } from '../../../../../src/renderer/components/workflows/canvas-arrange';
import { estimatedCardHeight, withMeasuredHeights } from '../../../../../src/renderer/components/workflows/canvas-card-heights';
import { controllingPlanStep, planStepWait, waitMarker } from '../../../../../src/renderer/components/workflows/plan-step-wait';
import { buildWorkflowAriaLabelConfig } from '../../../../../src/renderer/components/workflows/workflow-aria-labels';
import {
  BREADCRUMB_STEP_COUNT, breadcrumbNameRoom, breadcrumbStepAttributes, firstCrumbBackTarget, pageBackTarget, resolveFirstCrumb,
} from '../../../../../src/renderer/components/workflows/workflow-breadcrumb';
import {
  addBlockerRefusal, blockerCandidates, canBlock, canWait, firstInRunOrder, linkRefusal, otherBoardDoneColor, pendingBlockers, reachedStepCount, removeRefusal, runOrder,
  stepRefusal, taskLabel, toggledRoute, unlinkRefusal, waitingOf, workflowColor, wouldLoop,
} from '../../../../../src/renderer/components/workflows/workflow-graph';
import { layoutWorkflow, smoothPath, transitiveReduction } from '../../../../../src/renderer/components/workflows/workflow-layout';
import type { LayoutLink, LayoutTask, Point } from '../../../../../src/renderer/components/workflows/workflow-layout';
import { workflowLiveState } from '../../../../../src/renderer/components/workflows/workflow-live-tasks';
import type { WorkflowTaskSession } from '../../../../../src/renderer/components/workflows/workflow-live-tasks';
import { progressShape } from '../../../../../src/renderer/components/workflows/workflow-progress';
import { isRunSpanCounting, rowClock, runSpanMs, shownPauseAt } from '../../../../../src/renderer/components/workflows/workflow-run-span';
import { countsLine, progressBarTitle, progressText, tasksText } from '../../../../../src/renderer/components/workflows/workflow-text';
import { trackStops } from '../../../../../src/renderer/components/workflows/workflow-track';
import type { ActivityReason, ActivityState, SessionStatus, WorkflowDetail, WorkflowRouteStep, WorkflowSummary, WorkflowTaskPlace, WorkflowViewTask } from '../../../../../src/shared/types';
import type { WorkflowOrigin } from '../../../../../src/renderer/stores/workflows-page-store';

const places: WorkflowTaskPlace[] = ['planned', 'todo', 'working', 'done'];
const none = null as string | null;

const graph = (detail: WorkflowDetail) => {
  const keys = [...detail.tasks.map((task) => task.key), 'gone'];
  return {
    tasks: detail.tasks.map((task) => ({
      label: taskLabel(task), doneColor: otherBoardDoneColor(detail, task), pending: pendingBlockers(detail, task.key).map((blocker) => blocker.key), waiting: waitingOf(detail, task),
      canWait: canWait(task), canBlock: canBlock(task), addBlocker: addBlockerRefusal(task), remove: removeRefusal(task), reached: reachedStepCount(task),
      steps: task.steps.map((_, index) => stepRefusal(task, index)), candidates: blockerCandidates(detail, task.key).map((candidate) => candidate.key),
    })),
    pairs: keys.flatMap((blocker) => keys.map((blocked) => ({ link: linkRefusal(detail, blocker, blocked), unlink: unlinkRefusal(detail, blocker, blocked), loops: wouldLoop(detail, blocker, blocked) }))),
    order: runOrder(detail).map((group) => group.map((task) => task.key)),
    first: firstInRunOrder(detail), firstOfSome: firstInRunOrder(detail, new Set(['d', 'z', 'c'])), firstOfNone: firstInRunOrder(detail, new Set()),
  };
};

const layout = (tasks: LayoutTask[], links: LayoutLink[]) => {
  const { positions, automaticPositions, edges, layers } = layoutWorkflow(tasks, links);
  return { positions: Object.fromEntries(positions), automaticPositions: Object.fromEntries(automaticPositions), edges, layers: Object.fromEntries(layers) };
};
const nodes = (places: [string, Point][]) => places.map(([id, position]) => ({ id, position }));

const session = (taskId: string, activity: ActivityState | null, reason: ActivityReason | null, startedAt: number | null = null, status: SessionStatus = 'running'): WorkflowTaskSession => (
  { taskId, displayId: Number(taskId.slice(1)), session: { status, suspendedBy: null } as WorkflowTaskSession['session'], activity, reason, reasonStartedAt: startedAt, reasonSettled: true });
const asks = (hours: number): ActivityReason => ({ kind: 'permission', since: NOW - hours * HOUR, waitKind: 'approval' });
const live: WorkflowTaskSession[] = [
  session('t1', 'thinking', { kind: 'turn-active' }), session('t2', 'permission', asks(1), NOW - HOUR), session('t3', 'permission', asks(3), NOW - 3 * HOUR),
  session('t4', 'idle', { kind: 'idle', since: NOW - 2 * HOUR }, NOW - 2 * HOUR), session('t5', 'thinking', { kind: 'tool', pendingCount: 1, currentTool: 'Bash' }),
  session('t6', 'idle', { kind: 'idle', since: NOW - 9000, inOwnCall: true }, NOW - 9000), session('t7', null, null, null, 'suspended'), session('t8', null, null, null, 'exited'),
  { ...session('t9', null, null), session: null }, session('t10', 'permission', { kind: 'permission', since: NOW - HOUR }, null),
];

const running = { started_at: isoAt(-5) };
const spans: WorkflowSummary[] = [
  summary('draft'), summary('running', {}, running), summary('done', {}, { ...running, finished_at: isoAt(-2) }), summary('paused', {}, { ...running, paused_at: isoAt(-1) }),
  summary('running', { inProgressCount: 2, pausedTasks: [pausedTask('a', isoAt(-4)), pausedTask('b', isoAt(-3))] }, running),
  summary('running', { inProgressCount: 2, pausedTasks: [pausedTask('b', isoAt(-3)), pausedTask('a', isoAt(-4))] }, running),
  summary('running', { inProgressCount: 2, pausedTasks: [pausedTask('a', isoAt(-4))] }, running),
  summary('running', { inProgressCount: 2, pausedTasks: [pausedTask('a', isoAt(-4)), pausedTask('b', null)] }, running),
  summary('running', { inProgressCount: 1, pausedTasks: [pausedTask('a', '')] }, running),
  summary('running', {}, { started_at: isoAt(4) }), summary('running', {}, { started_at: '' }), summary('done', {}, { ...running, finished_at: '' }),
];

const counts = [0, 1, 2, 1234];
const progress = [[0, 0, 0, 0], [5, 1, 2, 1], [12, 12, 0, 0], [13, 0, 0, 0], [13, 4, 5, 3], [13, 4, 6, 3], [40, 0, 8, 0], [40, 40, 0, 0], [40, 10, 20, 10], [100, 3, 9, 1], [3, 9, 9, 9], [-1, 2, 0, 0], [20, -3, 4, -1]]
  .map(([total, done, working, needsYou]) => ({ total, done, working, needsYou }));

const origins: (WorkflowOrigin | null)[] = [null, { kind: 'monitor' }, { kind: 'board', projectId: 'q' }, { kind: 'board', projectId: 'gone' }];
const flags = [false, true];
const crumbs = origins.flatMap((origin) => flags.flatMap((detached) => [null, '', 'q'].flatMap((currentProjectId) => flags.map((workflowOnCurrentBoard) => (
  { origin, detached, currentProjectId, homeProjectId: 'p', projectNames: { p: 'kangentic', q: 'mobile' }, workflowOnCurrentBoard })))));

const ends = { todo: { swimlaneId: 'todo', name: 'To Do', color: null, icon: null }, done: { swimlaneId: 'done', name: 'Done', color: '#10b981', icon: 'flag' } };
const route: WorkflowRouteStep[] = [step('Planning', 'done'), step('Skip', 'skipped'), step('Executing', 'current', { icon: 'play' }), step('Merge', 'ahead', { color: null })];

const start: [string, Point][] = [['a', { x: 0, y: 0 }], ['b', { x: 352, y: 10.5 }], ['c', { x: 704, y: 0 }]];
const edge = (blockerKey: string, blockedKey: string, waypoints: Point[] = []) => ({ id: `${blockerKey}->${blockedKey}`, blockerKey, blockedKey, waypoints });
const before = [edge('a', 'b'), edge('b', 'c'), edge('a', 'c', [{ x: 352, y: 6 }, { x: 608, y: 6 }])];

const headings = ['Features', ' FIXES: ', 'What’s new', 'whats new', 'Bug fixes', 'Breaking Change', 'Other', 'other::', 'Docs', '', 'constructor', '__proto__', 'toString', 'New:'];
const notes = [
  '', '\n\n', 'Just a line', '## Features\n- One\n- Two\n\n## Bug Fixes\r\n* Three\r\n+ Four\r\n',
  '## Other\n- z\n## Fixes\n- y\n## Features\n- x\n## Breaking changes\n- w', '## Docs\n- d\n## Features\n- f\n## Empty\n\n## Docs\n- again\n## Fixes\n- a\n## Fix\n- b',
  '- a line that\n  goes on\n  and on\n\n  a paragraph\nplain\n continued\nnew', '# C#\n- a\n## Title ##\n- b\n### Closed  ###  \n- c\n## ##\n- d\n# \n- e\n#Tight\n####### Seven\n- f',
  'a <!-- hidden --> b\n- <!<!-- x -->-- y --> z', '- kept\n<!-- opens\n- gone', '- kept\n   <!-- opens\n- gone', '- kept\n    <!-- opens\n- kept too', '- in <!-- a line\n- after', 'stray --> closer\n- x',
  '    - four spaces\n   - three\n\t- tab\n-none\n-\n- \n*  wide', '## constructor\n- lost\n## Features\n- f', '## Features\n- caf\u00e9 \u{1f642}\n- line\u2028break\n## A\u2028B\n- u', '- one\r- two\n## Fix\r- three', '\ufeff## Features\n- bom',
];

export default {
  ...flow,
  ...parts,
  'workflow-graph': { call: graph, inputs: details.map((detail) => [detail]) },
  'workflow-color': { call: workflowColor, inputs: [0, 1, 2.4, 2.5, 6, 7, -3, 0.4, -0.5].map((slot) => [slot]) },
  'toggled-route': { call: (steps: WorkflowRouteStep[], id: string) => toggledRoute(steps, id), inputs: [...route.map((one) => [route, one.swimlaneId]), [route, 'gone'], [[route[0]], 'planning'], [[], 'x']] },
  'plan-step-wait': {
    call: (task: WorkflowViewTask, held: boolean) => ({
      controlling: controllingPlanStep(task)?.swimlaneId ?? null,
      steps: task.steps.map((one, index) => { const wait = planStepWait(task, index, held); return { wait, marker: waitMarker(one, wait), plain: waitMarker(one, null) }; }),
    }),
    inputs: planTasks.flatMap((task) => flags.map((held) => [task, held])),
  },
  'workflow-layout': { call: layout, inputs: layouts },
  'transitive-reduction': { call: transitiveReduction, inputs: layouts.map(([tasks, links]) => [tasks.map((task) => task.key).slice(0, 9), links]) },
  'smooth-path': {
    call: (points: Point[], inset: number | null) => smoothPath(points, inset ?? undefined),
    inputs: [[], [{ x: 1, y: 2 }], [{ x: 0, y: 0 }, { x: 96, y: 0 }], [{ x: 96, y: 5 }, { x: 0, y: 5 }], [{ x: 3, y: 5 }, { x: 3, y: 5 }], [{ x: 0, y: 0 }, { x: 96, y: 40.25 }], [{ x: 0, y: 0 }, { x: -300, y: 40 }],
      [{ x: 256, y: 49 }, { x: 352, y: 6 }, { x: 608, y: 6 }, { x: 704, y: 1 / 3 }]].flatMap((points) => [null, 0, 9, 6.75].map((inset) => [points, inset])),
  },
  'canvas-arrange': {
    call: (places: [string, Point][], edges: ReturnType<typeof edge>[]) => {
      const change = arrangeChange(arrangeStart(nodes(start), before), nodes(places), edges);
      return change && { movedKeys: [...change.movedKeys].sort(), hiddenEdgeIds: [...change.hiddenEdgeIds].sort() };
    },
    inputs: [[start, before], [[...start, ['new', { x: 1, y: 1 }]], before], [[start[0], start[1], ['c', { x: 704, y: 1 }]], before],
      [[['a', { x: 1, y: 0 }], start[1], start[2]], [edge('b', 'c', [{ x: 1, y: 1 }]), edge('b', 'new'), before[2]]]],
  },
  'canvas-card-heights': {
    call: (current: [string, number][], changes: [string, number][]) => {
      const held = new Map(current);
      const next = withMeasuredHeights(held, changes.map(([id, height]) => ({ id, type: 'dimensions' as const, dimensions: { width: 256, height } })));
      return { same: next === held, heights: Object.fromEntries(next) };
    },
    inputs: [[[], []], [[], [['a', 100.5]]], [[['a', 100]], [['a', 100.4]]], [[['a', 100]], [['a', 0], ['b', 0.4], ['c', 90], ['c', 91]]], [[['a', 100]], [['a', 120], ['a', 100]]]],
  },
  'estimated-card-height': { call: (place: WorkflowTaskPlace) => (['compact', 'default', 'comfortable'] as const).map((density) => estimatedCardHeight({ place }, density)), inputs: places.map((place) => [place]) },
  'first-crumb': {
    call: (input: (typeof crumbs)[number]) => { const crumb = resolveFirstCrumb({ ...input, projectNames: new Map(Object.entries(input.projectNames)) }); return { crumb, back: crumb && firstCrumbBackTarget(crumb) }; },
    inputs: crumbs.map((crumb) => [crumb]),
  },
  'page-back-target': { call: (origin: WorkflowOrigin | null, detached: boolean) => pageBackTarget(origin, detached, (id) => id === 'q'), inputs: origins.flatMap((origin) => flags.map((detached) => [origin, detached])) },
  'breadcrumb-steps': { call: () => ({ room: [0, 119.5, 120, 400].map(breadcrumbNameRoom), steps: Array.from({ length: BREADCRUMB_STEP_COUNT }, (_, index) => breadcrumbStepAttributes(index)) }), inputs: [[]] },
  'live-state': {
    call: (total: number, done: number, tasks: WorkflowTaskSession[]) => workflowLiveState({ total, done }, tasks, NOW), inputs: [[0, 0, []], [12, 2, live], [12, 2, [...live].reverse()]], now: new Date(NOW).toISOString(),
  },
  'progress-shape': { call: progressShape, inputs: progress.map((one) => [one]) },
  'run-span': {
    call: (one: WorkflowSummary) => ({ pausedAt: shownPauseAt(one), span: runSpanMs(one, NOW), counting: isRunSpanCounting(one), clock: rowClock(one, NOW) }), inputs: spans.map((one) => [one]),
  },
  'workflow-text': {
    call: (one: WorkflowSummary) => { const line = countsLine(one); const text = progressText(one.doneCount, one.taskCount); return { tasks: tasksText(one.taskCount), line, text, title: progressBarTitle(text, line) }; },
    inputs: counts.flatMap((first) => counts.map((second) => [summary('running', { taskCount: first, doneCount: second, inProgressCount: second, queuedCount: first, blockedCount: first === second ? 3 : 0 })])),
  },
  'track-stops': {
    call: trackStops, inputs: places.flatMap((place) => [null, ends, { todo: null, done: ends.done }, { todo: ends.todo, done: null }].flatMap((one) => [[], route].map((steps) => [steps, one, place]))),
  },
  'aria-labels': {
    call: () => {
      const labels = buildWorkflowAriaLabelConfig();
      const moved = labels['node.a11yDescription.ariaLiveMessage']!;
      return { on: labels['node.a11yDescription.default'], off: labels['node.a11yDescription.keyboardDisabled'], port: labels['handle.ariaLabel'], moved: ['left', 'right', 'up', 'down', ''].map((direction) => moved({ direction, x: 1234, y: -7 })) };
    },
    inputs: [[]],
  },
  // A heading that names a member of every object finds that member. It has no text, so it is written down as null.
  'section-key': { call: (heading: string) => { const key = sectionKeyForHeading(heading) as unknown; return typeof key === 'string' ? key : none; }, inputs: headings.map((heading) => [heading]) },
  'release-sections': { call: (text: string) => { const sections = parseReleaseSections(text); return { sections, counts: Object.entries(releaseSectionCounts(sections)) }; }, inputs: notes.map((text) => [text]) },
};
