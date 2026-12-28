// What Recharts works out for the charts. `fixtures/drawn/charts.json` has what a browser draws of it.
import { createElement, type ComponentType } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { defaultAreaProps } from '../../../../../../../node_modules/recharts/es6/cartesian/Area.js';
import { AreaRevealShape } from '../../../../../../../node_modules/recharts/es6/cartesian/AreaRevealShape.js';
import { defaultBarProps } from '../../../../../../../node_modules/recharts/es6/cartesian/Bar.js';
import { getTicks } from '../../../../../../../node_modules/recharts/es6/cartesian/getTicks.js';
import { animationControllerImpl } from '../../../../../../../node_modules/recharts/es6/animation/AnimationControllerImpl.js';
import { JavascriptAnimation } from '../../../../../../../node_modules/recharts/es6/animation/AnimationHandle.js';
import { configBezier } from '../../../../../../../node_modules/recharts/es6/animation/easing.js';
import { matchAnimationItems, matchByDataKey } from '../../../../../../../node_modules/recharts/es6/animation/matchBy.js';
import { computePieSectors, defaultPieProps } from '../../../../../../../node_modules/recharts/es6/polar/Pie.js';
import { getPath } from '../../../../../../../node_modules/recharts/es6/shape/Curve.js';
import { Rectangle } from '../../../../../../../node_modules/recharts/es6/shape/Rectangle.js';
import { Sector } from '../../../../../../../node_modules/recharts/es6/shape/Sector.js';
import { combineTooltipInteractionState } from '../../../../../../../node_modules/recharts/es6/state/selectors/combiners/combineTooltipInteractionState.js';
import { mouseLeaveItem, setActiveClickItemIndex, setActiveMouseOverItemIndex, setKeyboardInteraction, tooltipReducer } from '../../../../../../../node_modules/recharts/es6/state/tooltipSlice.js';
import { Global } from '../../../../../../../node_modules/recharts/es6/util/Global.js';
import { getNiceTickValues, getTickValuesFixedDomain } from '../../../../../../../node_modules/recharts/es6/util/scale/getNiceTickValues.js';
import { getTooltipTranslateXY } from '../../../../../../../node_modules/recharts/es6/util/tooltip/translate.js';

