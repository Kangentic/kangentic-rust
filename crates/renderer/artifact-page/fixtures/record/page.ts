// A small stand-in for the browser, so viewer.ts runs in the recorder. src/viewer/fake.rs is the same
// stand-in for the port, and both have to place an element, focus it and time a frame the same way.

export type Step = { do: string; [key: string]: unknown };
export type Scenario = { query: string; reducedMotion?: boolean; cannotMove?: boolean; steps: Step[] };

export const TOKEN = 'ab12'.repeat(12);
const ORIGIN = 'http://127.0.0.1:7000/';
const FRAME_MS = 16;
const HEADER_HEIGHT = 36;
const TIME_ORIGIN = 1_798_000_001_234.5;
/** How many pixels a letter of a title is wide. */
const LETTER_WIDTH = 8;

type Listener = (event: FakeEvent) => void;
type Listening = { type: string; listener: Listener; capture: boolean; once: boolean };

const kebab = (name: string): string => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);

class FakeEvent {
  currentTarget: unknown = null;
  prevented = false;
  stopped = false;
  stoppedAtOnce = false;
  constructor(readonly type: string, readonly target: unknown, readonly bubbles: boolean, details: Record<string, unknown> = {}) {
    Object.assign(this, details);
  }
  preventDefault(): void { this.prevented = true; }
  stopPropagation(): void { this.stopped = true; }
  stopImmediatePropagation(): void { this.stopped = true; this.stoppedAtOnce = true; }
}

class Listens {
  readonly listening: Listening[] = [];
  addEventListener(type: string, listener: Listener, options?: boolean | { capture?: boolean; once?: boolean }): void {
    const { capture = false, once = false } = typeof options === 'object' ? options : { capture: options === true };
    this.listening.push({ type, listener, capture, once });
  }
  hear(event: FakeEvent, capture: boolean): void {
    for (const entry of [...this.listening]) {
      if (entry.type !== event.type || entry.capture !== capture || event.stoppedAtOnce) continue;
      if (entry.once) this.listening.splice(this.listening.indexOf(entry), 1);
      event.currentTarget = this;
      entry.listener(event);
    }
  }
}

class FakeText {
  parent: FakeElement | null = null;
  constructor(readonly text: string) {}
}

type FakeNode = FakeElement | FakeText;

class FakeElement extends Listens {
  parent: FakeElement | null = null;
  nodes: FakeNode[] = [];
  readonly attributes = new Map<string, string>();
  readonly styles = new Map<string, string>();
  readonly ownWindow = {
    frame: this,
    postMessage: (data: unknown, origin: string): void => { this.page.log.push(['post', this.src, data, origin]); },
  };
  readonly dataset: Record<string, string | undefined>;
  readonly style: Record<string, unknown>;

  constructor(readonly page: FakePage, readonly tag: string) {
    super();
    const { attributes, styles } = this;
    this.dataset = new Proxy({}, {
      get: (_, name) => attributes.get(`data-${kebab(String(name))}`),
      set: (_, name, value) => { attributes.set(`data-${kebab(String(name))}`, String(value)); return true; },
      deleteProperty: (_, name) => { attributes.delete(`data-${kebab(String(name))}`); return true; },
    });
    const setProperty = (name: string, value: string): void => {
      if (value === '') styles.delete(name);
      else styles.set(name, value);
    };
    this.style = new Proxy({}, {
      get: (_, name) => (name === 'setProperty' ? setProperty : styles.get(kebab(String(name))) ?? ''),
      set: (_, name, value) => { setProperty(kebab(String(name)), String(value)); return true; },
    });
  }

