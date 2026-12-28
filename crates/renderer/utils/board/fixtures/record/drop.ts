/** Where a dragged card lands, and what the page shows before the drop. */
import type { Task } from '../../../../../../src/shared/types';
import type { RunGroup, RunOrderAnchor } from '../../../../../../src/shared/sessions/column-run-order';
import * as drop from '../../../../../../src/renderer/utils/board-drop-preview';
import { onPage, type FakeNode, type FakePage } from './fake-page';
import { constant, pairs, seeded } from './helpers';
import { task } from './samples';

type Step = [string, ...unknown[]];
const next = seeded(89);
const pick = <Value>(values: readonly Value[]): Value => values[next(values.length)];
const placed = (id: string, position: number, swimlane_id = 'l1') => task(id, { position, swimlane_id });

// ---- Places ----

const mixed = [placed('c', 2), placed('x', 0, 'l2'), placed('a', 0), placed('moved', 1), placed('b', 1), placed('d', 1), placed('half', 0.5), placed('minus', -3)];
const groups: Record<string, RunGroup> = { c: 'holding', b: 'inLine' };
const spans = (count: number, height = 66): drop.CardSpan[] => Array.from({ length: count }, (_, index) => ({ top: index * (height + 8), bottom: index * (height + 8) + height }));

interface Place { top: number; height: number }
interface Moment { has_target: boolean; ghost: Place | null; collisions: { id: string; place: Place | null }[] }
/** The drag library's event, from the parts the original reads. */
const insertion = ({ has_target, ghost, collisions }: Moment, tasks: Task[]) => drop.getInsertionIndex({
  active: { rect: { current: { translated: ghost } } },
  over: has_target ? {} : null,
  collisions: collisions.map(({ id, place }) => ({ id, data: { droppableContainer: { rect: { current: place } } } })),
} as never, tasks);
const lane = (ids: string[]) => ids.map((id, index) => placed(id, index * 4));
function moment(): [Moment, Task[]] {
  const ids = ['a', 'b', 'c', 'd', 'e'].slice(0, next(6));
  const near = [...ids, 'l1', 'other'].filter(() => next(4) !== 0).sort(() => next(3) - 1);
  if (next(8) === 0 && near.length > 0) near.push(near[0]);
  const place = (id: string): Place | null => (next(8) === 0 ? null : { top: 'abcde'.indexOf(id) * 74.5 + 10, height: 60 + next(9) });
  return [{ has_target: next(10) !== 0, ghost: next(10) === 0 ? null : { top: next(480) - 40.25, height: 40 + next(80) }, collisions: near.map((id) => ({ id, place: place(id) })) }, lane(ids)];
}

type GapInput = Parameters<typeof drop.dropGapTarget>[0];
const gap: GapInput = { activeId: 't1', originLaneId: 'l1', targetLaneId: 'l2', doneLaneId: 'done', lockedLaneId: null, refused: false };
const gapChanges: Partial<GapInput>[] = [
  {}, { activeId: 'column:l2' }, { activeId: '' }, { originLaneId: null }, { originLaneId: '' }, { targetLaneId: null }, { targetLaneId: '' }, { targetLaneId: 'l1' }, { targetLaneId: 'done' },
  { doneLaneId: null }, { lockedLaneId: 'l1' }, { lockedLaneId: '' }, { refused: true },
];
const anchors: (RunOrderAnchor | null)[] = [null, { kind: 'before', taskId: 'b' }, { kind: 'after', taskId: 'b' }, { kind: 'after', taskId: 'c' }, { kind: 'before', taskId: 'gone' }, { kind: 'end' }];

// ---- The page ----

