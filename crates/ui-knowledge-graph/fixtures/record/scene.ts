// The map as something to draw, and its camera. The original's hook runs on a page made here: a canvas whose WebGL only
// counts, a clock and frames that the story moves on, and the few hooks of React it uses. Numbers are rounded to six
// places, since the last digit of a sine differs between two programs.
import * as React from 'react';
import { PerspectiveCamera, Vector3 } from 'three';
import type { BufferGeometry, ShaderMaterial } from 'three';
import {
  WORLD_SIZE, applyViewport, buildEdgeStrengths, clusterHue, describeViewport, fitDefaultView,
} from '../../../../src/renderer/components/knowledge-graph/knowledge-graph-scene';
import type { KnowledgeGraphScene, SceneNodeStyle, ViewportInsets } from '../../../../src/renderer/components/knowledge-graph/knowledge-graph-scene';
import { useKnowledgeGraphScene } from '../../../../src/renderer/components/knowledge-graph/useKnowledgeGraphScene';
import type { KnowledgeGraphSceneHandle, RememberedCamera } from '../../../../src/renderer/components/knowledge-graph/useKnowledgeGraphScene';
import type { KnowledgeGraphEdge, KnowledgeGraphNode } from '../../../../src/shared/types';
import { node } from './graph-data';

type Triple = [number, number, number];
const round = (value: number): number => Math.round(value * 1e6) / 1e6 + 0;
const triple = ({ x, y, z }: Vector3): Triple => [round(x), round(y), round(z)];
const vectors = (points: Triple[]): Vector3[] => points.map((point) => new Vector3(...point));
const NONE: ViewportInsets = { left: 0, right: 0, top: 0, bottom: 0 };

// ---- the page ------------------------------------------------------------------------------------------------------

class Heard {
  private listeners: Array<[string, (event: unknown) => void]> = [];
  addEventListener(name: string, listener: (event: unknown) => void): void { this.listeners.push([name, listener]); }
  removeEventListener(name: string, listener: (event: unknown) => void): void {
    const at = this.listeners.findIndex((entry) => entry[0] === name && entry[1] === listener);
    if (at !== -1) this.listeners.splice(at, 1);
  }
  tell(name: string, event: unknown): void {
    for (const [known, listener] of [...this.listeners]) if (known === name) listener(event);
  }
  get count(): number { return this.listeners.length; }
}

/** A graphics card that draws nothing and notes what it was asked to draw. */
function graphicsCard(drawn: string[]): unknown {
  const POINTS = 0;
  const named = new Map<string, number>([['POINTS', POINTS], ['LINES', 1], ['VERSION', 7938], ['VIEWPORT', 2978], ['SCISSOR_BOX', 3088]]);
  const number = (name: string): number => {
    if (!named.has(name)) named.set(name, 100_000 + named.size);
    return named.get(name) as number;
  };
  const known: Record<string, unknown> = {
    getContextAttributes: () => ({ alpha: true }),
    getExtension: () => null,
    getSupportedExtensions: () => [],
    getParameter: (name: number) => {
      if (name === number('VERSION')) return 'WebGL 2.0';
      return name === number('VIEWPORT') || name === number('SCISSOR_BOX') ? [0, 0, 1, 1] : 16;
    },
    getShaderPrecisionFormat: () => ({ precision: 23, rangeMin: 127, rangeMax: 127 }),
    getProgramParameter: (_: unknown, name: number) => (name === number('LINK_STATUS') ? true : 0),
    getShaderParameter: () => true,
    getShaderInfoLog: () => '',
    getProgramInfoLog: () => '',
    getAttribLocation: () => -1,
    isContextLost: () => false,
    drawArrays: (shape: number) => { drawn.push(shape === POINTS ? 'points' : 'lines'); },
  };
  return new Proxy(known, {
    get: (target, name) => {
      const key = String(name);
      if (key in target) return target[key];
      if (/^[A-Z][A-Z0-9_]*$/.test(key)) return number(key);
      return key.startsWith('create') ? () => ({}) : () => undefined;
    },
  });
}

class Canvas extends Heard {
  readonly ownerDocument = new Heard();
  readonly style: Record<string, string> = {};
  readonly drawn: string[] = [];
  width = 300;
  height = 150;
  isConnected = true;
  private readonly card = graphicsCard(this.drawn);
  constructor(readonly around: { clientWidth: number; clientHeight: number }) { super(); }
  getContext(): unknown { return this.card; }
  getBoundingClientRect(): object { return { left: 0, top: 0, width: this.around.clientWidth, height: this.around.clientHeight }; }
  setAttribute(): void {}
  removeAttribute(): void {}
}