  getAttribute(name: string): string | null { return this.attributes.get(name) ?? null; }
  setAttribute(name: string, value: string): void { this.attributes.set(name, String(value)); }
  removeAttribute(name: string): void { this.attributes.delete(name); }
  hasAttribute(name: string): boolean { return this.attributes.has(name); }
  toggleAttribute(name: string, on: boolean): void {
    if (on) this.setAttribute(name, '');
    else this.removeAttribute(name);
  }
  /** Only the dots have any: the fade always, and the breath while they breathe. What the breath starts at is logged. */
  getAnimations({ subtree }: { subtree: boolean }): object[] {
    const { log } = this.page;
    if (!subtree || !this.hasAttribute('data-breathes')) {
      log.push(['breath', null]);
      return [{}];
    }
    const breath = new FakeCssAnimation();
    Object.defineProperty(breath, 'startTime', { set: (start: number) => log.push(['breath', start]) });
    return [{ set startTime(_: number) { throw new Error('the fade keeps its own start'); } }, breath];
  }
  get className(): string { return this.getAttribute('class') ?? ''; }
  set className(value: string) { this.setAttribute('class', value); }
  get title(): string { return this.getAttribute('title') ?? ''; }
  set title(value: string) { this.setAttribute('title', value); }
  get type(): string { return this.getAttribute('type') ?? ''; }
  set type(value: string) { this.setAttribute('type', value); }
  get width(): string { return this.getAttribute('width') ?? ''; }
  set width(value: string) { this.setAttribute('width', value); }
  get src(): string { return this.getAttribute('src') ?? ''; }
  set src(value: string) { this.setAttribute('src', value); }
  get hidden(): boolean { return this.attributes.has('hidden'); }
  set hidden(value: boolean) {
    if (value) this.setAttribute('hidden', '');
    else this.removeAttribute('hidden');
  }
  get classList(): { add: (name: string) => void; remove: (...names: string[]) => void } {
    const names = (): string[] => this.className.split(' ').filter(Boolean);
    return {
      add: (name) => { this.className = [...names().filter((other) => other !== name), name].join(' '); },
      remove: (...removed) => { this.className = names().filter((name) => !removed.includes(name)).join(' '); },
    };
  }

