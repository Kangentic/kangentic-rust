/** Dragging: a panel's edge, the rows of the backlog, and the cards and columns of the board. */
import { endings, page, play, type Step } from './page';
import { mount } from './hooks';
import { project, reset } from './panels';
import { session } from './sessions';
import { onPage, type FakeNode, type FakePage } from '../../../ui-helpers-board/fixtures/record/fake-page';
import { task as taskSample } from '../../../ui-helpers-board/fixtures/record/samples';
import * as coalescer from '../../../../src/renderer/lib/session-update-coalescer';
import { startPanelDrag } from '../../../../src/renderer/hooks/panel-drag';
import { clampSplitRatio, displayedSplitRatio, splitRatioFromPointer } from '../../../../src/renderer/hooks/task-split-ratio';
import { computeSlotReorder, useBacklogDragDrop } from '../../../../src/renderer/hooks/useBacklogDragDrop';
import { useBoardDragDrop } from '../../../../src/renderer/hooks/useBoardDragDrop';
import { useBacklogStore } from '../../../../src/renderer/stores/backlog-store';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../src/renderer/stores/workflows-page-store';
import type { BacklogTask, Session, Swimlane, Task } from '../../../../src/shared/types';

// ---- A panel's edge ----

const CSS_NAMES: Record<string, string> = { userSelect: 'user-select', cursor: 'cursor' };
const playPanel = (steps: Step[]) => play(steps, ({ note, send }) => {
  page.body = { style: new Proxy({}, { set: (_target, name, value) => { note('style', CSS_NAMES[String(name)], value); return true; } }) };
  return {
    press: (cursor: 'col-resize' | 'row-resize' | null) => startPanelDrag({ preventDefault: () => note('prevented') } as never, {
      ...(cursor === null ? {} : { cursor }),
      onMove: ({ clientX, clientY }) => note('moves', clientX, clientY),
      onRelease: () => note('released'),
    }),
    move: (clientX: number, clientY: number) => send('mousemove', { clientX, clientY }),
    up: () => send('mouseup', {}),
  };
});

// ---- The backlog ----

const rows = (ids: string[]) => ids.map((id) => ({ id }));
interface BacklogStart { display: string[]; all: string[] }
const playBacklog = (start: BacklogStart, steps: Step[]) => play(steps.flatMap((step): Step[] => [step, ['look']]), ({ note }) => {
  useBacklogStore.setState({ reorderItems: (ids: string[], moved: string) => note('order', ids, moved) } as never);
  let props = start;
  const mounted = mount(({ display, all }: BacklogStart) => useBacklogDragDrop(rows(display) as BacklogTask[], rows(all) as BacklogTask[]), props);
  const event = (active: string, over: string | null) => ({ active: { id: active }, over: over === null ? null : { id: over } }) as never;
  return {
    start: (id: string) => mounted.result().handleDragStart(event(id, null)),
    end: (active: string, over: string | null) => mounted.result().handleDragEnd(event(active, over)),
    cancel: () => mounted.result().handleDragCancel(),
    rows: (display: string[], all: string[]) => { props = { display, all }; mounted.update(props); },
    look: () => note('drags', mounted.result().activeId, mounted.result().activeItem?.id ?? null),
  };
});

// ---- The board ----

type Rect = { left: number; top: number; width: number; height: number };
interface Target { id: string; rect: Rect; type: string }
type Fields<Row> = Partial<Row> & { id: string };
interface BoardStart {
  lanes: Fields<Swimlane>[];
  tasks: Fields<Task>[];
  archived: Fields<Task>[];
  collapsed: string[];
  groups: Record<string, Record<string, string>>;
  project: string | null;
  sessions: Partial<Session>[];
  activity: Record<string, string>;
  progress: Record<string, string>;
  summaries: unknown[];
  /** The card whose links show. */
  links: string | null;
  linksLoading: boolean;
  autoCleanup: boolean;
  targets: Target[];
  page: FakePage;
}
const laneOf = (fields: Fields<Swimlane>) => ({ role: null, auto_spawn: false, max_agents: null, ...fields }) as Swimlane;
const taskOf = ({ id, ...fields }: Fields<Task>) => taskSample(id, fields);
const groupMaps = (groups: BoardStart['groups']) => new Map(Object.entries(groups).map(([lane, cards]) => [lane, new Map(Object.entries(cards))]));