/** One component, drawn as React does it: every cleanup comes before the first effect. */
class Drawn<Given, Result> {
  private hooks: unknown[] = [];
  private at = 0;
  private asked = false;
  private pending: Array<{ layout: boolean; end: () => void; start: () => void }> = [];
  result: Result | undefined;
  constructor(private readonly draw: (given: Given) => Result, private given: Given) {}

  private slot<Value>(first: () => Value): { value: Value } {
    const at = this.at++;
    this.hooks[at] ??= { value: first() };
    return this.hooks[at] as { value: Value };
  }

  private effect(layout: boolean, create: () => void | (() => void), given?: unknown[]): void {
    const kept = this.slot<{ given?: unknown[]; end?: void | (() => void) } | null>(() => null);
    if (kept.value && given && kept.value.given?.every((value, index) => Object.is(value, given[index]))) return;
    const last = kept.value;
    const next: { given?: unknown[]; end?: void | (() => void) } = { given };
    kept.value = next;
    this.pending.push({ layout, end: () => last?.end?.(), start: () => { next.end = create(); } });
  }

  render(given: Given = this.given): Result {
    this.given = given;
    do {
      this.asked = false;
      this.at = 0;
      const hooks = {
        useRef: (first: unknown) => this.slot(() => ({ current: first })).value,
        useState: (first: unknown) => {
          const kept = this.slot(() => first);
          return [kept.value, (next: unknown) => { kept.value = next; this.asked = true; }];
        },
        useCallback: (call: unknown, given: unknown[]) => {
          const kept = this.slot(() => ({ call, given }));
          if (!kept.value.given.every((value, index) => Object.is(value, given[index]))) kept.value = { call, given };
          return kept.value.call;
        },
        useEffect: (create: () => void, given?: unknown[]) => this.effect(false, create, given),
        useLayoutEffect: (create: () => void, given?: unknown[]) => this.effect(true, create, given),
      };
      const internals = (React as unknown as Record<string, { H: unknown }>).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
      const before = internals.H;
      internals.H = hooks;
      try { this.result = this.draw(given); } finally { internals.H = before; }
      const pending = this.pending.splice(0);
      for (const layout of [true, false]) {
        const turn = pending.filter((effect) => effect.layout === layout);
        for (const effect of turn) effect.end();
        for (const effect of turn) effect.start();
      }
    } while (this.asked);
    return this.result as Result;
  }

  end(): void {
    for (const hook of this.hooks) (hook as { value?: { end?: () => void } }).value?.end?.();
    this.hooks = [];
  }
}

// ---- the stories ---------------------------------------------------------------------------------------------------

interface Map { signature: string; nodes: KnowledgeGraphNode[]; edges: KnowledgeGraphEdge[] }
interface Given {
  map: string; insets: ViewportInsets; framing: number[] | null; extent: number; key: string | null; edgeColor: string;
}
interface PointerInput { id: number; kind: 'mouse' | 'touch'; buttons: number; x: number; y: number }

export type Step =
  | ({ do: 'draw' } & Partial<Given>)
  | { do: 'frame'; ms: number; times?: number }
  | { do: 'resize'; width: number; height: number }
  | { do: 'down' | 'move' | 'up'; pointer: PointerInput }
  | { do: 'wheel'; deltaY: number; x: number; y: number }
  | { do: 'keydown'; key: string; ctrl?: boolean } | { do: 'keyup'; key: string } | { do: 'blur' }
  | { do: 'reset' } | { do: 'anchor'; index: number | null } | { do: 'fly'; indices: number[] }
  | { do: 'styles'; styles: SceneNodeStyle[]; animate: boolean }
  | { do: 'opacity'; opacity: number } | { do: 'pick'; at: [number, number] }
  | { do: 'leave' };

interface Setting { width: number; height: number; ratio: number; reduced: boolean; maps: Map[]; given: Given; numbers: boolean }

const numbersOf = (scene: KnowledgeGraphScene): Record<string, number[]> => {
  const all: Record<string, number[]> = {};
  scene.scene.children.forEach((child, at) => {
    const { attributes } = (child as unknown as { geometry: BufferGeometry }).geometry;
    for (const [name, attribute] of Object.entries(attributes)) {
      all[`${at === 0 ? 'nodes' : 'links'}.${name}`] = Array.from(attribute.array as Float32Array, round);
    }
  });
  return all;
};

