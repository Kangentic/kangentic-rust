// The map's component. The original runs whole on the page of `page.ts`, and what it gives the scene, where it puts each
// name and what the pointer finds are read there. Its frame gets a camera from here, so the scene's own never matters.
import { createElement } from 'react';
import type { ReactElement } from 'react';
import { PerspectiveCamera, Quaternion, Vector3 } from 'three';
import { pieces } from '../../../../dialogs/forms/fixtures/record/pieces';
import * as original from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphCanvas';
import type { KnowledgeGraphCanvasProps } from '../../../../../../../src/renderer/components/knowledge-graph/KnowledgeGraphCanvas';
import type { KnowledgeGraphScene, SceneNodeStyle, ViewportInsets } from '../../../../../../../src/renderer/components/knowledge-graph/knowledge-graph-scene';
import { useChromeInsets } from '../../../../../../../src/renderer/components/knowledge-graph/useChromeInsets';
import type { KnowledgeGraphNode, KnowledgeGraphProjection } from '../../../../../../../src/shared/types';
import { node, scattered as map } from './graph-data';
import { Canvas, Drawn, Heard } from './page';

const {
  formatCompactCount, formatCost, formatCostWithTokens, formatDuration, HoverCard, KnowledgeGraphCanvas, nodeSetKey,
  RegionHoverCard, withLabelRoom,
} = original as typeof original & {
  HoverCard: (props: object) => ReactElement;
  RegionHoverCard: (props: object) => ReactElement;
  withLabelRoom: (base: ViewportInsets, showTitles: boolean, showLabels: boolean) => ViewportInsets;
};

const round = (value: number): number => Math.round(value * 1e6) / 1e6 + 0;

// ---- the page ------------------------------------------------------------------------------------------------------

