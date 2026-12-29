// Whole gestures, played on the library's own code with the few things of a page it asks for. The steps are made from a
// fixed seed, so two recordings are the same. Each step says all there is to know, and the Rust test plays the same.
import { ConnectionMode, Position, XYDrag, XYHandle, XYPanZoom, infiniteExtent } from '@xyflow/system';
import type { ConnectionInProgress, HandleType, InternalNodeBase, NodeDragItem, Rect, Transform, XYPosition } from '@xyflow/system';
import { useKeyPress } from '@xyflow/react';
import * as React from 'react';
import { createFilter } from '../../../../node_modules/@xyflow/system/src/xypanzoom/filter';

export interface View { x: number; y: number; zoom: number }
/** The mouse has no finger. */
interface Pointer { finger: number | null; client: XYPosition }

/** Every number of a place, so that the last digits of two languages are the same. */
const rounded = (value: number) => Math.round(value * 1e6);
const roundedPoint = ({ x, y }: XYPosition): XYPosition => ({ x: rounded(x), y: rounded(y) });

// A long run: PORT_SAMPLES=20000 node scripts/port-record.mjs crates/libraries/flow-canvas/fixtures/record.ts, then the
// tests of the crate, then record without it, because only the small sample is committed.
const SAMPLES = Number(process.env.PORT_SAMPLES ?? 60);

/** Numbers that are the same in every run. */
class Dice {
  constructor(private state: number) {}

  /** A whole number from 0 up to `limit`, without it. */
  below(limit: number): number {
    this.state = (Math.imul(this.state, 1_103_515_245) + 12_345) >>> 0;
    return Math.floor((this.state / 2 ** 32) * limit);
  }

  one<Of>(of: readonly Of[]): Of {
    return of[this.below(of.length)];
  }

  is(oneIn: number): boolean {
    return this.below(oneIn) === 0;
  }
}

const samples = <Input>(seed: number, make: (dice: Dice) => Input): Input[] => {
  const dice = new Dice(seed);
  return Array.from({ length: SAMPLES }, () => make(dice));
};

type Hear = (this: unknown, event: unknown) => unknown;

/** What hears events: an element, the window or the document. */
class Target {
  private heard: { name: string; hear: Hear }[] = [];

  addEventListener(name: string, hear: Hear): void {
    this.heard.push({ name, hear });
  }

  removeEventListener(name: string, hear: Hear): void {
    this.heard = this.heard.filter((other) => other.name !== name || other.hear !== hear);
  }

  hears(name: string): boolean {
    return this.heard.some((other) => other.name === name);
  }

  tell(name: string, event: object): void {
    Object.assign(event, { currentTarget: this });
    for (const { hear } of this.heard.filter((other) => other.name === name)) hear.call(this, event);
  }
}

/** Where the canvas is in the window. */
export const area = { left: 40, top: 20, width: 1000, height: 600 };

class FakeElement extends Target {
  clientLeft = 0;
  clientTop = 0;
  // What a touch screen shows.
  ontouchstart = null;
  style = { setProperty: () => {} };
  parentNode: FakeElement | null = null;
  classes: string[] = [];
  marks: Record<string, string | null> = {};
  classList = { contains: (name: string) => this.classes.includes(name) };

  getBoundingClientRect() {
    return area;
  }

  getAttribute(name: string): string | null {
    return this.marks[name] ?? null;
  }

  closest(selector: string): FakeElement | null {
    return this.classes.includes(selector.slice(1)) ? this : null;
  }
}

class FakeMouseEvent {}
class FakeTouchEvent {}

/** The page while a gesture is played. A timer and a frame wait until they are asked for. */
class Page {
  window = Object.assign(new Target(), { document: { documentElement: { style: {}, onselectstart: null } } });
  private timers = new Map<number, () => void>();
  private frames = new Map<number, () => void>();
  private last = 0;

  private later(waiting: Map<number, () => void>) {
    return (call: () => void) => {
      this.last += 1;
      waiting.set(this.last, call);
      return this.last;
    };
  }

  private static ring(waiting: Map<number, () => void>): void {
    const calls = [...waiting.values()];
    waiting.clear();
    for (const call of calls) call();
  }

  /** Half a second later, or more. */
  wait(): void {
    Page.ring(this.timers);
  }

  frame(): void {
    Page.ring(this.frames);
  }

