// What the canvas library answers, asked of the library itself. Whole gestures are in gestures.ts.
import { PanOnScrollMode, Position, calcAutoPan, getBezierPath, getHandlePosition, getNodesBounds, getNodesInside, getOverlappingArea, getViewportForBounds, oppositePosition, pointToRendererPoint, rendererPointToPoint } from '@xyflow/system';
import type { HandleType, InternalNodeBase, Rect, Transform, XYPosition } from '@xyflow/system';
import { interpolateZoom } from 'd3-interpolate';
import { select } from 'd3-selection';
import { zoom, zoomIdentity } from 'd3-zoom';
import { createPanOnScrollHandler } from '../../../../node_modules/@xyflow/system/src/xypanzoom/eventhandler';
import { getD3Transition } from '../../../../node_modules/@xyflow/system/src/xypanzoom/utils';
import { getClosestHandle } from '../../../../node_modules/@xyflow/system/src/xyhandle/utils';
import gestures from './gestures';

interface View { x: number; y: number; zoom: number }
interface Size { width: number; height: number }

const rect = (x: number, y: number, width: number, height: number): Rect => ({ x, y, width, height });
const at = (x: number, y: number): XYPosition => ({ x, y });
const view = (x: number, y: number, zoom: number): View => ({ x, y, zoom });
const transformOf = ({ x, y, zoom }: View): Transform => [x, y, zoom];

const sizes: Size[] = [{ width: 1280, height: 720 }, { width: 501.5, height: 333 }, { width: 60, height: 1000 }];
const bounds = [rect(0, 0, 256, 150), rect(-300, 40.5, 4000, 900), rect(12, -7, 900, 640.25), rect(0, 0, 608, 5000), rect(1e4, 1e4, 1100, 600)];
const views = [view(0, 0, 1), view(-120.5, 33, 0.5), view(640, -200, 1.37), view(17, 17, 2)];
const points = [at(0, 0), at(39, 41), at(-300, 4000), at(1239.5, 700), at(20, 360), at(1241, 681)];

/** The last digits of `exp` and `log` differ between the browser's library and Rust's. */
const rounded = (value: number) => Math.round(value * 1e6);

/** What d3-zoom makes of the interpolator while a transition runs. */
const glide = (from: View, to: View, { width, height }: Size) => {
  const middle = [width / 2, height / 2];
  const length = Math.max(width, height);
  const seen = ({ x, y, zoom }: View): [number, number, number] => [(middle[0] - x) / zoom, (middle[1] - y) / zoom, length / zoom];
  const between = interpolateZoom(seen(from), seen(to));
  return [0, 0.1, 0.5, 0.9, 1].map((time) => {
    if (time === 1) return [to.x, to.y, to.zoom].map(rounded);
    const [x, y, wide] = between(time);
    const zoom = length / wide;
    return [middle[0] - x * zoom, middle[1] - y * zoom, zoom].map(rounded);
  });
};

interface Port extends Rect { id: string | null; type: HandleType; position: Position }
interface Card { key: string; rect: Rect; handles: Port[] }

const nodeOf = ({ key, rect: { x, y, width, height }, handles }: Card) => {
  const of = (type: HandleType) => handles.filter((handle) => handle.type === type).map((handle) => ({ ...handle, nodeId: key }));
  const place = { x, y };
  return [key, { id: key, position: place, data: {}, measured: { width, height }, internals: { positionAbsolute: place, z: 0, handleBounds: { source: of('source'), target: of('target') } } }] as unknown as [string, InternalNodeBase];
};