/** Numbers from 0 to 1 that look random and are the same on every run. */
function randoms(seed: number): () => number {
  let state = seed;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

const list = <Item>(count: number, make: (index: number) => Item): Item[] => Array.from({ length: count }, (_, index) => make(index));

const next = randoms(42);

const heights: number[] = [
  0, 1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 19, 20, 21, 39, 40, 41, 99, 100, 101, 399, 400, 401, 1000, 4_000, 4_001, 12_345, 1_500_000, 9_300_000, 123_456_789,
  0.1, 0.2, 0.3, 0.30000000000000004, 0.004, 0.04, 0.05, 0.4, 0.41, 0.8, 0.95, 1.2, 1.25, 2.4, 3.3, 3.9999999999999996, 0.1 + 0.7, 1e-7, 3.2e-9, 5e12, 1.7976e15,
  ...list(60, (index) => next() * 10 ** ((index % 12) - 3)),
];

const HOUR = 3_600_000;
const START = 1_780_272_000_000;
const ranges: [number, number][] = [
  [0, 1], [0.94, 0.96], [0.6, 1], [0.94, 1], [0.2, 0.61], [0.1, 0.3], [0, 0.01], [0.99, 1], [0.123456789, 0.987654321], [0.5, 0.5], [0, 0],
  [0.8566666666666667, 0.9433333333333334], [0.30000000000000004, 0.7], [START, START], [START, START + HOUR], [START, START + 11 * HOUR], [START, START + 23 * HOUR],
  [START, START + 29 * 24 * HOUR], [START + 1, START + 300_001], [START, START + 364 * 24 * HOUR], [START, START + 3],
  ...list(30, (): [number, number] => { const low = next(); return [low, low + (1 - low) * next()]; }),
  ...list(20, (): [number, number] => { const low = START + Math.floor(next() * 1e10); return [low, low + Math.floor(next() * 1e10) + 1]; }),
];

type Interval = 'preserveEnd' | 'preserveStartEnd';

/** The labels that show, for ticks at these places with labels of these sizes. */
function labelsThatFit(places: number[], sizes: number[], length: number, gap: number, interval: Interval, isUpright: boolean) {
  const span = { style: {}, textContent: '', getBoundingClientRect: () => ({ width: sizes[Number(span.textContent)], height: sizes[Number(span.textContent)] }) };
  const page = globalThis as { document?: unknown };
  const { document } = page;
  page.document = { getElementById: () => span };
  Global.isSsr = false;
  try {
    const shown = getTicks({
      // A size is kept for its text, so every call has texts of its own.
      tick: true, ticks: places.map((coordinate, index) => ({ coordinate, value: index, index })), interval, minTickGap: gap, unit: undefined, angle: 0,
      orientation: isUpright ? 'left' : 'bottom', tickFormatter: (value: number) => String(value).padStart(3 + (run % 300), '0'),
      viewBox: isUpright ? { x: 0, y: 0, width: 0, height: length } : { x: 0, y: 0, width: length, height: 0 },
    } as never, `${run += 1}px`, undefined);
    return shown.map((tick: { index: number; tickCoord: number }) => [tick.index, tick.tickCoord]);
  } finally {
    Global.isSsr = true;
    page.document = document;
  }
}
let run = 0;

function tickCases(): [number[], number[], number, number, Interval, boolean][] {
  return list(80, (index) => {
    const count = [0, 1, 2, 3, 5, 5, 7, 24, 30, 90][index % 10];
    const length = 60 + Math.floor(next() * 600);
    const isUpright = index % 4 === 3;
    const places = list(count, (position) => (count === 1 ? length / 2 : 20 + ((length - 28) * position) / (count - 1)));
    const wide = 5 + next() * 60;
    return [
      isUpright ? places.reverse() : places, list(count, () => (isUpright ? 16.5 : wide * (0.6 + next()))), length,
      [5, 24, 48][index % 3], index % 2 === 0 ? 'preserveEnd' : 'preserveStartEnd', isUpright,
    ];
  });
}

interface Bar { bucket: number; x: number; y: number; width: number; height: number; ground: number }

function barMotion(before: Bar[] | null, after: Bar[], progress: number) {
  const item = ({ bucket, ground, ...area }: Bar) => ({ ...area, stackedBarStart: ground, payload: { x: bucket } });
  const matched = matchAnimationItems(before?.map(item) as never, after.map(item) as never, matchByDataKey('x') as never);
  return (defaultBarProps.animationInterpolateFn as never as (items: unknown, progress: number, layout: string) => Record<string, number>[])(matched, progress, 'horizontal')
    .map(({ x, y, width, height }) => [x, y, width, height]);
}

function lineMotion(before: number[][] | null, after: number[][], progress: number) {
  const item = ([bucket, x, y]: number[]) => ({ x, y, payload: { x: bucket } });
  const matched = matchAnimationItems(before?.map(item) as never, after.map(item) as never, matchByDataKey('x') as never);
  return (defaultAreaProps.animationInterpolateFn as never as (items: unknown, progress: number) => Record<string, number>[])(matched, progress)
    .map(({ x, y }) => [x, y]);
}

/** The sectors of these slices. A slice is its id and its value. */
function sectors(slices: [string, number][]) {
  const pieSettings = {
    startAngle: 0, endAngle: 360, minAngle: 0, paddingAngle: 1, dataKey: 'value', nameKey: 'label', cx: '50%', cy: '50%', innerRadius: '68%', outerRadius: '94%',
  };
  return computePieSectors({
    pieSettings: pieSettings as never, displayedData: slices.map(([id, value]) => ({ id, value, label: id })) as never, cells: [],
    offset: { left: 0, top: 0, width: 140, height: 120, right: 0, bottom: 0, brushBottom: 0 } as never,
  }) ?? [];
}

const angles = (sector: { startAngle: number; endAngle: number }) => [sector.startAngle, sector.endAngle];

function pieMotion(before: [string, number][] | null, after: [string, number][], progress: number) {
  const matched = matchAnimationItems(before && sectors(before) as never, sectors(after) as never, matchByDataKey('id') as never);
  return (defaultPieProps.animationInterpolateFn as never as (items: unknown, progress: number) => { startAngle: number; endAngle: number }[])(matched, progress).map(angles);
}

const bar = (bucket: number, height: number, ground = 150): Bar => ({ bucket, x: bucket * 14.3, y: ground - height, width: 11, height, ground });
const progresses = [0, 0.0001, 0.25, 0.3333333333333333, 0.7, 0.99, 1];
const over = <Input>(pairs: [Input | null, Input][]): [Input | null, Input, number][] => pairs.flatMap(([before, after]) => progresses.map((progress): [Input | null, Input, number] => [before, after, progress]));

type Slices = [string, number][];
const slices: Slices[] = [
  [['a', 40], ['b', 25], ['c', 20], ['d', 10], ['e', 5]], [['a', 1]], [['a', 0], ['b', 5], ['c', 0], ['d', 7]], [['a', 0], ['b', 0]], [],
  [['a', 0.1], ['b', 0.2], ['c', 1e-9]], [['a', 3], ['b', 0], ['c', 0]], [['b', 9], ['a', 2]],
];

const point = (x: number, y: number) => ({ x, y });
const lines = [
  [], [point(3, 4)], [point(0, 1), point(10.12345, 7.98765)], [point(0, 0), point(1, 1), point(2, 0)], [point(0, 5), point(0, 5), point(4, 9), point(8, 9)],
  [point(0, 5), point(0, 9), point(4, 1), point(4, 3), point(9, 3)], [point(1, 1), point(1, 1)], [point(1, 1), point(1, 1), point(1, 1)],
  [point(0, 10), point(5, 10), point(9, 10), point(20, 2)], list(24, (index) => point(52 + index * 14.7826, 6 + next() * 144)),
  list(40, (index) => point(index * 3.1, next() < 0.4 ? 28 : next() * 28)),
  [point(0, 1), point(0, 2), point(0, 5), point(4, 9)], [point(3, 9), point(3, 4), point(3, 1)],
];

/** The outline a shape draws, or null when it draws nothing. */
const outline = (shape: ComponentType<object>, props: object) => / d="([^"]*)"/.exec(renderToStaticMarkup(createElement(shape, props)))?.[1] ?? null;