  /** Plays with these in the places of the browser's own. */
  async play<Answer>(call: () => Promise<Answer>, document: Target = new Target()): Promise<Answer> {
    const own: Record<string, unknown> = {
      window: this.window,
      document,
      navigator: { userAgent: 'Windows', platform: 'Win32', maxTouchPoints: 5 },
      Element: FakeElement,
      MouseEvent: FakeMouseEvent,
      TouchEvent: FakeTouchEvent,
      setTimeout: this.later(this.timers),
      clearTimeout: (timer: number) => this.timers.delete(timer),
      requestAnimationFrame: this.later(this.frames),
      cancelAnimationFrame: (frame: number) => this.frames.delete(frame),
    };
    const before = Object.keys(own).map((name): [string, PropertyDescriptor | undefined] => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
    for (const [name, value] of Object.entries(own)) Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    try {
      return await call();
    } finally {
      for (const [name, known] of before) {
        if (known) Object.defineProperty(globalThis, name, known);
        else Reflect.deleteProperty(globalThis, name);
      }
    }
  }
}

/** Until every promise that can go on has gone on. */
const settle = async () => { for (let turn = 0; turn < 12; turn += 1) await Promise.resolve(); };

interface Pressed { changed: Pointer[]; down: Pointer[] }
const names = { press: ['mousedown', 'touchstart'], move: ['mousemove', 'touchmove'], lift: ['mouseup', 'touchend'] } as const;
type Gesture = keyof typeof names;

const isMouse = ({ changed }: Pressed) => changed[0].finger === null;
const nameOf = (gesture: Gesture, pressed: Pressed) => names[gesture][isMouse(pressed) ? 0 : 1];

/** The event a browser makes of it. */
const eventOf = (gesture: Gesture, pressed: Pressed, page: Page, target: Target, isInside = true): object => {
  const of = (pointers: Pointer[]) => pointers.map(({ finger, client }) => ({ identifier: finger, clientX: client.x, clientY: client.y, target }));
  const mouse = { button: 0, clientX: pressed.changed[0].client.x, clientY: pressed.changed[0].client.y };
  const fingers = { touches: of(pressed.down), changedTouches: of(pressed.changed) };
  return Object.assign(isMouse(pressed) ? new FakeMouseEvent() : new FakeTouchEvent(), isMouse(pressed) ? mouse : fingers, {
    type: nameOf(gesture, pressed), view: page.window, target, ctrlKey: false,
    composedPath: () => (isInside ? [target] : []), preventDefault: () => {}, stopImmediatePropagation: () => {},
  });
};

/** The mouse is heard in the window once it was pressed, and a finger where it came down. */
const dispatch = (gesture: Gesture, pressed: Pressed, page: Page, target: Target, isInside = true) => {
  const event = eventOf(gesture, pressed, page, target, isInside);
  const where: Target = isMouse(pressed) && gesture !== 'press' ? page.window : target;
  where.tell(nameOf(gesture, pressed), event);
};

/** The fingers of a hand, or the mouse, that come and go by chance. */
class Hand {
  down: Pointer[] = [];

  constructor(private dice: Dice, private isMouse: boolean, private place: () => XYPosition) {}

  private from({ x, y }: XYPosition): XYPosition {
    // Most of them small: a pointer that goes some pixels is what counts for a threshold.
    if (this.dice.is(4)) return this.place();
    const reach = this.dice.one([1, 3, 8, 60]);
    const by = () => this.dice.below(4 * reach + 1) / 2 - reach;
    return { x: x + by(), y: y + by() };
  }

  private some(): Pointer[] {
    const some = this.down.filter(() => this.dice.is(2));
    return some.length ? some : [this.dice.one(this.down)];
  }

  press(): Pressed {
    const free = this.isMouse ? [null] : [1, 2, 3, 4].filter((finger) => !this.down.some((other) => other.finger === finger));
    const count = !this.isMouse && free.length > 1 && this.dice.is(4) ? 2 : 1;
    const changed = free.slice(0, count).map((finger): Pointer => ({ finger, client: this.place() }));
    this.down = [...this.down, ...changed];
    return { changed, down: this.down };
  }

  move(): Pressed {
    const changed = this.some().map(({ finger, client }): Pointer => ({ finger, client: this.from(client) }));
    this.down = this.down.map((pointer) => changed.find((other) => other.finger === pointer.finger) ?? pointer);
    return { changed, down: this.down };
  }