const port = (type: HandleType, x: number, y: number): Port => ({ id: null, type, position: type === 'source' ? Position.Right : Position.Left, x, y, width: 12, height: 12 });
/** A port at each side, where its middle is on the edge of the card. */
const card = (key: string, x: number, y: number): Card => ({ key, rect: rect(x, y, 256, 100), handles: [port('source', 250, 44), port('target', -6, 44)] });
const apart = [card('a', 0, 0), card('b', 352, 0), card('c', 352, 160.5)];
// The way out of one and the way into the next are at the same place.
const touching = [card('a', 0, 0), card('b', 256, 0), card('c', 512, 0)];
// Two ways in at one place, and two ways out.
const stacked = [card('a', 0, 0), card('b', 352, 0), card('c', 352, 0)];
// Its port sticks out further than cards are looked for.
const far: Card[] = [card('a', 0, 0), { key: 'b', rect: rect(800, 0, 256, 100), handles: [port('target', -400, 44)] }];
// Its port is far above it, where the card is looked for just as far.
const high: Card[] = [card('a', 0, 0), { key: 'b', rect: rect(352, 200, 256, 100), handles: [port('target', -6, -200)] }];
const reaches: [XYPosition, Card[]][] = [
  ...[at(352, 50), at(332, 50), at(331.999, 50), at(340, 66), at(340, 66.1), at(352, 130.25), at(256, 50), at(0, 50), at(608, 50), at(150, 50)].map((point): [XYPosition, Card[]] => [point, apart]),
  ...[at(256, 50), at(250, 52), at(512, 50)].flatMap((point) => [touching, [...touching].reverse()].map((cards): [XYPosition, Card[]] => [point, cards])),
  ...[at(352, 50), at(608, 50), at(360, 40)].flatMap((point) => [stacked, [...stacked].reverse()].map((cards): [XYPosition, Card[]] => [point, cards])),
  [at(406, 50), far], [at(531, 50), far], [at(0, 0), []], [at(358, 10), high],
];

interface Turn { deltaX: number; deltaY: number; deltaMode: number; ctrlKey: boolean; shiftKey: boolean }
const turn = (deltaX: number, deltaY: number, more: Partial<Turn> = {}): Turn => ({ deltaX, deltaY, deltaMode: 0, ctrlKey: false, shiftKey: false, ...more });

/** What the wheel makes of the canvas, by the library's own handler and d3's zoom. */
const wheeled = (wheel: Turn, seen: View, { x, y }: XYPosition, isMac: boolean) => {
  const known = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent: isMac ? 'Macintosh' : 'Windows' } });
  try {
    const pane = { __zoom: zoomIdentity.translate(seen.x, seen.y).scale(seen.zoom), clientLeft: 0, clientTop: 0, getBoundingClientRect: () => ({ left: 0, top: 0 }) };
    const zoomPanValues = { isPanScrolling: false, panScrollTimeout: undefined };
    const turns = createPanOnScrollHandler({
      zoomPanValues: zoomPanValues as never, noWheelClassName: '', d3Selection: select(pane as never) as never, panOnScrollMode: PanOnScrollMode.Free, panOnScrollSpeed: 0.5, zoomOnPinch: true,
      d3Zoom: zoom().scaleExtent([0.5, 2]).extent([[0, 0], [1280, 720]]) as never,
    });
    turns({ ...wheel, clientX: x, clientY: y, currentTarget: pane, target: pane, type: 'wheel', preventDefault: () => {}, stopImmediatePropagation: () => {} } as never);
    clearTimeout(zoomPanValues.panScrollTimeout);
    const { x: left, y: top, k } = pane.__zoom;
    return [left, top, k].map(rounded);
  } finally {
    if (known) Object.defineProperty(globalThis, 'navigator', known);
  }
};

/** The ease the library gives a move that names none. */
const eased = (time: number) => {
  let ease = (now: number) => now;
  const moving = { duration: () => moving, ease: (given: typeof ease) => { ease = given; return moving; }, on: () => moving };
  getD3Transition({ transition: () => moving } as never, 200);
  return ease(time);
};

const sides = [Position.Left, Position.Right];
const ends = [[at(0, 0), at(96, 0)], [at(256, 49), at(704, 210.5)], [at(300, 10), at(-20.25, 5)], [at(5, 5), at(5, 5)]];