const playBoard = (start: BoardStart, steps: Step[]) => play(steps.flatMap((step): Step[] => [step, ['look']]), ({ note }) => {
  reset();
  coalescer.resetCoalescerForHmr();
  const globals = globalThis as unknown as Record<string, unknown>;
  const names = ['Node', 'Element', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'KeyboardEvent', 'innerWidth', 'innerHeight', 'getSelection', 'CSS', 'getComputedStyle'];
  const before = names.map((name) => globals[name]);
  endings.push(() => { names.forEach((name, index) => { globals[name] = before[index]; }); });
  const open = onPage(start.page, (opened) => opened);
  // The shared page takes a class away and gives none, so a given one is written down as an attribute.
  for (const element of open.elements) {
    const own = element.classList;
    Object.defineProperty(element, 'classList', { value: { ...own, add: (token: string) => element.setAttribute('added-class', token) } });
  }

  let tasks = start.tasks.map(taskOf);
  const swimlanes = start.lanes.map(laneOf);
  const archivedTasks = start.archived.map(taskOf);
  const actions = {
    loadBoard: () => note('loads'),
    moveTask: (input: object, skip: boolean, projectId: string | null) => note('moves', input, skip, projectId),
    unarchiveTask: (input: object) => note('restores', input),
    reorderSwimlanes: (ids: string[]) => note('columns', ids),
    reorderTaskInColumn: (id: string, lane: string, active: string, over: string, groupOf?: ((id: string) => string) | null) => note('sorts', id, lane, active, over, groupOf ? groupOf(over) : null),
    addCompletingTaskId: (id: string) => note('hides', id),
    setCompletingTask: ({ task, ...completing }: { task: Task }, options?: { gated?: boolean }) => note('flies', { ...completing, task: task.id }, options?.gated ?? false),
    approveCompletion: (id: string) => note('approved', id),
    requestDoneConfirmAnimated: ({ taskId }: { taskId: string }, changes: object) => note('asks', taskId, changes),
    requestDoneConfirmDirect: () => note('asks directly'),
  };
  useBoardStore.setState({ ...actions, swimlanes, tasks, archivedTasks } as never);
  useProjectStore.setState({ currentProject: start.project === null ? null : project(start.project) });
  const config = useConfigStore.getState().config;
  useConfigStore.setState({
    config: { ...config, git: { ...config.git, autoCleanup: start.autoCleanup } },
    setColumnCollapsed: (projectId: string, lane: string, collapsed: boolean) => note('collapsed', projectId, lane, collapsed),
  } as never);
  useSessionStore.setState({
    _sessionByTaskId: new Map(start.sessions.map((fields) => [fields.taskId, session(fields)])), sessionActivity: start.activity, spawnProgress: start.progress,
  } as never);
  useWorkflowStore.setState({
    summaries: start.summaries, homeSummaries: {}, linkFocus: start.links === null ? null : { taskId: start.links }, linkFocusLoading: start.linksLoading,
    clearLinks: () => { note('no links'); useWorkflowStore.setState({ linkFocus: null, linkFocusLoading: false }); },
    showLinks: (id: string, home: string, workflow: string) => note('links', id, home, workflow),
  } as never);
  useWorkflowsPageStore.setState({ openWorkflow: (home: string, workflow: string, id: string) => note('workflow', home, workflow, id) } as never);
  useToastStore.setState({
    addToast: (({ onOpen, ...toast }: { onOpen?: () => void }) => {
      note('toast', toast);
      onOpen?.();
      return 'toast';
    }) as never,
  });

  const runGroupsRef = { current: groupMaps(start.groups) as never };
  const collapsedLaneIds = new Set(start.collapsed);
  const props = () => ({ swimlanes, tasks, archivedTasks, collapsedLaneIds, runGroupsRef });
  const mounted = mount(useBoardDragDrop, props());
  let targets = start.targets;
  const container = ({ id, rect, type }: Target) => ({ id, rect: { current: { ...rect, right: rect.left + rect.width, bottom: rect.top + rect.height } }, data: { current: { type } }, disabled: false });
  let event: { active: { id: string; rect: { current: { initial: Rect; translated: Rect } } }; over: { id: string } | null; collisions: unknown[]; delta: { x: number; y: number } };
  return {
    start: (id: string) => {
      const { rect } = targets.find((target) => target.id === id)!;
      event = { active: { id, rect: { current: { initial: rect, translated: rect } } }, over: null, collisions: [], delta: { x: 0, y: 0 } };
      mounted.result().handleDragStart(event as never);
    },
    // Moves the pointer this far from where it picked the card up. A key has no pointer.
    to: (x: number, y: number, byKey: boolean) => {
      const { initial } = event.active.rect.current;
      const delta = mounted.result().modifiers.reduce((transform, modify) => modify({ transform } as never), { x, y, scaleX: 1, scaleY: 1 });
      const translated = { ...initial, left: initial.left + delta.x, top: initial.top + delta.y };
      const containers = targets.map(container);
      const collisions = mounted.result().collisionDetection({
        active: event.active,
        collisionRect: { ...translated, right: translated.left + translated.width, bottom: translated.top + translated.height },
        droppableRects: new Map(containers.map(({ id, rect }) => [id, rect.current])),
        droppableContainers: containers,
        pointerCoordinates: byKey ? null : { x: initial.left + initial.width / 2 + x, y: initial.top + initial.height / 2 + y },
      } as never);
      const over = containers.find(({ id }) => id === collisions[0]?.id) ?? null;
      const isOtherTarget = over?.id !== event.over?.id;
      event = { active: { id: event.active.id, rect: { current: { initial, translated } } }, over, collisions, delta: { x: delta.x, y: delta.y } };
      note('near', collisions.map(({ id }) => id));
      mounted.result().handleDragMove(event as never);
      if (isOtherTarget) mounted.result().handleDragOver(event as never);
    },
    drop: () => { void mounted.result().handleDragEnd(event as never); },
    cancel: () => mounted.result().handleDragCancel(),
    targets: (next: Target[]) => { targets = next; },
    tasks: (next: Fields<Task>[]) => {
      tasks = next.map(taskOf);
      useBoardStore.setState({ tasks });
      mounted.update(props());
    },
    lands: (lanes: Record<string, string[]>) => mounted.result().settleDropHandoff(new Map(Object.entries(lanes).map(([lane, ids]) => [lane, ids.map((id) => taskSample(id))])), tasks),
    leave: () => mounted.unmount(),
    look: () => {
      const { activeTask, modifiers, dropAnimation, sortableColumnIds } = mounted.result();
      const keyframes = (dropAnimation as { keyframes: (input: object) => object[] }).keyframes({ transform: { initial: null, final: null } });
      note('shows', activeTask?.id ?? null, coalescer.isBoardDragActive(), modifiers[0]({ transform: { x: 7, y: 9 } } as never), 'opacity' in keyframes[0] ? 'hide' : 'slide', sortableColumnIds);
      note('page', open.log.splice(0));
    },
  };
});