/** The last digits of a sine are not the same everywhere. */
const digits12 = (value: number) => Number(value.toPrecision(12));

type Kind = 'bar' | 'area' | 'pie';
const BEGIN: Record<Kind, number> = { bar: defaultBarProps.animationBegin, area: defaultAreaProps.animationBegin, pie: defaultPieProps.animationBegin };

/** How far a chart is on its way after each frame of the page, at these times. */
function motionTimes(kind: Kind, times: number[]): number[] {
  let now = times[0];
  let progress = 0;
  let waiting: { call: (now: number) => void; since: number; delay: number } | undefined;
  // `RequestAnimationFrameTimeoutController`, with the frames of this list.
  const frames = {
    setTimeout(call: (now: number) => void, delay: number) {
      waiting = { call, since: now, delay };
      return () => { waiting = undefined; };
    },
  };
  const animation = new JavascriptAnimation({
    animationId: 'one', easing: configBezier('ease-out'), animationDuration: 250, animationBegin: BEGIN[kind], from: 0, to: 1,
  } as never);
  animationControllerImpl(frames as never, animation as never, ((drawn: number) => { progress = drawn; }) as never);
  return times.map((time) => {
    now = time;
    const due = waiting;
    if (due && now - due.since >= due.delay) {
      waiting = undefined;
      due.call(now);
    }
    return digits12(progress);
  });
}