function play(setting: Setting, steps: Step[]): unknown[] {
  let clock = 1000;
  let frames: Array<[number, () => void]> = [];
  let nextFrame = 1;
  let observer: { call: (entries: unknown[]) => void } | null = null;
  const container = { clientWidth: setting.width, clientHeight: setting.height };
  let canvas = new Canvas(container);
  const page = globalThis as unknown as Record<string, unknown> & { window: Record<string, unknown>; document: { documentElement: { classList: object } } };
  class Rect { constructor(public x = 0, public y = 0, public width = 0, public height = 0) {} get left(): number { return this.x; } get top(): number { return this.y; } }
  Object.assign(page, {
    DOMRect: Rect,
    requestAnimationFrame: (call: () => void) => { frames.push([nextFrame, call]); return nextFrame++; },
    cancelAnimationFrame: (id: number) => { frames = frames.filter(([known]) => known !== id); },
    ResizeObserver: class {
      constructor(readonly call: (entries: unknown[]) => void) {}
      observe(): void { observer = this; }
      disconnect(): void { observer = null; }
    },
  });
  page.window.devicePixelRatio = setting.ratio;
  Object.assign(page.document.documentElement.classList, { contains: () => setting.reduced });
  performance.now = () => clock;

  let given = setting.given;
  let framed = 0;
  const cameraMemory: { current: RememberedCamera | null } = { current: null };
  const containerRef = { current: container as unknown as HTMLDivElement };
  const canvasRef = { current: canvas as unknown as HTMLCanvasElement };
  const draw = (now: Given): KnowledgeGraphSceneHandle => {
    const map = setting.maps.find((entry) => entry.signature === now.map) as Map;
    return useKnowledgeGraphScene({
      canvasRef, containerRef, nodes: map.nodes, edges: map.edges, signature: map.signature, edgeColor: now.edgeColor,
      regionOf: (entry) => entry.clusters.balanced, onFrame: () => { framed += 1; }, insets: now.insets,
      framingIndices: now.framing, worldExtent: now.extent, cameraMemory, cameraMemoryKey: now.key,
    });
  };
  let component = new Drawn(draw, given);
  let last: unknown = null;

  return steps.map((step) => {
    let answer: unknown = null;
    framed = 0;
    canvas.drawn.length = 0;
    const handle = component.result as KnowledgeGraphSceneHandle;
    const scene = handle?.scene as KnowledgeGraphScene;
    switch (step.do) {
      case 'draw': {
        const { do: _, ...changed } = step;
        if (!canvas.isConnected) {
          canvas = new Canvas(container);
          canvasRef.current = canvas as unknown as HTMLCanvasElement;
          component = new Drawn(draw, given);
        }
        given = { ...given, ...changed };
        component.render(given);
        break;
      }
      case 'frame':
        for (let time = 0; time < (step.times ?? 1); time += 1) {
          clock += step.ms;
          for (const [, call] of frames.splice(0)) call();
        }
        break;
      case 'resize':
        container.clientWidth = Math.round(step.width);
        container.clientHeight = Math.round(step.height);
        (observer as { call: (entries: unknown[]) => void } | null)?.call([{ contentRect: { width: step.width, height: step.height } }]);
        break;
      case 'down': case 'move': case 'up': {
        const { id, kind, buttons, x, y } = step.pointer;
        const event = { pointerId: id, pointerType: kind, buttons, clientX: x, clientY: y, movementX: 0, movementY: 0, cancelable: true, preventDefault: () => {} };
        if (step.do === 'down') canvas.tell('pointerdown', event);
        else canvas.ownerDocument.tell(step.do === 'move' ? 'pointermove' : 'pointerup', event);
        break;
      }
      case 'wheel':
        canvas.tell('wheel', { deltaX: 0, deltaY: step.deltaY, deltaMode: 0, ctrlKey: false, clientX: step.x, clientY: step.y, preventDefault: () => {} });
        break;
      case 'keydown':
        answer = false;
        canvas.tell('keydown', { key: step.key, ctrlKey: step.ctrl === true, metaKey: false, altKey: false, preventDefault: () => { answer = true; } });
        break;
      case 'keyup': canvas.tell('keyup', { key: step.key }); break;
      case 'blur': canvas.tell('blur', {}); break;
      case 'reset': handle.resetView(); break;
      case 'anchor': handle.setOrbitAnchor(step.index); break;
      case 'fly': handle.frameNodes(step.indices); break;
      case 'styles': scene.setNodeStyles(step.styles, { animate: step.animate }); handle.requestRender(); break;
      case 'opacity': scene.setEdgeOpacity(step.opacity); handle.requestRender(); break;
      case 'pick': answer = scene.pick(...step.at); break;
      case 'leave': canvas.isConnected = false; component.end(); break;
    }
    const live = canvas.isConnected ? (component.result as KnowledgeGraphSceneHandle).scene : null;
    const memory = cameraMemory.current;
    // As the graphics card gets them.
    const uniforms = (at: number): Record<string, number> => {
      const { material } = live?.scene.children[at] as unknown as { material: ShaderMaterial };
      return Object.fromEntries(Object.entries(material.uniforms).map(([name, { value }]) => [name, round(Math.fround(value as number))]));
    };
    const shown = live && {
      camera: triple(live.camera.position),
      projection: live.camera.projectionMatrix.elements.map(round),
      view: live.camera.matrixWorldInverse.elements.map(round),
      canvas: [canvas.width, canvas.height],
      ...(canvas.drawn.includes('points') && { nodes: uniforms(0) }),
      ...(canvas.drawn.includes('lines') && { links: uniforms(1) }),
      ...(setting.numbers && { numbers: numbersOf(live) }),
    };
    const isSame = JSON.stringify(shown) === JSON.stringify(last);
    last = shown;
    return {
      answer, framed, drawn: [...canvas.drawn], waits: frames.length > 0, shown: isSame ? 'as before' : shown,
      remembered: memory && { ...memory, position: triple(memory.position), target: triple(memory.target) },
    };
  });
}

