/**
 * The original's charts at fixed sizes, to record what they draw. TypeScript, because the original is.
 *
 * `node scripts/port-walk-serve.mjs <port>` serves it at `/crates/renderer/components/settings/panel/examples/original/charts.html`.
 * In that page `await window.recordCharts()` gives the recording kept in `fixtures/drawn/charts.json`: the input of
 * each case, the size of each text a tick can show, and the markup at rest, under the pointer and after keys.
 * `port-check.mjs` does not record it again, so record it by hand after an edit here.
 */
import { useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import '../../../../../../../src/renderer/index.css';
import { activateLocale } from '../../../../../../../src/renderer/i18n';
import { KngBarChart } from '../../../../../../../src/renderer/components/stats/charts/KngBarChart';
import { KngDonut } from '../../../../../../../src/renderer/components/stats/charts/KngDonut';
import { KngLineAreaChart } from '../../../../../../../src/renderer/components/stats/charts/KngLineAreaChart';
import { KngSparkline } from '../../../../../../../src/renderer/components/stats/charts/KngSparkline';
import type { DonutSlice, ModelStackRow, ModelStackSeries, TimePoint } from '../../../../../../../src/renderer/components/stats/useStatsData';

type Format = 'plain' | 'cost' | 'percent' | 'hour' | 'day';

/** What a test does to a chart before its markup is read. */
interface Step {
  name: string;
  /** The pointer goes here, from the chart's top left. */
  move?: [number, number];
  leave?: boolean;
  keys?: string[];
  focus?: boolean;
  click?: [number, number];
}

type Case = {
  name: string;
  width: number;
  height: number;
  steps?: Step[];
} & (
  | { chart: 'bar'; series: ModelStackSeries[]; rows: ModelStackRow[]; y: Format }
  | { chart: 'area'; points: TimePoint[]; y: Format; x: Format; yDomain?: [number, number] }
  | { chart: 'donut'; slices: DonutSlice[]; highlighted?: string; y: Format }
  | { chart: 'spark'; points: TimePoint[] }
);

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** Midnight of a day in UTC. The labels are built from it with no time zone. */
const START = Date.UTC(2026, 5, 1);

function format(kind: Format, value: number): string {
  switch (kind) {
    case 'plain': return String(value);
    case 'cost': return `$${value.toFixed(2)}`;
    case 'percent': return `${Math.round(value * 1000) / 10}%`;
    case 'hour': return new Date(value).toISOString().slice(11, 16);
    case 'day': return `Jun ${new Date(value).getUTCDate()}`;
  }
}

const SERIES: ModelStackSeries[] = [
  { key: 'stack0', label: 'Opus', colorVar: '--kng-chart-1' },
  { key: 'stack1', label: 'Sonnet', colorVar: '--kng-chart-2' },
  { key: 'stack2', label: 'Other', colorVar: '--kng-fg-faint' },
];

/** Numbers that look random and are the same on every run. */
function noise(index: number, scale: number): number {
  return Math.round(((index * 7919 + 104729) % 1000) * scale) / 1000;
}

function rows(count: number, step: number, label: Format, scale: number, series: ModelStackSeries[]): ModelStackRow[] {
  return Array.from({ length: count }, (_, index) => {
    const x = START + index * step;
    const row: ModelStackRow = { x, label: format(label, x) };
    series.forEach((entry, position) => {
      row[entry.key] = (index + position) % 4 === 3 ? 0 : noise(index * 3 + position, scale);
    });
    return row;
  });
}

function points(count: number, step: number, scale: number): TimePoint[] {
  return Array.from({ length: count }, (_, index) => ({ x: START + index * step, y: noise(index, scale) }));
}

function slices(values: number[]): DonutSlice[] {
  return values.map((value, index) => ({
    id: `model-${index}`,
    label: `Model ${index}`,
    value,
    costUsd: value / 100,
    colorVar: `--kng-chart-${(index % 6) + 1}`,
  }));
}

const MOVES: Step[] = [
  { name: 'pointer near the left', move: [70, 40] },
  { name: 'pointer in the middle', move: [201, 90] },
  { name: 'pointer near the right', move: [388, 120] },
  { name: 'pointer on the y axis', move: [20, 60] },
  { name: 'pointer in the middle again', move: [240, 60] },
  { name: 'pointer gone', leave: true },
];

const KEYS: Step[] = [
  { name: 'focused', focus: true },
  { name: 'right twice', keys: ['ArrowRight', 'ArrowRight'] },
  { name: 'left once', keys: ['ArrowLeft'] },
  { name: 'enter', keys: ['Enter'] },
];

const CASES: Case[] = [
  { name: 'bars of 7 days in 3 parts', chart: 'bar', width: 400, height: 180, series: SERIES, rows: rows(7, DAY, 'day', 42, SERIES), y: 'cost', steps: MOVES },
  { name: 'bars of 30 days in 3 parts', chart: 'bar', width: 520, height: 200, series: SERIES, rows: rows(30, DAY, 'day', 12_000, SERIES), y: 'plain', steps: KEYS },
  { name: 'bars of 24 hours with one series', chart: 'bar', width: 640, height: 220, series: SERIES.slice(0, 1), rows: rows(24, HOUR, 'hour', 3.4, SERIES.slice(0, 1)), y: 'cost' },
  { name: 'bars with one row', chart: 'bar', width: 300, height: 160, series: SERIES, rows: rows(1, DAY, 'day', 5, SERIES), y: 'plain', steps: MOVES.slice(0, 2) },
  { name: 'bars with nothing in them', chart: 'bar', width: 300, height: 160, series: SERIES.slice(0, 2), rows: rows(5, DAY, 'day', 0, SERIES), y: 'plain', steps: MOVES.slice(1, 2) },
  { name: 'bars with no row', chart: 'bar', width: 300, height: 160, series: SERIES, rows: [], y: 'plain', steps: MOVES.slice(1, 2) },
  { name: 'bars with labels that repeat', chart: 'bar', width: 420, height: 180, series: SERIES, rows: rows(30, HOUR, 'hour', 80, SERIES), y: 'plain', steps: MOVES.slice(0, 3) },
  { name: 'bars that are very narrow', chart: 'bar', width: 260, height: 120, series: SERIES, rows: rows(90, DAY, 'day', 1_500_000, SERIES), y: 'plain', steps: MOVES.slice(1, 2) },
  { name: 'bars with a bar of small height', chart: 'bar', width: 400, height: 180, series: SERIES.slice(0, 1), rows: [
    { x: START, label: 'a b', stack0: 1000 }, { x: START + DAY, label: 'c', stack0: 3 }, { x: START + 2 * DAY, label: 'd', stack0: 12 },
  ], y: 'plain' },
  { name: 'a line of 24 hours', chart: 'area', width: 400, height: 180, points: points(24, HOUR, 9.3), y: 'cost', x: 'hour', steps: MOVES },
  { name: 'a line of 30 days', chart: 'area', width: 640, height: 200, points: points(30, DAY, 48_000), y: 'plain', x: 'day', steps: KEYS },
  { name: 'a line with a fixed range', chart: 'area', width: 400, height: 180, points: points(12, HOUR, 0.04).map((point) => ({ x: point.x, y: 0.95 + point.y })), y: 'percent', x: 'hour', yDomain: [0.94, 1], steps: MOVES.slice(0, 2) },
  { name: 'a line above its fixed range', chart: 'area', width: 400, height: 180, points: points(12, HOUR, 1), y: 'percent', x: 'hour', yDomain: [0.2, 0.61] },
  { name: 'a line with one point', chart: 'area', width: 400, height: 180, points: points(1, HOUR, 9), y: 'plain', x: 'hour', steps: MOVES.slice(1, 2) },
  { name: 'a line with two points', chart: 'area', width: 400, height: 180, points: points(2, HOUR, 90), y: 'plain', x: 'hour', steps: MOVES.slice(1, 2) },
  { name: 'a line of zeros', chart: 'area', width: 400, height: 180, points: points(6, HOUR, 0), y: 'plain', x: 'hour' },
  { name: 'a line with no point', chart: 'area', width: 400, height: 180, points: [], y: 'plain', x: 'hour', steps: MOVES.slice(1, 2) },
  { name: 'a line that is small', chart: 'area', width: 170, height: 90, points: points(24, HOUR, 9_300_000), y: 'plain', x: 'hour' },
  { name: 'a donut of 5', chart: 'donut', width: 140, height: 140, slices: slices([40, 25, 20, 10, 5]), y: 'plain', steps: [
    { name: 'pointer on the first', move: [135, 60] },
    { name: 'pointer on another', move: [20, 40] },
    { name: 'pointer in the hole', move: [70, 70] },
    { name: 'pointer gone', leave: true },
  ] },
  { name: 'a donut with one lit', chart: 'donut', width: 140, height: 140, slices: slices([3, 2, 1]), highlighted: 'model-1', y: 'plain' },
  { name: 'a donut of one', chart: 'donut', width: 150, height: 110, slices: slices([12]), y: 'plain' },
  { name: 'a donut with empty parts', chart: 'donut', width: 140, height: 140, slices: slices([0, 5, 0, 7]), y: 'plain', steps: KEYS.slice(0, 2) },
  { name: 'a donut of nothing', chart: 'donut', width: 140, height: 140, slices: slices([0, 0]), y: 'plain' },
  { name: 'a spark of 24', chart: 'spark', width: 160, height: 28, points: points(24, HOUR, 9_000), steps: [
    { name: 'pointer on it', move: [60, 14] }, { name: 'pointer gone', leave: true }, ...KEYS.slice(0, 2),
  ] },
  { name: 'a spark of one', chart: 'spark', width: 160, height: 28, points: points(1, HOUR, 9_000) },
  { name: 'a spark of zeros', chart: 'spark', width: 160, height: 28, points: points(5, HOUR, 0) },
];

const clicked: number[] = [];

function Chart({ example, animate }: { example: Case; animate: boolean }) {
  const [hovered, setHovered] = useState<string | null>(null);
  switch (example.chart) {
    case 'bar':
      return (
        <KngBarChart
          series={example.series} rows={example.rows} yFormatter={(value) => format(example.y, value)}
          ariaLabel={example.name} onBucketClick={(bucket) => clicked.push(bucket)} animate={animate}
        />
      );
    case 'area':
      return (
        <KngLineAreaChart
          points={example.points} colorVar="--kng-accent" yFormatter={(value) => format(example.y, value)}
          xFormatter={(value) => format(example.x, value)} seriesLabel="Tokens" ariaLabel={example.name}
          onBucketClick={(bucket) => clicked.push(bucket)} animate={animate} yDomain={example.yDomain}
        />
      );
    case 'donut':
      return (
        <KngDonut
          slices={example.slices} centerValue="100" centerLabel="Total" valueFormatter={(value) => format(example.y, value)}
          ariaLabel={example.name} highlightedSliceId={hovered ?? example.highlighted ?? null} onSliceHover={setHovered} animate={animate}
        />
      );
    case 'spark':
      return <KngSparkline points={example.points} colorVar="--kng-chart-1" animate={animate} />;
  }
}

let root: Root;

function draw(examples: Case[], animate: boolean, generation: number) {
  root.render(
    <I18nProvider i18n={i18n}>
      <div className="flex flex-wrap gap-4 p-4">
        {examples.map((example) => (
          <div key={`${generation}-${example.name}`} data-case={example.name} style={{ width: example.width, height: example.height }}>
            <Chart example={example} animate={animate} />
          </div>
        ))}
      </div>
    </I18nProvider>,
  );
}

/** Long enough for the frame that a move waits for and what is drawn after it. */
const settle = () => new Promise<void>((resolve) => { setTimeout(resolve, 200); });

async function play(box: HTMLElement, step: Step) {
  const wrapper = box.querySelector<HTMLElement>('.recharts-wrapper');
  if (!wrapper) return;
  box.scrollIntoView({ block: 'center' });
  const at = (point: [number, number]) => {
    const area = wrapper.getBoundingClientRect();
    return { clientX: area.left + point[0], clientY: area.top + point[1], bubbles: true, cancelable: true };
  };
  if (step.move) {
    const where = at(step.move);
    const target = document.elementFromPoint(where.clientX, where.clientY) ?? wrapper;
    const under = wrapper.contains(target) ? target : wrapper;
    const before = lastUnder.get(wrapper) ?? document.body;
    if (before !== under) {
      before.dispatchEvent(new MouseEvent('mouseout', { ...where, relatedTarget: under }));
      under.dispatchEvent(new MouseEvent('mouseover', { ...where, relatedTarget: before }));
    }
    lastUnder.set(wrapper, under);
    under.dispatchEvent(new MouseEvent('mousemove', where));
  }
  if (step.leave) {
    const before = lastUnder.get(wrapper) ?? wrapper;
    before.dispatchEvent(new MouseEvent('mouseout', { bubbles: true, cancelable: true, relatedTarget: document.body }));
    lastUnder.delete(wrapper);
  }
  const surface = wrapper.querySelector<SVGElement>('svg');
  if (step.focus) surface?.focus();
  for (const key of step.keys ?? []) {
    surface?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    await settle();
  }
  await settle();
}

const lastUnder = new Map<Element, Element>();

/** The size of each text a tick can show, measured as the chart library measures it. */
function sizes(box: HTMLElement): Record<string, [number, number]> {
  const found: Record<string, [number, number]> = {};
  const span = document.createElement('span');
  Object.assign(span.style, {
    position: 'absolute', top: '-20000px', left: '0', padding: '0', margin: '0', border: 'none', whiteSpace: 'pre', fontSize: '11px',
  });
  document.body.appendChild(span);
  for (const text of box.querySelectorAll('.recharts-text')) {
    const label = text.textContent ?? '';
    span.textContent = label;
    const area = span.getBoundingClientRect();
    found[label] = [area.width, area.height];
  }
  span.remove();
  return found;
}

/** Every text the ticks of a case can show, hidden ones too, so a test can hide the same ones. */
function labels(example: Case): string[] {
  if (example.chart === 'bar') return example.rows.map((row) => row.label);
  return [];
}

async function recordCharts(): Promise<string> {
  await document.fonts.ready;
  draw(CASES, false, 1);
  await settle();
  await settle();
  const recorded = [];
  for (const example of CASES) {
    const box = document.querySelector<HTMLElement>(`[data-case="${example.name}"]`);
    if (!box) throw new Error(`no box for ${example.name}`);
    const { steps, ...input } = example;
    const texts = sizes(box);
    const span = document.createElement('span');
    Object.assign(span.style, { position: 'absolute', top: '-20000px', whiteSpace: 'pre', fontSize: '11px' });
    document.body.appendChild(span);
    for (const label of labels(example)) {
      span.textContent = label;
      const area = span.getBoundingClientRect();
      texts[label] = [area.width, area.height];
    }
    span.remove();
    const drawn = { input, texts, markup: box.innerHTML, steps: [] as unknown[] };
    for (const step of steps ?? []) {
      await play(box, step);
      const tip = box.querySelector<HTMLElement>('.recharts-tooltip-wrapper');
      drawn.steps.push({
        step,
        // What the box of the tooltip measures decides where it stands.
        tip: tip ? [tip.getBoundingClientRect().width, tip.getBoundingClientRect().height] : null,
        markup: box.innerHTML,
      });
    }
    (document.activeElement as HTMLElement | null)?.blur();
    recorded.push(drawn);
  }
  return JSON.stringify(recorded, null, 1);
}

Object.assign(window, { recordCharts, clicked });

await activateLocale('en');
const container = document.getElementById('root');
if (!container) throw new Error('no root');
root = createRoot(container);
draw(CASES, new URLSearchParams(location.search).get('animate') === '1', 0);
