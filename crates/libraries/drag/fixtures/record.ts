// What `@dnd-kit` answers for made-up lists. The crate has to answer the same.
import { closestCenter, closestCorners, KeyboardCode, KeyboardSensor, pointerWithin, rectIntersection } from '@dnd-kit/core';
import type { ClientRect, CollisionDetection } from '@dnd-kit/core';
import { arrayMove, defaultNewIndexGetter, horizontalListSortingStrategy, sortableKeyboardCoordinates, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
// The library does not export how it scrolls at an edge, so that part is cut out of its text.
import librarySource from '../../../../node_modules/@dnd-kit/core/dist/core.esm.js' with { type: 'text' };
import sortableSource from '../../../../node_modules/@dnd-kit/sortable/dist/sortable.esm.js' with { type: 'text' };

interface Box { left: number; top: number; width: number; height: number }
/** One with no list is a plain target, not an item that sorts. */
interface Target { id: string; rect: Box; list: string | null; index: number }
/** `apart` holds the targets that scroll with another element than the item does. */
interface Step { key: string; active: string; over: string | null; dragged: Box; targets: Target[]; apart?: string[] }
interface Point { x: number; y: number }
interface Scroller { rect: Box; inner: Point; offset: Point; limit: Point }

// The library reads classes off `window`. Of these made-up elements only the pages and the keys are one of them.
class MadeUpPage { constructor(readonly scrollingElement: object) {} }
class MadeUpKey { constructor(readonly code: string) {} preventDefault() {} }
Object.assign(globalThis, {
  document: { scrollingElement: null },
  window: { Document: MadeUpPage, HTMLElement: class {}, SVGElement: class {}, KeyboardEvent: MadeUpKey },
});

const sides = (box: Box): ClientRect => ({ ...box, right: box.left + box.width, bottom: box.top + box.height });

const detect = (rule: CollisionDetection) => (dragged: Box, targets: Target[], pointer: { x: number; y: number } | null) =>
  rule({
    active: { id: 'dragged' },
    collisionRect: sides(dragged),
    droppableRects: new Map(targets.map((target) => [target.id, sides(target.rect)])),
    droppableContainers: targets.map((target) => ({ id: target.id })),
    pointerCoordinates: pointer,
  } as unknown as Parameters<CollisionDetection>[0]).map(({ id, data }) => ({ id, value: data?.value }));

const sort = (strategy: typeof verticalListSortingStrategy) => (boxes: (Box | null)[], dragged: Box | null, active: number, over: number) =>
  boxes.map((_, index) => {
    const by = strategy({
      rects: boxes.map((box) => (box ? sides(box) : null)) as ClientRect[],
      activeNodeRect: dragged ? sides(dragged) : null,
      activeIndex: active,
      overIndex: over,
      index,
    });
    return by ? { x: by.x, y: by.y } : null;
  });

const [ownScroller, otherScroller] = [{ name: 'own' }, { name: 'other' }];
const step = ({ key, active, over, dragged, targets, apart }: Step) => {
  const containers = new Map(targets.map((target) => [target.id, {
    id: target.id,
    node: { current: apart ? new MadeUpPage(apart.includes(target.id) ? otherScroller : ownScroller) : {} },
    data: { current: target.list === null ? {} : { sortable: { containerId: target.list, index: target.index, items: [] } } },
  }]));
  const answer = sortableKeyboardCoordinates(
    { code: key, preventDefault() {} } as unknown as KeyboardEvent,
    {
      context: {
        active: { id: active },
        collisionRect: sides(dragged),
        droppableRects: new Map(targets.map((target) => [target.id, sides(target.rect)])),
        droppableContainers: { getEnabled: () => [...containers.values()], get: (id: string) => containers.get(id) },
        over: over ? { id: over } : null,
        scrollableAncestors: apart ? [ownScroller] : [],
      },
    } as unknown as Parameters<typeof sortableKeyboardCoordinates>[1],
  );
  return answer ?? null;
};

const sidesOf = (box: Box) => ({ left: box.left, top: box.top, right: box.left + box.width, bottom: box.top + box.height, width: box.width, height: box.height });
const element = ({ rect, inner, offset, limit }: Scroller, scroll: (how: string, by: { left?: number; top?: number }) => void = () => {}) => ({
  clientWidth: inner.x,
  clientHeight: inner.y,
  scrollLeft: offset.x,
  scrollTop: offset.y,
  scrollWidth: inner.x + limit.x,
  scrollHeight: inner.y + limit.y,
  getBoundingClientRect: () => sidesOf(rect),
  scrollTo: (to: { left?: number; top?: number }) => scroll('to', to),
  scrollBy: (by: { left?: number; top?: number }) => scroll('by', by),
});

/** What the keyboard scrolls, and how far it moves the item, when a key takes it from one place to another. */
const follow = (key: string, from: Point, to: Point, scrollers: Scroller[]) => {
  const answer: { scroll: object | null; moved: object | null } = { scroll: null, moved: null };
  const elements = scrollers.map((scroller, index) => element(scroller, (how, { left, top }) => {
    const rest = how === 'to' ? scroller.offset : { x: 0, y: 0 };
    answer.scroll = { scroller: index, how, x: left ?? rest.x, y: top ?? rest.y };
  }));
  const sensor = Object.create(KeyboardSensor.prototype);
  sensor.props = {
    active: 'dragged',
    context: { current: { collisionRect: { left: from.x, top: from.y }, scrollableAncestors: elements } },
    options: { coordinateGetter: () => to },
    onMove: ({ x, y }: Point) => { answer.moved = { x, y }; },
  };
  sensor.handleKeyDown(new MadeUpKey(key));
  return answer;
};

const cut = (from: string, to: string, source: string = librarySource): string => {
  const start = source.indexOf(from);
  const end = source.indexOf(to, start);
  if (start < 0 || end < 0) throw new Error(`the library has no ${from}`);
  return source.slice(start, end + to.length);
};
const directionAndSpeed = new Function(`
${cut('var Direction;', '(Direction = {}));')}
const isDocumentScrollingElement = () => false;
${cut('function getScrollPosition(', '\n}\n')}
${cut('const defaultThreshold = {', '\n};')}
${cut('function getScrollDirectionAndSpeed(', '\n}\n')}
return getScrollDirectionAndSpeed;`)();

/** One step of the scroll while the item is near an edge, for a pointer that has moved every way. */
const edge = (pointer: Point, scroller: Scroller, acceleration: number, threshold: Point) => {
  const { direction, speed } = directionAndSpeed(element(scroller), sidesOf(scroller.rect), { left: pointer.x, right: pointer.x, top: pointer.y, bottom: pointer.y }, acceleration, threshold);
  return { x: speed.x * direction.x, y: speed.y * direction.y };
};

let seed = 20261224;
const pick = (limit: number): number => {
  seed = (seed * 1103515245 + 12345) % 2147483648;
  return seed % limit;
};
const box = (): Box => ({ left: pick(900) + pick(4) / 4, top: pick(700) + pick(4) / 4, width: 40 + pick(300), height: 20 + pick(120) });

/** Lists side by side, as on the board: each a column of cards with a gap of 8. */
const board = (): Target[] => {
  const targets: Target[] = [];
  for (let list = 0; list < 3; list += 1) {
    let top = 60;
    for (let index = 0; index < 1 + pick(5); index += 1) {
      const height = 40 + pick(3) * 18.5;
      targets.push({ id: `card-${list}-${index}`, rect: { left: 20 + list * 304, top, width: 272, height }, list: `list-${list}`, index });
      top += height + 8;
    }
  }
  return targets;
};

const collisionInputs = Array.from({ length: 40 }, (_, round) => {
  const targets = round % 2 ? board() : Array.from({ length: 1 + pick(6) }, (_, index) => ({ id: `box-${index}`, rect: box(), list: 'boxes', index }));
  return [box(), targets, round % 5 ? { x: pick(1000), y: pick(700) } : null] as [Box, Target[], { x: number; y: number } | null];
});

const row = (across: boolean): (Box | null)[] => {
  let place = pick(30);
  return Array.from({ length: 2 + pick(6) }, (_, index) => {
    const size = 30 + pick(80);
    const start = place;
    place += size + (index % 3 ? 8 : pick(12));
    if (pick(12) === 0) return null;
    return across ? { left: start, top: 10, width: size, height: 50 } : { left: 10, top: start, width: 200, height: size };
  });
};
const sortInputs = (across: boolean) => Array.from({ length: Math.max(40, SAMPLES) }, () => {
  const boxes = row(across);
  return [boxes, pick(4) ? box() : null, pick(boxes.length), pick(boxes.length)] as [(Box | null)[], Box | null, number, number];
});

const steps = Array.from({ length: 80 }, (_, round): [Step] => {
  const targets = board();
  const held = targets[pick(targets.length)];
  const at = targets[pick(targets.length)];
  return [{
    key: ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'][round % 4],
    active: round % 11 ? held.id : 'not-a-target',
    over: round % 7 ? at.id : null,
    dragged: { ...at.rect, width: held.rect.width, height: held.rect.height },
    targets,
  }];
});

/** Like `pick`, from the seed's high bits. The low ones repeat, so `pick(2)` only goes back and forth. */
const draw = (limit: number): number => {
  pick(1);
  return Math.floor(seed / 65536) % limit;
};
/** Columns of unlike widths with a plain target below, and some targets that scroll with another element. */
const unevenSteps = () => Array.from({ length: Math.max(80, SAMPLES) }, (_, round): [Step] => {
  const targets: Target[] = board().map((target) => ({ ...target, rect: { ...target.rect, width: 272 - draw(3) * 20 } }));
  targets.push({ id: 'plain', rect: box(), list: null, index: 0 });
  const held = targets[draw(targets.length)];
  const at = targets[draw(targets.length)];
  return [{
    key: ['ArrowDown', 'ArrowUp', 'ArrowRight', 'ArrowLeft'][round % 4],
    active: held.id,
    over: round % 3 ? at.id : null,
    dragged: { ...at.rect, width: held.rect.width, height: held.rect.height },
    targets,
    apart: round % 2 ? targets.filter(() => draw(3) === 0).map(({ id }) => id) : [],
  }];
});

/** The item is over the nearest target already, so a key goes on to the next one, when there is one. */
const alreadyOver = ([2, 3] as const).flatMap((count): [Step][] => {
  const targets: Target[] = Array.from({ length: count }, (_, index) => ({ id: `row-${index}`, rect: { left: 10, top: 10 + index * 48, width: 200, height: 40 }, list: 'rows', index }));
  const at = (key: string, active: number, over: number): [Step] => [{ key, active: targets[active].id, over: targets[over].id, dragged: { ...targets[active].rect, top: targets[over].rect.top + (key === 'ArrowDown' ? -4 : 4) }, targets }];
  return [at('ArrowDown', 0, 1), at('ArrowUp', count - 1, count - 2)];
});

/** An item that covers so little of a target that the answer, in four decimals, falls on a half. */
const halves = Array.from({ length: 40 }, (_, round): [Box, Target[], null] => [
  { left: 0, top: 0, width: 5, height: 2 * round + 1 },
  [{ id: 'large', rect: { left: 0, top: 0, width: 400, height: 250 }, list: 'boxes', index: 0 }],
  null,
]);

const place = (): Point => ({ x: draw(900) + draw(2) / 2, y: draw(700) + draw(2) / 2 });
/** At its start, at its end, or between them. Its borders and scroll bar can take some of its size. */
const scroller = (): Scroller => {
  const rect = { left: draw(300), top: draw(200), width: 200 + draw(600), height: 150 + draw(500) };
  const limit = { x: draw(3) ? draw(800) : 0, y: draw(3) ? draw(800) : 0 };
  const offset = (end: number) => [0, end, draw(end + 1)][draw(3)];
  return { rect, inner: { x: rect.width - draw(2) * 17, y: rect.height - draw(2) * 17 }, offset: { x: offset(limit.x), y: offset(limit.y) }, limit };
};
const follows = () => Array.from({ length: Math.max(200, SAMPLES) }, (_, round) => {
  const key = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'][round % 4];
  const from = place();
  // Half of the steps go straight along the arrow, as inside one list.
  const to = place();
  if (draw(2)) to[round % 4 < 2 ? 'x' : 'y'] = from[round % 4 < 2 ? 'x' : 'y'];
  return [key, from, to, Array.from({ length: draw(4) }, scroller)] as [string, Point, Point, Scroller[]];
});
const edges = () => Array.from({ length: Math.max(200, SAMPLES) }, (_, round) => {
  const at = scroller();
  // Near a corner most of the time, and at times past it.
  const near = (start: number, size: number) => start + [0, size, draw(size)][draw(3)] + draw(80) - 40;
  const pointer = { x: near(at.rect.left, at.rect.width), y: near(at.rect.top, at.rect.height) };
  return [pointer, at, round % 4 ? 10 : 25, round % 4 ? { x: 0.2, y: 0.2 } : { x: 0.1, y: 0.15 }] as [Point, Scroller, number, Point];
});

/** What the library reads off an element, with the functions it does not export. The window is the size of a test's. */
const { restingRect, isScrollable, hasExceededDistance, scrollIntoViewIfNeeded, defaultKeyboardCodes } = new Function('KeyboardCode', `
let view = { width: 0, height: 0 };
const window = { get innerWidth() { return view.width; }, get innerHeight() { return view.height; } };
const getFirstScrollableAncestor = () => ({});
const getClientRect = undefined;
${cut('function parseTransform(', '\n}\n')}
${cut('function inverseTransform(', '\n}\n')}
${cut('function isScrollable(', '\n}\n')}
${cut('function hasExceededDistance(', '\n}\n')}
${cut('function scrollIntoViewIfNeeded(', '\n}\n')}
${cut('const defaultKeyboardCodes = {', '\n};')}
return {
  restingRect: inverseTransform, isScrollable, hasExceededDistance, defaultKeyboardCodes,
  scrollIntoViewIfNeeded: (rect, size) => {
    view = size;
    let scrolled = false;
    scrollIntoViewIfNeeded({ scrollIntoView: () => { scrolled = true; } }, () => rect);
    return scrolled;
  },
};`)(KeyboardCode);
const { disabledTransition, defaultTransition } = new Function('CSS', `
${cut('const defaultTransition = {', '\n};', sortableSource)}
${cut("const transitionProperty = 'transform';", '\n});', sortableSource)}
return { disabledTransition, defaultTransition };`)(CSS);

/** The same numbers in every run, and apart from the ones above, so that a new case here changes none there. */
let state = 20_261_228;
const below = (limit: number): number => {
  state = (Math.imul(state, 1_103_515_245) + 12_345) >>> 0;
  return Math.floor((state / 2 ** 32) * limit);
};
const oneOf = <Value>(values: Value[]): Value => values[below(values.length)];
/**
 * A long run: PORT_SAMPLES=20000 node scripts/port-record.mjs crates/libraries/drag/fixtures/record.ts, then the tests of the crate, then
 * record without it, because only the small sample is committed.
 */
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 60);
const samples = <Input>(make: (round: number) => Input): Input[] => Array.from({ length: SAMPLES }, (_, round) => make(round));
const part = (limit: number): number => below(limit * 4) / 4;
const anyBox = (): Box => ({ left: part(1200) - 100, top: part(900) - 100, width: oneOf([0, 1, 40 + part(300)]), height: oneOf([0, 1, 20 + part(200)]) });