type Play = ['key' | 'enter' | 'click', number] | ['leave'];

/** Which slice shows its tooltip after each of these, and where the tooltip stands. */
function slicePointing(plays: Play[]) {
  let state = tooltipReducer(undefined, { type: 'start' });
  return plays.map(([name, index]) => {
    const slice = { activeIndex: String(index), activeDataKey: 'value', activeGraphicalItemId: 'pie', activeCoordinate: { x: Number(index) * 10, y: 5 } };
    const actions = {
      key: () => setKeyboardInteraction({ active: true, activeIndex: slice.activeIndex, activeCoordinate: slice.activeCoordinate } as never),
      enter: () => setActiveMouseOverItemIndex(slice as never), click: () => setActiveClickItemIndex(slice as never), leave: () => mouseLeaveItem(),
    };
    state = tooltipReducer(state, actions[name]());
    const shown = combineTooltipInteractionState(state, 'item', 'hover', undefined);
    return [shown.active ? Number(shown.index) : null, shown.coordinate?.x ?? null];
  });
}

/** The left edge, the width and the height of the part of a new line that shows. */
function uncovered(places: number[][], ground: number, strokeWidth: number, progress: number) {
  const points = places.map(([x, y]) => ({ x, y }));
  const drawn = renderToStaticMarkup(createElement(AreaRevealShape as never as ComponentType<object>, {
    points, baseLine: ground, strokeWidth, stroke: '#000', animationElapsedTime: progress, isAnimating: true, isEntrance: true,
  }));
  const rect = /<rect ([^>]*)>/.exec(drawn)?.[1];
  return rect === undefined ? null : ['x', 'width', 'height'].map((name) => Number(new RegExp(`(?:^| )${name}="([^"]*)"`).exec(rect)?.[1]));
}

