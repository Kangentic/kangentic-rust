// The drags of a layer: a window by its title bar and by its edges, a seam between two tiles, and an outer edge of them.
// The page is made of elements that write down what a drag does to them.
import { endings, page, play, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import { FootprintResizer, type FootprintEdge } from '../../../../../src/renderer/window-manager/components/FootprintResizer';
import { TileSplitter } from '../../../../../src/renderer/window-manager/components/TileSplitter';
// @ts-expect-error The original does not export it. The recorder takes it all the same.
import { WindowManagerContext } from '../../../../../src/renderer/window-manager/context';
import { useWindowDrag } from '../../../../../src/renderer/window-manager/dnd/useWindowDrag';
import { useWindowResize, type ResizeDirection } from '../../../../../src/renderer/window-manager/dnd/useWindowResize';
import { createWindowManagerStore, type WindowManager } from '../../../../../src/renderer/window-manager/store/window-store';
import type { FractionalRect } from '../../../../../src/renderer/window-manager/store/types';
import { isManagerResizeInProgress } from '../../../../../src/renderer/window-manager/terminal/manager-resize-gate';
import { resolveTileLayout } from '../../../../../src/renderer/window-manager/tiling/resolve-layout';

export type Note = (...line: unknown[]) => void;
export interface Rect { left: number; top: number; width: number; height: number }

/** An element. A layout change asks it for the scope it is in, and there is none, so the change is made at once. */
const element = (note: Note, name: string, rect: Rect) => {
  let held: number | null = null;
  return {
    getBoundingClientRect: () => rect,
    style: new Proxy({}, { set: (_style, property, value) => { note('style', name, property, value); return true; } }),
    setPointerCapture: (id: number) => { held = id; note('hold', name, id); },
    hasPointerCapture: (id: number) => held === id,
    releasePointerCapture: (id: number) => { held = null; note('let go', name, id); },
    closest: () => { note('layout change', name); return null; },
  };
};

export const overlayRect: Rect = { left: 64, top: 40, width: 1200, height: 800 };
interface Layer { min: { width: number; height: number }; hostArranged?: boolean }
export const small: Layer = { min: { width: 300, height: 200 } };

/** What the scenes have in common: a layer after `actions`, its page, and what is written down of both. */
export const begin = (note: Note, actions: Step[], { min, hostArranged }: Layer) => {
  const manager: WindowManager = createWindowManagerStore({ idPrefix: 'w', kind: 'task-detail' });
  const act = ([name, ...values]: Step) => {
    const state = manager.store.getState() as unknown as Record<string, (...given: unknown[]) => unknown>;
    state[name](...values);
  };
  actions.forEach(act);
  const seen = () => {
    const { windows, order, tileTree, tileTreeRect } = manager.store.getState();
    return { windows: Object.values(windows).map(({ id, state, geometry }) => ({ id, state, geometry })), order, tileTree, tileTreeRect };
  };
  let last = JSON.stringify(seen());
  endings.push(manager.store.subscribe(() => {
    const now = seen();
    const text = JSON.stringify(now);
    if (text === last) return;
    last = text;
    note('windows', now);
  }));
  const snap = {
    show: (rect: Rect) => note('preview', rect),
    hide: () => note('preview', null),
    register: () => {},
  };
  (WindowManagerContext as { _currentValue: unknown })._currentValue = { manager, snap, layer: { minSize: min, hostArranged } };
  const elements = new Map<string, unknown>();
  const known = (name: string, rect: Rect = overlayRect) => {
    if (!elements.has(name)) elements.set(name, element(note, name, rect));
    return elements.get(name);
  };
  page.querySelector = (selector: string) => {
    const name = /^\[data-testid="(.*)"\]$/.exec(selector)![1];
    // A window that is not drawn yet.
    return name.includes('window-9') ? null : known(name);
  };
  page.body = { style: { set userSelect(value: string) { note('select', value); } } };
  page.hidden = false;
  endings.push(() => { page.querySelector = () => null; delete page.body; delete page.hidden; });
  const overlayRef = { current: known('overlay') } as never;
  let gate = false;
  const noteGate = () => {
    if (isManagerResizeInProgress() !== gate) note('gate', gate = !gate);
  };
  return { manager, act, known, overlayRef, noteGate };
};

type Handler = (event: never) => void;
/** Tells a handler of a pointer: where it is, then what is not usual about it. Says after it whether it took the event. */
const point = (note: Note, handler: Handler | undefined, x: number, y: number, more: object = {}, currentTarget?: unknown) => {
  let isTaken = false;
  const take = () => { isTaken = true; };
  handler?.({ clientX: x, clientY: y, pointerId: 1, button: 0, currentTarget, ...more, preventDefault: take, stopPropagation: take } as never);
  if (isTaken) note('taken');
};

const drag = (actions: Step[], windowId: string, rect: Rect, layer: Layer, steps: Step[]) => play(steps, ({ note, send, dispatch }) => {
  const { act, known, overlayRef } = begin(note, actions, layer);
  const frame = { left: rect.left + overlayRect.left, top: rect.top + overlayRect.top, width: rect.width, height: rect.height };
  const frameRef = { current: known(`window-frame-${windowId}`, frame) } as never;
  const hook = mount(useWindowDrag, { windowId, frameRef, overlayRef });
  const at = (name: 'titleBarPointerDown' | 'framePointerMove' | 'framePointerUp' | 'framePointerCancel') => (x: number, y: number, more?: object) =>
    point(note, hook.result()[name] as Handler, x, y, more);
  return {
    down: at('titleBarPointerDown'), move: at('framePointerMove'), up: at('framePointerUp'), cancel: at('framePointerCancel'),
    key: (key: string) => send('keydown', { key, stopImmediatePropagation: () => {} }),
    blur: () => dispatch('blur'),
    hidden: (hidden: boolean) => { page.hidden = hidden; send('visibilitychange', {}); page.hidden = false; },
    do: (...step: Step) => act(step),
  };
});

const resize = (rect: Rect, layer: Layer, steps: Step[]) => play(steps, ({ note, send }) => {
  const { known, overlayRef, noteGate } = begin(note, [['openWindow', { anchor: 'a', title: 'a', sessionId: null }]], layer);
  const windowId = 'w-window-1';
  const frame = { left: rect.left + overlayRect.left, top: rect.top + overlayRect.top, width: rect.width, height: rect.height };
  const hook = mount(useWindowResize, { windowId, frameRef: { current: known(`window-frame-${windowId}`, frame) } as never, overlayRef });
  const gated = <Values extends unknown[]>(run: (...values: Values) => void) => (...values: Values) => { run(...values); noteGate(); };
  return {
    down: gated((direction: ResizeDirection, x: number, y: number, more?: object) => point(note, hook.result().handlePointerDown(direction) as Handler, x, y, more)),
    move: gated((x: number, y: number, more?: object) => point(note, hook.result().handlePointerMove as Handler, x, y, more)),
    up: gated((x: number, y: number, more?: object) => point(note, hook.result().handlePointerUp as Handler, x, y, more)),
    // What the gate hears of the pointer, wherever it is.
    gate: gated((name: string, pointer: object) => send(name, pointer)),
    leave: gated(() => hook.unmount()),
  };
});

type Drawn = { props: { className: string; style: Rect; children: Drawn; 'data-movable'?: string } & Record<`on${string}`, Handler | undefined> };
/** The handlers of a splitter, and whether it looks dragged. */
const splitter = (note: Note, noteGate: () => void, name: string, drawn: () => Drawn, known: (name: string) => unknown, unmount: () => void, send: (name: string, fields: Record<string, unknown>) => void) => {
  const at = (handler: `on${string}`) => (x: number, y: number, more?: object) => {
    point(note, drawn().props[handler], x, y, more, known(name));
    noteGate();
  };
  return {
    down: at('onPointerDown'), move: at('onPointerMove'), up: at('onPointerUp'), double: at('onDoubleClick'),
    gate: (event: string, pointer: Record<string, unknown>) => { send(event, pointer); noteGate(); },
    leave: () => { unmount(); noteGate(); },
    dragged: () => {
      const { className } = drawn().props.children.props;
      note('dragged', / bg-accent$/.test(className));
    },
  };
};
const SEAM_PX = 10;

const seam = (actions: Step[], place: number, layer: Layer, steps: Step[]) => play(steps, ({ note, send }) => {
  const { manager, known, overlayRef, noteGate } = begin(note, actions, layer);
  const propsNow = () => {
    const { tileTree, tileTreeRect: part } = manager.store.getState();
    const treeSize = { width: part.w * overlayRect.width, height: part.h * overlayRect.height };
    const treeOrigin = { left: part.x * overlayRect.width, top: part.y * overlayRect.height };
    const layout = resolveTileLayout(tileTree!, treeSize, 0, SEAM_PX, treeOrigin, layer.hostArranged ? layer.min : undefined);
    return { seam: layout.seams[place], tileTree: tileTree!, treeSize, treeOrigin, gapPx: 0, seamPx: SEAM_PX, overlayRef };
  };
  const first = propsNow();
  const drawn = mount(TileSplitter as never as (props: typeof first) => Drawn, first);
  const name = `tile-splitter-${first.seam.splitId}:${first.seam.index}`;
  return {
    ...splitter(note, noteGate, name, drawn.result, known, drawn.unmount, send),
    // The layer draws it again after a change of the store.
    draw: () => drawn.update(propsNow()),
  };
});

const edge = (actions: Step[], side: FootprintEdge, layer: Layer, steps: Step[]) => play(steps, ({ note, send }) => {
  const { manager, known, overlayRef, noteGate } = begin(note, actions, layer);
  const propsNow = () => {
    const { tileTree, tileTreeRect } = manager.store.getState();
    return { edge: side, tileTree: tileTree!, tileTreeRect, containerSize: { width: overlayRect.width, height: overlayRect.height }, gapPx: 0, seamPx: SEAM_PX, overlayRef };
  };
  const drawn = mount(FootprintResizer as never as (props: ReturnType<typeof propsNow>) => Drawn, propsNow());
  return {
    ...splitter(note, noteGate, `footprint-resizer-${side}`, drawn.result, known, drawn.unmount, send),
    draw: () => drawn.update(propsNow()),
  };
});

export const open = (...anchors: string[]): Step[] => anchors.map((anchor) => ['openWindow', { anchor, title: anchor, sessionId: null }]);
export const id = (number: number) => `w-window-${number}`;
export const place = (number: number, x: number, y: number, w: number, h: number): Step => ['setGeometry', id(number), { x, y, w, h } satisfies FractionalRect];
export const pair: Step[] = [...open('a', 'b'), ['dockWindow', id(1), 'left'], ['dockWindow', id(2), 'right']];
const row: Step[] = [...pair, ...open('c'), ['dockIntoWindow', id(3), id(2), 'right']];
export const stack: Step[] = [...open('a', 'b'), ['dockIntoWindow', id(1), id(2), 'top']];
export const mixed: Step[] = [...pair, ...open('c'), ['dockIntoWindow', id(3), id(2), 'bottom']];
const part: Step = ['setTileTreeRect', { x: 0.2, y: 0.1, w: 0.6, h: 0.7 }];
export const floating: Rect = { left: 120, top: 80, width: 480, height: 400 };
const up = { pointerId: 1, buttons: 0, button: -1 };

export const gestureRecordings = {
  'window-drag': {
    call: drag,
    inputs: [
      // A press that is no drag, a button that is not the first one, and a pointer that is another one.
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 303, 143], ['key', 'Escape'], ['up', 303, 143]]],
      [open('a'), id(1), floating, small, [['down', 300, 140, { button: 2 }], ['move', 400, 140], ['up', 400, 140]]],
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 400, 200, { pointerId: 2 }], ['move', 400, 200], ['up', 900, 900, { pointerId: 2 }], ['move', 500, 200]]],
      // To a place, and past the edges of the layer.
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 304, 140], ['move', 360.5, 190.25], ['up', 380.5, 200.25]]],
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 1100, 700], ['up', 1100, 700]]],
      [open('a'), id(1), { ...floating, width: 1300, height: 900 }, small, [['down', 300, 140], ['move', 260, 100], ['up', 260, 100]]],
      // Taken away, and cut short.
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 360, 200], ['cancel', 0, 0], ['cancel', 0, 0]]],
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 360, 200], ['blur'], ['blur'], ['up', 360, 200]]],
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 360, 200], ['hidden', false], ['hidden', true], ['hidden', true]]],
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 360, 200], ['key', 'a'], ['key', 'Escape'], ['key', 'Escape'], ['move', 400, 200], ['up', 400, 200]]],
      // To each edge, and away from it again.
      ...[[640, 42], [66, 400], [1262, 400], [640, 838]].map(([x, y]) => [open('a'), id(1), floating, small, [['down', 300, 140], ['move', x, y], ['up', x, y]]]),
      [open('a'), id(1), floating, small, [['down', 300, 140], ['move', 66, 400], ['move', 120, 400], ['up', 120, 400]]],
      [[...open('a', 'b'), place(1, 0.4, 0, 0.6, 1)], id(2), floating, small, [['down', 300, 140], ['move', 66, 400], ['up', 66, 400]]],
      [[...open('a', 'b'), place(1, 0, 0, 0.9, 1)], id(2), floating, { min: { width: 650, height: 500 } }, [['down', 300, 140], ['move', 1262, 400], ['up', 1262, 400]]],
      // Into another window, on each of its sides.
      ...[[720, 300], [1160, 300], [940, 200], [940, 600]].map(([x, y]) => [[...open('a', 'b'), place(1, 0.5, 0.1, 0.45, 0.8)], id(2), floating, small, [['down', 300, 140], ['move', x, y], ['up', x, y]]]),
      [[...open('a', 'b'), place(1, 0.1, 0.1, 0.8, 0.8)], id(2), floating, small, [['down', 300, 140], ['move', 380, 200], ['move', 500, 300], ['key', 'Escape']]],
      [[...open('a', 'b'), place(1, 0.5, 0.1, 0.45, 0.8), ['parkWindow', id(1)]], id(2), floating, small, [['down', 300, 140], ['move', 720, 300], ['up', 720, 300]]],
      [[...pair, ...open('c')], id(3), floating, small, [['down', 300, 140], ['move', 740, 500], ['move', 1240, 500], ['up', 1240, 500]]],
      [[...pair, part, ...open('c')], id(3), floating, small, [['down', 300, 140], ['move', 640, 700], ['up', 640, 700]]],
      // Out of the place it was maximized, snapped or tiled to.
      [[...open('a'), place(1, 0.1, 0.1, 0.5, 0.6), ['maximizeWindow', id(1)]], id(1), { left: 0, top: 0, width: 1200, height: 800 }, small, [['down', 964, 50], ['move', 966, 60], ['move', 900, 160], ['up', 900, 160]]],
      [[...open('a'), ['snapWindow', id(1), { x: 0.5, y: 0, w: 0.5, h: 1 }]], id(1), { left: 600, top: 0, width: 600, height: 800 }, { min: { width: 650, height: 500 } }, [['down', 1200, 60], ['move', 1190, 90], ['up', 1190, 90]]],
      [[...open('a'), ['snapWindow', id(1), { x: 0.5, y: 0, w: 0.5, h: 1 }]], id(1), { left: 600, top: 0, width: 0, height: 0 }, { min: { width: 5000, height: 5000 } }, [['down', 1200, 60], ['move', 1190, 90], ['up', 1190, 90]]],
      [pair, id(2), { left: 600, top: 0, width: 600, height: 800 }, small, [['down', 800, 60], ['move', 780, 90], ['move', 400, 300], ['up', 400, 300]]],
      [row, id(2), { left: 400, top: 0, width: 400, height: 800 }, small, [['down', 800, 60], ['move', 780, 90], ['key', 'Escape']]],
      // One that its layer arranged has no earlier place.
      [[...open('a', 'b'), ['arrangeTiles', [id(1), id(2)]]], id(2), { left: 600, top: 0, width: 600, height: 800 }, small, [['down', 800, 60], ['move', 780, 90], ['up', 780, 90]]],
      // All the tiles together, because they do not fill the layer.
      [[...pair, part], id(1), { left: 240, top: 80, width: 360, height: 560 }, small, [['down', 400, 140], ['move', 420, 170], ['move', 2000, -500], ['up', 430, 160]]],
      [[...pair, part, ...open('c')], id(2), { left: 600, top: 80, width: 360, height: 560 }, small, [['down', 700, 140], ['move', 100, 170], ['key', 'Escape'], ['up', 100, 170]]],
      [[...pair, ['setTileTreeRect', { x: 0.01, y: 0.02, w: 0.98, h: 0.97 }]], id(1), { left: 12, top: 16, width: 588, height: 776 }, small, [['down', 400, 70], ['move', 420, 200], ['up', 420, 200]]],
      // A window goes away under the drag.
      [open('a', 'b'), id(1), floating, small, [['down', 300, 140], ['move', 360, 200], ['do', 'closeWindow', id(1)], ['move', 380, 210], ['up', 380, 210]]],
    ],
  },
  'window-resize': {
    call: resize,
    inputs: [
      ...(['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const).map((direction) => [floating, small, [['down', direction, 500, 400], ['move', 530.5, 440.25], ['move', 480, 370], ['up', 0, 0]]]),
      // Smaller than the least size, and out of the layer.
      ...(['nw', 'se'] as const).flatMap((direction) => [
        [floating, small, [['down', direction, 500, 400], ['move', direction === 'nw' ? 1000 : 0, direction === 'nw' ? 1000 : 0], ['up', 0, 0]]],
        [floating, small, [['down', direction, 500, 400], ['move', direction === 'nw' ? -1000 : 3000, direction === 'nw' ? -1000 : 3000], ['up', 0, 0]]],
      ]),
      [floating, { min: { width: 2000, height: 2000 } }, [['down', 'e', 500, 400], ['move', 510, 400], ['up', 0, 0]]],
      // A press with no move, another button, another pointer.
      [floating, small, [['down', 'e', 500, 400], ['up', 500, 400], ['up', 500, 400]]],
      [floating, small, [['down', 'e', 500, 400, { button: 1 }], ['move', 510, 400], ['up', 510, 400]]],
      [floating, small, [['down', 'e', 500, 400], ['move', 510, 400, { pointerId: 2 }], ['move', 520, 400], ['up', 510, 400, { pointerId: 2 }], ['move', 540, 400]]],
      [floating, small, [['down', 'e', 500, 400], ['up', 500, 400, { pointerId: 2 }], ['move', 520, 400], ['up', 520, 400]]],
      // The gate finds the button up, and the window goes away.
      [floating, small, [['down', 'e', 500, 400], ['move', 540, 400], ['gate', 'pointermove', up], ['up', 540, 400]]],
      [floating, small, [['down', 'e', 500, 400], ['move', 540, 400], ['gate', 'pointermove', up], ['down', 'e', 540, 400], ['move', 510, 400], ['up', 510, 400]]],
      [floating, small, [['down', 'sw', 500, 400], ['move', 540, 400], ['gate', 'pointerup', up], ['wait', 5], ['move', 600, 400]]],
      [floating, small, [['down', 'e', 500, 400], ['move', 540, 400], ['leave']]],
      [floating, small, [['down', 'e', 500, 400], ['leave']]],
    ],
  },
  'tile-seam-drag': {
    call: seam,
    inputs: [
      [pair, 0, small, [['dragged'], ['down', 664, 300], ['dragged'], ['move', 700.5, 300], ['move', 0, 300], ['move', 5000, 300], ['move', 764, 300], ['up', 764, 300], ['dragged'], ['draw'], ['double', 764, 300], ['draw'], ['double', 664, 300]]],
      [stack, 0, small, [['down', 600, 440], ['move', 600, 500], ['up', 600, 500]]],
      [stack, 0, small, [['down', 600, 440], ['move', 600, 0], ['up', 600, 0]]],
      [row, 1, small, [['down', 864, 300], ['move', 900, 300], ['up', 900, 300]]],
      [row, 0, { min: { width: 200, height: 200 } }, [['down', 464, 300], ['move', 520, 300], ['up', 520, 300], ['draw'], ['down', 520, 300], ['move', 500, 300], ['up', 500, 300]]],
      [[...mixed, part], 1, { min: { width: 100, height: 100 } }, [['down', 800, 400], ['move', 800, 460], ['up', 800, 460]]],
      // With no room to move it.
      [pair, 0, { min: { width: 650, height: 500 } }, [['down', 664, 300], ['move', 700, 300], ['up', 700, 300], ['double', 664, 300]]],
      [[...pair, ['setSeamRatio', 'w-split-3', 0, 0.8]], 0, { min: { width: 500, height: 300 }, hostArranged: true }, [['down', 664, 300], ['move', 764, 300], ['up', 764, 300], ['draw'], ['double', 764, 300]]],
      // A press alone, another button, a second press, another pointer.
      [pair, 0, small, [['down', 664, 300], ['up', 664, 300]]],
      [pair, 0, small, [['down', 664, 300, { button: 2 }], ['move', 700, 300], ['up', 700, 300]]],
      [pair, 0, small, [['down', 664, 300], ['down', 670, 300], ['move', 700, 300, { pointerId: 2 }], ['up', 700, 300, { pointerId: 2 }], ['up', 700, 300]]],
      // The gate finds the button up, and the seam goes away.
      [pair, 0, small, [['down', 664, 300], ['move', 700, 300], ['gate', 'pointermove', up], ['dragged'], ['up', 700, 300]]],
      [pair, 0, small, [['down', 664, 300], ['gate', 'pointerup', up], ['wait', 5], ['dragged']]],
      [pair, 0, small, [['down', 664, 300], ['move', 700, 300], ['leave']]],
    ],
  },
  'footprint-drag': {
    call: edge,
    inputs: [
      ...(['left', 'right', 'top', 'bottom'] as const).flatMap((side) => [
        [[...pair, part], side, small, [['dragged'], ['down', 304, 120], ['dragged'], ['move', 500.5, 300.5], ['move', -100, -100], ['move', 5000, 5000], ['move', 700, 500], ['up', 700, 500], ['dragged']]],
        [[...mixed, part], side, { min: { width: 100, height: 100 } }, [['down', 304, 120], ['move', 5000, 5000], ['move', -100, -100], ['up', 0, 0], ['draw'], ['down', 500, 500], ['move', 600, 600], ['up', 600, 600]]],
      ]),
      [pair, 'right', small, [['down', 1262, 300], ['up', 1262, 300]]],
      [pair, 'right', { min: { width: 2000, height: 10 } }, [['down', 1262, 300], ['move', 900, 300], ['up', 900, 300]]],
      [pair, 'left', small, [['down', 66, 300, { button: 2 }], ['move', 90, 300], ['up', 90, 300]]],
      [pair, 'left', small, [['down', 66, 300], ['down', 70, 300], ['move', 90, 300, { pointerId: 2 }], ['up', 90, 300, { pointerId: 2 }], ['up', 90, 300]]],
      [pair, 'bottom', small, [['down', 600, 836], ['move', 600, 700], ['gate', 'pointermove', up], ['dragged'], ['up', 600, 700]]],
      // And takes the next drag.
      [[...pair, part], 'right', small, [['down', 960, 300], ['move', 1080, 300], ['gate', 'pointermove', up], ['draw'], ['down', 1080, 300], ['move', 1140, 300], ['up', 1140, 300], ['draw'], ['dragged']]],
      [pair, 'top', small, [['down', 600, 42], ['move', 600, 200], ['leave']]],
    ],
  },
};