export default {
  ...gestures,
  'flow-opposite': { call: (side: Position) => oppositePosition[side], inputs: sides.map((side) => [side]) },
  'flow-bounds': {
    call: (boxes: Rect[]) => getNodesBounds(boxes.map((box, index) => ({ id: String(index), position: at(box.x, box.y), data: {}, measured: { width: box.width, height: box.height } }))),
    inputs: [[bounds[0]], bounds, [...bounds].reverse(), [rect(-5, 7, 0, 0), rect(3, -2.5, 1, 1)]].map((boxes) => [boxes]),
  },
  'flow-fit': {
    call: (box: Rect, size: Size, maxZoom: number) => getViewportForBounds(box, size.width, size.height, 0.5, maxZoom, '6.5%'),
    inputs: bounds.flatMap((box) => sizes.flatMap((size) => [1, 2].map((maxZoom) => [box, size, maxZoom]))),
  },
  'flow-auto-pan': {
    call: (point: XYPosition, size: Size) => { const [x, y] = calcAutoPan(point, size); return { x, y }; },
    inputs: [
      ...points.flatMap((point) => sizes.map((size) => [point, size])),
      // Where the edge begins, and a little beyond it.
      ...[at(960, 560), at(960.5, 560.5), at(40, 40), at(39.5, 39.5)].map((point) => [point, { width: 1000, height: 600 }]),
    ],
  },
  'flow-points': {
    call: (point: XYPosition, seen: View) => ({ canvas: pointToRendererPoint(point, transformOf(seen)), screen: rendererPointToPoint(point, transformOf(seen)) }),
    inputs: points.flatMap((point) => views.map((seen) => [point, seen])),
  },
  'flow-overlap': { call: getOverlappingArea, inputs: bounds.flatMap((one) => bounds.map((other) => [one, other])) },
  'flow-bezier': {
    call: (source: XYPosition, sourcePosition: Position, target: XYPosition, targetPosition: Position) => (
      getBezierPath({ sourceX: source.x, sourceY: source.y, sourcePosition, targetX: target.x, targetY: target.y, targetPosition })[0]),
    inputs: ends.flatMap(([source, target]) => sides.flatMap((one) => sides.map((other) => [source, one, target, other]))),
  },
  // Where a line meets a port of a card.
  'flow-line-end': {
    call: (handle: Port, place: XYPosition) => getHandlePosition({ internals: { positionAbsolute: place } } as InternalNodeBase, { ...handle, nodeId: 'a' }, handle.position),
    inputs: [port('source', 250, 44), port('target', -6, 44), { ...port('target', 3.5, 10), width: 7, height: 9 }].flatMap((handle) => [at(0, 0), at(17.5, -30.25)].map((place) => [handle, place])),
  },
  // A link starts at the way out of the first card.
  'flow-closest-port': {
    call: (point: XYPosition, cards: Card[]) => {
      const found = getClosestHandle(point, 20, new Map(cards.map(nodeOf)), { nodeId: 'a', type: 'source', id: null });
      return found && { card: found.nodeId, type: found.type };
    },
    inputs: reaches,
  },
  'flow-wheel': {
    call: wheeled,
    inputs: [
      turn(0, 100), turn(30, -12.5), turn(0, 3, { deltaMode: 1 }), turn(2, 1, { deltaMode: 2 }), turn(7, 100, { shiftKey: true }), turn(7, -3, { shiftKey: true, deltaMode: 1 }),
      turn(0, 20, { ctrlKey: true }), turn(9, -20, { ctrlKey: true, shiftKey: true }), turn(0, 3, { ctrlKey: true, deltaMode: 1 }), turn(0, -1, { ctrlKey: true, deltaMode: 2 }), turn(0, 1e4, { ctrlKey: true }), turn(0, -1e4, { ctrlKey: true }),
    ].flatMap((wheel) => views.flatMap((seen) => [false, true].map((isMac): [Turn, View, XYPosition, boolean] => [wheel, seen, at(333.5, 120), isMac]))),
  },
  'flow-ease': { call: eased, inputs: [0, 0.05, 0.1, 1 / 3, 0.5, 0.500001, 0.75, 0.9, 1].map((time) => [time]) },
  'flow-in-view': {
    call: (box: Rect, seen: View, { width, height }: Size) => getNodesInside(new Map([nodeOf({ key: 'a', rect: box, handles: [] })]), rect(0, 0, width, height), transformOf(seen), true).length > 0,
    inputs: [rect(0, 0, 256, 100), rect(-256, 0, 256, 100), rect(-255.5, -99.5, 256, 100), rect(1280, 0, 256, 100), rect(1279.5, 719.5, 256, 100), rect(2801, 40, 256, 100), rect(-3000, -3000, 9000, 9000)].flatMap((box) => (
      views.flatMap((seen) => sizes.map((size): [Rect, View, Size] => [box, seen, size])))),
  },
  'flow-glide': { call: glide, inputs: [
    ...views.flatMap((from) => views.flatMap((to) => sizes.map((size) => [from, to, size]))),
    // The middle stays where it is, or goes so little that it counts as staying.
    [view(0, 0, 1), view(-640, -360, 2), sizes[0]], [view(-640, -360, 2), view(0, 0, 1), sizes[0]], [view(0, 0, 1), view(6e-7, 6e-7, 1), sizes[0]],
  ] },
};