/** Four columns side by side. A strip is 40 wide, and draws no cards. */
const LANES: Fields<Swimlane>[] = [{ id: 'todo', role: 'todo' }, { id: 'plan' }, { id: 'work', auto_spawn: true }, { id: 'done', role: 'done' }];
const TASKS: Fields<Task>[] = [
  { id: 'a', swimlane_id: 'todo', position: 0 }, { id: 'b', swimlane_id: 'todo', position: 1 },
  { id: 'c', swimlane_id: 'plan', position: 0 }, { id: 'd', swimlane_id: 'plan', position: 5 }, { id: 'e', swimlane_id: 'plan', position: 9 },
  { id: 'f', swimlane_id: 'work', position: 0 }, { id: 'g', swimlane_id: 'work', position: 1 }, { id: 'h', swimlane_id: 'work', position: 2 },
];
const ARCHIVED: Fields<Task>[] = [{ id: 'z', swimlane_id: 'done', position: 0, archived_at: '2026-04-30T00:00:00Z' }];
function board(change: Partial<BoardStart> = {}): BoardStart {
  const given = {
    lanes: LANES, tasks: TASKS, archived: ARCHIVED, collapsed: [], groups: {}, project: 'p', sessions: [], activity: {}, progress: {}, summaries: [], links: null, linksLoading: false, autoCleanup: true, ...change,
  };
  const targets: Target[] = [];
  const nodes: FakeNode[] = [];
  let left = 10;
  for (const lane of given.lanes) {
    const isStrip = given.collapsed.includes(lane.id);
    const width = isStrip ? 40 : 200;
    const cards = isStrip ? [] : lane.role === 'done' ? given.archived : given.tasks.filter((task) => task.swimlane_id === lane.id);
    targets.push({ id: `column:${lane.id}`, rect: { left, top: 0, width, height: 600 }, type: 'column' }, { id: lane.id, rect: { left: left + 5, top: 40, width: width - 10, height: 540 }, type: 'swimlane' });
    nodes.push({ id: `${lane.id}-column`, tag: 'DIV', attributes: { 'data-swimlane-id': lane.id } });
    if (!isStrip) nodes.push({ id: `${lane.id}-list`, tag: 'DIV', parent: `${lane.id}-column`, attributes: { 'data-swimlane-task-list': lane.id }, paddingTop: '8px' });
    cards.forEach(({ id }, index) => {
      targets.push({ id, rect: { left: left + 8, top: 50 + index * 76, width: width - 16, height: 68 }, type: 'task' });
      nodes.push({ id: `${id}-card`, tag: 'DIV', parent: `${lane.id}-list`, attributes: { 'data-task-id': id }, offset: [8 + index * 76, 68] });
    });
    if (!isStrip) nodes.push({ id: `${lane.id}-slot`, tag: 'DIV', parent: `${lane.id}-list`, attributes: { 'data-drop-slot': '' } });
    left += width + 20;
  }
  nodes.push({ id: 'picture', tag: 'DIV', matches: ['.drag-overlay [data-task-id]'], attributes: { role: 'button' } });
  return { targets, page: { nodes }, ...given } as BoardStart;
}
const workflow = (state: string, waitingFor: string[] = []) => ({
  workflow: {
    id: 'w', title: 'The plan', brief: null, source_task_id: null, state, draft: null, color_slot: 2, revision: 1, created_at: '2026-01-01T00:00:00.000Z', started_at: null, finished_at: null, paused_at: null,
    reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null, agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
  },
  taskCount: 1, doneCount: 0, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0,
  boardTasks: Object.fromEntries(['a', 'c', 'z'].map((id) => [id, { displayId: 1, waitingFor, hasLinks: true, stallReason: null }])), agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
});
const withTask = (id: string, fields: Partial<Task>) => TASKS.map((task) => (task.id === id ? { ...task, ...fields } : task));
const inWorkflow = (state: string, id: string, change: Partial<BoardStart> = {}) => board({
  summaries: [workflow(state)], tasks: withTask(id, { workflow_id: 'w' }), archived: ARCHIVED.map((task) => ({ ...task, workflow_id: 'w' })), ...change,
});
const LIMIT = { work: { f: 'holding', g: 'inLine', h: 'parked' } };
const running = (taskId: string, change: Partial<Session> = {}) => ({ id: `s-${taskId}`, taskId, ...change });
/** Card `id` as it is once its move is done. */
const moved = (id: string, swimlane_id: string, position: number) => withTask(id, { swimlane_id, position });
const to = (x: number, y = 0): Step => ['to', x, y, false];
const byKey = (x: number, y = 0): Step => ['to', x, y, true];
const start = (id: string): Step => ['start', id];
const DROP: Step = ['drop'];
const HOLD: Step[] = [['wait', 49], ['wait', 1], ['wait', 16], ['wait', 16]];
const WORKTREE = { worktree_path: '/work/p/a', pr_number: 7, pr_state: 'open', pr_url: 'https://x.test/7', pr_head_sha: 'one', pr_head_local_sha: '' } as Partial<Task>;
const CHECK = 'git.checkPendingChanges';
const changes = (hasPendingChanges: boolean) => ({ hasPendingChanges, uncommittedFileCount: 2, unpushedCommitCount: 1, currentBranch: 'work' });
const LANDED = { todo: ['b'], plan: ['c', 'a', 'd', 'e'], work: ['f', 'g', 'h'] };

