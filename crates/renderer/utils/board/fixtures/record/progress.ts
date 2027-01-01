/** Which sessions show, which one is next, and what a card shows of its own. Most inputs come from a fixed seed. */
import type { ActivityState, Project, ProjectGroup, Session, SessionUsage, Swimlane, Task } from '../../../../../../src/shared/types';
import * as autoFocus from '../../../../../../src/renderer/utils/auto-focus';
import * as groups from '../../../../../../src/renderer/utils/column-run-groups';
import * as cycle from '../../../../../../src/renderer/utils/cycle-targets';
import * as focused from '../../../../../../src/renderer/utils/focused-sessions';
import * as progress from '../../../../../../src/renderer/utils/task-progress';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { groupSidebarProjects, sidebarVisualOrder } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-project-order';
import { shownActivitySessionId } from '../../../../../../src/renderer/stores/session-store/design-agent-session';
import { each, pairs, seeded } from './helpers';
import { mountHook } from './hooks';
import { lane, session, task } from './samples';

const next = seeded(77);
const pick = <Value>(values: readonly Value[]): Value => values[next(values.length)];
const some = <Value>(values: readonly Value[]): Value[] => values.filter(() => next(2) === 0);
const many = <Value>(count: number, make: () => Value): Value[] => Array.from({ length: count }, make);
const maybe = <Value>(value: Value): Value | undefined => (next(2) === 0 ? value : undefined);

const ids = ['a', 'b', 'c', 'd', 'e'];
const statuses: Session['status'][] = ['running', 'running', 'queued', 'suspended', 'exited'];
const activities: (ActivityState | undefined)[] = ['thinking', 'idle', 'permission', undefined];
const activityMap = () => Object.fromEntries(ids.map((id) => [id, pick(activities)]).filter(([, state]) => state)) as Record<string, ActivityState>;

// ---- Which sessions show ----

const focusedInputs = many(200, () => ({
  activeView: pick(['board', 'board', 'backlog']),
  terminalPanelVisible: pick([true, false, undefined]),
  panelSessionId: pick([null, ...ids]),
  dialogSessionIds: [...some(ids), ...some(ids)],
  commandBarVisible: next(2) === 0,
  transientSessionIds: some(ids),
  parkedSessionIds: maybe(new Set(some(ids))),
  remotelyOwnedSessionIds: maybe(new Set(some(ids))),
  workflowAgentSessionId: pick([undefined, null, ...ids]),
  shellPaneSessionIds: maybe(some(ids)),
}));

const someSessions = () => some(ids).map((id) => session(id, { status: pick(statuses), projectId: pick(['p1', 'p1', 'p2']), transient: pick([undefined, undefined, false, true]) }));

const panelInputs = many(300, () => ({
  activeSessionId: pick([null, '__all__', ...ids, ...ids]),
  sessions: someSessions(),
  currentProjectId: pick(['p1', 'p1', 'p1', null]),
  sessionActivity: activityMap(),
  ownedSessionIds: maybe(new Set(some(ids))),
  panelShowsTerminal: pick([undefined, true, true, false]),
}));

const autoFocusInputs = many(400, () => ({
  sessionId: pick(ids),
  newState: pick(['thinking', 'idle', 'permission'] as const),
  previousState: pick(activities),
  currentActiveSessionId: pick([null, '__all__', ...ids, ...ids]),
  ownedSessionIds: new Set(some(some(ids))),
  sessionActivity: activityMap(),
  sessions: someSessions(),
}));

// ---- The next one ----