  get children(): FakeElement[] { return this.nodes.filter((node) => node instanceof FakeElement); }
  get firstElementChild(): FakeElement | null { return this.children[0] ?? null; }
  get nextElementSibling(): FakeElement | null {
    const siblings = this.parent?.children ?? [];
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  get parentElement(): FakeElement | null { return this.parent; }
  get isConnected(): boolean { return this.page.root.contains(this); }
  get contentWindow(): unknown { return this.isConnected ? this.ownWindow : null; }
  set textContent(text: string) { this.replaceChildren(new FakeText(text)); }

  append(...added: FakeNode[]): void {
    for (const node of added) {
      this.page.detach(node);
      node.parent = this;
      this.nodes.push(node);
    }
  }
  replaceChildren(...added: FakeNode[]): void {
    for (const node of [...this.nodes]) this.page.detach(node);
    this.append(...added);
  }
  remove(): void { this.page.detach(this); }
  moveBefore(node: FakeElement, before: FakeElement | null): void {
    // Unlike append, it keeps the focus.
    this.nodes.splice(this.nodes.indexOf(node), 1);
    this.nodes.splice(before ? this.nodes.indexOf(before) : this.nodes.length, 0, node);
  }
  contains(node: unknown): boolean {
    for (let up = node instanceof FakeElement ? node : null; up; up = up.parent) if (up === this) return true;
    return false;
  }
  hasClass(name: string): boolean { return this.className.split(' ').includes(name); }
  closest(selector: string): FakeElement | null {
    const [, name, unsent] = /^\.([a-z-]+)(:not\(\[data-pending\]\))?$/.exec(selector) ?? [];
    if (!name) throw new Error(`no such selector here: ${selector}`);
    for (let up: FakeElement | null = this; up; up = up.parent) if (up.hasClass(name) && !(unsent && up.attributes.has('data-pending'))) return up;
    return null;
  }
  querySelector(selector: string): FakeElement | null {
    const number = /^\.mark-badge\[data-number="(.*)"\]:not\(\[data-pending\]\)$/.exec(selector)?.[1];
    if (number === undefined) throw new Error(`no such selector here: ${selector}`);
    return this.all().find((node) => node.hasClass('mark-badge') && node.getAttribute('data-number') === number && !node.attributes.has('data-pending')) ?? null;
  }
  matches(): boolean { return this.page.focusVisible; }
  /** This element and everything in it, in document order. */
  all(): FakeElement[] { return [this, ...this.children.flatMap((child) => child.all())]; }

  get clientWidth(): number { return this.page.canvas.hidden ? 0 : this.page.width; }
  get clientHeight(): number { return this.page.canvas.hidden ? 0 : this.page.height; }
  offset(): [number, number] {
    if (this.page.width === 0) return [0, 0];
    switch (this.className) {
      case 'board-actions':
        if (this.closest('.board-side-tab')) return [84, 92];
        return this.hasAttribute('data-icons') ? [92, 28] : [180, 28];
      case 'board-title': return [(this.nodes[0] as FakeText).text.length * LETTER_WIDTH, 20];
      case 'board-status': return this.hasAttribute('data-icon-only') ? [18, 18] : [74, 18];
      case 'board-fidelity': return [70, 18];
      case 'viewer-tip': return [180, 24];
      default: return [0, 0];
    }
  }
  get offsetWidth(): number { return this.offset()[0]; }
  get offsetHeight(): number { return this.offset()[1]; }
  getBoundingClientRect(): { left: number; top: number; width: number; height: number; right: number; bottom: number } {
    const [left, top, width, height] = this.page.bounds(this);
    return { left, top, width, height, right: left + width, bottom: top + height };
  }
  focus(): void { this.page.focus(this); }
  setPointerCapture(pointer: number): void { this.page.log.push(['capture', pointer]); }
  decode(): Promise<void> {
    return new Promise((resolve, reject) => { this.page.pictures.push((ok) => (ok ? resolve() : reject(new Error('no picture')))); });
  }

  html(): string {
    const styles = [...this.styles].sort(([left], [right]) => (left < right ? -1 : 1)).map(([name, value]) => `${name}:${value}`).join(';');
    const attributes = [...this.attributes].sort(([left], [right]) => (left < right ? -1 : 1)).map(([name, value]) => ` ${name}="${value}"`).join('');
    const inside = this.nodes.map((node) => (node instanceof FakeText ? node.text : node.html())).join('');
    return `<${this.tag}${attributes}${styles && ` style="${styles}"`}>${inside}</${this.tag}>`;
  }
}

class FakeCssAnimation {}
class FakeButton { static [Symbol.hasInstance](value: unknown): boolean { return value instanceof FakeElement && value.tag === 'button'; } }
class FakeFrame { static [Symbol.hasInstance](value: unknown): boolean { return value instanceof FakeElement && value.tag === 'iframe'; } }
class FakeKeyboardEvent { static [Symbol.hasInstance](value: unknown): boolean { return value instanceof FakeEvent && value.type.startsWith('key'); } }
class FakeWheelEvent { static readonly DOM_DELTA_PIXEL = 0; }

class FakePage {
  readonly log: unknown[] = [];
  readonly root = new FakeElement(this, 'html');
  readonly body = new FakeElement(this, 'body');
  readonly canvas = new FakeElement(this, 'div');
  readonly layer = new FakeElement(this, 'div');
  readonly designerDots = new FakeElement(this, 'div');
  readonly pdf = new FakeElement(this, 'iframe');
  readonly window = new Listens();
  width = 1000;
  height = 700;
  active: FakeElement = this.body;
  focusVisible = false;
  now = 0;
  count = 0;
  timers: { id: number; due: number; run: () => void }[] = [];
  frames: { id: number; run: (now: number) => void }[] = [];
  requests: { url: string; answer: (status: number, text: string) => void; cut: () => void }[] = [];
  pictures: ((ok: boolean) => void)[] = [];
  resized: () => void = () => undefined;