const boardScenes: Array<[BoardStart, Step[]]> = [
  // The gap follows the card, and hands over to it.
  [board(), [start('a'), to(100), to(220), to(220, 20), to(220, 60), to(220, 61), to(220, 100), to(220, 400), to(220, 60), DROP, ['tasks', moved('a', 'plan', 5)], ['lands', LANDED], ...HOLD]],
  [board(), [start('a'), to(220, 400), DROP, ['lands', {}], ['wait', 999], ['wait', 1], ['lands', LANDED]]],
  // One that a filter hides never lands.
  [board(), [start('a'), to(220), DROP, ['tasks', moved('a', 'plan', 0)], ['lands', { plan: ['c'] }], ['wait', 1000]]],
  // The next drag ends what the last one holds.
  [board(), [start('a'), to(220), DROP, ['lands', LANDED], ['wait', 50], start('b'), ['wait', 100], ['cancel']]],
  [board(), [start('a'), to(220), DROP, ['lands', LANDED], ['wait', 66], start('b'), ['wait', 100], ['cancel']]],
  [board(), [start('a'), to(220), DROP, start('c'), to(0, 76), DROP, ['wait', 1000]]],
  // What the first drop holds goes when the second begins, and does not end what that one holds.
  [board(), [start('a'), to(220), DROP, ['lands', LANDED], ['wait', 60], start('b'), to(220), DROP, ['lands', { plan: ['b', 'c'] }], ['wait', 20], ['wait', 29], ['wait', 1], ['wait', 32]]],
  // From column to column, and back to its own.
  [board(), [start('a'), to(220, 60), to(440, 60), to(440, 160), to(0, 76), DROP]],
  [board(), [start('a'), to(220), ['cancel'], start('a'), to(220), ['leave']]],
  [board(), [['leave']]],
  // Sorting a column.
  [board(), [start('c'), to(0, 80), DROP]],
  [board(), [start('c'), to(0, 0), DROP]],
  [board({ groups: LIMIT }), [start('f'), to(0, 150), DROP]],
  // A column that shows no card is all there is to drop on.
  [board({ tasks: TASKS.filter((task) => task.swimlane_id !== 'plan') }), [start('a'), to(220, 200), DROP]],
  [board({ tasks: TASKS.filter((task) => task.id === 'a') }), [start('a'), to(0, 100), ['targets', board().targets.filter((target) => target.id === 'column:todo' || target.id === 'plan')], to(0, 100), DROP]],
  // Nothing under it.
  [board(), [start('a'), to(220), ['targets', []], to(220, 60), DROP]],
  [board(), [start('column:plan'), ['targets', []], to(220), DROP]],
  // Between two columns, and past the last one.
  [board(), [start('a'), ['targets', board().targets.filter((target) => target.type !== 'column')], to(110), to(440), DROP]],
  [board(), [start('a'), to(2000, 50), to(-500), DROP]],
  // The board changes under the drag.
  [board(), [start('a'), to(220, 60), ['tasks', TASKS.filter((task) => task.id !== 'c')], to(220, 61), DROP]],
  [board(), [start('a'), to(220, 60), ['tasks', TASKS.filter((task) => task.id !== 'a')], DROP]],
  // Done.
  [board(), [start('a'), to(660), DROP]],
  [board(), [start('a'), to(660, 30), to(440), DROP]],
  [board(), [start('a'), to(660), ['tasks', TASKS.filter((task) => task.id !== 'a')], DROP]],
  ...[true, false].map((dirty): [BoardStart, Step[]] => [board({ tasks: withTask('a', WORKTREE), autoCleanup: dirty }), [start('a'), to(660, 12), DROP, ['answer', CHECK, changes(dirty)]]]),
  [board({ tasks: withTask('a', { ...WORKTREE, pr_head_sha: null, pr_head_local_sha: 'two' }), project: null }), [start('a'), ['fail', 'git.prefetchRemotes', 'no network'], to(660), DROP, ['fail', CHECK, 'no git']]],
  [board({ tasks: withTask('a', { worktree_path: '' }) }), [start('a'), to(660), DROP]],
  // The card over Done but its pointer beside it.
  [board(), [start('g'), to(105), to(115), DROP]],
  [board(), [start('a'), byKey(660), byKey(640), DROP]],
  // Out of Done.
  [board(), [start('z'), to(-440, 60), DROP]],
  [board(), [start('z'), to(-440, 400), DROP]],
  [board(), [start('z'), to(0, 20), DROP]],
  [board(), [start('z'), to(-220, 20), DROP]],
  [board({ groups: LIMIT, sessions: [running('z', { status: 'suspended', suspendedBy: 'user' })] }), [start('z'), to(-220, 400), DROP]],
  [board({ groups: LIMIT, sessions: [running('z', { status: 'suspended', suspendedBy: 'user' })] }), [start('z'), to(-220, 20), DROP]],
  // One whose own column is another than Done.
  [board({ archived: ARCHIVED.map((task) => ({ ...task, swimlane_id: 'work' })) }), [start('z'), to(-220, 20), to(-440, 20), DROP]],
  [inWorkflow('running', 'a'), [start('z'), to(-660), DROP]],
  [inWorkflow('running', 'a'), [start('z'), to(-440), DROP]],
  [inWorkflow('running', 'a', { sessions: [running('z')], activity: { 's-z': 'thinking' } }), [start('z'), to(-440), DROP]],
  // Strips.
  [board({ collapsed: ['plan'] }), [start('a'), to(140), to(200), DROP]],
  [board({ collapsed: ['plan', 'work'], project: null }), [start('a'), to(140), to(200), to(260), DROP]],
  [board({ collapsed: ['plan'] }), [start('a'), byKey(140), DROP]],
  [board({ collapsed: ['done'] }), [start('a'), to(590), DROP]],
  [board({ collapsed: ['plan'] }), [start('z'), to(-360), DROP]],
  // An agent limit.
  ...[-60, 76, 300].flatMap((y): Array<[BoardStart, Step[]]> => [
    [board({ groups: LIMIT }), [start('a'), to(440, y), DROP]],
    [board({ groups: LIMIT, sessions: [running('a', { status: 'suspended', suspendedBy: 'user' })] }), [start('a'), to(440, y), DROP]],
    [board({ groups: LIMIT, sessions: [running('a', { status: 'suspended', suspendedBy: 'system' })], progress: { a: 'Starting' } }), [start('a'), to(440, y), DROP]],
    [board({ groups: { plan: { c: 'holding', d: 'holding', e: 'parked' } } }), [start('a'), to(220, y), DROP]],
  ]),
  // A workflow.
  [inWorkflow('running', 'c', { sessions: [running('c')], activity: { 's-c': 'thinking' } }), [start('c'), to(220, 80), to(-300, 140), DROP]],
  [inWorkflow('running', 'c', { progress: { c: 'Starting' } }), [start('c'), to(660, 0), ['cancel'], start('d'), to(220)]],
  [inWorkflow('running', 'c', { sessions: [running('c')], activity: { 's-c': 'idle' } }), [start('c'), to(-220), to(-220, 70), to(220), to(-220), DROP]],
  [inWorkflow('running', 'c'), [start('c'), to(-220), DROP]],
  [inWorkflow('running', 'c'), [start('c'), to(-220), ['cancel'], start('d'), to(-220), DROP]],
  [inWorkflow('running', 'c'), [start('c'), to(440), DROP]],
  [inWorkflow('paused', 'c'), [start('c'), to(-220), DROP]],
  [inWorkflow('running', 'c', { project: null }), [start('c'), to(-220), DROP]],
  [inWorkflow('running', 'a', { summaries: [workflow('running', ['#4'])] }), [start('a'), to(220), DROP]],
  // The links of a workflow.
  [board({ links: 'a' }), [start('a'), to(220), DROP]],
  [board({ links: 'a' }), [start('a'), to(660), DROP]],
  [board({ links: 'b' }), [start('a'), to(660), DROP]],
  [board({ linksLoading: true }), [start('column:plan'), ['cancel']]],
  // Columns.
  [board(), [start('column:plan'), to(220), DROP]],
  [board(), [start('column:work'), to(-220), DROP]],
  [board(), [start('column:plan'), to(-220), DROP]],
  [board(), [start('column:todo'), to(220), DROP]],
  [board(), [start('column:plan'), to(440), DROP]],
  [board(), [start('column:plan'), to(0), DROP]],
  [board(), [start('column:plan'), ['targets', board().targets.filter((target) => target.type === 'task')], to(220), DROP]],
  [board({ lanes: [{ id: 'plan' }, { id: 'work' }] }), [start('column:plan'), to(220), DROP]],
  [board(), [start('column:plan'), ['targets', [{ id: 'column:gone', rect: { left: 0, top: 0, width: 9, height: 9 }, type: 'column' }]], to(0), DROP]],
  // A drop that failed.
  [board(), [start('a'), to(220), DROP, ['wait', 2000], start('a'), to(660), DROP]],
];
let seed = 4127;
const below = (count: number): number => { seed = (seed * 48_271) % 2_147_483_647; return seed % count; };
const pick = <Value>(values: readonly Value[]): Value => values[below(values.length)];
for (let count = 0; count < 120; count += 1) {
  const id = pick(['a', 'b', 'c', 'd', 'g', 'h', 'z', 'column:plan', 'column:work']);
  const isInWorkflow = below(3) === 0;
  const change: Partial<BoardStart> = {
    collapsed: pick([[], [], [], ['plan'], ['work', 'plan'], ['done']]), groups: pick([{}, LIMIT]), project: pick(['p', 'p', 'p', null]), links: pick([null, null, 'a', 'b']), linksLoading: below(6) === 0,
    sessions: pick([[], [running('a'), running('c')], [running('a', { status: 'suspended', suspendedBy: 'user' })]]), activity: pick([{}, { 's-a': 'thinking', 's-c': 'thinking' }, { 's-a': 'idle' }]), progress: pick([{}, {}, { a: 'Starting' }]),
  };
  const given = isInWorkflow ? inWorkflow(pick(['running', 'running', 'paused']), pick(['a', 'c']), change) : board({ ...change, tasks: withTask('a', pick([{}, WORKTREE])) });
  if (!given.targets.some((target) => target.id === id)) continue;
  const moves = Array.from({ length: 2 + below(6) }, (): Step => ['to', below(1400) - 600, below(560) - 160, below(8) === 0]);
  boardScenes.push([given, [start(id), ...moves, pick<Step>([DROP, DROP, DROP, ['cancel'], ['leave']]), ['lands', LANDED], ['wait', 50], ['wait', 32], ['wait', 1000]]]);
}

