// What `@dnd-kit` answers for made-up lists, and what `lucide-react` draws. src/drag and src/icon have to
// answer the same.
import { closestCenter, closestCorners, KeyboardSensor, pointerWithin, rectIntersection } from '@dnd-kit/core';
import type { ClientRect, CollisionDetection } from '@dnd-kit/core';
import { horizontalListSortingStrategy, sortableKeyboardCoordinates, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { Layers, LoaderCircle, Pin, TriangleAlert } from 'lucide-react';
import type { LucideProps } from 'lucide-react';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
// The library does not export how it scrolls at an edge, so that part is cut out of its text.
import librarySource from '../../../../node_modules/@dnd-kit/core/dist/core.esm.js' with { type: 'text' };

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

const cut = (from: string, to: string): string => {
  const start = librarySource.indexOf(from);
  const end = librarySource.indexOf(to, start);
  if (start < 0 || end < 0) throw new Error(`the library has no ${from}`);
  return librarySource.slice(start, end + to.length);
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
const sortInputs = (across: boolean) => Array.from({ length: 40 }, () => {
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
const unevenSteps = () => Array.from({ length: 80 }, (_, round): [Step] => {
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
const follows = () => Array.from({ length: 200 }, (_, round) => {
  const key = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'][round % 4];
  const from = place();
  // Half of the steps go straight along the arrow, as inside one list.
  const to = place();
  if (draw(2)) to[round % 4 < 2 ? 'x' : 'y'] = from[round % 4 < 2 ? 'x' : 'y'];
  return [key, from, to, Array.from({ length: draw(4) }, scroller)] as [string, Point, Point, Scroller[]];
});
const edges = () => Array.from({ length: 200 }, (_, round) => {
  const at = scroller();
  // Near a corner most of the time, and at times past it.
  const near = (start: number, size: number) => start + [0, size, draw(size)][draw(3)] + draw(80) - 40;
  const pointer = { x: near(at.rect.left, at.rect.width), y: near(at.rect.top, at.rect.height) };
  return [pointer, at, round % 4 ? 10 : 25, round % 4 ? { x: 0.2, y: 0.2 } : { x: 0.1, y: 0.15 }] as [Point, Scroller, number, Point];
});

/** The attributes of the first element by name, and what is inside it. An attribute's place says nothing. */
const parts = (html: string) => {
  const tag = html.slice(0, html.indexOf('>'));
  const attributes = [...tag.matchAll(/([\w-]+)="([^"]*)"/g)]
    .map(([, name, value]) => [name, value.replaceAll('&quot;', '"').replaceAll('&amp;', '&')])
    .sort(([one], [other]) => (one < other ? -1 : 1));
  // `<path d=""></path>` and `<path d=""/>` are one element.
  return { attributes: Object.fromEntries(attributes), inside: html.slice(tag.length + 1).replace(/><\/(path|rect|circle|line)>/g, '/>') };
};
const ICONS = { Layers, LoaderCircle, Pin, TriangleAlert };

export default {
  icon: {
    call: (name: keyof typeof ICONS, props: LucideProps) => parts(renderToStaticMarkup(createElement(ICONS[name], props))),
    inputs: [
      ['Layers', {}],
      ['LoaderCircle', { size: 12, strokeWidth: 2.5, className: 'animate-spin' }],
      ['TriangleAlert', { size: 14, className: 'shrink-0 text-danger shrink-0' }],
      ['Pin', { size: 14, strokeWidth: 1.75, fill: 'currentColor' }],
      ['Pin', { size: 12, 'aria-label': 'Pinned "here" & now' }],
      ['Pin', { role: 'img' }],
      ['Layers', { 'aria-hidden': 'false' }],
      ['Layers', { 'data-testid': 'layers' }],
    ],
  },
  'closest-center': { call: detect(closestCenter), inputs: collisionInputs },
  'closest-corners': { call: detect(closestCorners), inputs: collisionInputs },
  'pointer-within': { call: detect(pointerWithin), inputs: collisionInputs },
  'rect-intersection': { call: detect(rectIntersection), inputs: [...collisionInputs, ...halves] },
  'vertical-list': { call: sort(verticalListSortingStrategy), inputs: sortInputs(false) },
  'horizontal-list': { call: sort(horizontalListSortingStrategy), inputs: sortInputs(true) },
  'keyboard-step': { call: step, inputs: [...steps, ...unevenSteps()] },
  'keyboard-scroll': { call: follow, inputs: follows() },
  'edge-scroll': { call: edge, inputs: edges() },
  'transform-text': {
    call: (x: number, y: number, scaleX: number, scaleY: number) => CSS.Transform.toString({ x, y, scaleX, scaleY }),
    inputs: [[0, 0, 1, 1], [1.5, -1.5, 1, 1], [-0.4, 0.5, 1, 1], [120, -33.6, 1, 1], [-2.5, 2.5, 1, 1], [3.2, 40, 0.75, 1], [0, -8.5, 1, 58.5 / 77]],
  },
};