  constructor() {
    this.root.append(this.body);
    this.body.append(this.canvas, this.pdf);
    this.canvas.append(this.designerDots, this.layer);
    this.canvas.setAttribute('id', 'canvas');
    this.layer.setAttribute('id', 'layer');
    this.designerDots.setAttribute('id', 'designer-dots');
    this.pdf.setAttribute('id', 'document');
    this.pdf.hidden = true;
  }

  detach(node: FakeNode): void {
    if (!node.parent) return;
    // Chromium tells a focused element that it loses the focus just before it takes it out.
    if (node instanceof FakeElement && node.contains(this.active)) {
      const last = this.active;
      this.active = this.body;
      this.dispatch(new FakeEvent('blur', last, false));
    }
    node.parent.nodes.splice(node.parent.nodes.indexOf(node), 1);
    node.parent = null;
  }

  focus(node: FakeElement): void {
    if (node === this.active || !node.isConnected) return;
    for (let up: FakeElement | null = node; up; up = up.parent) if (up.getAttribute('data-hidden') === 'true') return;
    const last = this.active;
    this.active = node;
    this.dispatch(new FakeEvent('blur', last, false));
    this.dispatch(new FakeEvent('focus', node, false));
  }

  /** Left, top, width and height on screen. */
  bounds(node: FakeElement): [number, number, number, number] {
    if (this.canvas.hidden || !node.isConnected) return [0, 0, 0, 0];
    if (node === this.canvas) return [0, 0, this.width, this.height];
    const section = node.closest('.board');
    const moved = /^translate\((.*)px, (.*)px\) scale\((.*)\)$/.exec(this.layer.styles.get('transform') ?? '');
    if (!section || !moved) return [0, 0, 0, 0];
    const [viewX, viewY, zoom] = moved.slice(1).map(Number);
    const size = (element: FakeElement | undefined, name: string): number => Number.parseFloat(element?.styles.get(name) ?? '0');
    const width = size(section, 'width');
    const height = size(section.all().find((inner) => inner.tag === 'iframe'), 'height');
    const place = (x: number, y: number, wide: number, high: number): [number, number, number, number] =>
      [viewX + (size(section, 'left') + x) * zoom, viewY + (size(section, 'top') + y) * zoom, wide * zoom, high * zoom];
    if (node.tag === 'iframe' || node.className === 'board-frame') return place(0, HEADER_HEIGHT, width, height);
    if (node.tag === 'button') {
      const index = ['board-action board-fit', 'board-action board-copy', 'board-action board-play'].indexOf(node.className);
      return node.closest('.board-side-tab') ? place(width + 2, HEADER_HEIGHT + index * 30, 84, 28) : place(width - 180 + index * 60, 4, 58, 24);
    }
    return place(0, 0, width, HEADER_HEIGHT + height);
  }

  dispatch(event: FakeEvent): FakeEvent {
    const path: Listens[] = [];
    for (let up = event.target instanceof FakeElement ? event.target : null; up; up = up.parent) path.push(up);
    if (event.bubbles) {
      this.window.hear(event, true);
      path.push(this.window);
    }
    for (const place of event.bubbles ? path : path.slice(0, 1)) if (!event.stopped) place.hear(event, false);
    return event;
  }