const letters = (text: string) => text.split('');
export default {
  'panel-drag': {
    call: playPanel,
    inputs: ([
      [['press', 'col-resize'], ['move', 10, 20], ['move', 12, 25], ['up'], ['move', 1, 1], ['up']],
      [['press', 'row-resize'], ['up']],
      [['press', null], ['move', 3, 4], ['up'], ['press', 'row-resize'], ['move', 5, 6], ['up']],
      [['move', 1, 2], ['up']],
    ] as Step[][]).map((steps) => [steps]),
  },
  'clamp-split-ratio': { call: clampSplitRatio, inputs: [0, 0.2499, 0.25, 0.4, 0.5, 0.75, 0.7501, 3, -1].map((value) => [value]) },
  'split-ratio-from-pointer': { call: splitRatioFromPointer, inputs: [[500, 0, 1000], [350, 100, 500], [0, 100, 500], [900, 100, 500], [10, 0, 0], [10, 0, -20], [333, 0, 1000]] },
  'displayed-split-ratio': { call: displayedSplitRatio, inputs: [[false, 0.3, 0.6], [true, 0.3, 0.6], [true, 0.6, 0.6]] },
  'slot-reorder': {
    call: (order: string[], all: string[]) => computeSlotReorder(rows(order), rows(order), rows(all)),
    inputs: [['bca', 'abc'], ['ba', 'ab'], ['abc', 'abc'], ['dbe', 'abcde'], ['cb', 'abcd'], ['b', 'abc'], ['ca', 'abc'], ['fa', 'abcdef'], ['cba', 'abc'], ['eca', 'abcde'], ['', ''], ['', 'abc'], ['a', 'a'], ['gone', 'ab']]
      .map((pair) => pair.map(letters)),
  },
  'backlog-drag': {
    call: playBacklog,
    inputs: ([
      [{ display: ['a', 'b', 'c'], all: ['a', 'b', 'c'] }, [['start', 'a'], ['end', 'a', 'c'], ['start', 'c'], ['end', 'c', 'a']]],
      [{ display: ['d', 'b'], all: ['a', 'b', 'c', 'd'] }, [['start', 'd'], ['end', 'd', 'b']]],
      [{ display: ['a', 'b'], all: ['a', 'b'] }, [['start', 'a'], ['end', 'a', null], ['start', 'a'], ['end', 'a', 'a'], ['start', 'a'], ['cancel'], ['end', 'a', 'gone'], ['end', 'gone', 'a']]],
      [{ display: ['a', 'b'], all: ['a', 'b'] }, [['start', 'a'], ['rows', ['b'], ['b']], ['end', 'a', 'b'], ['start', 'gone'], ['cancel']]],
    ] as Array<[BacklogStart, Step[]]>),
  },
  'board-drag': { call: playBoard, inputs: boardScenes },
};
