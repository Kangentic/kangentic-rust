// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import '../../../../hooks/fixtures/record/hooks';
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement, type ComponentType } from 'react';
import type { ActivityState, Session } from '../../../../../../src/shared/types';
import { pieces } from '../../../dialogs/forms/fixtures/record/pieces';
import { fill, startOver } from '../../examples/original/draws';
import { markup, starts } from '../record/markup';
import { lists, ordered, rowsOf, type List } from '../record/sidebar-drop';
import { DndContext } from '@dnd-kit/core';
import { GroupContextMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/GroupContextMenu';
import { GroupHeader } from '../../../../../../src/renderer/components/sidebar/project-sidebar/GroupHeader';
import { ProjectContextMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/ProjectContextMenu';
import { SidebarBackgroundMenu } from '../../../../../../src/renderer/components/sidebar/project-sidebar/SidebarBackgroundMenu';
import { SidebarNameDialog } from '../../../../../../src/renderer/components/sidebar/project-sidebar/SidebarNameDialog';
import { countRunningAgents, pausedCountFits, rollUpCommandTerminals } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-counts';
import { groupSidebarProjects, moveProjectByStep, siblingProjects } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-project-order';
import type { State } from '../../../../../../scripts/port-walk';

const nothing = () => {};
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
  groupHeader: [GroupHeader, {
    onToggleCollapsed: nothing, onRename: nothing, onContextMenu: nothing, onCancelRename: nothing, onOpenCommandTerminals: nothing, dragHandle: { ref: nothing, listeners: undefined },
  }],
};

const DIVIDER = '<div class="border-t border-edge my-1"></div>';
/** A project has one board here until card 240 brings several. It then takes this away, and the menus get their entries of boards. */
const withoutBoards = (html: string) => html
  .replace(/<button (?:(?!<\/button>).)*?(?:Add board|Duplicate board)(?:(?!<\/button>).)*?<\/button>/g, '')
  .replaceAll(DIVIDER + DIVIDER, DIVIDER);

const part = (name: string, given: Given, state: State = {}): string[] => {
  startOver();
  fill(state);
  const [component, usual] = PARTS[name];
  return pieces(withoutBoards(drawn(createElement(DndContext, null, createElement(component as ComponentType<Given>, { ...usual, ...given })))));
};
const inGroup = { group: group('a'), isExpanded: true, isFirstRow: false, isRenaming: false, projects: [project('one', 'a'), project('two', 'a')] };
const busy: State = {
  sessions: [session('s1', 'one'), session('s2', 'two'), session('s3', 'elsewhere'), terminal('t1', 'one'), terminal('t2', 'two')],
  activity: { s1: 'thinking', s2: 'idle', s3: 'idle', t1: 'idle', t2: 'thinking' }, paused: { one: [paused('p1')], two: [paused('p2'), paused('p3')], elsewhere: [paused('p4')] },
};

interface Running { sessions: Session[]; sessionActivity: Record<string, ActivityState> }
const running = {
  sessions: [
    session('works', 'a'), session('waits', 'a'), session('asks', 'a'), session('new', 'a'), session('paused', 'a', { status: 'suspended' }), session('elsewhere', 'b'), terminal('shell', 'a'), terminal('calm', 'b'),
    terminal('calm2', 'd'), terminal('busy', 'd'), terminal('busy2', 'e'), terminal('silent', 'f'),
  ],
  sessionActivity: { works: 'thinking', waits: 'idle', asks: 'permission', elsewhere: 'thinking', shell: 'idle', calm: 'idle', calm2: 'idle', busy: 'thinking', busy2: 'thinking' },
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
  'sidebar-counts': {
    call: (state: Running, projectIds: string[]) => ({
      agents: countRunningAgents(state as never, (one) => projectIds.includes(one.projectId)),
      terminals: rollUpCommandTerminals(state as never, projectIds),
    }),
    inputs: [[], ['a'], ['b'], ['none'], ['a', 'b'], ['b', 'a'], ['a', 'd', 'e'], ['f', 'e', 'd'], ['f'], ['f', 'b']].map((ids): [Running, string[]] => [running, ids]),
  },
  'sidebar-paused-fits': {
    call: (idleCount: number, thinkingCount: number, terminalCount: number) => pausedCountFits({ idleCount, thinkingCount, terminalCount }),
    inputs: [[0, 0, 0], [1, 0, 0], [1, 2, 0], [0, 2, 1], [3, 0, 9], [1, 2, 1]],
  },
  'sidebar-markup': { call: markup, inputs: starts((draw) => draw === 'sidebar'), now: '2026-11-02T09:10:00.000Z' },
  'sidebar-parts': {
    call: part,
    inputs: [
      ['projectMenu', { project: project('one'), groups: [], isFirst: true, isLast: true }],
      ['projectMenu', { project: project('one'), groups: [group('a'), group('b')], isFirst: false, isLast: true }],
      ['projectMenu', { project: project('one', 'a'), groups: [group('a')], isFirst: true, isLast: false }],
      ['projectMenu', { project: project('one', 'a'), groups: [group('a'), group('b')], isFirst: false, isLast: false }],
      ['groupMenu', { isFirst: true, isLast: false }], ['groupMenu', { isFirst: false, isLast: true }],
      ['backgroundMenu', {}], ['nameDialog', {}],
      ['groupHeader', inGroup], ['groupHeader', { ...inGroup, isFirstRow: true, isRenaming: true }], ['groupHeader', { ...inGroup, isExpanded: false, projects: [] }],
      ['groupHeader', { ...inGroup, isExpanded: false }, busy], ['groupHeader', inGroup, busy],
      ['groupHeader', { ...inGroup, isExpanded: false }, { ...busy, sessions: (busy.sessions as unknown[]).slice(1) }],
    ] as [string, Given, State?][],
  },
};
