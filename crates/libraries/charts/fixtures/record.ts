// What Recharts works out for a chart. tests/recorded.rs asks the port the same.
import { createElement, type ComponentType } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { defaultAreaProps } from '../../../../node_modules/recharts/es6/cartesian/Area.js';
import { defaultBarProps } from '../../../../node_modules/recharts/es6/cartesian/Bar.js';
import { getTicks } from '../../../../node_modules/recharts/es6/cartesian/getTicks.js';
import { animationControllerImpl } from '../../../../node_modules/recharts/es6/animation/AnimationControllerImpl.js';
import { JavascriptAnimation } from '../../../../node_modules/recharts/es6/animation/AnimationHandle.js';
import { configBezier } from '../../../../node_modules/recharts/es6/animation/easing.js';
import { matchAnimationItems, matchByDataKey } from '../../../../node_modules/recharts/es6/animation/matchBy.js';
import { computePieSectors, defaultPieProps } from '../../../../node_modules/recharts/es6/polar/Pie.js';
import { getPath } from '../../../../node_modules/recharts/es6/shape/Curve.js';
import { Rectangle } from '../../../../node_modules/recharts/es6/shape/Rectangle.js';
import { Sector } from '../../../../node_modules/recharts/es6/shape/Sector.js';
import { combineTooltipInteractionState } from '../../../../node_modules/recharts/es6/state/selectors/combiners/combineTooltipInteractionState.js';
import { mouseLeaveItem, setActiveClickItemIndex, setActiveMouseOverItemIndex, setKeyboardInteraction, tooltipReducer } from '../../../../node_modules/recharts/es6/state/tooltipSlice.js';
import { addXAxis, addYAxis } from '../../../../node_modules/recharts/es6/state/cartesianAxisSlice.js';
import { setChartData } from '../../../../node_modules/recharts/es6/state/chartDataSlice.js';
import { addCartesianGraphicalItem } from '../../../../node_modules/recharts/es6/state/graphicalItemsSlice.js';
import { setChartSize, setLayout, setMargin } from '../../../../node_modules/recharts/es6/state/layoutSlice.js';
import { updateOptions } from '../../../../node_modules/recharts/es6/state/rootPropsSlice.js';
import { selectArea } from '../../../../node_modules/recharts/es6/state/selectors/areaSelectors.js';
import { implicitXAxis, implicitYAxis, selectTicksOfAxis } from '../../../../node_modules/recharts/es6/state/selectors/axisSelectors.js';
import { selectBarRectangles } from '../../../../node_modules/recharts/es6/state/selectors/barSelectors.js';
import { selectActivePropsFromChartPointer } from '../../../../node_modules/recharts/es6/state/selectors/selectActivePropsFromChartPointer.js';
import { createRechartsStore } from '../../../../node_modules/recharts/es6/state/store.js';
import { getRelativeCoordinate } from '../../../../node_modules/recharts/es6/util/getRelativeCoordinate.js';
import { Global } from '../../../../node_modules/recharts/es6/util/Global.js';
import { getNiceTickValues, getTickValuesFixedDomain } from '../../../../node_modules/recharts/es6/util/scale/getNiceTickValues.js';
import { getTooltipTranslate, getTooltipTranslateXY } from '../../../../node_modules/recharts/es6/util/tooltip/translate.js';
import { getElementSize } from '../../../../node_modules/recharts/es6/util/useElementSize.js';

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
/** Input of its own for what came later, so that the older recordings stay as they are. PORT_SAMPLES makes a long run of it. */
const later = randoms(7);
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 40);
const between = (low: number, high: number) => low + later() * (high - low);
const whole = (low: number, high: number) => Math.floor(between(low, high + 1));
const oneOf = <Item>(items: Item[]): Item => items[whole(0, items.length - 1)];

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

/** Numbers no chart of the app has: far beyond the digits of an integer, and close to nothing. */
const extremes: number[] = [
  1e17, 1.23456789e18, 1.7e18, 1.8e18, 1e19, 1.2345678901234567e20, 1e21, 7.7e25, 1e40, 1e300, Number.MAX_VALUE, 1e-15, 3e-19, 1e-20, 4e-21, 1e-25, 1e-300,
  ...list(SAMPLES, () => between(1, 10) * 10 ** whole(-30, 30)), ...list(SAMPLES, () => Math.floor(10 ** between(0, 15))), ...list(SAMPLES, () => Math.round(10 ** between(0, 6)) / 100),
];
const wideRanges: [number, number][] = [
  [0, 1e19], [1e19, 1e21], [0, 1e300], [0, Infinity], [-3, 4], [0, 1e-25], [-1e19, 1], [-0.7, -0.2], [0, 30],
  ...list(SAMPLES, (): [number, number] => { const low = between(-1, 1) * 10 ** whole(-6, 14); return [low, low + between(0.01, 9) * 10 ** whole(-6, 14)]; }),
];