  globals(scenario: Scenario): Record<string, unknown> {
    const setTimer = (run: () => void, wait: number): number => {
      this.count += 1;
      this.timers.push({ id: this.count, due: this.now + wait, run });
      return this.count;
    };
    Object.assign(this.window, {
      setTimeout: setTimer,
      clearTimeout: (id: number) => { this.timers = this.timers.filter((timer) => timer.id !== id); },
      requestAnimationFrame: (run: (now: number) => void) => { this.count += 1; this.frames.push({ id: this.count, run }); return this.count; },
      cancelAnimationFrame: (id: number) => { this.frames = this.frames.filter((frame) => frame.id !== id); },
      matchMedia: () => ({ matches: scenario.reducedMotion === true }),
    });
    Object.defineProperty(this.window, 'innerWidth', { get: () => this.width });
    Object.defineProperty(this.window, 'innerHeight', { get: () => this.height });
    const page = this;
    return {
      window: this.window,
      document: {
        documentElement: this.root,
        body: this.body,
        get activeElement() { return page.active; },
        getElementById: (id: string) => this.root.all().find((node) => node.getAttribute('id') === id) ?? null,
        createElement: (tag: string) => new FakeElement(this, tag),
        createElementNS: (_: string, tag: string) => new FakeElement(this, tag),
        createTextNode: (text: string) => new FakeText(text),
      },
      location: { search: scenario.query, href: `${ORIGIN}viewer/index.html${scenario.query}` },
      performance: { now: () => this.now, timeOrigin: TIME_ORIGIN },
      ResizeObserver: class { constructor(resized: () => void) { page.resized = resized; } observe(): void { /* The first size is a step. */ } },
      CSS: { supports: (_: string, color: string) => color.startsWith('#') || color.startsWith('rgb(') || color === 'white' },
      Image: class { constructor() { return new FakeElement(page, 'img'); } },
      CSSAnimation: FakeCssAnimation,
      Element: FakeElement,
      HTMLElement: FakeElement,
      HTMLButtonElement: FakeButton,
      HTMLIFrameElement: FakeFrame,
      Date: { now: () => TIME_ORIGIN + this.now },
      KeyboardEvent: FakeKeyboardEvent,
      WheelEvent: FakeWheelEvent,
      fetch: (url: string, { cache }: { cache: string }) => {
        this.log.push(['fetch', url, cache]);
        return new Promise((resolve, reject) => {
          this.requests.push({
            url,
            answer: (status, text) => resolve({ status, ok: status >= 200 && status < 300, text: async () => text, json: async () => JSON.parse(text) as unknown }),
            cut: () => reject(new Error('cut off')),
          });
        });
      },
    };
  }
}

const settle = (): Promise<void> => new Promise((resolve) => { setImmediate(resolve); });

async function advance(page: FakePage, wait: number): Promise<void> {
  const end = page.now + wait;
  for (;;) {
    const timer = page.timers.reduce<FakePage['timers'][number] | null>((first, next) => (!first || next.due < first.due ? next : first), null);
    const frameAt = page.frames.length > 0 ? (Math.floor(page.now / FRAME_MS) + 1) * FRAME_MS : Infinity;
    const next = Math.min(timer?.due ?? Infinity, frameAt);
    if (next > end) break;
    page.now = Math.max(page.now, next);
    if (timer && timer.due <= frameAt) {
      page.timers = page.timers.filter((other) => other !== timer);
      timer.run();
    } else {
      // A frame asked for during a frame is the next one's.
      for (const frame of page.frames.splice(0)) frame.run(page.now);
    }
    await settle();
  }
  page.now = end;
}

type Commands = Record<string, (...values: unknown[]) => unknown>;

async function take(page: FakePage, commands: Commands, step: Step): Promise<void> {
  const nth = (nodes: FakeElement[], index: unknown): FakeElement | undefined => (nodes.length > 0 && typeof index === 'number' ? nodes[index % nodes.length] : undefined);
  /** The element a step names by its exact class, or by its tag or id. */
  const target = (): FakeElement | undefined => {
    if (step.on === undefined || step.on === 'canvas') return page.canvas;
    return nth(page.body.all().filter((node) => (step.on === 'iframe' ? node.tag === 'iframe' && node !== page.pdf : node.className === step.on)), step.nth ?? 0);
  };
  const details = Object.fromEntries(Object.entries(step).filter(([key]) => !['do', 'on', 'nth', 'type'].includes(key)));
  const send = (type: string, at: unknown, bubbles = true): void => {
    const event = page.dispatch(new FakeEvent(type, at, bubbles, details));
    if (event.prevented) page.log.push(['prevented', type]);
  };
  switch (step.do) {
    case 'call': {
      const command = String(step.command);
      const answer = commands[command](...(step.with as unknown[]));
      if (answer instanceof Promise) void answer.then((value) => page.log.push(['answer', command, value]));
      else page.log.push(['answer', command, answer ?? null]);
      return;
    }
    case 'pump': {
      const pump = (): void => { void (commands.next() as Promise<unknown>).then((events) => { page.log.push(['events', events]); pump(); }); };
      pump();
      return;
    }
    case 'advance': return advance(page, Number(step.wait));
    case 'resize':
      page.width = Number(step.width);
      page.height = Number(step.height);
      page.resized();
      return;
    case 'answer': {
      const index = page.requests.findIndex((request) => request.url.includes(String(step.url)));
      if (index === -1) return;
      const [request] = page.requests.splice(index, 1);
      if (step.status === 'cut') request.cut();
      else request.answer(Number(step.status), String(step.text));
      return;
    }
    case 'load': {
      const frame = target();
      if (frame) page.dispatch(new FakeEvent('load', frame, false));
      return;
    }
    case 'message': {
      const from = step.from === 'stranger' ? undefined : nth(page.body.all().filter((node) => node.tag === 'iframe' && node !== page.pdf), step.from);
      page.window.hear(new FakeEvent('message', page.window, false, { source: from?.contentWindow ?? {}, data: step.data }), false);
      return;
    }
    case 'focus':
      page.focusVisible = step.visible === true;
      target()?.focus();
      page.focusVisible = false;
      return;
    case 'picture':
      page.pictures.shift()?.(step.ok === true);
      return;
    case 'blurWindow':
      page.window.hear(new FakeEvent('blur', page.window, false), false);
      return;
    case 'event': {
      const at = step.on === 'active' ? page.active : target();
      if (at) send(String(step.type), at, !['pointerenter', 'pointerleave'].includes(String(step.type)));
      return;
    }
    case 'page':
      page.log.push(['page', page.root.html()]);
      return;
    default: throw new Error(`no such step: ${step.do}`);
  }
}

/** What shows the most, logged after a step that changed it. */
function glance(page: FakePage): string {
  const read = (node: FakeElement, name: string): string => node.styles.get(name) ?? '';
  const { active, canvas, layer } = page;
  const state = ['tool', 'marking', 'panning'].map((name) => canvas.getAttribute(`data-${name}`) ?? '-').join(' ');
  const root = ['viewer-state', 'still', 'still-height', 'still-width', 'still-reason'].map((name) => page.root.getAttribute(`data-${name}`) ?? '-').join(' ');
  return [read(layer, 'transform'), read(canvas, 'background-position'), `${active.tag}.${active.className}`, state, root, `${layer.all().length} ${page.body.children.length}`].join(' | ');
}

export async function play(load: () => Promise<unknown>, scenario: Scenario): Promise<unknown[]> {
  const page = new FakePage();
  if (scenario.cannotMove) Object.defineProperty(page.layer, 'moveBefore', { value: undefined });
  const globals = page.globals(scenario);
  const before = Object.keys(globals).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
  for (const [name, value] of Object.entries(globals)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  try {
    await load();
    await settle();
    const commands = (page.window as unknown as Record<string, Commands>).__kngViewer;
    let last = '';
    for (const [index, step] of scenario.steps.entries()) {
      page.log.push(index);
      await take(page, commands, step);
      await settle();
      const shown = glance(page);
      if (shown !== last) page.log.push(shown);
      last = shown;
    }
    return page.log;
  } finally {
    for (const [name, descriptor] of before) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
}
