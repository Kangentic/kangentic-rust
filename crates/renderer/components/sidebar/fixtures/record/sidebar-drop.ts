/** Where a dragged project lands, and the whole drag. */
import { mount } from '../../../../hooks/fixtures/record/hooks';
import { groupSidebarProjects, sidebarVisualOrder } from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-project-order';
import {
  currentOpenSlot,
  isCrossContainerTarget,
  isInHeaderHold,
  openSlotFor,
  resolveSidebarDrop,
  sidebarContainers,
  sidebarDropWrites,
  toStaticY,
  type SidebarDropTarget,
  type SidebarRowDropTarget,
  type VerticalSpan,
} from '../../../../../../src/renderer/components/sidebar/project-sidebar/sidebar-drop';
import { useSidebarDragDrop } from '../../../../../../src/renderer/components/sidebar/project-sidebar/useSidebarDragDrop';
import type { Project, ProjectGroup } from '../../../../../../src/shared/types';

/** Id, group, position. */
type ProjectRow = [string, string | null, number];
type GroupRow = [string, number];
export interface List { projects: ProjectRow[]; groups: GroupRow[]; /** The ids of the collapsed groups. */ folded?: string[] }

const projectOf = ([id, group_id, position]: ProjectRow): Project => ({
  id, name: id, path: `/mock/${id}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id, position,
  last_opened: '2026-12-07T00:00:00.000Z', created_at: '2026-12-07T00:00:00.000Z',
});
const groupOf = ([id, position]: GroupRow, folded: string[]): ProjectGroup => ({ id, name: id, position, is_collapsed: folded.includes(id) });
export const rowsOf = ({ projects, groups, folded = [] }: List) => [projects.map(projectOf), groups.map((group) => groupOf(group, folded))] as const;
const grouped = (list: List) => {
  const grouping = groupSidebarProjects(...rowsOf(list));
  return { grouping, containers: sidebarContainers(grouping) };
};
const ids = (rows: readonly { id: string }[]) => rows.map((row) => row.id);

export const usual: List = {
  projects: [['a1', 'A', 0], ['a2', 'A', 1], ['b1', 'B', 2], ['b2', 'B', 3], ['u1', null, 4], ['u2', null, 5]],
  groups: [['A', 0], ['B', 1], ['E', 2]],
};
export const lists: List[] = [
  usual,
  { projects: [], groups: [] },
  { projects: [], groups: [['A', 0]] },
  // The group of `a1` is gone, with no group left and with another one left.
  { projects: [['a1', 'gone', 0], ['u1', null, 1]], groups: [] },
  { projects: [['a1', 'gone', 0], ['u1', null, 1], ['b1', 'B', 2]], groups: [['B', 0]] },
  // Out of order, with equal positions, and with a group id of no letters.
  { projects: [['b2', 'B', 9], ['u2', '', 7], ['a2', 'A', 3], ['a1', 'A', 3], ['u1', null, 1], ['b1', 'B', -1]], groups: [['B', 5], ['A', 5], ['C', 1.5]] },
  // The keys go through a collapsed group too, where it stands.
  { ...usual, folded: ['A', 'E'] },
];

const span = (top: number, height = 40): VerticalSpan => ({ top, height });
const all = ['a1', 'a2', 'b1', 'b2', 'u1', 'u2', 'none'];
const headers = ['group:A', 'group:B', 'group:E', 'group:none', 'group:'];
const spots: Array<[number | null, VerticalSpan | null]> = [[null, span(80)], [100, null], [99, span(80)], [100, span(80)], [101, span(80)], [null, null]];
const targets: SidebarDropTarget[] = [
  ...['A', 'B', 'E', 'ungrouped', 'none'].map((container): SidebarDropTarget => ({ container, anchorId: null, side: 'before' })),
  ...(['before', 'after'] as const).flatMap((side) => all.flatMap((anchorId) => ['A', 'B', 'ungrouped'].map((container): SidebarDropTarget => ({ container, anchorId, side })))),
];

/** What can be dropped on: its top, or its top and its height. */
type Places = Record<string, number | [number, number]>;
/** The rect of a row of 200 by 40, or of another height. */
const rect = (top: number, height = 40) => ({ top, bottom: top + height, height, left: 0, right: 200, width: 200 });
export type Step =
  | ['start', string]
  /** The row, its top when it was picked up, its top now, and the row it is over with that one's top. */
  | ['move' | 'end', string, number | null, number | null, string | null, number]
  /** The top of what is dragged, each target, and its height where its block is higher than its row. */
  | ['collide', number, Places, number?]
  | ['cancel'];

const settle = async () => { for (let turn = 0; turn < 10; turn += 1) await Promise.resolve(); };

/** What the hook shows and asked for after each step. In `newer/record.ts`: a group can be dragged too since 0.74.0. */
export async function playDrag(list: List, steps: Step[]): Promise<unknown[]> {
  let lines: unknown[] = [];
  const reorder = (order: string[]) => { lines.push(['order', order]); };
  const setGroup = (projectId: string, groupId: string | null) => { lines.push(['group', projectId, groupId]); };
  const reorderGroups = (order: string[]) => { lines.push(['groups', order]); };
  const [projects, groups] = rowsOf(list);
  const drag = useSidebarDragDrop as unknown as (...given: unknown[]) => ReturnType<typeof useSidebarDragDrop>;
  const mounted = mount(() => drag(projects, groups, reorder, setGroup, reorderGroups), undefined);
  // Its own row is 40 high, whatever lies under it.
  const data = { current: { rowHeight: () => 40 } };
  const answers: unknown[] = [];
  for (const step of steps) {
    const hook = mounted.result();
    if (step[0] === 'start') hook.handleDragStart({ active: { id: step[1] } } as never);
    else if (step[0] === 'cancel') hook.handleDragCancel();
    else if (step[0] === 'collide') {
      const rects = Object.entries(step[2]).map(([id, place]) => [id, Array.isArray(place) ? rect(...place) : rect(place)] as const);
      const found = hook.collisionDetection({
        active: { id: hook.activeId, data, rect: { current: { initial: null, translated: null } } },
        collisionRect: rect(step[1], step[3]),
        droppableRects: new Map(rects),
        droppableContainers: rects.map(([id, known]) => ({ id, rect: { current: known } })),
      } as never);
      lines.push(['found', found.map((collision) => collision.id)]);
    } else {
      const [name, id, pickedUp, now, over, overTop] = step;
      const event = {
        active: { id, data, rect: { current: { initial: pickedUp === null ? null : rect(pickedUp), translated: now === null ? null : rect(now) } } },
        over: over === null ? null : { id: over, rect: rect(overTop) },
      } as never;
      if (name === 'move') hook.handleDragMove(event);
      else hook.handleDragEnd(event);
    }
    await settle();
    const { activeId, dropPreview } = mounted.result();
    answers.push([...lines, ['shows', activeId, dropPreview]]);
    lines = [];
  }
  mounted.unmount();
  return answers;
}

/** The rows and headers of `usual`, each 40 high with nothing between them. */
export const tops = (scrolled = 0): Record<string, number> => Object.fromEntries(
  ['group:A', 'a1', 'a2', 'group:B', 'b1', 'b2', 'group:E', 'u1', 'u2'].map((id, index) => [id, index * 40 - scrolled]),
);
export const sweep = (from: number, to: number, by: number, places: Places = tops(), height?: number): Step[] => {
  const steps: Step[] = [];
  for (let top = from; by > 0 ? top <= to : top >= to; top += by) steps.push(['collide', top, places, ...(height === undefined ? [] : [height] as const)]);
  return steps;
};
export const scenes: Array<[List, Step[]]> = [
  // Up out of a group: into the slot after the last row above it, on the slot, below it, and dropped there.
  [usual, [['start', 'b1'], ['move', 'b1', 160, 150, 'b1', 160], ['move', 'b1', 160, 90, 'a2', 80], ...sweep(160, 0, -20), ['move', 'b1', 160, 125, 'a2', 80], ['move', 'b1', 160, 165, 'group:B', 120], ['end', 'b1', 160, 125, 'a2', 80]]],
  // The slot opens at the top of a row, and the drop is on a header.
  [usual, [['start', 'u2'], ['move', 'u2', 320, 70, 'a2', 80], ...sweep(0, 200, 20), ['move', 'u2', 320, 10, 'group:A', 0], ...sweep(0, 100, 10), ['end', 'u2', 320, 10, 'group:A', 0]]],
  // The list scrolls under an open slot.
  [usual, [['start', 'b1'], ['move', 'b1', 160, 90, 'a2', 80], ['collide', 90, tops(30)], ['collide', 130, tops(30)], ['collide', 140, tops()], ['cancel']]],
  // The header of its own group is never the first answer while another is there.
  [usual, [['start', 'a1'], ...sweep(0, 120, 20), ['collide', 0, { 'group:A': 0 }], ['collide', 0, {}], ['end', 'a1', 40, 80, 'a2', 80]]],
  // From a slot onto a collapsed header, held there, then let go of.
  [usual, [['start', 'u1'], ['move', 'u1', 280, 90, 'a2', 80], ['move', 'u1', 280, 165, 'group:B', 120], ['collide', 125, tops()], ['collide', 175, tops()], ['collide', 181, tops()], ['collide', 125, tops()], ['collide', 125, { a1: 0 }], ['end', 'u1', 280, 130, 'group:B', 120]]],
  // Nothing to write: over itself, over nothing, over a row or a header that is not in the list.
  [usual, [['start', 'a1'], ['end', 'a1', 40, 45, 'a1', 40]]],
  [usual, [['start', 'a1'], ['move', 'a1', 40, 45, 'a2', 80], ['end', 'a1', 40, 45, null, 0]]],
  [usual, [['start', 'a1'], ['end', 'a1', 40, 45, 'none', 40], ['start', 'a1'], ['end', 'a1', 40, 45, 'group:none', 40]]],
  [usual, [['start', 'a1'], ['end', 'a1', 40, 45, 'group:A', 0]]],
  // Out of every group, into an empty one, and within one.
  [usual, [['start', 'a1'], ['move', 'a1', 40, 330, 'u2', 320], ['end', 'a1', 40, 345, 'u2', 320]]],
  [usual, [['start', 'a1'], ['end', 'a1', 40, 240, 'group:E', 240]]],
  [usual, [['start', 'b2'], ['end', 'b2', 200, 160, 'b1', 160]]],
  // A search hides `a2`, `b1` and `u1`. They keep their places when a row is dropped among the others.
  [usual, [['start', 'b2'], ['collide', 45, { 'group:A': 0, a1: 40, 'group:B': 80, b2: 120, u2: 160 }], ['end', 'b2', 120, 45, 'a1', 40]]],
  // With no rect of the dragged row.
  [usual, [['start', 'a1'], ['move', 'a1', null, null, 'b1', 160], ['move', 'a1', null, 190, 'b2', 200], ['end', 'a1', null, null, 'b1', 160]]],
  // No groups at all.
  [{ projects: usual.projects.map(([id, , position]): ProjectRow => [id, null, position]), groups: [] }, [['start', 'a1'], ['collide', 30, { a1: 0, a2: 40, b1: 80 }], ['end', 'a1', 0, 40, 'a2', 40]]],
];

/** In `newer/record.ts`: the projects in no group stand above every group since 0.74.0, so each full order is another one. */
export const ordered = {
  'sidebar-lists': {
    call: (list: List) => {
      const { grouping, containers } = grouped(list);
      return {
        sortedGroups: ids(grouping.sortedGroups),
        ungrouped: ids(grouping.ungroupedProjects),
        grouped: [...grouping.groupedProjectsMap].map(([id, projects]) => [id, ids(projects)]),
        order: ids(sidebarVisualOrder(grouping)),
        containers: containers.containerOrder.map((key) => [key, containers.idsByContainer.get(key)]),
        containerOf: [...containers.containerByProjectId].sort(([left], [right]) => (left < right ? -1 : 1)),
      };
    },
    inputs: lists.map((list): [List] => [list]),
  },
  'sidebar-drop-writes': {
    call: (activeId: string, target: SidebarDropTarget) => {
      const { grouping, containers } = grouped(usual);
      return sidebarDropWrites(grouping, containers, activeId, target);
    },
    inputs: ['a1', 'a2', 'b2', 'u1'].flatMap((activeId) => targets.map((target): [string, SidebarDropTarget] => [activeId, target])),
  },
};

export default {
  'sidebar-drop-target': {
    call: (activeId: string, overId: string, ghostCenterY: number | null, overRect: VerticalSpan | null) => {
      const { containers } = grouped(usual);
      const target = resolveSidebarDrop({ activeId, overId, ghostCenterY, overRect, containers });
      return { target, opensSlot: isCrossContainerTarget(target, activeId, containers) };
    },
    inputs: ['a1', 'b1', 'u2', 'none'].flatMap((activeId) => [...all, ...headers].flatMap((overId) => spots.map(([center, over]): [string, string, number | null, VerticalSpan | null] => [activeId, overId, center, over]))),
  },
  'sidebar-open-slot': {
    call: (side: 'before' | 'after', anchorNow: VerticalSpan | null, points: number[]) => {
      const target: SidebarRowDropTarget = { container: 'A', anchorId: 'a2', side };
      const opened = { target, heightPx: 30, anchorRect: span(80) };
      const slot = currentOpenSlot(opened, anchorNow ? new Map([['a2', anchorNow]]) : null);
      return { slot, opened: openSlotFor(target, opened.anchorRect, 30), points: points.map((point) => toStaticY(point, slot)), closed: toStaticY(points[0], currentOpenSlot(null, null)) };
    },
    inputs: (['before', 'after'] as const).flatMap((side) => [null, span(50), span(50.5, 20.25)].map((anchor): [typeof side, VerticalSpan | null, number[]] => [side, anchor, [0, 49.9, 50, 50.5, 70.75, 79, 80, 90, 109.9, 110, 119, 120, 149, 150, 400]])),
  },
  'sidebar-header-hold': {
    call: (points: number[]) => points.map((point) => isInHeaderHold(point, span(120), { headerId: 'group:B', extendPx: 40 })),
    inputs: [[[119, 120, 159, 160, 199, 199.9, 200, 300]]],
  },
};