type Interval = 'preserveEnd' | 'preserveStartEnd';

/** The labels that show, for ticks at these places with labels of these sizes. */
/** The labels that show, and which ones were measured for it. */
function labelsThatFit(places: number[], sizes: number[], length: number, gap: number, interval: Interval, isUpright: boolean) {
  const measured: number[] = [];
  const span = {
    style: {}, textContent: '',
    getBoundingClientRect: () => {
      const index = Number(span.textContent);
      measured.push(index);
      return { width: sizes[index], height: sizes[index] };
    },
  };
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
    return { shown: shown.map((tick: { index: number; tickCoord: number }) => [tick.index, tick.tickCoord]), measured };
  } finally {
    Global.isSsr = true;
    page.document = document;
  }
}
let run = 0;

function tickCases(): [number[], number[], number, number, Interval, boolean][] {
  // One label on the edge of the room that is left, one past it, and labels that all stand in one place.
  const odd = ([[[0, 10, 25, 75, 80, 100], false], [[100, 90, 75, 25, 20, 0], true], [[50, 50, 50], false], [[50, 50, 50], true], [[0, 0], false], [[100, 100], false]] as [number[], boolean][])
    .flatMap(([places, isUpright]) => (['preserveEnd', 'preserveStartEnd'] as Interval[])
      .map((interval): [number[], number[], number, number, Interval, boolean] => [places, places.map(() => 20), 100, 5, interval, isUpright]));
  return odd.concat(list(80, (index) => {
    const count = [0, 1, 2, 3, 5, 5, 7, 24, 30, 90][index % 10];
    const length = 60 + Math.floor(next() * 600);
    const isUpright = index % 4 === 3;
    const places = list(count, (position) => (count === 1 ? length / 2 : 20 + ((length - 28) * position) / (count - 1)));
    const wide = 5 + next() * 60;
    return [
      isUpright ? places.reverse() : places, list(count, () => (isUpright ? 16.5 : wide * (0.6 + next()))), length,
      [5, 24, 48][index % 3], index % 2 === 0 ? 'preserveEnd' : 'preserveStartEnd', isUpright,
    ];
  }));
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

/** A chart in the library's own store, as its parts put themselves in there. */
function chartOf(name: string, size: [number, number], margin: object, rows: object[], axes: { x: object; y: object } | null, items: object[]) {
  const store = createRechartsStore({
    options: { chartName: name, defaultTooltipEventType: 'axis', validateTooltipEventTypes: ['axis'], tooltipPayloadSearcher: () => undefined, eventEmitter: undefined },
  } as never, name);
  store.dispatch(updateOptions({ ...store.getState().rootProps, barCategoryGap: '12%' } as never));
  store.dispatch(setLayout('horizontal'));
  store.dispatch(setMargin(margin as never));
  store.dispatch(setChartSize({ width: size[0], height: size[1] }));
  store.dispatch(setChartData(rows as never));
  if (axes) {
    store.dispatch(addXAxis({ ...implicitXAxis, hide: false, ...axes.x } as never));
    store.dispatch(addYAxis({ ...implicitYAxis, hide: false, width: 52, ...axes.y } as never));
  }
  for (const [index, item] of items.entries()) {
    store.dispatch(addCartesianGraphicalItem({ id: `item-${index}`, xAxisId: 0, yAxisId: 0, zAxisId: 0, data: undefined, hide: false, isPanorama: false, ...item } as never));
  }
  const state = store.getState();
  return {
    state,
    ticks: (axis: 'xAxis' | 'yAxis') => (selectTicksOfAxis(state, axis, 0, false) ?? []).map(({ value, coordinate }: { value: unknown; coordinate: number }) => [value, coordinate]),
    /** The bucket under each point, and where its tooltip belongs. */
    pointed: (points: [number, number][]) => points.map(([relativeX, relativeY]) => {
      const active = selectActivePropsFromChartPointer(state, { relativeX, relativeY } as never);
      return active?.activeIndex == null ? null : [Number(active.activeIndex), active.activeCoordinate?.x, active.activeCoordinate?.y];
    }),
  };
}

const MARGIN = { top: 6, right: 8, bottom: 0, left: 0 };

/** Everything a chart of stacked bars has, for rows of a value of each series. */
function barChart(width: number, height: number, series: number, rows: number[][], points: [number, number][]) {
  const chart = chartOf(
    'BarChart', [width, height], MARGIN, rows.map((amounts, index) => ({ x: index, label: `day ${index}`, amounts })), { x: { dataKey: 'label' }, y: { allowDecimals: false } },
    list(series, (part) => ({ type: 'bar', dataKey: `amounts[${part}]`, stackId: 'stack', barSize: undefined, maxBarSize: 28, minPointSize: 0 })),
  );
  return {
    ticks: chart.ticks('yAxis'), buckets: chart.ticks('xAxis').map(([, at]) => at), pointed: chart.pointed(points),
    // The axes and the margin take 60 by 36. The store has bars for a plot without room too, and `tests/drawn.rs` shows that Recharts draws none.
    bars: width <= 60 || height <= 36 ? [] : list(series, (part) => (selectBarRectangles(chart.state, `item-${part}`, false, undefined) ?? []).filter((bar) => bar != null).map(({ x, y, width: wide, height: high }) => [x, y, wide, high])),
  };
}

/** Everything a chart of one line has, for points of a time and a value. */
function lineChart(width: number, height: number, points: [number, number][], range: [number, number] | null, places: [number, number][]) {
  const chart = chartOf(
    'AreaChart', [width, height], MARGIN, points.map(([x, y]) => ({ x, y })),
    { x: { dataKey: 'x', type: 'number', domain: ['dataMin', 'dataMax'], scale: 'linear' }, y: range ? { domain: range, allowDataOverflow: true } : { allowDecimals: false } },
    [{ type: 'area', dataKey: 'y', stackId: undefined, baseValue: undefined, connectNulls: false }],
  );
  return {
    ticks: chart.ticks('yAxis'), times: chart.ticks('xAxis'), pointed: chart.pointed(places),
    line: (selectArea(chart.state, 'item-0', false)?.points ?? []).map(({ x, y }) => [x, y]),
  };
}

function bareChart(width: number, height: number, points: [number, number][]) {
  const chart = chartOf(
    'AreaChart', [width, height], { top: 2, right: 0, bottom: 0, left: 0 }, points.map(([x, y]) => ({ x, y })), null,
    [{ type: 'area', dataKey: 'y', stackId: undefined, baseValue: undefined, connectNulls: false }],
  );
  return (selectArea(chart.state, 'item-0', false)?.points ?? []).map(({ x, y }) => [x, y]);
}

const amount = (kind: number) => [() => Math.floor(10 ** between(0, 9)), () => Math.round(between(0, 5000)) / 100, () => later(), () => 0][kind]();
const somePlaces = (width: number, height: number) => list(6, (): [number, number] => [whole(0, width), whole(0, height)]);
const someSize = (): [number, number] => [whole(62, 1200), whole(38, 400)];
const someTimes = (count: number, kind: number): [number, number][] => {
  let time = START;
  return list(count, (): [number, number] => { time += whole(1, 5) * HOUR; return [time, amount(kind)]; });
};

/** A pointer at a place of the page, and an element shown there with a size of its own. */
const pointIn = (x: number, y: number, [left, top, width, height]: number[], [offsetWidth, offsetHeight]: number[]) => {
  const { relativeX, relativeY } = getRelativeCoordinate({ clientX: x, clientY: y, currentTarget: { offsetWidth, offsetHeight, getBoundingClientRect: () => ({ left, top, width, height }) } } as never);
  return [relativeX, relativeY];
};

/** How a tooltip of a size looks at a point, in a room. */
function tipLook(coordinate: { x: number; y: number } | null, size: number[] | null, [x, y, width, height]: number[]) {
  const { cssClasses, cssProperties } = getTooltipTranslate({
    allowEscapeViewBox: { x: false, y: false }, coordinate: coordinate ?? undefined, offsetTop: 10, offsetLeft: 10, position: undefined, reverseDirection: { x: false, y: false },
    tooltipBox: size && { width: size[0], height: size[1] }, useTranslate3d: false, viewBox: { x, y, width, height },
  } as never);
  return [cssClasses, (cssProperties as { transform?: string }).transform ?? null];
}

/** The border box of an element with this style. The names are the ones of a style sheet. */
function borderBox(style: Record<string, string>) {
  const page = globalThis as { window?: unknown };
  const { window: before } = page;
  const camel = (name: string) => name.replace(/-(\w)/g, (_, letter: string) => letter.toUpperCase());
  page.window = { getComputedStyle: () => Object.fromEntries(Object.entries(style).map(([name, value]) => [camel(name), value])) };
  try {
    const { width, height } = getElementSize({ getClientRects: () => [1], offsetWidth: -1, offsetHeight: -1 } as never, 'border-box');
    // It takes what it finds with `offsetWidth` where the style has no pixels.
    return width === -1 ? null : [width, height];
  } finally {
    page.window = before;
  }
}
const SIDES = {
  'padding-left': '1.5px', 'padding-right': '2px', 'padding-top': '4px', 'padding-bottom': '8.25px', 'border-left-width': '16px', 'border-right-width': '32px', 'border-top-width': '64px',
  'border-bottom-width': '128px',
};
const styled = (style: object) => ({ width: '100.5px', height: '40px', 'box-sizing': 'content-box', ...SIDES, ...style });

export default {
  'chart-extreme-ticks': {
    call: (highest: number, isWhole: boolean) => getNiceTickValues([0, highest], 5, !isWhole),
    inputs: extremes.flatMap((height): [number, boolean][] => [[height, true], [height, false]]),
  },
  'chart-extreme-ranges': { call: (lowest: string, highest: string) => getTickValuesFixedDomain([Number(lowest), Number(highest)], 5, true).map(String), inputs: wideRanges.map(([low, high]): [string, string] => [String(low), String(high)]) },
  'chart-bar-layout': {
    call: barChart,
    inputs: ([[400, 180, 2, []], [400, 180, 1, [[0], [0]]], [60, 36, 1, [[5]]], [61, 37, 1, [[5]]], [400, 180, 3, [[0, 0, 0], [0, 5, 0], [5, 0, 0]]]] as [number, number, number, number[][]][]).concat(
      list(SAMPLES, (index): [number, number, number, number[][]] => {
        const series = whole(1, 5);
        return [...someSize(), series, list(oneOf([1, 2, 7, 24, 31, 90]), () => list(series, () => amount(later() < 0.2 ? 3 : index % 3)))];
      }),
    ).map(([width, height, series, rows]): [number, number, number, number[][], [number, number][]] => [width, height, series, rows, [[52, 6], [width - 8, height - 30], ...somePlaces(width, height)]]),
  },
  'chart-line-layout': {
    call: lineChart,
    inputs: list(SAMPLES, (index): [number, number, [number, number][], [number, number] | null] => {
      const range: [number, number] | null = index % 3 === 2 ? [Math.round(between(0, 60)) / 100, 1] : null;
      return [...someSize(), someTimes(oneOf([0, 1, 2, 5, 24, 60]), index % 3), range];
    }).map(([width, height, points, range]): [number, number, [number, number][], [number, number] | null, [number, number][]] => [width, height, points, range, [[52, 6], ...somePlaces(width, height)]]),
  },
  'chart-bare-layout': { call: bareChart, inputs: list(SAMPLES, (index): [number, number, [number, number][]] => [whole(1, 300), whole(3, 60), someTimes(oneOf([1, 2, 3, 24, 48]), index % 4)]) },
  'chart-point-in': {
    call: pointIn,
    inputs: ([
      [10.4, 20.5, [0, 0, 100, 50], [100, 50]], [110, 95.5, [10.5, 20.25, 200, 25], [100, 50]], [5, 5, [10, 10, 0, 0], [0, 0]], [30, 30, [10, 10, 80, 40], [0, 40]], [30, 30, [10, 10, 80, 40], [80, 0]],
    ] as [number, number, number[], number[]][]).concat(list(SAMPLES, (): [number, number, number[], number[]] => [between(-50, 1000), between(-50, 700), [between(-20, 90), between(-20, 90), between(1, 900), between(1, 500)], [whole(1, 900), whole(1, 500)]])),
  },
  'chart-tip-look': {
    call: tipLook,
    inputs: ([
      [null, [50, 30], [0, 0, 100, 100]], [{ x: 5, y: 5 }, null, [0, 0, 100, 100]], [{ x: 10, y: 10 }, [90, 30], [0, 0, 100, 100]], [{ x: 95, y: 10 }, [20, 30], [0, 0, 100, 100]], [{ x: 10, y: 95 }, [20, 30], [0, 0, 100, 100]],
      [{ x: 95, y: 95 }, [20, 30], [0, 0, 100, 100]], [{ x: 0, y: 0 }, [200, 300], [0, 0, 100, 100]],
    ] as [{ x: number; y: number } | null, number[] | null, number[]][]).concat(list(SAMPLES, () => [{ x: whole(0, 400), y: whole(0, 200) }, [between(1, 300), between(1, 150)], [oneOf([0, 52]), oneOf([0, 6]), whole(0, 400), whole(0, 200)]])),
  },
  'chart-border-box': {
    call: borderBox,
    inputs: [
      {}, { 'box-sizing': 'border-box' }, { width: 'auto' }, { height: 'auto' }, { width: '50%' }, { height: '' }, { width: '' }, { 'padding-left': '' }, { 'border-top-width': 'medium' }, { width: '0px', height: '0px' },
    ].map((style): [Record<string, string>] => [styled(style)]),
  },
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
  'chart-ease-out': { call: (time: number) => digits12((configBezier('ease-out') as (time: number) => number)(time)), inputs: [...list(101, (index) => index / 100), 1e-5, 4e-5, 5e-5, 1e-4, 1.3, -1e-3, -0.05, -0.3, -2].map((time): [number] => [time]) },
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
