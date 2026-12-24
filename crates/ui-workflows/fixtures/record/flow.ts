// The arithmetic of the canvas library, asked of the library itself.
import { Position, calcAutoPan, getBezierPath, getOverlappingArea, getViewportForBounds, pointToRendererPoint, rendererPointToPoint } from '@xyflow/system';
import type { Rect, Transform, XYPosition } from '@xyflow/system';
import { interpolateZoom } from 'd3-interpolate';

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

const sides = [Position.Left, Position.Right];
const ends = [[at(0, 0), at(96, 0)], [at(256, 49), at(704, 210.5)], [at(300, 10), at(-20.25, 5)], [at(5, 5), at(5, 5)]];

export const flow = {
  'flow-fit': {
    call: (box: Rect, size: Size, maxZoom: number) => getViewportForBounds(box, size.width, size.height, 0.5, maxZoom, '6.5%'),
    inputs: bounds.flatMap((box) => sizes.flatMap((size) => [1, 2].map((maxZoom) => [box, size, maxZoom]))),
  },
  'flow-auto-pan': {
    call: (point: XYPosition, size: Size) => { const [x, y] = calcAutoPan(point, size); return { x, y }; },
    inputs: points.flatMap((point) => sizes.map((size) => [point, size])),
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
  'flow-glide': { call: glide, inputs: views.flatMap((from) => views.flatMap((to) => sizes.map((size) => [from, to, size]))) },
};