/** A color of its own for each text, so that a recorded color says which text it was. */
function colorOf(css: string): string {
  if (/^#[0-9a-f]{6}$/.test(css)) return css;
  let mixed = 0;
  for (const letter of css) mixed = (mixed * 31 + letter.charCodeAt(0)) & 0xffffff;
  return `#${mixed.toString(16).padStart(6, '0')}`;
}

class Parser {
  private color = '#000000';
  get fillStyle(): string { return this.color; }
  set fillStyle(css: string) { this.color = colorOf(css); }
}

class Box extends Heard {
  readonly style: Record<string, string> = {};
  textContent = '';
  offsetWidth = 216;
  constructor(readonly kind: string, readonly clientWidth: number, readonly clientHeight: number) { super(); }
  getBoundingClientRect(): object { return { left: 40, top: 10, width: this.clientWidth, height: this.clientHeight }; }
}

/** Gives every `ref` of a drawing its element, the same one each time. */
function place(drawing: unknown, path: string, elements: Map<string, Box | Canvas>, make: (kind: string) => Box | Canvas): void {
  if (Array.isArray(drawing)) {
    drawing.forEach((child, at) => place(child, `${path}/${(child as ReactElement | null)?.key ?? at}`, elements, make));
    return;
  }
  if (typeof drawing !== 'object' || drawing === null || !('props' in drawing)) return;
  const { type, props } = drawing as ReactElement<Record<string, unknown>>;
  const { ref } = props;
  if (ref) {
    const kind = props.cluster ? `region:${(props.cluster as { id: number }).id}` : String(props['data-testid'] ?? type);
    if (!elements.has(path)) elements.set(path, make(kind));
    const element = elements.get(path);
    if (typeof ref === 'function') ref(element);
    else (ref as { current: unknown }).current = element;
  }
  place(props.children, `${path}>`, elements, make);
}

// ---- the stories ---------------------------------------------------------------------------------------------------

interface Eye { position: [number, number, number]; rotation: [number, number, number, number] }
interface Given {
  projection: KnowledgeGraphProjection; width: number; height: number; eye: Eye; accent: string; hovered: number | null; places: [number, number][];
  look: Pick<KnowledgeGraphCanvasProps, 'selectedIndex' | 'colorMode' | 'granularity' | 'islands' | 'showLabels' | 'showTitles'>
    & { highlighted?: number[]; ringed?: number[]; strengths?: [number, number][] };
}

/** Where a frame put a name, or `null` where it hid it. */
function shownAt({ style, textContent }: Box): unknown {
  if (!style.opacity || style.opacity === '0') return null;
  const [, x, y] = /^translate3d\((\S+)px, (\S+)px, 0\)/.exec(style.transform) as RegExpExecArray;
  // A page shows half an emoji as U+FFFD, and a recording cannot hold it as it is.
  const text = (textContent as string & { toWellFormed(): string }).toWellFormed();
  return { ...(text !== '' && { text }), x: round(Number(x)), y: round(Number(y)), opacity: round(Number(style.opacity)) };
}

function drawMap({ projection: map, width, height, eye, accent, hovered, places, look }: Given): unknown {
  const parser = new Parser();
  Object.assign(globalThis, {
    requestAnimationFrame: () => 1,
    cancelAnimationFrame: () => {},
    ResizeObserver: class { observe(): void {} disconnect(): void {} },
    getComputedStyle: () => ({ getPropertyValue: (name: string) => (name === '--kng-active' ? ` ${accent} ` : '') }),
  });
  Object.assign((globalThis as unknown as { document: object }).document, { createElement: () => ({ getContext: () => parser }) });
  Object.assign((globalThis as unknown as { document: { documentElement: { classList: object } } }).document.documentElement.classList, { contains: () => true });
  performance.now = () => 1000;

  const elements = new Map<string, Box | Canvas>();
  const make = (kind: string): Box | Canvas => (kind === 'canvas' ? new Canvas({ clientWidth: width, clientHeight: height }) : new Box(kind, width, height));
  let styles: readonly SceneNodeStyle[] = [];
  const eases: (boolean | undefined)[] = [];
  let scene: KnowledgeGraphScene | undefined;
  const { highlighted, ringed, strengths, ...plain } = look;
  const props: KnowledgeGraphCanvasProps = {
    ...plain,
    projection: map,
    ...(highlighted && { highlighted: new Set(highlighted) }),
    ...(ringed && { ringed: new Set(ringed) }),
    ...(strengths && { strengths: new Map(strengths) }),
  };
  const component: Drawn<KnowledgeGraphCanvasProps, ReactElement<Record<string, unknown>>> = new Drawn(
    (given) => KnowledgeGraphCanvas(given) as ReactElement<Record<string, unknown>>, props,
    (drawing) => {
      place(drawing, '', elements, make);
      const built = component.values().find((value) => (value as { scene?: object } | null)?.scene) as { scene: KnowledgeGraphScene } | undefined;
      if (!built || built.scene === scene) return;
      scene = built.scene;
      scene.setNodeStyles = (given, options) => { styles = given; eases.push(options?.animate); };
    },
  );
  component.render();
  const drawn = scene as unknown as KnowledgeGraphScene;
  const point = (x: number, y: number, hit: number | null): void => {
    drawn.pick = () => hit;
    const canvas = (component.result?.props.children as ReactElement<Record<string, (event: object) => void>>[]).find((child) => child?.type === 'canvas');
    canvas?.props.onPointerMove({ clientX: x, clientY: y });
    component.render();
  };
  // The second and third thing it keeps of its own, after two references and the clustering.
  const pointed = (): unknown => ({ node: component.values()[3], region: component.values()[4] });
  if (hovered !== null) point(0, 0, hovered);
  const given = styles;

  const camera = new PerspectiveCamera(45, width / height, 0.1, 4000);
  camera.position.set(...eye.position);
  camera.quaternion.set(...eye.rotation);
  camera.updateMatrixWorld();
  const onFrame = component.values().find((value) => typeof (value as { current?: unknown } | null)?.current === 'function') as { current: (scene: object) => void };
  onFrame.current({ camera, positions: drawn.positions });
  const all = [...elements.values()].filter((element) => element instanceof Box);
  const names = (kind: (name: string) => boolean): unknown[] => all.filter((element) => kind(element.kind)).map(shownAt);
  const seen = {
    drawnCount: component.result?.props['data-drawn-count'],
    styles: given.map(({ color, scale, alpha, ring }) => [...color, scale, alpha, ring ?? 0].map(round)),
    islands: names((kind) => kind === 'knowledge-graph-island-label'),
    regions: names((kind) => kind.startsWith('region:')),
    titles: names((kind) => kind === 'knowledge-graph-node-title').filter(Boolean),
    pointed: places.map(([x, y]) => { point(x, y, null); return pointed(); }),
  };
  // Another look with the pointer where it was.
  component.render({ ...props, colorMode: look.colorMode === 'size' ? 'cost' : 'size' });
  return { ...seen, eases };
}

// ---- what is played ------------------------------------------------------------------------------------------------

/** At `position`, looking at `target`. */
function eye(position: [number, number, number], target: [number, number, number] = [0, 0, 0]): Eye {
  const camera = new PerspectiveCamera();
  camera.position.set(...position);
  camera.lookAt(new Vector3(...target));
  const { x, y, z, w } = camera.quaternion as Quaternion;
  return { position, rotation: [x, y, z, w] };
}

const FAR = eye([60, 45, 150]);
const INSIDE = eye([10, 5, 12], [-20, 0, -40]);
const grid: [number, number][] = Array.from({ length: 180 }, (_, at) => [40 + (at % 18) * 66 + 7, 10 + Math.floor(at / 18) * 70 + 9]);
const big = map(70, 5);
const story = (look: Given['look'] = {}, given: Partial<Given> = {}): [Given] =>
  [{ projection: big, width: 1200, height: 700, eye: FAR, accent: '#4ade80', hovered: null, places: grid, look, ...given }];
/** Two that stand apart. The cut goes through the emoji of the first, and right after that of the second. */
const emoji: KnowledgeGraphProjection = {
  ...map(2, 1, 0),
  nodes: [32, 31].map((letters, at) => node(`emoji-${at}`, { title: `${'a'.repeat(letters)}\u{1F680} and more`, x: 0.5, y: 0.35 + at * 0.3, z: 0.5 })),
};
const every = (step: number): number[] => Array.from({ length: Math.ceil(70 / step) }, (_, at) => at * step);
const ISLANDS = [{ name: 'Alpha', start: 0, end: 30 }, { name: 'Another project', start: 30, end: 70 }, { name: 'None yet', start: 70, end: 70 }, { name: 'Past', start: 68, end: 90 }, { name: 'Far', start: 3, end: 4 }].map((island) => ({ projectId: island.name, ...island }));

/** A tenth of a pixel inside and outside of an edge: of the names of two islands and of a region, from `FAR`. */
const EDGES: [number, number][] = ([
  [688.7787, 60, 1, 0], [660, 38.9737, 0, -1], [532.6139, 500, 1, 0], [506, 475.1389, 0, -1], [690.9558, 275, 1, 0],
] as const).flatMap(([x, y, toRight, toBottom]) => [-0.1, 0.1].map((off): [number, number] => [40 + x + off * toRight, 10 + y + off * toBottom]));

const REGION = { id: 3, label: 'Login & <tokens>', x: 0, y: 0, z: 0, size: 10 };
const DAY = 86_400_000;
// Of a day in 2023, in UTC. Nearly every zone has the same date then.
const NOON = 1_699_963_200_000;
const facts = (given: Partial<KnowledgeGraphNode> = {}): KnowledgeGraphNode => node('facts', given);
const at = (x: number, y: number) => ({ x, y, containerWidth: 900, containerHeight: 600 });

interface Rect { left: number; top: number; right: number; bottom: number }
const box = ({ left, top, right, bottom }: Rect): object => ({ left, top, right, bottom, width: right - left, height: bottom - top });
function insetsOf(root: Rect | null, panels: [string, Rect][]): ViewportInsets {
  Object.assign(globalThis, { ResizeObserver: class { observe(): void {} disconnect(): void {} } });
  const element = root && {
    getBoundingClientRect: () => box(root),
    querySelectorAll: () => panels.map(([edge, rect]) => ({ getBoundingClientRect: () => box(rect), getAttribute: () => edge })),
    addEventListener: () => {}, removeEventListener: () => {},
  };
  return new Drawn(() => useChromeInsets({ current: element as unknown as HTMLElement | null }, 'panels'), null).render();
}
const ROOT: Rect = { left: 64, top: 50, right: 1264, bottom: 750 };
const rect = (left: number, top: number, right: number, bottom: number): Rect => ({ left, top, right, bottom });

type Markup = (element: ReactElement) => string;
const HOUR = 3_600_000;
export const canvas = (markup: Markup) => {
  const drawn = (element: ReactElement): string[] => pieces(markup(element));
  return {
  'node-set-key': {
    call: nodeSetKey,
    inputs: [
      [[]], [[0]], [[1, 2, 3]], [[3, 1, 2]], [[1, 2, 3, 4]], [[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]], [[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12]], [[5, 9, 13, 200, 4096]],
    ],
  },
  'format-duration': {
    call: formatDuration,
    inputs: [0, 20_000, 29_999, 30_000, 90_000, 59.4 * 60_000, 59.5 * 60_000, HOUR, HOUR + 60_000, 8 * HOUR + 7 * 60_000, 23.99 * HOUR, DAY, DAY + HOUR, 2 * DAY + 4 * HOUR + 59 * 60_000, 400 * DAY].map((given) => [given]),
  },
  'format-cost': { call: formatCost, inputs: [0, 0.004, 0.0099, 0.01, 0.005, 1.005, 2.675, 41.01, 41.04, 1206.5, 1_234_567.891].map((given) => [given]) },
  'format-compact-count': {
    call: formatCompactCount,
    inputs: [0, 7, 999, 999.5, 1000, 1500, 9949, 9950, 9999, 10_000, 10_500, 999_499, 999_500, 999_999, 1_000_000, 70_300_000, 1_250_000_000].map((given) => [given]),
  },
  'format-cost-with-tokens': {
    call: formatCostWithTokens,
    inputs: [[null, null], [null, 70_300_000], [null, 0], [41.32, 60_100_000], [41.32, null], [41.32, 0], [0, 12], [0.001, 900]],
  },
  'label-room': {
    call: withLabelRoom,
    inputs: [true, false].flatMap((titles) => [true, false].map((labels) => [{ left: 232, right: 12, top: 64, bottom: 3.5 }, titles, labels])),
  },
  'chrome-insets': {
    call: insetsOf,
    inputs: [
      [null, []], [ROOT, []], [rect(0, 0, 0, 400), [['left', rect(0, 0, 200, 400)]]],
      [ROOT, [['left', rect(76, 62, 296, 700)], ['left', rect(76, 62, 200.5, 100)], ['top', rect(400, 62, 900, 98.25)], ['right', rect(932, 62, 1252, 738)], ['bottom', rect(500, 700, 716, 738)]]],
      // Not shown, off the map, and with an edge nobody knows.
      [ROOT, [['left', rect(76, 62, 76, 700)], ['right', rect(1400, 62, 1500, 738)], ['bottom', rect(0, 0, 10, 0)], ['middle', rect(100, 100, 900, 700)], ['', rect(100, 100, 900, 700)]]],
    ],
  },
  'canvas-frame': {
    call: drawMap,
    inputs: [
      story(), story({}, { eye: INSIDE }), story({}, { eye: eye([0, 0, 600]) }), story({}, { eye: eye([0, 0, 100], [0, 0, 200]) }), story({ islands: ISLANDS }, { eye: eye([0, 0, 0], [1, 0, 0]) }),
      story({ colorMode: 'recency', granularity: 'fine' }), story({ colorMode: 'outcome', granularity: 'coarse' }), story({ colorMode: 'size' }),
      story({ colorMode: 'duration', selectedIndex: 4 }, { accent: 'var(--other)' }), story({ colorMode: 'cost' }, { hovered: 12 }),
      story({ selectedIndex: 12 }, { hovered: 12 }), story({ selectedIndex: 30 }, { hovered: 31 }),
      // What a filter left: some, none of it any more, nothing, and one of each region.
      story({ highlighted: every(3) }), story({ highlighted: [500] }), story({ highlighted: [500], selectedIndex: 2 }), story({ highlighted: [] }), story({ highlighted: [0, 1, 2, 3, 4], selectedIndex: 40 }),
      // An answer: strong ones, weak ones alone, some the agent found itself, and a strength of a node that is not lit.
      story({ highlighted: every(2), strengths: every(2).map((index, rank) => [index, 1.2 - rank / 25]), ringed: [2, 4, 5] }, { hovered: 8 }),
      story({ highlighted: every(4), strengths: every(4).map((index) => [index, 0.2]), ringed: [4], selectedIndex: 4 }), story({ highlighted: every(4), strengths: [...every(4).map((index): [number, number] => [index, 0.49]), [1, 0.9]] }),
      story({ strengths: every(2).map((index) => [index, 0.1]), ringed: [1] }),
      // One that is lit weakly under the pointer, and ones just strong enough for a name.
      story({ highlighted: every(2), strengths: every(2).map((index, rank) => [index, 1.2 - rank / 25]) }, { hovered: 44 }),
      story({ highlighted: every(4), strengths: every(4).map((index, rank) => [index, rank % 2 ? 0.5 : 0.49]) }),
      story({ islands: ISLANDS }, { places: EDGES }),
      story({ showLabels: false }), story({ showTitles: false }), story({ showTitles: false, showLabels: false, islands: ISLANDS }),
      story({ islands: ISLANDS }), story({ islands: ISLANDS }, { eye: INSIDE }), story({ islands: [] }),
      story({}, { projection: map(1, 1, 0) }), story({ colorMode: 'recency' }, { projection: map(1, 1) }), story({ colorMode: 'cost' }, { projection: map(1, 1, 0) }), story({}, { projection: map(0, 0) }),
      story({ colorMode: 'duration' }, { projection: map(3, 3, 0), hovered: 1 }), story({}, { projection: map(140, 3), eye: eye([20, 10, 95]) }),
      story({}, { width: 300, height: 260, places: grid.slice(0, 60) }), story({}, { projection: emoji, eye: eye([0, 0, 90]) }),
      story({}, { projection: map(200, 4), width: 9000, height: 5600, eye: eye([10, 10, 95]) }),
    ],
  },
  'hover-card': {
    call: (node: KnowledgeGraphNode, cluster: object | null, pointer: object) => drawn(createElement(HoverCard, { node, cluster, ...pointer })),
    inputs: [
      [facts(), null, at(10, 20)], [facts({ title: null, outcome: 'active' }), REGION, at(700, 20)], [facts({ title: '', outcome: 'done', agent: 'claude' }), REGION, at(10.5, 500.25)],
      [facts({ agent: 'claude', model: 'claude-opus-4-6', costUsd: 12.5, tokens: 1_200_000, durationMs: 7 * HOUR, lastActivityMs: NOON }), REGION, at(624, 410)],
      [facts({ agent: 'codex', model: 'o9', costUsd: 0, tokens: 0, durationMs: 0, lastActivityMs: 0 }), REGION, at(625, 411)], [facts({ model: 'gpt-5', tokens: 12 }), null, at(0, 0)], [facts({ agent: 'x', model: '' }), null, at(0, 0)],
    ],
  },
  'region-hover-card': {
    call: (nodes: KnowledgeGraphNode[], cluster: object | null, pointer: object) =>
      drawn(createElement(RegionHoverCard, { nodes, cluster, regionOf: (entry: KnowledgeGraphNode) => entry.clusters.balanced, ...pointer })),
    inputs: [
      [[facts()], null, at(10, 10)], [[facts()], REGION, at(10, 10)],
      ...[
        [facts()], [facts({ outcome: 'done', costUsd: 1.25, tokens: 900, durationMs: 2 * HOUR, lastActivityMs: NOON }), facts({ outcome: 'active', tokens: 700, lastActivityMs: NOON - 100 * DAY })],
        [facts({ costUsd: 0.5 }), facts({ costUsd: 0, durationMs: 0, lastActivityMs: 0 })], [facts({ lastActivityMs: -DAY / 2 })], [facts({ lastActivityMs: -DAY / 2 }), facts({ lastActivityMs: 1.5 * DAY })], Array.from({ length: 1200 }, () => facts()),
      ].map((nodes) => [nodes, { ...REGION, id: 0 }, at(700, 450)]),
    ],
  },
  canvas: {
    call: (look: Given['look'] & Partial<KnowledgeGraphCanvasProps>, shown: KnowledgeGraphProjection) => {
      const { highlighted, ringed, strengths, ...plain } = look;
      return drawn(createElement(KnowledgeGraphCanvas, {
        ...plain, projection: shown, ...(highlighted && { highlighted: new Set(highlighted) }), ...(ringed && { ringed: new Set(ringed) }), ...(strengths && { strengths: new Map(strengths) }),
      }));
    },
    inputs: ([
      [{}, 0], [{}, 6], [{ highlighted: [1, 3], colorMode: 'cost', showLabels: false, showTitles: false }, 6], [{ highlighted: [1], selectedIndex: 2, granularity: 'fine' }, 6],
      [{ islands: [{ projectId: 'a', name: 'Alpha', start: 0, end: 3 }, { projectId: 'b', name: 'Alpha', start: 3, end: 6 }], chromeInsets: { left: 232, right: 12.5, top: 64, bottom: 0 } }, 6], [{ islands: [] }, 2],
    ] as [object, number][]).map(([look, count]) => [look, map(count, 3)]),
  },
  };
};