/** The second column's id needs an escape. Its cards `x` and `z` show, and `y` is behind a filter. */
const OTHER = 'l"2\\';
const cardNode = (id: string, parent: string, index: number, more: Partial<FakeNode> = {}): FakeNode[] => [
  { id, tag: 'DIV', parent, attributes: { 'data-task-id': id, 'data-testid': 'task-card', id: `card-${id}`, tabindex: '0', role: 'button' }, offset: [8 + index * 74, 66 + index], ...more },
  // A card inside a card is not the column's.
  { id: `${id}-inside`, tag: 'SPAN', parent: id, attributes: { 'data-task-id': 'b', title: 'kept', 'aria-pressed': 'false' } },
];
const boardPage: FakePage = {
  nodes: [
    { id: 'one', tag: 'DIV', attributes: { 'data-swimlane-task-list': 'l1' }, paddingTop: '8px' }, ...['a', 'b', 'c'].flatMap((id, index) => cardNode(id, 'one', index)),
    { id: 'one-slot', tag: 'DIV', parent: 'one', attributes: { 'data-drop-slot': '' } },
    { id: 'two', tag: 'DIV', attributes: { 'data-swimlane-task-list': OTHER }, paddingTop: '' }, ...['x', 'z'].flatMap((id, index) => cardNode(id, 'two', index)),
    { id: 'two-slot', tag: 'DIV', parent: 'two', attributes: { 'data-drop-slot': '' } },
    { id: 'empty', tag: 'DIV', attributes: { 'data-swimlane-task-list': 'l3' }, paddingTop: '6.5px' }, { id: 'empty-slot', tag: 'DIV', parent: 'empty', attributes: { 'data-drop-slot': '' } },
    { id: 'plain', tag: 'DIV', attributes: { 'data-swimlane-task-list': 'l4' }, paddingTop: '8px' },
    ...cardNode('overlay', 'nowhere', 0, { parent: undefined, classes: ['shadow-xl', 'card'], styles: { transform: 'scale(1)', transition: 'none', opacity: '0.4', color: 'red' } }),
  ],
};
const laneCards: Record<string, string[]> = { l1: ['a', 'b', 'c'], [OTHER]: ['x', 'y', 'z'], l3: ['q'], l4: [], none: ['a'] };
function dragSteps(page: FakePage, steps: Step[]) {
  return onPage(page, (open) => steps.map(([action, laneId, slot, size, template]) => {
    const list = laneId === undefined ? null : drop.laneTaskList(laneId as string);
    const cards = lane(laneCards[laneId as string] ?? []);
    if (list && action === 'gap') drop.applyDropGap(list, cards, slot as number, size as number);
    if (list && action === 'place') drop.placeDropSlot(list, cards, slot as number, size as number, () => open.maybe(template as string | null));
    if (list && action === 'close') drop.closeDropGap(list);
    if (action === 'settle') drop.settleDropGap();
    if (action === 'release') drop.releaseDropSettle();
    if (action === 'clear') drop.clearDropGapDom();
    return [list !== null, open.log.splice(0)];
  }).concat([open.dump()] as never));
}
function dragStep(): Step {
  const action = pick(['gap', 'gap', 'gap', 'place', 'place', 'place', 'close', 'settle', 'release', 'clear']);
  if (action === 'settle' || action === 'release' || action === 'clear') return [action];
  const laneId = pick(['l1', 'l1', OTHER, OTHER, 'l3', 'l4', 'none']);
  if (action === 'close') return [action, laneId];
  return [action, laneId, next(5), pick([74, 74, 80.5]), ...(action === 'place' ? [pick(['overlay', 'overlay', null])] : [])];
}

export default {
  'card-gap': constant(drop.CARD_GAP_PX),
  'lane-tasks-for-drop': {
    call: (tasks: Task[], laneId: string, activeId: string, byGroup: boolean) => drop.laneTasksForDrop(tasks, laneId, activeId, byGroup ? (id) => groups[id] ?? 'parked' : null).map(({ id }) => id),
    inputs: pairs(['l1', 'l2', 'l3'], ['moved', 'none']).flatMap(([laneId, active]) => [true, false].map((byGroup): [Task[], string, string, boolean] => [mixed, laneId, active, byGroup])),
  },
  'slot-index-at': {
    call: drop.slotIndexAt,
    inputs: [[500, [], 66, 8] as const, ...Array.from({ length: 80 }, () => [next(400) - 40, spans(1 + next(4)), pick([66, 40, 140]), 8] as const)].map(([center, cards, height, space]): Parameters<typeof drop.slotIndexAt> => [center, cards, height, space]),
  },
  'insertion-index': { call: insertion, inputs: Array.from({ length: 90 }, moment) },
  'raw-drop-position': { call: drop.rawDropPosition, inputs: pairs([lane([]), [placed('a', 0), placed('b', 5), placed('c', 9)], [placed('a', 3), placed('b', 4)]], [0, 1, 2, 3, 99]) },
  'restore-position': {
    call: (order: Task[], id: string, slot: number, anchor: RunOrderAnchor | null) => drop.restorePosition(order, id, { slot, anchor }),
    inputs: pairs(anchors, ['restored', 'a']).flatMap(([anchor, id]) => [lane(['a', 'b', 'c']), lane([])].map((order): [Task[], string, number, RunOrderAnchor | null] => [order, id, 2, anchor])),
  },
  'drop-gap-target': { call: drop.dropGapTarget, inputs: gapChanges.map((change): [GapInput] => [{ ...gap, ...change }]) },
  'drop-gap-steps': { call: dragSteps, inputs: Array.from({ length: 60 }, (): [FakePage, Step[]] => [boardPage, Array.from({ length: 10 }, dragStep)]) },
};