// ---- what is played ------------------------------------------------------------------------------------------------

const digit = (seed: number): number => {
  const value = Math.sin(seed * 78.233 + 1.7) * 43758.5453;
  return Math.round((value - Math.floor(value)) * 1000) / 1000;
};
/** Flat, so it has a side that it is best seen from. */
const cloud = (signature: string, count: number, from = 0): Map => ({
  signature,
  nodes: Array.from({ length: count }, (_, at) => node(`${signature}-${at}`, {
    x: digit(from + at * 3), y: 0.4 + digit(from + at * 3 + 1) * 0.2, z: digit(from + at * 3 + 2), clusters: { coarse: 0, balanced: at % 3, fine: at },
  })),
  edges: Array.from({ length: Math.max(0, count - 1) }, (_, at) => ({ source: at, target: (at * 5 + 3) % count, similarity: 0.7 + digit(at) * 0.3 })),
});
const MAPS: Map[] = [
  cloud('a', 24), cloud('b', 30, 500), { signature: 'empty', nodes: [], edges: [] }, cloud('one', 1),
  // Its last link ends at a node that is not there.
  { ...cloud('small', 5), edges: [{ source: 0, target: 3, similarity: 0.9 }, { source: 1, target: 2, similarity: 0.8 }, { source: 4, target: 1, similarity: 0.95 }, { source: 2, target: 9, similarity: 0.7 }] },
];
const PANELS: ViewportInsets = { left: 232, right: 12, top: 64, bottom: 0 };
const GIVEN: Given = { map: 'a', insets: PANELS, framing: null, extent: 1, key: 'p1', edgeColor: '#8b949e' };
const setting = (given: Partial<Given> = {}, other: Partial<Setting> = {}): Setting =>
  ({ width: 1200, height: 700, ratio: 1, reduced: false, maps: MAPS, given: { ...GIVEN, ...given }, numbers: false, ...other });
const frames = (times: number, ms = 16): Step => ({ do: 'frame', ms, times });
const mouse = (x: number, y: number, buttons = 1): PointerInput => ({ id: 1, kind: 'mouse', buttons, x, y });
const drag: Step[] = [
  { do: 'down', pointer: mouse(600, 300) }, frames(1), { do: 'move', pointer: mouse(640, 330) }, frames(2),
  { do: 'move', pointer: mouse(700, 350) }, frames(3), { do: 'up', pointer: mouse(700, 350, 0) }, frames(80),
];
/** What a page does by itself: the first drawing, and the observer's first word. */
const OPEN: Step[] = [{ do: 'draw' }, { do: 'resize', width: 1200, height: 700 }, frames(4)];
const style = (at: number, given: Partial<SceneNodeStyle> = {}): SceneNodeStyle =>
  ({ color: [digit(at), digit(at + 1), digit(at + 2)], scale: 1 + digit(at + 3), alpha: 1, ...given });
