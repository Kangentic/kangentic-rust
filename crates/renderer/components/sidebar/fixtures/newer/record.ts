// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import '../../../../hooks/fixtures/record/hooks';
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement, type ComponentType } from 'react';
import type { ActivityState, Session } from '../../../../../../src/shared/types';
import { pieces } from '../../../dialogs/forms/fixtures/record/pieces';
import { fill, startOver } from '../../examples/original/draws';
import { markup, starts, startsOnAllColumns } from '../record/markup';
import { lists, ordered, playDrag, rowsOf, scenes, sweep, usual, type List, type Step } from '../record/sidebar-drop';
import { DndContext } from '@dnd-kit/core';
import { BoardContextMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/BoardContextMenu';
import { GroupContextMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/GroupContextMenu';
import { GroupHeader } from '../../../../../../src/renderer/components/sidebar/project-sidebar/GroupHeader';
import { ProjectContextMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/ProjectContextMenu';
import { SidebarBackgroundMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/SidebarBackgroundMenu';
import { BoardDragGhost, GroupDragGhost, ProjectDragGhost } from '../../../../../../src/renderer/components/sidebar/project-sidebar/SidebarDragGhost';
import {
  UNGROUPED_SPOT_ID, groupBlockAt, groupBlockId, groupOrderAfterDrop, isCrossContainerTarget, resolveSidebarDrop, sidebarContainers, sidebarDropWrites, spanAt,
} from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-drop';
import { SidebarNameDialog } from '../../../../../../src/renderer/components/sidebar/project-sidebar/SidebarNameDialog';
import { countRunningAgents, pausedCountFits, rollUpCommandTerminals } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-counts';
import { groupSidebarProjects, moveProjectByStep, siblingProjects } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-project-order';
import type { State } from '../../../../../../scripts/port-walk';

const nothing = () => {};
type Block = { id: string; top: number; height: number };
/** A folded group, a tall open one and another folded one, under two projects without a group. */
const blocks: Block[] = [{ id: 'low', top: 480, height: 40 }, { id: 'high', top: 80, height: 40 }, { id: 'tall', top: 120, height: 360 }];
/** A group's header, a project that is four rows high, and one of a single row. */
const spans: Block[] = [{ id: 'header', top: 0, height: 40 }, { id: 'tall', top: 42, height: 160 }, { id: 'next', top: 202, height: 40 }];

/** `usual` with every project in a group: the spot above the first header, and each group's block under its header and rows. */
const allGrouped: List = { ...usual, projects: usual.projects.map(([id, group, position]) => [id, group ?? 'B', position]) };
const grid = {
  'ungrouped-spot': [0, 0], 'group-block:A': [0, 120], 'group:A': 0, a1: 40, a2: 80, 'group-block:B': [120, 200], 'group:B': 120, b1: 160, b2: 200, u1: 240, u2: 280, 'group-block:E': [320, 40], 'group:E': 320,
} satisfies Record<string, number | [number, number]>;
const groupScenes: Array<[List, Step[]]> = [
  // A group over the others, each way. A move of it opens nothing.
  [allGrouped, [['start', 'group-block:A'], ...sweep(0, 360, 20, grid, 120), ['move', 'group-block:A', 0, 130, 'group-block:B', 120], ['end', 'group-block:A', 0, 230, 'group-block:B', 120]]],
  [allGrouped, [['start', 'group-block:E'], ...sweep(320, -40, -20, grid), ['end', 'group-block:E', 320, 10, 'group-block:A', 0]]],
  [allGrouped, [['start', 'group-block:B'], ['collide', 120, {}], ['end', 'group-block:B', 120, 120, 'group-block:B', 120]]],
  [allGrouped, [['start', 'group-block:B'], ['end', 'group-block:B', 120, 120, null, 0], ['start', 'group-block:B'], ['cancel']]],
  // A project to the top of the list, back onto the rows, and dropped at the top.
  [allGrouped, [['start', 'a1'], ...sweep(40, -40, -10, grid), ['move', 'a1', 40, -25, 'ungrouped-spot', 0], ...sweep(-40, 120, 10, grid), ['move', 'a1', 40, 100, 'a2', 80], ...sweep(60, 0, -20, grid), ['move', 'a1', 40, -25, 'ungrouped-spot', 0], ['end', 'a1', 40, -25, 'ungrouped-spot', 0]]],
  [allGrouped, [['start', 'b1'], ...sweep(160, -20, -15, grid), ['end', 'b1', 160, -20, 'ungrouped-spot', 0]]],
  // A search hides the projects without a group, and the one that leaves its group goes above them.
  [usual, [['start', 'b1'], ['collide', -20, grid], ['end', 'b1', 160, -20, 'ungrouped-spot', 0]]],
  // Rows that are several rows high, and a dragged one that is.
  [usual, [['start', 'u1'], ...sweep(-20, 260, 10, { 'group:A': 0, a1: [40, 160], a2: 200, 'group:B': 240 })]],
  [usual, [['start', 'a1'], ...sweep(0, 260, 10, { 'group:A': 0, a1: [40, 120], a2: 160, 'group:B': 200 }, 120)]],
];
/** The same start with its columns on a board. A role that is neither To Do nor Done goes: this version cannot draw one in the table. */
const onBoard = ([draw, props, state]: [string, Record<string, unknown>, State]): [string, Record<string, unknown>, State] => {
  const list = (value: unknown) => value as Record<string, unknown>[] | undefined;
  const rows = list(props.rows)?.map((row) => (['todo', 'done', null].includes(row.role as string | null) ? row : { ...row, role: null }));
  const swimlanes = list(state.swimlanes)?.map((lane) => ({ ...lane, board_id: 'board' }));
  return [draw, rows ? { ...props, rows } : props, swimlanes ? { ...state, swimlanes } : state];
};
const position = { x: 40, y: 60 };
const project = (id: string, group_id: string | null = null) => ({ id, name: `Project ${id}`, path: `/work/${id}`, group_id, position: 0 });
const group = (id: string, is_collapsed = false) => ({ id, name: `Group ${id}`, position: 0, is_collapsed });
const session = (id: string, projectId: string, more: object = {}) => ({
  id, taskId: `task-${id}`, projectId, pid: 1, status: 'running', shell: 'bash', cwd: '/work', startedAt: '2026-11-02T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null,
  transient: false, slotId: null, ...more,
});
const terminal = (id: string, projectId: string) => session(id, projectId, { transient: true, slotId: `slot-${id}` });
const paused = (taskId: string) => ({ taskId, displayId: 4, title: `Paused ${taskId}`, columnName: 'Executing', suspendedBy: 'user' });

type Given = Record<string, unknown>;
const PARTS: Record<string, [ComponentType<never>, Given]> = {
  projectMenu: [ProjectContextMenu, {
    position, hasSeveralBoards: false, canDuplicateBoard: true, onRename: nothing, onEditColumns: nothing, onOpenSettings: nothing, onOpenInExplorer: nothing, onAddBoard: nothing, onDuplicateBoard: nothing,
    onMoveUp: nothing, onMoveDown: nothing, onMoveToGroup: nothing, onDelete: nothing, onClose: nothing,
  }],
  groupMenu: [GroupContextMenu, { position, onRename: nothing, onAddProject: nothing, onMoveUp: nothing, onMoveDown: nothing, onDelete: nothing, onClose: nothing }],
  backgroundMenu: [SidebarBackgroundMenu, { position, openProjectName: null, onAddGroup: nothing, onAddProject: nothing, onAddBoard: nothing, onClose: nothing }],
  nameDialog: [SidebarNameDialog, { subject: { kind: 'group' }, boards: [], onCreate: async () => true, onClose: nothing }],
  boardMenu: [BoardContextMenu, {
    position, onRename: nothing, onEditColumns: nothing, onOpenInExplorer: nothing, onDuplicate: nothing, onMoveUp: nothing, onMoveDown: nothing, onDelete: nothing, onClose: nothing,
  }],
  projectGhost: [ProjectDragGhost, {}], groupGhost: [GroupDragGhost, {}], boardGhost: [BoardDragGhost, {}],
  groupHeader: [GroupHeader, {
    onToggleCollapsed: nothing, onRename: nothing, onContextMenu: nothing, onCancelRename: nothing, onOpenCommandTerminals: nothing, dragHandle: { ref: nothing, listeners: undefined },
  }],
};

const part = (name: string, given: Given, state: State = {}): string[] => {
  startOver();
  fill(state);
  const [component, usual] = PARTS[name];
  return pieces(drawn(createElement(DndContext, null, createElement(component as ComponentType<Given>, { ...usual, ...given }))));
};
const inGroup = { group: group('a'), isExpanded: true, isFirstRow: false, isRenaming: false, projects: [project('one', 'a'), project('two', 'a')] };
const busy: State = {
  sessions: [session('s1', 'one'), session('s2', 'two'), session('s3', 'elsewhere'), terminal('t1', 'one'), terminal('t2', 'two')],
  activity: { s1: 'thinking', s2: 'idle', s3: 'idle', t1: 'idle', t2: 'thinking' }, paused: { one: [paused('p1')], two: [paused('p2'), paused('p3')], elsewhere: [paused('p4')] },
};

const board = (id: string, name: string | null, taskCount = 0) => ({ id, name, isHome: id === 'home', taskCount });
/** Four agents of `one`: one on each board, one of a task that no board is known for, and one on a board of its own. */
const several: State = {
  ...busy,
  boards: { one: { boards: [board('home', 'Work', 3), board('bugs', 'Bugs <b>', 1)], boardIdByTaskId: { 'task-s1': 'home', 'task-s4': 'bugs', 'task-s5': 'bugs', p1: 'bugs' } }, two: { boards: [board('home', null)], boardIdByTaskId: {} } },
  sessions: [...busy.sessions as unknown[], session('s4', 'one'), session('s5', 'one', { status: 'suspended' }), session('s6', 'one')],
  paused: { one: [{ ...paused('p1'), boardId: 'bugs' }, { ...paused('p5'), boardId: null }], two: [paused('p2')] },
};
/** The rows of the walks, which have all their fields. */
const rowOf = (draw: string, name: string) => (starts((one) => one === draw).find(([, , state]) => (state[name] as unknown[] | undefined)?.length)?.[2][name] as object[])[0];
const lane = (id: string, board_id: string) => ({ ...rowOf('boardManager', 'swimlanes'), id, board_id, name: id, role: null, position: 0 });
const whole = (id: string, group_id: string | null = null) => ({ ...rowOf('sidebar', 'projects'), ...project(id, group_id) });
const panel = (more: State): [string, Record<string, unknown>, State] => ['sidebar', {}, { ...several, projects: [whole('one', 'a'), whole('two', 'a'), whole('three')], groups: [group('a')], ...more }];
const panels = [
  // A project that is not open selects none of its boards.
  panel({}), panel({ open: 'two' }),
  // The open board by its columns, by what was saved, and the first one while neither is known.
  panel({ open: 'one', swimlanes: [lane('todo', 'bugs'), lane('done', 'home')] }),
  panel({ open: 'one', swimlanes: [lane('todo', 'of-another-project')], openBoards: { one: 'bugs' } }),
  panel({ open: 'one', openBoards: { one: 'gone' } }),
  panel({ open: 'one', folded: ['one'] }), panel({ folded: ['one', 'two'] }),
  panel({ open: 'one', projects: [whole('one')], groups: [] }), panel({ projects: [whole('one')], groups: [], folded: ['one'] }),
];

interface Running { sessions: Session[]; sessionActivity: Record<string, ActivityState> }
const running = {
  sessions: [
    session('works', 'a'), session('waits', 'a'), session('asks', 'a'), session('new', 'a'), session('paused', 'a', { status: 'suspended' }), session('elsewhere', 'b'), terminal('shell', 'a'), terminal('calm', 'b'),
    terminal('calm2', 'd'), terminal('busy', 'd'), terminal('busy2', 'e'), terminal('silent', 'f'),
    session('parent', 'g'), session('draws', 'g', { transient: true, designAgentFor: 'task-parent' }),
  ],
  sessionActivity: { works: 'thinking', waits: 'idle', asks: 'permission', elsewhere: 'thinking', shell: 'idle', calm: 'idle', calm2: 'idle', busy: 'thinking', busy2: 'thinking', parent: 'idle', draws: 'thinking' },
} as unknown as Running;

export default {
  ...ordered,
  'sidebar-moves': {
    call: (list: List, projectId: string) => {
      const grouping = groupSidebarProjects(...rowsOf(list));
      return { siblings: siblingProjects(grouping, projectId).map(({ id }) => id), up: moveProjectByStep(grouping, projectId, -1), down: moveProjectByStep(grouping, projectId, 1) };
    },
    inputs: lists.flatMap((list) => [...list.projects.map(([id]) => id), 'none'].map((id): [List, string] => [list, id])),
  },
  'sidebar-drag': { call: playDrag, inputs: [...scenes, ...groupScenes] },
  'sidebar-drop-spot': {
    call: (list: List, activeId: string) => {
      const grouping = groupSidebarProjects(...rowsOf(list));
      const containers = sidebarContainers(grouping);
      const target = resolveSidebarDrop({ activeId, overId: UNGROUPED_SPOT_ID, ghostCenterY: 0, overRect: { top: 0, height: 0 }, containers });
      return { target, opensSlot: isCrossContainerTarget(target, activeId, containers), writes: target && sidebarDropWrites(grouping, containers, activeId, target) };
    },
    inputs: [[usual, 'b1'], [usual, 'u1'], [usual, 'u2'], [allGrouped, 'a1'], [allGrouped, 'b2']] as [List, string][],
  },
  'sidebar-group-at': {
    call: (centers: number[], activeId: string, given: Block[]) => centers.map((center) => groupBlockAt(center, activeId, given)?.id ?? null),
    inputs: [...['high', 'tall', 'low', 'none'].map((id): [number[], string, Block[]] => [[0, 99, 100, 101, 140, 290, 300, 310, 470, 500, 501, 2000], id, blocks]), [[10], 'high', []]] as [number[], string, Block[]][],
  },
  'sidebar-group-order': {
    call: (active: string, over: string) => groupOrderAfterDrop(['A', 'B', 'C', 'D'], active, over),
    inputs: [['A', 'C'], ['D', 'B'], ['A', 'A'], ['A', 'gone'], ['gone', 'A']].map(([active, over]): [string, string] => [groupBlockId(active), groupBlockId(over)]).concat([['a1', 'group-block:B'], ['group-block:B', 'group:A']]),
  },
  'sidebar-span-at': {
    call: (centers: number[], given: Block[]) => centers.map((center) => spanAt(center, given)?.id ?? null),
    inputs: [spans, [...spans].reverse(), []].map((given): [number[], Block[]] => [[-50, 0, 39, 40, 40.5, 41, 41.5, 42, 45, 200, 202, 242, 900], given]),
  },
  'sidebar-counts': {
    call: (state: Running, projectIds: string[]) => ({
      agents: countRunningAgents(state as never, (one) => projectIds.includes(one.projectId)),
      terminals: rollUpCommandTerminals(state as never, projectIds),
    }),
    inputs: [[], ['a'], ['b'], ['none'], ['a', 'b'], ['b', 'a'], ['a', 'd', 'e'], ['f', 'e', 'd'], ['f'], ['f', 'b'], ['g']].map((ids): [Running, string[]] => [running, ids]),
  },
  'sidebar-paused-fits': {
    call: (idleCount: number, thinkingCount: number, terminalCount: number) => pausedCountFits({ idleCount, thinkingCount, terminalCount }),
    inputs: [[0, 0, 0], [1, 0, 0], [1, 2, 0], [0, 2, 1], [3, 0, 9], [1, 2, 1]],
  },
  'all-columns-markup': { call: markup, inputs: starts(startsOnAllColumns).map(onBoard), now: '2026-11-02T09:10:00.000Z' },
  'sidebar-markup': { call: markup, inputs: [...starts((draw) => draw === 'sidebar'), ...panels], now: '2026-11-02T09:10:00.000Z' },
  'sidebar-parts': {
    call: part,
    inputs: [
      ['projectMenu', { project: project('one'), groups: [], isFirst: true, isLast: true }],
      ['projectMenu', { project: project('one'), groups: [group('a'), group('b')], isFirst: false, isLast: true }],
      ['projectMenu', { project: project('one', 'a'), groups: [group('a')], isFirst: true, isLast: false }],
      ['projectMenu', { project: project('one', 'a'), groups: [group('a'), group('b')], isFirst: false, isLast: false }],
      ['groupMenu', { isFirst: true, isLast: false }], ['groupMenu', { isFirst: false, isLast: true }],
      ['projectMenu', { project: project('one'), groups: [], isFirst: true, isLast: true, hasSeveralBoards: true }],
      ['projectMenu', { project: project('one'), groups: [], isFirst: true, isLast: true, canDuplicateBoard: false }],
      ['boardMenu', { isFirst: true, isLast: false }], ['boardMenu', { isFirst: false, isLast: true }],
      ['backgroundMenu', {}], ['backgroundMenu', { openProjectName: 'Shop <0>two</0>' }], ['nameDialog', {}],
      ...[[], [board('home', null)], [board('home', 'Work')], [board('home', null), board('bugs', 'Bugs')]].flatMap((boards): [string, Given][] => [
        ['nameDialog', { subject: { kind: 'board', projectId: 'one' }, boards }],
        ['nameDialog', { subject: { kind: 'duplicate', projectId: 'one', sourceBoardId: 'home' }, boards }],
      ]),
      ['groupHeader', inGroup], ['groupHeader', { ...inGroup, isFirstRow: true, isRenaming: true }], ['groupHeader', { ...inGroup, isFirstRow: true }], ['groupHeader', { ...inGroup, isExpanded: false, projects: [] }],
      ['groupHeader', { ...inGroup, isExpanded: false }, busy], ['groupHeader', inGroup, busy],
      ['groupHeader', { ...inGroup, isExpanded: false }, { ...busy, sessions: (busy.sessions as unknown[]).slice(1) }],
      ...[true, false].flatMap((is): [string, Given, State][] => [
        ['projectGhost', { project: project('one', 'a'), isActive: is, isGrouped: is }, busy], ['groupGhost', { group: group('a'), projects: inGroup.projects, isExpanded: is }, busy],
      ]),
      ['projectGhost', { project: project('one'), isActive: true, isGrouped: false }, busy],
      ['projectGhost', { project: project('one'), isActive: true, isGrouped: false }, several],
      ['projectGhost', { project: project('one'), isActive: true, isGrouped: false }, { ...several, folded: ['one'] }],
      ...[true, false].flatMap((is): [string, Given, State][] => ['home', 'bugs'].map((id) => (
        ['boardGhost', { projectId: 'one', board: board(id, id === 'home' ? null : 'Bugs'), isActive: is, isGrouped: is }, several]
      ))),
    ] as [string, Given, State?][],
  },
};