const project = (id: string, group: string | null, position: number): Project => ({
  id, name: id, path: `/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null,
  group_id: group, position, last_opened: '2026-01-01T00:00:00.000Z', created_at: '2026-01-01T00:00:00.000Z',
} as Project);
const projectGroup = (id: string, position: number): ProjectGroup => ({ id, name: id, position, is_collapsed: false });

const orderInputs = many(40, (): [Project[], ProjectGroup[]] => [
  ['p1', 'p2', 'p3', 'p4', 'p5'].map((id) => project(id, pick([null, 'g1', 'g2', 'gone']), next(5))),
  some([projectGroup('g1', next(3)), projectGroup('g2', next(3))]),
]);

const slots = ['slot-1', 'slot-2', 'slot-10', '3', 'odd', '', null, undefined];
const cycleInputs = many(150, () => ({
  projectIds: pick([['p1', 'p2'], ['p2', 'p1'], ['p1'], []]),
  sessions: ids.concat('f', 'g').map((id) => session(id, {
    status: pick(['running', 'running', 'running', 'suspended']),
    projectId: pick(['p1', 'p2', 'p3']),
    commandTerminalSlot: pick(slots),
    ...pick<Partial<Session>>([{}, { transient: false }, { transient: true }, { transient: true }, { transient: true, workflowId: 'w' }, { transient: true, designAgentFor: 't' }, { transient: true, workflowId: null }]),
  })),
  remoteDetailTaskIds: some(['task-a', 'task-c']),
  commandTerminalsElsewhere: new Set(some(some(['p1', 'p2']))),
}));

const target = (id: string, projectId: string): cycle.CycleTarget => ({ kind: 'agent', projectId, sessionId: id, taskId: `task-${id}` });
const stepInputs = many(400, () => ({
  list: many(next(5), () => target(pick(ids), pick(['p1', 'p2', 'p3', 'p9']))),
  currentSessionId: pick([null, null, 'gone', ...ids]),
  currentProjectId: pick([null, 'p1', 'p2', 'p3', 'p8']),
  projectIds: pick([['p1', 'p2', 'p3'], ['p3', 'p1', 'p2'], ['p2', 'p1', 'p2'], []]),
  direction: pick([1, -1] as const),
}));

// ---- What a card shows ----

const kinds = ['none', 'preparing', 'initializing', 'queued', 'running', 'suspended', 'exited'] as const;
const roles = ['todo', 'done', null, undefined, 'later' as never] as const;
const usage = (percentage: number): SessionUsage => ({
  contextWindow: { usedPercentage: percentage, usedTokens: 1500, cacheTokens: 0, totalInputTokens: 1000, totalOutputTokens: 500, contextWindowSize: 200000 },
  cost: { totalCostUsd: 0.05, totalDurationMs: 10000 },
  model: { id: 'model', displayName: 'Model' },
} as SessionUsage);

const cardSession = (id: string) => session(id, {
  status: pick(statuses),
  taskId: pick(['t1', 't2']),
  exitCode: pick([null, 0, 3]),
  resuming: next(3) === 0,
  startBlockedReason: pick([undefined, null, 'spawn-failed' as never]),
  suspendedBy: pick([undefined, null, 'user', 'system' as never]),
  designAgentFor: pick([undefined, undefined, 't1']),
  transient: undefined,
});

const progressInputs = many(150, () => ({
  session: pick([undefined, cardSession('a'), cardSession('b'), cardSession('c')]),
  usage: maybe(usage(42)),
  activity: pick(activities),
  spawnProgressLabel: pick([undefined, null, null, '', 'Creating worktree...']),
}));

interface Card {
  sessions: Session[];
  _sessionByTaskId: Map<string, Session>;
  sessionUsage: Record<string, SessionUsage>;
  sessionActivity: Record<string, ActivityState>;
  spawnProgress: Record<string, string>;
  pendingCommandLabel: Record<string, string>;
}
const card = (): Card => {
  const sessions = ['a', 'b', 'c'].map(cardSession);
  return {
    sessions,
    // The indexed session can be newer than the one in the list.
    _sessionByTaskId: new Map(some(['t1', 't2']).map((taskId) => [taskId, { ...pick(sessions), exitCode: 9 }])),
    sessionUsage: Object.fromEntries(some(['a', 'b', 'c']).map((id) => [id, usage(next(100))])),
    sessionActivity: activityMap(),
    spawnProgress: Object.fromEntries(some(some(['t1', 't2'])).map((id) => [id, 'Fetching latest...'])),
    pendingCommandLabel: Object.fromEntries(some(some(['t1', 't2'])).map((id) => [id, pick(['/review', ''])])),
  };
};
const inStore = <Result>(state: Card, hook: () => Result): Result => {
  useSessionStore.setState(state);
  return mountHook(hook).result;
};

const cardInputs = many(150, (): [Card, string, string | undefined, string | undefined] => {
  const state = card();
  const sessionId = pick([undefined, 'a', 'b', 'c', 'gone']);
  // What the store of another task answers. The port takes it as a function.
  return [state, 't1', sessionId, shownActivitySessionId(state as never, 't1', sessionId as never) as string | undefined];
});

// A session with an empty id is found by nothing.
const unnamed: Card = { ...cardInputs[0][0], sessions: [session('')], _sessionByTaskId: new Map([['t1', session('')]]), sessionUsage: { '': usage(1) }, sessionActivity: { '': 'thinking' }, spawnProgress: {} };
cardInputs.push([unnamed, 't1', '', ''], [{ ...unnamed, sessions: [session('a')], _sessionByTaskId: new Map() }, 't1', 'a', shownActivitySessionId({ ...unnamed, sessions: [session('a')], _sessionByTaskId: new Map() } as never, 't1', 'a' as never) as string | undefined]);

const lanes = [lane('l1', { auto_command: '/test' }), lane('l2'), lane('l3', { auto_command: '' })];
const overlayTasks = () => ['a', 'b'].map((id) => task(`task-${id}`, { session_id: id, swimlane_id: pick(['l1', 'l1', 'l2', 'l3', 'gone']) }));
const overlayInputs = many(60, (): [Card, Task[], Swimlane[], string, string] => [card(), overlayTasks(), lanes, pick(['t1', 't2']), pick(['a', 'b', 'c', 'gone'])]);

// ---- A column with a limit ----

const runCard = (id: string): groups.RunCard => ({
  id,
  position: next(6),
  state: { kind: pick(kinds), pausedByUser: false },
  arrivingAs: pick([null, null, null, null, 'inLine', 'parked']),
} as groups.RunCard);
const runColumns = () => some(['c1', 'c1', 'c2']).filter((id, index, all) => all.indexOf(id) === index)
  .map((id) => ({ id, maxAgents: next(4), cards: some(ids).map(runCard) }));

const all = {
  'focused-session-ids': {
    call: focused.deriveFocusedSessionIds,
    // An empty id is no session for the panel and the workflow, and stays in the lists.
    inputs: each([...focusedInputs, { ...focusedInputs[0], activeView: 'board', terminalPanelVisible: true, panelSessionId: '', workflowAgentSessionId: '', dialogSessionIds: ['a'] }, { ...focusedInputs[0], panelSessionId: null, workflowAgentSessionId: null, dialogSessionIds: [''], parkedSessionIds: undefined }]),
  },
  'panel-session-id': { call: focused.derivePanelSessionId, inputs: each(panelInputs) },
  'auto-focus-target': { call: autoFocus.resolveAutoFocusTarget, inputs: each(autoFocusInputs) },

  'project-cycle-order': {
    // The last argument is the sidebar's own order, which is another task's. The port takes it as a function.
    call: (projects: Project[], projectGroups: ProjectGroup[], _sidebarOrder: Project[]) => cycle.projectCycleOrder(projects, projectGroups),
    inputs: orderInputs.map(([projects, projectGroups]): [Project[], ProjectGroup[], Project[]] => [projects, projectGroups, sidebarVisualOrder(groupSidebarProjects(projects, projectGroups))]),
  },
  'terminal-cycle-list': { call: cycle.buildTerminalCycleList, inputs: each(cycleInputs) },
  'cycle-step': { call: cycle.cycleStep, inputs: each(stepInputs) },

  'task-detail-surface': {
    call: (kind: typeof kinds[number], role: typeof roles[number]) => [
      progress.laneHoldsSession(role),
      progress.taskDetailSurfaceFor(kind, role),
      progress.opensOnEditForm(kind, role, false),
      progress.opensOnEditForm(kind, role, true),
      progress.sessionLifecyclePhase(kind),
      progress.isActiveKind(kind),
      progress.hasSessionLifecycle(kind),
    ],
    inputs: pairs(kinds, roles),
  },
  'get-task-progress': { call: progress.getTaskProgress, inputs: each(progressInputs) },
  'task-progress': {
    call: (state: Card, taskId: string, sessionId: string | undefined, _shown: string | undefined) => [
      inStore(state, () => progress.useTaskProgress(taskId, sessionId)),
      inStore(state, () => progress.useTaskDisplayKind(taskId)),
    ],
    inputs: cardInputs,
  },
  'terminal-overlay-label': {
    call: (state: Card, tasks: Task[], swimlanes: Swimlane[], taskId: string, sessionId: string) => {
      useBoardStore.setState({ tasks, swimlanes });
      return inStore(state, () => progress.useTerminalOverlay(taskId, sessionId)).overlayLabel;
    },
    inputs: overlayInputs,
  },

  'card-run-states': {
    call: (taskIds: string[], sessions: Map<string, Session>, spawnProgress: Record<string, string>, asked: string[]) =>
      asked.map(groups.readCardRunStates(groups.cardRunStatesKey(taskIds, { _sessionByTaskId: sessions, spawnProgress }))),
    inputs: many(80, (): [string[], Map<string, Session>, Record<string, string>, string[]] => {
      const { _sessionByTaskId, spawnProgress } = card();
      return [some(['t1', 't2', 't3']), _sessionByTaskId, spawnProgress, ['t1', 't2', 't3']];
    }),
  },
  'arriving-run-group': { call: (autoSpawn: boolean, paused: boolean) => groups.arrivingRunGroup({ auto_spawn: autoSpawn }, paused), inputs: pairs([true, false], [true, false]) },
  'column-run-groups': {
    call: (steps: [groups.RunColumn[], boolean][]) => {
      let drawn = groups.NO_RUN_GROUPS;
      return steps.map(([columns, frozen]) => {
        drawn = groups.nextColumnRunGroups(drawn, columns, frozen);
        const groupOf = groups.runGroupOfColumn(drawn, 'c1');
        return [drawn, groupOf && ['a', 'b', 'gone'].map(groupOf)];
      });
    },
    inputs: each(many(80, () => many(6, (): [groups.RunColumn[], boolean] => [runColumns(), next(3) === 0]))),
  },
};

// Their inputs come from the seed above, so they stay here. Their tests are in the crates that gather them: the
// hooks and the app.
const { 'auto-focus-target': autoFocusTarget, 'project-cycle-order': projectCycleOrder, 'terminal-cycle-list': terminalCycleList, 'cycle-step': cycleStep, ...own } = all;
export const autoFocusEntry = { 'auto-focus-target': autoFocusTarget };
export const cycleEntries = { 'project-cycle-order': projectCycleOrder, 'terminal-cycle-list': terminalCycleList, 'cycle-step': cycleStep };
export default own;