const small = setting({ map: 'small' }, { numbers: true, ratio: 1.25 });

const corners = [0, 0.5, 1].flatMap((x) => [0, 0.5, 1].flatMap((y) => [0, 0.5, 1].map((z): Triple => [(x - 0.5) * WORLD_SIZE, (y - 0.5) * WORLD_SIZE, (z - 0.5) * WORLD_SIZE])));
const leaning: Triple[] = [
  ...Array.from({ length: 100 }, (_, at): Triple => [Math.cos((at / 100) * Math.PI * 2) * 12, Math.sin((at / 100) * Math.PI * 2) * 12 - 35, ((at % 5) - 2) * 5]),
  ...Array.from({ length: 50 }, (_, at): Triple => [(at / 49 - 0.5) * 50, ((at / 49) * 0.9 - 0.2) * 100, ((at % 3) - 1) * 8]),
];
const ring = Array.from({ length: 150 }, (_, at): Triple => [Math.cos((at / 150) * Math.PI * 2) * 30, Math.sin((at / 150) * Math.PI * 2) * 30, ((at % 5) - 2) * 10]);
type Pane = [number, number, ViewportInsets];
const WIDE: Pane = [2560, 1266, NONE];
const PANELED: Pane = [2000, 1000, PANELS];

function fit(points: Triple[], [width, height, insets]: Pane, from: Triple | null): unknown {
  const framing = fitDefaultView(vectors(points), 45, describeViewport(width, height, insets), from ? new Vector3(...from) : undefined);
  return framing && { center: triple(framing.center), direction: triple(framing.direction), distance: round(framing.distance) };
}

