// A page with no browser, so the original terminal can be opened, typed into and clicked while it is
// recorded. It holds elements, events that bubble, and a clock that moves only when it is told to.
// Import it before xterm: xterm reads the browser and the system while it loads.

type Listener = (event: PageEvent) => unknown;

export interface PageEvent extends Record<string, unknown> {
  type: string;
  defaultPrevented: boolean;
  isStopped: boolean;
}

const CHAR_SIZE = { width: 10, ascent: 16, descent: 4 };
/** What a character measures, so what a cell is: 10 by 20 pixels. */
export const CELL = { width: CHAR_SIZE.width, height: CHAR_SIZE.ascent + CHAR_SIZE.descent };

class EventSource {
  listeners: { type: string; listener: Listener }[] = [];

  addEventListener(type: string, listener: Listener): void {
    if (!this.listeners.some((entry) => entry.type === type && entry.listener === listener)) this.listeners.push({ type, listener });
  }

  removeEventListener(type: string, listener: Listener): void {
    this.listeners = this.listeners.filter((entry) => entry.type !== type || entry.listener !== listener);
  }
}

class ClassList {
  names = new Set<string>();
  add(...names: string[]): void { names.forEach((name) => this.names.add(name)); }
  remove(...names: string[]): void { names.forEach((name) => this.names.delete(name)); }
  contains(name: string): boolean { return this.names.has(name); }
  toggle(name: string, force = !this.names.has(name)): boolean {
    if (force) this.names.add(name);
    else this.names.delete(name);
    return force;
  }
}

/** What a canvas is drawn with, when a recording needs more than the size of a letter. */
export const contexts: { make?: (canvas: PageElement, kind: string) => object | undefined } = {};

export class PageElement extends EventSource {
  parentNode: PageElement | null = null;
  children: PageElement[] = [];
  classList = new ClassList();
  style: Record<string, unknown> = { setProperty: () => undefined };
  dataset: Record<string, string> = {};
  textContent = '';
  value = '';
  selectionStart = 0;
  selectionEnd = 0;
  isConnected = true;
  offsetWidth = CELL.width;
  offsetHeight = CELL.height;

  constructor(readonly tagName: string) { super(); }

  get ownerDocument(): typeof page { return page; }
  get parentElement(): PageElement | null { return this.parentNode; }
  get className(): string { return [...this.classList.names].join(' '); }
  set className(names: string) { this.classList.names = new Set(names.split(' ').filter(Boolean)); }
  appendChild(child: PageElement): PageElement {
    for (const added of child.tagName === '#fragment' ? child.children : [child]) {
      added.remove();
      added.parentNode = this;
      this.children.push(added);
    }
    return child;
  }
  append(...children: PageElement[]): void { children.forEach((child) => this.appendChild(child)); }
  insertBefore(child: PageElement): PageElement { return this.appendChild(child); }
  removeChild(child: PageElement): void { child.remove(); }
  replaceChildren(...children: PageElement[]): void { this.children = []; this.append(...children); }
  remove(): void {
    if (this.parentNode) this.parentNode.children = this.parentNode.children.filter((child) => child !== this);
    this.parentNode = null;
  }
  setAttribute(): void {}
  removeAttribute(): void {}
  contains(other: PageElement): boolean {
    for (let at: PageElement | null = other; at; at = at.parentNode) if (at === this) return true;
    return false;
  }
  dispatchEvent(event: { type: string }): void { dispatch(this, event.type, event); }
  getAttribute(): null { return null; }
  getBoundingClientRect(): object { return { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 }; }
  select(): void { this.selectionStart = 0; this.selectionEnd = this.value.length; }
  focus(): void {
    if (page.activeElement === this) return;
    page.activeElement = this;
    dispatch(this, 'focus', {});
  }
  blur(): void {
    if (page.activeElement !== this) return;
    page.activeElement = null;
    dispatch(this, 'blur', {});
  }
  getContext(kind: string): object {
    return contexts.make?.(this, kind) ?? {
      font: '',
      fillStyle: '',
      measureText: () => ({ width: CHAR_SIZE.width, fontBoundingBoxAscent: CHAR_SIZE.ascent, fontBoundingBoxDescent: CHAR_SIZE.descent }),
      createLinearGradient: () => ({}),
      fillRect: () => undefined,
      getImageData: () => ({ data: [0, 0, 0, 255] }),
    };
  }
}