  lift(): Pressed {
    const changed = this.some();
    this.down = this.down.filter((pointer) => !changed.includes(pointer));
    // An event of the mouse always says where the mouse is.
    return { changed, down: this.isMouse ? changed : this.down };
  }
}

// The canvas.

interface Turn { deltaX: number; deltaY: number; deltaMode: number; ctrlKey: boolean; shiftKey: boolean }
type PanStep =
  | ({ does: Gesture } & Pressed)
  | { does: 'wheel'; at: XYPosition; turn: Turn }
  | { does: 'zoom-key'; isHeld: boolean };

/** Where the canvas is after each step, whether it looks held, and whether the next click is taken away. */
const pan = async (start: View, steps: PanStep[]) => {
  const page = new Page();
  const pane = new FakeElement();
  return page.play(async () => {
    let isDragging = false;
    const panZoom = XYPanZoom({
      domNode: pane as unknown as Element, minZoom: 0.5, maxZoom: 2, translateExtent: infiniteExtent, viewport: start,
      onDraggingChange: (next) => { isDragging = next; },
    });
    const update = (zoomActivationKeyPressed: boolean) => panZoom.update({
      noWheelClassName: 'nowheel', noPanClassName: 'nopan', userSelectionActive: false, panOnScroll: true, panOnDrag: true, panOnScrollMode: 'free' as never,
      panOnScrollSpeed: 0.5, preventScrolling: true, zoomOnPinch: true, zoomOnScroll: false, zoomOnDoubleClick: false, panActivationKeyPressed: false, zoomActivationKeyPressed,
      lib: 'react', onTransformChange: () => {}, connectionInProgress: false, paneDragThreshold: 4,
    });
    update(false);
    await settle();
    return steps.map((step) => {
      if (step.does === 'wheel') {
        const { at, turn } = step;
        const event = { ...turn, button: 0, clientX: at.x, clientY: at.y, currentTarget: pane, target: pane, type: 'wheel', preventDefault: () => {}, stopImmediatePropagation: () => {} };
        pane.tell('wheel', Object.assign(new FakeMouseEvent(), event));
      } else if (step.does === 'zoom-key') {
        update(step.isHeld);
      } else {
        dispatch(step.does, step, page, pane);
      }
      const isClickTaken = page.window.hears('click');
      page.wait();
      const { x, y, zoom } = panZoom.getViewport();
      return { view: [x, y, zoom].map(rounded), isDragging, isClickTaken };
    });
  });
};

const starts: View[] = [{ x: 0, y: 0, zoom: 1 }, { x: -120.5, y: 33, zoom: 0.5 }, { x: 640, y: -200, zoom: 1.37 }, { x: 17, y: 17, zoom: 2 }];

const panInput = (dice: Dice): [View, PanStep[]] => {
  const place = () => ({ x: 40 + dice.below(2001) / 2, y: 20 + dice.below(1201) / 2 });
  const byMouse = dice.is(3);
  const hand = new Hand(dice, byMouse, place);
  let isHeld = false;
  const step = (): PanStep => {
    if (dice.is(8)) return { does: 'zoom-key', isHeld: (isHeld = !isHeld) };
    if (dice.is(5)) {
      const turn = { deltaX: dice.below(200) - 100, deltaY: dice.below(200) - 100, deltaMode: dice.one([0, 0, 1]), ctrlKey: dice.is(2), shiftKey: dice.is(4) };
      return { does: 'wheel', at: byMouse && hand.down.length ? hand.down[0].client : place(), turn };
    }
    if (!hand.down.length || (!byMouse && hand.down.length < 4 && dice.is(4))) {
      const pressed = hand.press();
      // A finger that also holds a card counts for the canvas, which never hears that it was lifted.
      if (!byMouse && hand.down.length > 1 && dice.is(4)) hand.lift();
      return { does: 'press', ...pressed };
    }
    return dice.is(4) ? { does: 'lift', ...hand.lift() } : { does: 'move', ...hand.move() };
  };
  return [dice.one(starts), Array.from({ length: 14 }, step)];
};

// A card.

type CardStep =
  | ({ does: Gesture; isInside: boolean } & Pressed)
  | { does: 'fix' | 'free' | 'hide' | 'show' | 'remove' | 'return' | 'frame' }
  | { does: 'place'; view: View }
  // The cards were read again, and this one is somewhere else.
  | { does: 'moved'; at: XYPosition };

const cardOf = (key: string, position: XYPosition, draggable: boolean) => {
  const node = { id: key, position, data: {}, draggable, measured: { width: 200, height: 100 } };
  return { ...node, internals: { positionAbsolute: position, z: 0, userNode: node } } as unknown as InternalNodeBase;
};

/** Where the card and the canvas are after each step, and what the page was told. */
const drag = async (start: View, at: XYPosition, steps: CardStep[]) => {
  const page = new Page();
  const pane = new FakeElement();
  return page.play(async () => {
    let view = start;
    let told: string[] = [];
    let looksDragged = false;
    let draggable = true;
    const lookup = new Map([['a', cardOf('a', at, true)]]);
    const put = (position: XYPosition) => lookup.set('a', cardOf('a', position, draggable));
    const store = () => ({
      nodes: [], nodeLookup: lookup, edges: [], nodeExtent: infiniteExtent, snapGrid: [1, 1], snapToGrid: false, nodeOrigin: [0, 0], multiSelectionActive: false,
      domNode: pane, transform: [view.x, view.y, view.zoom], autoPanOnNodeDrag: true, nodesDraggable: true, selectNodesOnDrag: false, nodeDragThreshold: 4,
      unselectNodesAndEdges: () => {}, onError: () => {},
      panBy: ({ x, y }: XYPosition) => {
        view = { ...view, x: view.x + x, y: view.y + y };
        return Promise.resolve(true);
      },
      updateNodePositions: (items: Map<string, NodeDragItem>) => { for (const [key, item] of items) if (lookup.has(key)) put(item.position); },
    });
    let card = new FakeElement();
    let instance: ReturnType<typeof XYDrag> | null = null;
    // The library makes a new one for a card that can be dragged again.
    const listen = () => {
      instance = XYDrag({
        getStoreItems: store as never,
        onDragStart: () => { looksDragged = true; told.push('start'); },
        onDragStop: (_event, _items, node) => { looksDragged = false; told.push(`stop ${rounded(node.position.x)} ${rounded(node.position.y)}`); },
      });
      instance.update({ domNode: card as unknown as Element, nodeId: 'a', isSelectable: true });
    };
    const leave = () => { instance?.destroy(); instance = null; };
    const enter = () => { card = new FakeElement(); card.parentNode = pane; if (draggable) listen(); };
    enter();
    const changes = {
      fix: () => { draggable = false; put(lookup.get('a')!.position); leave(); },
      free: () => { draggable = true; put(lookup.get('a')!.position); listen(); },
      hide: leave,
      show: enter,
      remove: () => { lookup.delete('a'); leave(); },
      // It comes back as a card the canvas does not know.
      return: () => { put(at); looksDragged = false; enter(); },
      frame: () => page.frame(),
    };
    const seen = [];
    for (const step of steps) {
      told = [];
      if (step.does === 'place') view = step.view;
      else if (step.does === 'moved') { if (lookup.has('a')) put(step.at); }
      else if ('changed' in step) dispatch(step.does, step, page, card, step.isInside);
      else changes[step.does]();
      const isClickTaken = page.window.hears('click');
      await settle();
      page.wait();
      const position = lookup.get('a')?.position;
      seen.push({ card: position ? roundedPoint(position) : null, view: roundedPoint(view), told, looksDragged: looksDragged && !!position, isClickTaken });
    }
    return seen;
  });
};

const dragInput = (dice: Dice): [View, XYPosition, CardStep[]] => {
  // Often at the edge, where the canvas moves along.
  const place = () => ({ x: 40 + (dice.is(3) ? dice.below(60) : dice.below(2001) / 2), y: 20 + (dice.is(4) ? 560 + dice.below(60) : dice.below(1201) / 2) });
  const byMouse = dice.is(2);
  const hand = new Hand(dice, byMouse, place);
  let state: 'free' | 'fix' | 'hide' | 'remove' = 'free';
  const step = (): CardStep => {
    if (dice.is(9)) {
      if (state !== 'free') {
        const back = ({ fix: 'free', hide: 'show', remove: 'return' } as const)[state];
        state = 'free';
        return { does: back };
      }
      state = dice.one(['fix', 'hide', 'remove'] as const);
      return { does: state };
    }
    if (dice.is(12)) return { does: 'place', view: dice.one(starts) };
    if (dice.is(10)) return { does: 'moved', at: { x: dice.below(600), y: dice.below(400) } };
    if (dice.is(4)) return { does: 'frame' };
    const isInside = !dice.is(4);
    if (!hand.down.length || (!byMouse && hand.down.length < 3 && dice.is(6))) {
      // Nobody can press a card that is not there.
      return state === 'hide' || state === 'remove' ? { does: 'frame' } : { does: 'press', isInside, ...hand.press() };
    }
    return dice.is(5) ? { does: 'lift', isInside, ...hand.lift() } : { does: 'move', isInside, ...hand.move() };
  };
  return [dice.one(starts), { x: dice.below(600), y: dice.below(400) }, Array.from({ length: 16 }, step)];
};

// A link.

/** A port in the page, by its place in the card. One that is not measured is new since the library looked. */
interface Port { card: string; id: string | null; type: HandleType; rect: Rect; isConnectable: boolean; takesEnds: boolean; isMeasured: boolean }
type LinkStep = ({ does: Gesture } & Pressed) | { does: 'frame' } | { does: 'remove' } | { does: 'card'; at: XYPosition };

const positionOf = (type: HandleType) => (type === 'source' ? Position.Right : Position.Left);

/** The link after each step, where the canvas is, and the cards that were linked. `refused` are cards no link may end at. */
const link = async (start: View, places: Record<string, XYPosition>, ports: Port[], refused: string[], pressed: Pressed, from: string | null, steps: LinkStep[]) => {
  const page = new Page();
  const pane = new FakeElement();
  let view = start;
  // What the page shows. The library moves the canvas in it once an event is over.
  let shown = start;
  const cards = { ...places };
  const elements = ports.map((port) => {
    const element = new FakeElement();
    element.classes = ['react-flow__handle', port.type, ...(port.isConnectable ? ['connectable'] : []), ...(port.takesEnds ? ['connectableend'] : [])];
    element.marks = { 'data-nodeid': port.card, 'data-handleid': port.id, 'data-id': `1-${port.card}-${port.id}-${port.type}` };
    return element;
  });
  const below = (x: number, y: number) => {
    const point = { x: (x - area.left - shown.x) / shown.zoom, y: (y - area.top - shown.y) / shown.zoom };
    const at = ports.findLastIndex(({ card, rect }) => {
      const place = cards[card];
      return place && point.x >= place.x + rect.x && point.x < place.x + rect.x + rect.width && point.y >= place.y + rect.y && point.y < place.y + rect.y + rect.height;
    });
    return elements[at] ?? null;
  };
  const document = Object.assign(new Target(), {
    elementFromPoint: below,
    querySelector: (selector: string) => elements.find((element) => selector === `.react-flow__handle[data-id="${element.marks['data-id']}"]` && cards[element.marks['data-nodeid'] ?? '']) ?? null,
  });
  const lookup = new Map<string, InternalNodeBase>();
  const put = (key: string, place: XYPosition) => {
    cards[key] = place;
    const of = (type: HandleType) => ports.filter((port) => port.card === key && port.type === type && port.isMeasured)
      .map(({ id, rect }) => ({ id, type, nodeId: key, position: positionOf(type), ...rect }));
    lookup.set(key, { ...cardOf(key, place, true), internals: { positionAbsolute: place, z: 0, handleBounds: { source: of('source'), target: of('target') } } } as unknown as InternalNodeBase);
  };
  for (const [key, place] of Object.entries(places)) put(key, place);
  return page.play(async () => {
    let connection: ConnectionInProgress | null = null;
    let told: string[] = [];
    const target = Object.assign(new Target(), { getRootNode: () => document });
    XYHandle.onPointerDown(eventOf('press', pressed, page, target) as never, {
      connectionMode: ConnectionMode.Strict, connectionRadius: 20, handleId: from, nodeId: 'a', isTarget: false, domNode: pane as never, nodeLookup: lookup, lib: 'react',
      autoPanOnConnect: true, flowId: '1', dragThreshold: 1, handleDomNode: elements[0] as never,
      panBy: ({ x, y }: XYPosition) => { view = { ...view, x: view.x + x, y: view.y + y }; return Promise.resolve(true); },
      cancelConnection: () => { connection = null; },
      onConnect: ({ source, target: end }) => told.push(`${source} ${end}`),
      isValidConnection: ({ target: end }) => !refused.includes(end),
      updateConnection: (next) => { connection = next as ConnectionInProgress; },
      getTransform: (): Transform => [view.x, view.y, view.zoom],
      getFromHandle: () => connection?.fromHandle ?? null,
    });
    return steps.map((step) => {
      told = [];
      if (step.does === 'frame') page.frame();
      else if (step.does === 'remove') { lookup.delete('a'); delete cards.a; }
      else if (step.does === 'card') { if (lookup.has('a')) put('a', step.at); }
      else document.tell(nameOf(step.does, step), eventOf(step.does, step, page, target));
      shown = view;
      return {
        view: roundedPoint(view),
        told,
        link: connection && {
          from: roundedPoint(connection.from), pointer: roundedPoint(connection.pointer), to: roundedPoint(connection.to), side: connection.toPosition,
          end: connection.toHandle && [connection.toHandle.nodeId, connection.toHandle.id ?? null, connection.toHandle.type], isValid: connection.isValid,
        },
      };
    });
  }, document);
};

const linkInput = (dice: Dice): [View, Record<string, XYPosition>, Port[], string[], Pressed, string | null, LinkStep[]] => {
  const start = dice.one(starts);
  // Where the middle of the window is on the canvas, so that the cards are where the pointer goes.
  const near = () => ({ x: Math.round((dice.below(1000) - start.x) / start.zoom), y: Math.round((dice.below(600) - start.y) / start.zoom) });
  const places: Record<string, XYPosition> = { a: near(), b: near(), 'c d': near(), '日本': near() };
  const ports = Object.keys(places).flatMap((card): Port[] => {
    const port = (type: HandleType, id: string | null, y: number, isMeasured = true): Port => ({
      card, id, type, rect: { x: type === 'source' ? 194 : -6, y, width: 12, height: 12 }, isConnectable: !dice.is(5), takesEnds: !dice.is(6), isMeasured,
    });
    return [port('source', null, 44), port('target', null, 44), ...(dice.is(2) ? [port('source', 'more', 60), port('target', 'מעלה', 62)] : []), ...(dice.is(3) ? [port('target', 'new', 20, false)] : [])];
  });
  const from = ports.some((port) => port.card === 'a' && port.id === 'more') && dice.is(2) ? 'more' : null;
  const place = () => {
    if (dice.is(4)) return { x: 40 + dice.below(50), y: 20 + dice.below(600) };
    // Around a port, on it or beside it.
    const { card, rect } = dice.one(ports);
    const off = () => dice.below(61) / 2 - 15;
    return { x: (places[card].x + rect.x + 6) * start.zoom + start.x + 40 + off(), y: (places[card].y + rect.y + 6) * start.zoom + start.y + 20 + off() };
  };
  const hand = new Hand(dice, dice.is(2), place);
  const pressed = hand.press();
  const step = (): LinkStep => {
    if (dice.is(5)) return { does: 'frame' };
    if (dice.is(25)) return { does: 'remove' };
    if (dice.is(12)) return { does: 'card', at: near() };
    if (hand.down.length && !dice.is(8)) return { does: 'move', ...hand.move() };
    return hand.down.length ? { does: 'lift', ...hand.lift() } : { does: 'frame' };
  };
  return [start, places, ports, Object.keys(places).filter(() => dice.is(4)), pressed, from, Array.from({ length: 12 }, step)];
};

// The keys.

interface Modifiers { ctrl: boolean; meta: boolean; shift: boolean; alt: boolean }
type KeyEvent =
  | { does: 'down' | 'up'; key: string; code: string; modifiers: Modifiers; target: 'field' | 'button' | 'other' }
  | { does: 'pointer'; modifiers: Modifiers }
  | { does: 'forget' };

/** Whether the key is held after each event, and whether the browser was kept from it. */
const keys = async (watched: string, events: KeyEvent[]) => {
  const page = new Page();
  const document = new Target();
  return page.play(async () => {
    let isHeld = false;
    const shared = React as unknown as Record<string, { H: unknown }>;
    const dispatcher = shared.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
    const before = dispatcher.H;
    dispatcher.H = {
      useState: () => [isHeld, (next: boolean) => { isHeld = next; }],
      useRef: (current: unknown) => ({ current }),
      // The library is compiled with a cache of what it drew. It is empty here.
      useMemoCache: (size: number) => Array.from({ length: size }, () => Symbol.for('react.memo_cache_sentinel')),
      useEffect: (effect: () => unknown) => { effect(); },
    };
    try {
      useKeyPress(watched, { target: document as never });
    } finally {
      dispatcher.H = before;
    }
    return events.map((event) => {
      let isPrevented = false;
      if (event.does === 'forget') {
        page.window.tell('blur', {});
      } else {
        const { ctrl, meta, shift, alt } = event.modifiers;
        const flags = { ctrlKey: ctrl, metaKey: meta, shiftKey: shift, altKey: alt };
        if (event.does === 'pointer') {
          page.window.tell('pointerdown', { ...flags, pointerType: 'mouse' });
        } else {
          const nodeName = { field: 'INPUT', button: 'BUTTON', other: 'DIV' }[event.target];
          const target = { nodeType: 1, nodeName, hasAttribute: () => false, closest: () => null };
          document.tell(`key${event.does}`, { ...flags, key: event.key, code: event.code, target, preventDefault: () => { isPrevented = true; } });
        }
      }
      return { isHeld, isPrevented };
    });
  }, document);
};

/** The keys of a board, with what each writes with Shift. */
const board = [['Space', ' ', ' '], ['ControlLeft', 'Control', 'Control'], ['ControlRight', 'Control', 'Control'], ['MetaLeft', 'Meta', 'Meta'], ['ShiftLeft', 'Shift', 'Shift'], ['AltLeft', 'Alt', 'Alt'], ['KeyA', 'a', 'A'], ['Digit1', '1', '!'], ['', 'é', 'É']];

const keyInput = (dice: Dice): [string, KeyEvent[]] => {
  const watched = dice.one(['Space', 'Control', 'Meta', 'ShiftLeft', 'Shift', 'Alt', 'a']);
  const down = new Set<string>();
  const isDown = (name: string) => [...down].some((code) => code.startsWith(name));
  // Now and then an event that nobody hears: what is held is another thing than what was told.
  const modifiers = (): Modifiers => ({ ctrl: isDown('Control'), meta: isDown('Meta'), shift: isDown('Shift'), alt: isDown('Alt') });
  const step = (): KeyEvent => {
    if (dice.is(14)) return { does: 'forget' };
    if (dice.is(8)) down.clear();
    if (dice.is(8)) return { does: 'pointer', modifiers: modifiers() };
    const [code, plain, shifted] = dice.one(board);
    const isUp = down.has(code) && !dice.is(4);
    if (isUp) down.delete(code);
    else down.add(code);
    const now = modifiers();
    return { does: isUp ? 'up' : 'down', key: now.shift ? shifted : plain, code, modifiers: now, target: dice.one(['other', 'other', 'other', 'field', 'button'] as const) };
  };
  return [watched, Array.from({ length: 14 }, step)];
};

const stroke = (does: 'down' | 'up', key: string, code: string, held: Partial<Modifiers> = {}): KeyEvent => (
  { does, key, code, modifiers: { ctrl: false, meta: false, shift: false, alt: false, ...held }, target: 'other' });
const SPACE = [stroke('down', ' ', 'Space'), stroke('up', ' ', 'Space')];
/** Another key came and went before. When one is thought to be down still, the last key is not held alone. */
const seldomKeys: [string, KeyEvent[]][] = [
  // With Shift a held key repeats with another name, and goes up with that.
  ['Space', [
    stroke('down', 'a', 'KeyA'), stroke('down', 'Shift', 'ShiftLeft', { shift: true }), stroke('down', 'A', 'KeyA', { shift: true }),
    stroke('up', 'A', 'KeyA', { shift: true }), stroke('up', 'Shift', 'ShiftLeft'), ...SPACE,
  ]],
  // And it goes up with the first name, after Shift.
  ['Space', [
    stroke('down', 'a', 'KeyA'), stroke('down', 'Shift', 'ShiftLeft', { shift: true }), stroke('down', 'A', 'KeyA', { shift: true }),
    stroke('up', 'Shift', 'ShiftLeft'), stroke('up', 'a', 'KeyA'), ...SPACE,
  ]],
  // It goes up with another name than it came down with.
  ['Space', [
    stroke('down', 'a', 'KeyA'), stroke('down', 'Shift', 'ShiftLeft', { shift: true }), stroke('up', 'A', 'KeyA', { shift: true }),
    stroke('up', 'Shift', 'ShiftLeft'), ...SPACE,
  ]],
  // One that does not say where it is on the keyboard.
  ['Space', [stroke('down', 'é', ''), stroke('up', 'é', ''), ...SPACE]],
  // The end of the watched key ends every other one that is no modifier.
  ['Control', [
    stroke('down', 'Control', 'ControlLeft', { ctrl: true }), stroke('down', 'a', 'KeyA', { ctrl: true }), stroke('up', 'Control', 'ControlLeft'),
    stroke('down', 'Control', 'ControlLeft', { ctrl: true }), stroke('up', 'Control', 'ControlLeft'),
  ]],
  // The watched key takes another name while it is down, and goes up with that.
  ['a', [
    stroke('down', 'a', 'KeyA'), stroke('down', 'b', 'KeyA'), stroke('up', 'b', 'KeyA'), stroke('down', 'c', 'KeyC'), stroke('up', 'c', 'KeyC'),
    stroke('down', 'a', 'KeyA'), stroke('up', 'a', 'KeyA'),
  ]],
  ['Space', [stroke('down', 'Space', 'Meta'), stroke('down', '', 'Meta'), stroke('up', '', ''), ...SPACE]],
  // Shift is down all the while, so the key never counts.
  ['Space', [
    stroke('down', 'Shift', 'ShiftLeft', { shift: true }), ...[1, 2].flatMap(() => [stroke('down', ' ', 'Space', { shift: true }), stroke('up', ' ', 'Space', { shift: true })]),
    stroke('up', 'Shift', 'ShiftLeft'), ...SPACE,
  ]],
  // The end of Cmd ends every other key too.
  ['Space', [
    stroke('down', 'a', 'KeyA'), stroke('down', 'Meta', 'MetaLeft', { meta: true }), stroke('up', 'Meta', 'MetaLeft'), ...SPACE,
  ]],
];

// What a press takes hold of.

interface PressFacts { button: number; isCtrl: boolean; isSpaceHeld: boolean; isLinking: boolean; isOnCard: boolean; isOnLine: boolean; isInNopan: boolean }

const movesCanvas = async ({ button, isCtrl, isSpaceHeld, isLinking, isOnCard, isOnLine, isInNopan }: PressFacts) => new Page().play(async () => {
  const target = new FakeElement();
  target.classes = [...(isOnCard ? ['react-flow__node'] : []), ...(isOnLine ? ['react-flow__edge'] : []), ...(isInNopan ? ['nopan'] : [])];
  const filter = createFilter({
    panActivationKeyPressed: isSpaceHeld, zoomActivationKeyPressed: false, zoomOnScroll: false, zoomOnPinch: true, panOnDrag: true, panOnScroll: true, zoomOnDoubleClick: false,
    userSelectionActive: false, noWheelClassName: 'nowheel', noPanClassName: 'nopan', lib: 'react', connectionInProgress: isLinking,
  });
  return filter(Object.assign(new FakeMouseEvent(), { type: 'mousedown', button, ctrlKey: isCtrl, target }) as never);
});

const both = [false, true];
const presses = [0, 1, 2, 3].flatMap((button) => both.flatMap((isCtrl) => both.flatMap((isSpaceHeld) => both.flatMap((isLinking) => both.flatMap((isOnCard) => both.flatMap((isOnLine) => (
  both.map((isInNopan): [PressFacts] => [{ button, isCtrl, isSpaceHeld, isLinking, isOnCard, isOnLine, isInNopan }]))))))));

const byMouse = (does: Gesture, x: number, y: number): CardStep => {
  const mouse = [{ finger: null, client: { x, y } }];
  return { does, isInside: true, changed: mouse, down: mouse };
};
const byFingers = (does: Gesture, changed: number[], down: number[], x: number): CardStep => {
  const at = (finger: number): Pointer => ({ finger, client: { x: x + finger * 10, y: 300 } });
  return { does, isInside: true, changed: changed.map(at), down: down.map(at) };
};
/** What a random hand seldom does. */
const seldom: [View, XYPosition, CardStep[]][] = [
  // At the left edge: the canvas moves along by 15 with the second move, and the mouse goes just as far, or not at all.
  [{ x: 0, y: 0, zoom: 1 }, { x: 0, y: 200 }, [byMouse('press', 40, 300), byMouse('move', 100, 300), byMouse('move', 85, 300), { does: 'frame' }, byMouse('lift', 85, 300)]],
  [{ x: 0, y: 0, zoom: 1 }, { x: 0, y: 200 }, [byMouse('press', 40, 300), byMouse('move', 100, 300), byMouse('move', 100, 300), byMouse('lift', 100, 300)]],
  // Just as far as a press may go, and then a little farther.
  [{ x: 0, y: 0, zoom: 1 }, { x: 300, y: 200 }, [byMouse('press', 400, 300), byMouse('move', 404, 300), byMouse('move', 404, 300), byMouse('lift', 404, 300)]],
  [{ x: 0, y: 0, zoom: 1 }, { x: 300, y: 200 }, [byMouse('press', 400, 300), byMouse('move', 404.5, 300), byMouse('move', 410, 300), byMouse('lift', 410, 300)]],
  // Taken away for the second time, while the mouse still holds it at the edge.
  [{ x: 0, y: 0, zoom: 1 }, { x: 0, y: 200 }, [
    byMouse('press', 80, 300), { does: 'remove' }, { does: 'return' }, byMouse('move', 60, 300), byMouse('move', 50, 300), { does: 'frame' },
    { does: 'remove' }, { does: 'frame' }, { does: 'return' }, { does: 'frame' }, byMouse('lift', 50, 300),
  ]],
  // Two fingers give the drag up, and the card goes back to where the last one left it.
  [{ x: 0, y: 0, zoom: 1 }, { x: 300, y: 200 }, [
    byFingers('press', [1], [1], 400), byFingers('move', [1], [1], 420), byFingers('move', [1], [1], 450), byFingers('lift', [1], [], 450),
    { does: 'moved', at: { x: 10, y: 20 } }, byFingers('press', [1, 2], [1, 2], 400), byFingers('move', [1, 2], [1, 2], 430), byFingers('lift', [1, 2], [], 430),
  ]],
  // A second finger comes and goes, and the first still holds the card.
  [{ x: 0, y: 0, zoom: 1 }, { x: 300, y: 200 }, [
    byFingers('press', [1], [1], 400), byFingers('move', [1], [1], 420), byFingers('move', [1], [1], 450), byFingers('press', [2], [1, 2], 450),
    byFingers('lift', [2], [1], 450), byFingers('move', [1], [1], 480), byFingers('move', [1], [1], 500), byFingers('lift', [1], [], 500),
  ]],
];

export default {
  'flow-press': { call: movesCanvas, inputs: presses },
  'flow-pan': { call: pan, inputs: samples(1, panInput) },
  'flow-drag': { call: drag, inputs: [...seldom, ...samples(2, dragInput)] },
  'flow-link': { call: link, inputs: samples(3, linkInput) },
  'flow-keys': { call: keys, inputs: [...seldomKeys, ...samples(4, keyInput)] },
};