export const scene = {
  'cluster-hue': { call: (cluster: number) => round(clusterHue(cluster)), inputs: [[0], [1], [2], [3], [17], [40], [-1]] },
  'edge-strengths': {
    call: (similarities: number[]) => Array.from(buildEdgeStrengths(similarities.map((similarity) => ({ similarity }))), round),
    inputs: [[[0.981, 0.972, 0.995, 0.968]], [[0.5, 0.9, 0.7]], [Array.from({ length: 40 }, (_, at) => at / 40)], [[]], [[0.4]], [[0.8, 0.8, 0.8]]],
  },
  viewport: {
    call: (width: number, height: number, insets: ViewportInsets) => {
      const { aspect, offsetX, offsetY, safeFractionX, safeFractionY } = describeViewport(width, height, insets);
      const camera = new PerspectiveCamera(45, 1, 0.1, 4000);
      // One from before is taken away again.
      camera.setViewOffset(100, 100, 10, 20, 100, 100);
      if (width > 0 && height > 0) applyViewport(camera, width, height, insets);
      return { numbers: [aspect, offsetX, offsetY, safeFractionX, safeFractionY].map(round), projection: camera.projectionMatrix.elements.map(round) };
    },
    inputs: [
      [1600, 900, NONE], [2000, 1000, PANELS], [420, 900, { left: 232, right: 332, top: 64, bottom: 0 }], [420, 900, { left: 400, right: 0, top: 0, bottom: 880 }],
      [0, 900, PANELS], [900, 0, PANELS], [500, 500, { left: -20, right: 40, top: 40, bottom: 40 }],
    ],
  },
  'fit-default-view': {
    call: fit,
    inputs: [
      [corners, WIDE, null], [corners, [700, 1200, NONE], null], [[...corners, [90, -85, 80]], WIDE, null], [ring, WIDE, null], [[...ring, [600, 0, 0], [0, -500, 400]], WIDE, null],
      [leaning, WIDE, null], [leaning, PANELED, null], [leaning, [900, 1000, PANELS], null], [corners.map(([x, y, z]): Triple => [x + 200, y + 200, z + 200]), WIDE, null],
      [[[0, 0, 0]], WIDE, null], [[], WIDE, null], [corners, PANELED, [1, 0, 0]], [corners, PANELED, [0.3, 0.9, -0.2]], [corners, PANELED, [-6, 2, 7]],
      // Straight from above, where nothing is to the right of anything.
      [leaning, WIDE, [0, 1, 0]], [Array.from({ length: 9 }, (): Triple => [3, 3, 3]), WIDE, null], [leaning.map(([x, y, z]): Triple => [y, z, x]), WIDE, null], [leaning.map(([x, y, z]): Triple => [z, x, -y]), WIDE, null],
      [leaning.map(([x, y, z]): Triple => [x + y, y - x, z + 0.3 * y]), WIDE, null], [leaning.slice(0, 7), WIDE, null],
    ] as [Triple[], Pane, Triple | null][],
  },
  scene: {
    call: play,
    inputs: [
      // Drawn at once, with hidden ends, one that changes slowly, one into it, and what follows the pointer.
      [small, [
        ...OPEN,
        { do: 'styles', animate: true, styles: [0, 1, 2, 3, 4].map((at) => style(at)) }, frames(1),
        { do: 'styles', animate: true, styles: [style(9, { alpha: 0 }), style(8, { alpha: 0.3, ring: 1 }), style(7), style(6), style(5)] }, frames(1), frames(1, 100),
        { do: 'styles', animate: false, styles: [style(9), style(8), style(3, { scale: 2.2 })] }, frames(1, 100),
        { do: 'styles', animate: true, styles: [0, 1, 2, 3, 4, 5, 6].map((at) => style(at + 20, { alpha: at === 1 ? 0.0005 : 1 })) }, frames(1, 200), frames(1, 200), frames(1),
        { do: 'styles', animate: false, styles: [style(1)] }, frames(1),
        { do: 'draw', edgeColor: 'rgba(200, 10, 90, 0.4)' }, frames(1), { do: 'draw', edgeColor: '' }, frames(1),
        { do: 'opacity', opacity: 0 }, frames(1), { do: 'opacity', opacity: 0.14 }, frames(1),
      ]],
      [{ ...small, reduced: true, ratio: 3, given: { ...small.given, edgeColor: '' } }, [
        ...OPEN, { do: 'styles', animate: true, styles: [style(1)] }, frames(1), { do: 'styles', animate: true, styles: [style(2)] }, frames(1),
      ]],
      [setting({ map: 'empty' }, { numbers: true, ratio: 0 }), [...OPEN, { do: 'fly', indices: [0] }, { do: 'anchor', index: 0 }, { do: 'pick', at: [0, 0] }, { do: 'reset' }, frames(60)]],
      // What is under the pointer, and not when it is hidden or on its way out.
      [setting({ map: 'one' }), [
        ...OPEN, { do: 'pick', at: [0.18, -0.09] }, { do: 'pick', at: [0.5, 0.5] }, { do: 'pick', at: [0, 0] },
        { do: 'styles', animate: true, styles: [style(1)] }, { do: 'styles', animate: true, styles: [style(1, { alpha: 0 })] }, frames(1), { do: 'pick', at: [0.18, -0.09] }, frames(40), { do: 'fly', indices: [0] }, frames(90),
      ]],
    ],
  },
  'scene-camera': {
    call: play,
    inputs: [
      // The first view, a window that is dragged, and one after the person moved away.
      [setting({ insets: NONE }), [
        { do: 'draw' }, { do: 'draw', insets: PANELS }, { do: 'resize', width: 1200, height: 700 }, frames(5), { do: 'resize', width: 900.5, height: 640.25 }, frames(4),
        ...drag, { do: 'resize', width: 1400, height: 800 }, frames(4), { do: 'draw', insets: { ...PANELS, right: 340 } }, frames(2), { do: 'reset' }, frames(20), { do: 'resize', width: 1300, height: 800 }, frames(80),
        { do: 'resize', width: 0, height: 0 }, frames(2),
      ]],
      // The wheel takes over, and the view then stays.
      [setting(), [...OPEN, { do: 'wheel', deltaY: -240, x: 800, y: 200 }, frames(60), { do: 'resize', width: 800, height: 700 }, frames(3), { do: 'wheel', deltaY: 9000, x: 300, y: 300 }, frames(90)]],
      // Keys, one as a shortcut, a large one, and what a lost keyboard does.
      [setting(), [
        ...OPEN, { do: 'keydown', key: 'w' }, frames(5), { do: 'keydown', key: 'D' }, frames(5), { do: 'keyup', key: 'w' }, frames(3), { do: 'keyup', key: 'd' }, frames(3),
        { do: 'keydown', key: 's', ctrl: true }, { do: 'keydown', key: 'Shift' }, { do: 'keydown', key: 'x' }, { do: 'keydown', key: 's' }, { do: 'keydown', key: 'a' }, { do: 'keydown', key: 'q' }, frames(4, 400),
        { do: 'blur' }, frames(3), { do: 'keydown', key: 'e' }, frames(3), { do: 'keyup', key: 'E' }, frames(3),
      ]],
      // A node to turn around: at rest, given back, while the view flies, and dropped by a fly and by a reset.
      [setting(), [
        ...OPEN, { do: 'anchor', index: null }, { do: 'anchor', index: 4 }, frames(3), ...drag, { do: 'anchor', index: null }, frames(3), ...drag,
        { do: 'reset' }, frames(5), { do: 'anchor', index: 7 }, frames(3), { do: 'anchor', index: 9 }, frames(120), ...drag, { do: 'anchor', index: 99 }, frames(3),
        { do: 'anchor', index: 3 }, frames(3), { do: 'fly', indices: [1, 2, 99] }, frames(5), { do: 'anchor', index: 5 }, { do: 'fly', indices: [6, 7, 8, 9] }, frames(120), ...drag,
        { do: 'anchor', index: 2 }, { do: 'reset' }, { do: 'anchor', index: 2 }, { do: 'reset' }, frames(120), ...drag, { do: 'fly', indices: [] }, { do: 'fly', indices: [400] },
      ]],
      // An anchor through another size of the window.
      [setting(), [...OPEN, { do: 'anchor', index: 4 }, frames(3), { do: 'resize', width: 1000, height: 700 }, frames(3), ...drag]],
      // Only some of the map, then all of it again. Nothing moves before the next view.
      [setting({ framing: [1, 2, 3, 4, 77] }), [
        ...OPEN, { do: 'draw', framing: [5, 6] }, frames(2), { do: 'reset' }, frames(90), { do: 'draw', framing: [] }, { do: 'reset' }, frames(90), { do: 'draw', framing: null, insets: { left: 0, right: 0, top: 10, bottom: 300 } }, { do: 'reset' }, frames(90),
      ]],
      // Another map in the same graph: from the first view, from where the person went, and while it flies there.
      [setting(), [
        ...OPEN, { do: 'draw', map: 'b', extent: 2.6 }, { do: 'resize', width: 1200, height: 700 }, frames(20), { do: 'draw', extent: 1 }, frames(100), ...drag, { do: 'anchor', index: 2 },
        { do: 'draw', map: 'a' }, { do: 'resize', width: 1200, height: 700 }, frames(5), { do: 'anchor', index: 3 }, { do: 'anchor', index: null }, frames(3), ...drag,
        { do: 'reset' }, frames(3), { do: 'draw', map: 'b' }, { do: 'resize', width: 1100, height: 700 }, frames(60),
      ]],
      // Another project's map, and the same one built again.
      [setting(), [
        ...OPEN, { do: 'draw', map: 'b', key: 'p2' }, { do: 'resize', width: 1200, height: 700 }, frames(4), { do: 'leave' }, { do: 'draw' }, { do: 'resize', width: 1200, height: 700 }, frames(4),
        { do: 'wheel', deltaY: -300, x: 500, y: 500 }, frames(50), { do: 'leave' }, frames(2), { do: 'draw' }, { do: 'resize', width: 1200, height: 700 }, frames(4), { do: 'leave' }, { do: 'draw', key: 'p1' }, frames(4),
      ]],
      // As near as it goes.
      [setting(), [...OPEN, ...[1, 2, 3, 4, 5, 6].flatMap((): Step[] => [{ do: 'wheel', deltaY: -3000, x: 710, y: 380 }, frames(40)])]],
      // A node is picked on a new map before the observer's first word, which starts the fly again.
      [setting(), [...OPEN, { do: 'draw', map: 'b' }, { do: 'anchor', index: 2 }, { do: 'resize', width: 1200, height: 700 }, frames(4), frames(120), ...drag]],
      // It goes in the middle of a fly, with a node waiting and a key held.
      [setting(), [
        ...OPEN, { do: 'fly', indices: [3, 4, 5] }, { do: 'anchor', index: 3 }, { do: 'keydown', key: 'w' }, frames(4), { do: 'draw', map: 'b' }, frames(6), { do: 'leave' },
        { do: 'draw', map: 'a' }, frames(60),
      ]],
    ],
  },
} satisfies Record<string, { call: (...given: never[]) => unknown; inputs: unknown[][] }>;