const matrix = (): [string, string] => {
  const [scaleX, scaleY] = [oneOf([1, 1, 0, 0.5, 1.25, -1]), oneOf([1, 1, 0, 0.75, 2, -1])];
  const [x, y] = [part(400) - 200, part(400) - 200];
  const text = below(3) ? `matrix(${scaleX}, ${part(2)}, ${part(2)}, ${scaleY}, ${x}, ${y})` : `matrix3d(${scaleX}, 0, 0, 0, 0, ${scaleY}, 0, 0, 0, 0, 1, 0, ${x}, ${y}, 5, 1)`;
  return [text, `${part(300)}px ${part(200)}px${below(2) ? ' 0px' : ''}`];
};
const OVERFLOWS = ['visible', 'hidden', 'clip', 'auto', 'scroll', 'overlay', ''];

/** The Backlog scrolls up and down only: its edge has no width, and the speed there is no number. */
const noEdges = () => [[100, 100], [100, 300], [300, 100], [100, 590], [101, 101]].map(([x, y]) => [
  { x, y }, { rect: { left: 100, top: 100, width: 200, height: 500 }, inner: { x: 200, y: 500 }, offset: { x: 50, y: 50 }, limit: { x: 100, y: 100 } }, 10, { x: 0, y: 0.15 },
]) as [Point, Scroller, number, Point][];