/** Sends an event to an element and everything around it, up to the document. */
export function dispatch(target: PageElement | typeof page, type: string, fields: Record<string, unknown>): PageEvent {
  const path: EventSource[] = [];
  if (target instanceof PageElement) for (let at: PageElement | null = target; at; at = at.parentNode) path.push(at);
  path.push(page, pageWindow);
  let isEnded = false;
  const event: PageEvent = {
    ...fields,
    type,
    target,
    view: pageWindow,
    defaultPrevented: false,
    isStopped: false,
    preventDefault: () => { event.defaultPrevented = true; },
    stopPropagation: () => { event.isStopped = true; },
    stopImmediatePropagation: () => { event.isStopped = true; isEnded = true; },
    composedPath: () => path.filter((source) => source instanceof PageElement),
    getModifierState: (name: string) => (name === 'AltGraph' ? fields.altGraph === true : fields[`${name.toLowerCase()}Key`] === true),
  };
  for (const source of path) {
    for (const { type: wanted, listener } of [...source.listeners]) if (wanted === type && !isEnded) listener(event);
    if (event.isStopped) break;
  }
  return event;
}

interface Timer { id: number; at: number; every?: number; run: () => void }
let timers: Timer[] = [];
let now = 0;
let nextId = 0;
const start = (run: () => void, delay = 0, every?: number): number => {
  nextId += 1;
  timers.push({ id: nextId, at: now + delay, every, run });
  return nextId;
};
const stop = (id?: number): void => { timers = timers.filter((timer) => timer.id !== id); };

/** What time it is, in milliseconds since the page was made. */
export const clock = (): number => now;

/** Lets time pass, and runs what was waiting for it in the order it was due. */
export function wait(milliseconds: number): void {
  const end = now + milliseconds;
  for (;;) {
    const due = timers.filter((timer) => timer.at <= end).sort((left, right) => left.at - right.at || left.id - right.id)[0];
    if (!due) break;
    now = Math.max(now, due.at);
    stop(due.id);
    if (due.every !== undefined) timers.push({ ...due, at: due.at + due.every });
    due.run();
  }
  now = end;
}

/** Every request before a frame waits for that same frame, as in a browser. */
const FRAME = 16;
const pageWindow = Object.assign(new EventSource(), {
  devicePixelRatio: 1,
  ontouchstart: null,
  ResizeObserver: class { observe(): void {} disconnect(): void {} },
  setTimeout: (run: () => void, delay?: number) => start(run, delay),
  clearTimeout: stop,
  setInterval: (run: () => void, every: number) => start(run, every, every),
  clearInterval: stop,
  requestAnimationFrame: (run: (time: number) => void) => start(() => run(now), FRAME - (now % FRAME)),
  cancelAnimationFrame: stop,
  matchMedia: () => ({ addListener: () => undefined, removeListener: () => undefined }),
  getComputedStyle: () => ({ getPropertyValue: () => '0px' }),
});

export const page = Object.assign(new EventSource(), {
  activeElement: null as PageElement | null,
  defaultView: pageWindow,
  createElement: (tag: string) => new PageElement(tag),
  createDocumentFragment: () => new PageElement('#fragment'),
  hasFocus: () => true,
  createEvent: () => {
    const event = { type: '', initEvent: (type: string) => { event.type = type; } };
    return event;
  },
});

/** Forgets the timers and the focus of the case before. */
export function clearPage(): void {
  // A glide that is cut off would leave the original waiting for a frame that never comes.
  wait(3000);
  timers = [];
  now = 0;
  page.activeElement = null;
  // The original listens for fingers once for every terminal there will be.
  page.listeners = page.listeners.filter(({ type }) => type.startsWith('touch'));
  pageWindow.listeners = [];
}

const SYSTEMS: Record<string, string> = { win32: 'Win32', darwin: 'MacIntel', linux: 'Linux x86_64' };
Object.assign(pageWindow, { document: page });
Object.assign(globalThis, {
  ...pageWindow,
  window: pageWindow,
  document: page,
  Node: PageElement,
  Element: PageElement,
  HTMLElement: PageElement,
  Document: class {},
  WheelEvent: { DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 },
  OffscreenCanvas: class extends PageElement { constructor() { super('canvas'); } },
});
Object.defineProperty(globalThis, 'navigator', {
  value: { userAgent: 'Mozilla/5.0 (Page) AppleWebKit/537.36 Chrome/144.0.0.0 Safari/537.36', platform: SYSTEMS[process.platform], language: 'en-US' },
  configurable: true,
});
Date.now = clock;