export const charts = {
  'chart-motion-times': {
    call: motionTimes,
    inputs: ([
      list(48, (index) => 1000 + index * 16), [5, 21, 146, 271], [0, 0, 100, 250], [0, 100, 399, 400, 500, 649, 650, 700], [0, 1000, 1001, 1250, 1300],
    ] as number[][]).flatMap((times): [Kind, number[]][] => [['bar', times], ['area', times], ['pie', times]]),
  },
  'chart-slice-pointing': {
    call: slicePointing,
    inputs: ([
      [['enter', 1], ['leave']], [['key', 0], ['enter', 1], ['leave']], [['enter', 1], ['key', 0], ['leave']], [['enter', 1], ['key', 0], ['click', 1], ['leave']],
      [['key', 2], ['click', 1]], [['click', 1], ['key', 0], ['enter', 2], ['click', 2], ['leave'], ['key', 1]],
    ] as Play[][]).map((plays): [Play[]] => [plays]),
  },
  'chart-uncovered': {
    call: uncovered,
    inputs: ([[[0, 4], [30, 12.7], [60, 2]], [[52, 150], [400, 6]], [[3, 40]], []] as number[][][]).flatMap((places) => [2, 1.5].flatMap((width) =>
      [[28, 0], [28, 0.4], [28.6, 0.9], [150, 0.25]].map(([ground, progress]): [number[][], number, number, number] => [places, ground, width, progress]))),
  },
  'chart-ease-out': { call: (time: number) => digits12((configBezier('ease-out') as (time: number) => number)(time)), inputs: [...list(101, (index) => index / 100), 1e-5, 4e-5, 5e-5, 1e-4, 1.3].map((time): [number] => [time]) },
  'chart-nice-ticks': {
    call: (highest: number, isWhole: boolean) => getNiceTickValues([0, highest], 5, !isWhole),
    inputs: heights.flatMap((height): [number, boolean][] => [[height, true], [height, false]]),
  },
  'chart-fixed-ticks': { call: (lowest: number, highest: number) => getTickValuesFixedDomain([lowest, highest], 5, true), inputs: ranges },
  'chart-labels': { call: labelsThatFit, inputs: tickCases() },
  'chart-bar-motion': {
    call: barMotion,
    inputs: over<Bar[]>([
      [null, [bar(1, 30), bar(2, 50.5)]], [[bar(1, 30), bar(2, 50.5)], [bar(1, 80), bar(2, 5)]], [[bar(1, 30), bar(2, 50), bar(3, 9)], [bar(3, 20), bar(4, 7.77777)]],
      [[bar(1, 30)], []], [[], [bar(1, 30)]], [[bar(1, 30, 90), bar(1, 10, 50)], [bar(1, 44, 80), bar(5, 3)]],
    ]),
  },
  'chart-line-motion': {
    call: lineMotion,
    inputs: over<number[][]>([
      [null, [[1, 10, 20], [2, 20.5, 40]]], [[[1, 10, 20], [2, 20, 40]], [[1, 12.34567, 90], [2, 25, 3]]], [[[1, 10, 20], [2, 20, 40]], [[2, 10, 40], [3, 20, 60]]], [[], [[1, 10, 20]]],
    ]),
  },
  'chart-pie-sectors': { call: (values: Slices) => sectors(values).map((sector) => [...angles(sector as never), sector.paddingAngle, digits12(sector.tooltipPosition.x), digits12(sector.tooltipPosition.y)]), inputs: slices.map((values): [Slices] => [values]) },
  'chart-pie-motion': { call: pieMotion, inputs: over<Slices>([[null, slices[0]], [slices[0], slices[2]], [slices[2], slices[0]], [slices[0], slices[7]], [slices[1], slices[6]], [null, slices[3]], [slices[3], slices[1]]]) },
  'chart-bar-path': {
    call: (x: number, y: number, width: number, height: number, isRound: boolean) => outline(Rectangle as never, { x, y, width, height, radius: isRound ? [4, 4, 0, 0] : 0 }),
    inputs: [[54.9, 75.966, 18, 114.034], [10, 20, 6, 50], [10, 20, 28, 3], [10.123456, 20.98765, 28.33333, 0.5], [1, 2, 3, 0.00001], [0, 0, 8, 4], [5, 5, 0.4, 90], [5, 40, 18, 0], [5, 40, 0, 30]]
      .flatMap((area): [number, number, number, number, boolean][] => [true, false].map((isRound) => [area[0], area[1], area[2], area[3], isRound])),
  },
  'chart-sector-path': {
    call: (startAngle: number, endAngle: number) => outline(Sector as never, { cx: 70, cy: 70, innerRadius: 47.6, outerRadius: 65.8, startAngle, endAngle }),
    inputs: ([[0, 90], [1, 180], [10, 190], [10, 190.5], [0, 360], [12.3456, 13], [200, 359], [0, 359.9995]] as [number, number][]),
  },
  'chart-line-path': { call: (points: { x: number; y: number }[]) => getPath({ type: 'monotone', points, layout: 'horizontal' }), inputs: lines.map((points): [{ x: number; y: number }[]] => [points]) },
  'chart-area-path': { call: (points: { x: number; y: number }[], baseLine: number) => getPath({ type: 'monotone', points, baseLine, layout: 'horizontal' }), inputs: lines.map((points): [{ x: number; y: number }[], number] => [points, 28.5]) },
  'chart-tip-place': {
    call: (at: number, size: number, start: number, length: number) => getTooltipTranslateXY({
      allowEscapeViewBox: { x: false, y: false }, coordinate: { x: at, y: 0 }, key: 'x', offset: 10, position: undefined, reverseDirection: { x: false, y: false },
      tooltipDimension: size, viewBox: { x: start, y: 0, width: length, height: 0 }, viewBoxDimension: length,
    }),
    inputs: [[100, 50, 52, 340], [390, 50, 52, 340], [332, 50, 52, 340], [332.5, 50, 52, 340], [60, 330, 52, 340], [60, 340, 52, 340], [60, 341, 52, 340], [380, 341, 52, 340], [70, 100, 0, 140], [130, 100, 0, 140]] as [number, number, number, number][],
  },
};