/** Empty, with one item, with none that the rule can use, with many, and with ids of many letters or of another script. */
const crowd = (length: number, rect: (index: number) => Box): Target[] => Array.from({ length }, (_, index) => ({ id: `many-${index}`, rect: rect(index), list: 'many', index }));
const edgeCollisions: [Box, Target[], Point | null][] = [
  [box(), [], { x: 1, y: 1 }],
  [{ left: 0, top: 0, width: 0, height: 0 }, crowd(3, () => ({ left: 0, top: 0, width: 0, height: 0 })), { x: 0, y: 0 }],
  [{ left: 10, top: 10, width: 100, height: 40 }, crowd(4, () => ({ left: 10, top: 10, width: 100, height: 40 })), { x: 10, y: 10 }],
  [{ left: 10, top: 10, width: 100, height: 40 }, crowd(4, (index) => ({ left: 10 + (index % 2) * 100, top: 10 + Math.floor(index / 2) * 40, width: 100, height: 40 })), { x: 110, y: 50 }],
  [{ left: 200, top: 4000, width: 200, height: 40 }, crowd(600, (index) => ({ left: 200, top: index * 48, width: 200, height: 40 })), { x: 210, y: 4010 }],
  // So little of it is covered that four decimals leave nothing.
  [{ left: 0, top: 0, width: 200, height: 100 }, crowd(3, (index) => ({ left: 199.99 - index * 0.01, top: 99, width: 200, height: 100 })), null],
  [{ left: -500, top: -300, width: 90, height: 30 }, [{ id: 'ä😀'.repeat(300), rect: { left: -480, top: -310, width: 200, height: 40 }, list: 'many', index: 0 }, { id: 'שלום', rect: { left: -520, top: -290, width: 200, height: 40 }, list: 'many', index: 1 }], { x: -470, y: -290 }],
];
const randomCollisions = samples((): [Box, Target[], Point | null] => [anyBox(), crowd(below(12), anyBox), below(5) ? { x: part(1200) - 100, y: part(900) - 100 } : null]);
const allCollisions = [...collisionInputs, ...edgeCollisions, ...randomCollisions];

