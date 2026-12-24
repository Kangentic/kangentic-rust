// What `@dnd-kit` answers for made-up lists, and what `lucide-react` draws. src/drag and src/icon have to
// answer the same.
import { closestCenter, closestCorners, pointerWithin, rectIntersection } from '@dnd-kit/core';
import type { ClientRect, CollisionDetection } from '@dnd-kit/core';
import { horizontalListSortingStrategy, sortableKeyboardCoordinates, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { Layers, LoaderCircle, Pin, TriangleAlert } from 'lucide-react';
import type { LucideProps } from 'lucide-react';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

interface Box { left: number; top: number; width: number; height: number }
interface Target { id: string; rect: Box; list: string; index: number }
interface Step { key: string; active: string; over: string | null; dragged: Box; targets: Target[] }

// The library reads classes off `window`. None of these made-up elements is one of them.
Object.assign(globalThis, { window: { Document: class {}, HTMLElement: class {}, SVGElement: class {} } });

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

const step = ({ key, active, over, dragged, targets }: Step) => {
  const containers = new Map(targets.map((target) => [target.id, {
    id: target.id,
    node: { current: {} },
    data: { current: { sortable: { containerId: target.list, index: target.index, items: [] } } },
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
        scrollableAncestors: [],
      },
    } as unknown as Parameters<typeof sortableKeyboardCoordinates>[1],
  );
  return answer ?? null;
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
    ],
  },
  'closest-center': { call: detect(closestCenter), inputs: collisionInputs },
  'closest-corners': { call: detect(closestCorners), inputs: collisionInputs },
  'pointer-within': { call: detect(pointerWithin), inputs: collisionInputs },
  'rect-intersection': { call: detect(rectIntersection), inputs: collisionInputs },
  'vertical-list': { call: sort(verticalListSortingStrategy), inputs: sortInputs(false) },
  'horizontal-list': { call: sort(horizontalListSortingStrategy), inputs: sortInputs(true) },
  'keyboard-step': { call: step, inputs: steps },
  'transform-text': {
    call: (x: number, y: number) => CSS.Transform.toString({ x, y, scaleX: 1, scaleY: 1 }),
    inputs: [[0, 0], [1.5, -1.5], [-0.4, 0.5], [120, -33.6], [-2.5, 2.5]],
  },
};