/** Lists in which some items were not read yet, the held one often among them. Then the library takes where that was itself read. */
const partlyRead = (across: boolean) => samples((): [(Box | null)[], Box | null, number, number] => {
  let start = part(30);
  const boxes = Array.from({ length: 1 + below(7) }, () => {
    const size = 30 + part(80);
    const at = across ? { left: start, top: 10, width: size, height: 50 } : { left: 10, top: start, width: 200, height: size };
    start += size + part(12);
    return at;
  });
  const [active, over] = [below(boxes.length), below(boxes.length)];
  const held = boxes[active];
  return [boxes.map((at, index) => (below(index === active ? 2 : 6) ? at : null)), below(5) ? held : null, active, over];
});

const letters = (length: number): string[] => Array.from({ length }, (_, index) => `item-${index}`);
const moves = [
  [['a'], 0, 0], [['a', 'b'], 0, 1], [['a', 'b'], 1, 0], [['a', 'b', 'c'], 0, 9],
  ...samples((): [string[], number, number] => { const items = letters(1 + below(9)); return [items, below(items.length), below(items.length + 2)]; }),
] as [string[], number, number][];
const CODES = ['Space', 'Enter', 'NumpadEnter', 'Tab', 'Escape', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'KeyA', 'space', ''];

export default {
  'closest-center': { call: detect(closestCenter), inputs: allCollisions },
  'closest-corners': { call: detect(closestCorners), inputs: allCollisions },
  'pointer-within': { call: detect(pointerWithin), inputs: allCollisions },
  'rect-intersection': { call: detect(rectIntersection), inputs: [...allCollisions, ...halves] },
  'vertical-list': { call: sort(verticalListSortingStrategy), inputs: [...sortInputs(false), ...partlyRead(false)] },
  'horizontal-list': { call: sort(horizontalListSortingStrategy), inputs: [...sortInputs(true), ...partlyRead(true)] },
  'keyboard-step': { call: step, inputs: [...steps, ...alreadyOver, ...unevenSteps()] },
  'keyboard-scroll': { call: follow, inputs: follows() },
  'edge-scroll': { call: edge, inputs: [...edges(), ...noEdges()] },
  'array-move': { call: (items: string[], from: number, to: number) => arrayMove(items, from, to), inputs: moves },
  'sliding-to': {
    call: (items: string[], active: number, over: number) => items.map((id) => defaultNewIndexGetter({ id, items, activeIndex: active, overIndex: over })),
    inputs: moves.filter(([items, , over]) => over < items.length),
  },
  'key-codes': {
    call: (code: string) => ({ start: defaultKeyboardCodes.start.includes(code), cancel: defaultKeyboardCodes.cancel.includes(code), end: defaultKeyboardCodes.end.includes(code) }),
    inputs: CODES.map((code) => [code]),
  },
  'resting-rect': {
    call: (rect: Box, transform: string, origin: string) => { const { left, top, width, height } = restingRect(sidesOf(rect), transform, origin); return { left, top, width, height }; },
    inputs: [[{ left: 1, top: 2, width: 3, height: 4 }, 'none', '0px 0px'], ...samples(() => [anyBox(), ...matrix()])] as [Box, string, string][],
  },
  'can-scroll': {
    call: (overflowX: string, overflowY: string) => isScrollable({}, { overflow: overflowX === overflowY ? overflowX : `${overflowX} ${overflowY}`, overflowX, overflowY }),
    inputs: OVERFLOWS.flatMap((across) => OVERFLOWS.map((down) => [across, down])) as [string, string][],
  },
  'goes-far': {
    call: (from: Point, to: Point, distance: number) => hasExceededDistance({ x: from.x - to.x, y: from.y - to.y }, distance),
    inputs: [
      ...[[5, 0], [5.01, 0], [3, 4], [-3, -4], [3, 4.01], [0, 0]].map(([x, y]) => [{ x: 10, y: 10 }, { x: 10 + x, y: 10 + y }, 5]), [{ x: 1, y: 1 }, { x: 1, y: 1 }, 0],
      ...samples(() => [{ x: part(20), y: part(20) }, { x: part(20), y: part(20) }, part(20)]),
    ] as [Point, Point, number][],
  },
  'is-outside': {
    call: (rect: Box, size: Box) => scrollIntoViewIfNeeded(sidesOf(rect), size),
    inputs: [
      ...[[-100, 0], [-99, 0], [1000, 0], [999, 0], [0, -40], [0, -39], [0, 700], [0, 699]].map(([left, top]) => [{ left, top, width: 100, height: 40 }, { left: 0, top: 0, width: 1000, height: 700 }]),
      ...samples(() => [anyBox(), { left: 0, top: 0, width: 1000, height: 700 }]),
    ] as [Box, Box][],
  },
  // How the four kinds of items of the app write a move, the place they rest in, and their transitions.
  'move-styles': {
    call: (x: number, y: number) => ({
      whole: CSS.Transform.toString({ x, y, scaleX: 1, scaleY: 1 }), exact: `translate3d(${x}px, ${y}px, 0)`,
      rest: CSS.Transform.toString({ x: 0, y: 0, scaleX: 1, scaleY: 1 }), slides: CSS.Transition.toString({ ...defaultTransition, property: 'transform' }), still: disabledTransition,
    }),
    inputs: [[0, 0], [1.5, -1.5], [-0.25, 304], ...samples(() => [part(600) - 300, part(600) - 300])] as [number, number][],
  },
  'transform-text': {
    call: (x: number, y: number, scaleX: number, scaleY: number) => CSS.Transform.toString({ x, y, scaleX, scaleY }),
    inputs: [[0, 0, 1, 1], [1.5, -1.5, 1, 1], [-0.4, 0.5, 1, 1], [120, -33.6, 1, 1], [-2.5, 2.5, 1, 1], [3.2, 40, 0.75, 1], [0, -8.5, 1, 58.5 / 77]],
  },
};
