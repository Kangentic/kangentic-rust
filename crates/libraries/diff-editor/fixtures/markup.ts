// A page whose elements can be read back, for recording what monaco-editor puts into one. `monaco-page.ts` has the page
// that monaco loads in. This one takes its place only while `onPage` runs.
type Heard = (event: Record<string, unknown>) => void;
/** Those that only the element hears, and who asked to hear them before it. */
const STAYS = ['focus', 'blur'];

const dashed = (name: string) => (name.startsWith('--') ? name : name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`));
const escaped = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** What tells monaco that a mouse was used. */
export class PlainMouseEvent {
  constructor(public button: number) {}
  x = 1;
  y = 1;
}

export class PlainText {
  nodeType = 3;
  parentElement: PlainElement | null = null;
  constructor(public textContent: string, private readonly isMarkup = false) {}
  get html(): string { return this.isMarkup ? this.textContent : escaped(this.textContent); }
  get parentNode() { return this.parentElement; }
  remove() { this.parentElement?.removeChild(this); }
}
type Child = PlainText | PlainElement;

/** The styles of an element, by the names a style sheet has. */
function stylesOf(values: Map<string, string>): Record<string, unknown> {
  const own: Record<string, unknown> = {
    setProperty: (name: string, value: string) => { values.set(name, value); },
    removeProperty: (name: string) => { values.delete(name); },
    getPropertyValue: (name: string) => values.get(name) ?? '',
  };
  return new Proxy(own, {
    get: (_, name) => own[String(name)] ?? values.get(dashed(String(name))) ?? '',
    set: (_, name, value) => {
      if (value === '' || value === null) values.delete(dashed(String(name)));
      else values.set(dashed(String(name)), String(value));
      return true;
    },
  });
}

export class PlainElement {
  nodeType = 1;
  isConnected = true;
  parentElement: PlainElement | null = null;
  childNodes: Child[] = [];
  attributes = new Map<string, string>();
  styles = new Map<string, string>();
  style = stylesOf(this.styles);
  heard = new Map<string, Heard[]>();
  /** How large it is and where, which a recording can set. */
  box = { left: 0, top: 0, width: 0, height: 0 };
  scrollTop = 0;
  selected: [number, number] = [0, 0];
  private typed = '';
  get value() { return this.typed; }
  set value(value: string) {
    if (this.typed !== value) this.selected = [value.length, value.length];
    this.typed = value;
  }
  get selectionStart() { return this.selected[0]; }
  get selectionEnd() { return this.selected[1]; }
  constructor(public tagName: string, public ownerDocument: PlainPage) { this.tagName = tagName.toUpperCase(); }

  get classes(): string[] { return this.className.split(/\s+/).filter(Boolean); }
  get className() { return this.attributes.get('class') ?? ''; }
  set className(value: string) { this.attributes.set('class', value); }
  classList = {
    add: (...names: string[]) => { this.className = [...new Set([...this.classes, ...names])].join(' '); },
    remove: (...names: string[]) => { if (this.attributes.has('class')) this.className = this.classes.filter((name) => !names.includes(name)).join(' '); },
    contains: (name: string) => this.classes.includes(name),
    item: (index: number) => this.classes[index] ?? null,
    toggle: (name: string, isOn = !this.classes.includes(name)) => { this.classList[isOn ? 'add' : 'remove'](name); return isOn; },
  };
  getAttribute(name: string) { return this.attributes.get(name) ?? null; }
  setAttribute(name: string, value: unknown) { this.attributes.set(name.toLowerCase(), String(value)); }
  removeAttribute(name: string) { this.attributes.delete(name.toLowerCase()); }
  hasAttribute(name: string) { return this.attributes.has(name); }
  get id() { return this.attributes.get('id') ?? ''; }
  set id(value: string) { this.attributes.set('id', value); }
  get tabIndex() { return Number(this.attributes.get('tabindex') ?? -1); }
  set tabIndex(value: number) { this.attributes.set('tabindex', String(value)); }
  get title() { return this.attributes.get('title') ?? ''; }
  set title(value: string) { this.attributes.set('title', value); }
  /** Some of its rules ask for this one. */
  get type() { return this.attributes.get('type') ?? ''; }
  set type(value: string) { this.attributes.set('type', value); }
  get draggable() { return this.attributes.get('draggable') === 'true'; }
  set draggable(value: boolean) { this.attributes.set('draggable', String(value)); }

  get children() { return this.childNodes.filter((child) => child instanceof PlainElement); }
  get parentNode() { return this.parentElement; }
  get firstChild() { return this.childNodes[0] ?? null; }
  get lastChild() { return this.childNodes.at(-1) ?? null; }
  get firstElementChild() { return this.children[0] ?? null; }
  get nextSibling(): Child | null { const all = this.parentElement?.childNodes ?? []; return all[all.indexOf(this) + 1] ?? null; }
  insertBefore(child: Child, next: Child | null) {
    child.remove();
    const at = next ? this.childNodes.indexOf(next) : -1;
    this.childNodes.splice(at < 0 ? this.childNodes.length : at, 0, child);
    child.parentElement = this;
    return child;
  }
  appendChild(child: Child) { return this.insertBefore(child, null); }
  append(...all: (Child | string)[]) { for (const child of all) this.appendChild(typeof child === 'string' ? new PlainText(child) : child); }
  prepend(...all: (Child | string)[]) { const first = this.firstChild; for (const child of all) this.insertBefore(typeof child === 'string' ? new PlainText(child) : child, first); }
  removeChild(child: Child) {
    this.childNodes = this.childNodes.filter((own) => own !== child);
    child.parentElement = null;
    return child;
  }
  replaceChildren(...all: (Child | string)[]) { for (const child of this.childNodes) child.parentElement = null; this.childNodes = []; this.append(...all); }
  remove() { this.parentElement?.removeChild(this); }
  contains(other: unknown): boolean { return other === this || this.children.some((child) => (child as PlainElement).contains(other)); }
  /** Finds by one class or one name of an element, which is all that monaco asks for here. */
  querySelector(selector: string): PlainElement | null {
    for (const child of this.children as PlainElement[]) {
      const isIt = selector.startsWith('.') ? child.classes.includes(selector.slice(1)) : child.tagName === selector.toUpperCase();
      const found = isIt ? child : child.querySelector(selector);
      if (found) return found;
    }
    return null;
  }
  querySelectorAll() { return []; }
  getElementsByTagName() { return []; }
  closest() { return null; }
  matches() { return false; }
  get textContent(): string { return this.childNodes.map((child) => child.textContent).join(''); }
  set textContent(text: string | null) { this.replaceChildren(...(text ? [text] : [])); }
  get innerText() { return this.textContent; }
  set innerText(text: string) { this.textContent = text; }
  get innerHTML(): string { return this.childNodes.map((child) => child.html).join(''); }
  set innerHTML(markup: string) { this.replaceChildren(...(markup ? [new PlainText(String(markup), true)] : [])); }

  getBoundingClientRect() { const { left, top, width, height } = this.box; return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top }; }
  get offsetWidth() { return this.box.width; }
  get offsetHeight() { return this.ownerDocument.heightOf?.(this) ?? this.box.height; }
  get clientWidth() { return this.box.width; }
  get clientHeight() { return this.box.height; }
  get offsetLeft() { return this.box.left; }
  get offsetTop() { return this.box.top; }
  get offsetParent() { return this.ownerDocument.body.contains(this) ? this.parentElement : null; }
  getRootNode() { return this.ownerDocument; }
  /** What is shut off from the page stands in it like the rest. */
  attachShadow() { return this.appendChild(this.ownerDocument.createElement('shadow')); }
  setSelectionRange(start: number, end: number) { this.selected = [start, end]; }
  select() { this.selected = [0, this.value.length]; }

  first = new Set<Heard>();
  addEventListener(name: string, run: Heard, options?: boolean | { capture?: boolean }) {
    this.heard.set(name, [...(this.heard.get(name) ?? []), run]);
    if (typeof options === 'object' ? options.capture : options) this.first.add(run);
  }
  removeEventListener(name: string, run: Heard) { this.heard.set(name, (this.heard.get(name) ?? []).filter((own) => own !== run)); }
  /** Tells an element and all it is in of an event. */
  tell(name: string, event: Record<string, unknown> | PlainMouseEvent = {}) {
    let isStopped = false;
    const stop = () => { isStopped = true; };
    const full = { type: name, target: this, button: 0, detail: 1, defaultPrevented: false, timeStamp: 0, view: this.ownerDocument.defaultView, composedPath: () => [], preventDefault() {}, stopPropagation: stop, stopImmediatePropagation: stop, ...event };
    const line: PlainElement[] = [];
    for (let at: PlainElement | null = this; at; at = at.parentElement) line.push(at);
    const all = [...line.toReversed().map((at) => [at, true] as const), ...line.map((at) => [at, false] as const)];
    for (const [at, isFirst] of all) {
      if (isStopped) return;
      for (const run of at.heard.get(name) ?? []) if (at.first.has(run) === isFirst && (isFirst || at === this || !STAYS.includes(name))) run(Object.assign(Object.create(Object.getPrototypeOf(event)), full, { currentTarget: at }));
    }
  }
  focus() {
    const before = this.ownerDocument.activeElement;
    if (before === this) return;
    this.ownerDocument.activeElement = this;
    before?.tell('blur', { relatedTarget: this });
    this.tell('focus', { relatedTarget: before });
  }
  blur() { if (this.ownerDocument.activeElement === this) { this.ownerDocument.activeElement = null; this.tell('blur'); } }

  /** Its markup without what is never seen: what is hidden, and the parts with one of these classes. */
  seen(leftOut: RegExp): string {
    if (this.styles.get('display') === 'none' || this.tagName === 'STYLE' || leftOut.test(this.className)) return '';
    return this.markup(this.childNodes.map((child) => (child instanceof PlainElement ? child.seen(leftOut) : child.html)).join(''));
  }
  get html(): string { return this.markup(this.innerHTML); }
  /** The attributes stand in the order of their names, and the styles in the order they were set in. */
  private markup(inside: string): string {
    const styles = [...this.styles].map(([name, value]) => `${name}: ${value};`).join(' ');
    const own: [string, string][] = [...this.attributes].filter(([name, value]) => name !== 'class' || value !== '');
    if (styles) own.push(['style', styles]);
    own.sort(([one], [other]) => (one < other ? -1 : 1));
    const name = this.tagName.toLowerCase();
    return `<${name}${own.map(([key, value]) => ` ${key}="${value.replace(/&/g, '&amp;').replace(/"/g, '&quot;')}"`).join('')}>${name === 'input' ? '' : `${inside}</${name}>`}`;
  }
}

export class PlainPage {
  nodeType = 9;
  activeElement: PlainElement | null = null;
  documentElement = new PlainElement('html', this);
  body = new PlainElement('body', this);
  head = new PlainElement('head', this);
  defaultView: unknown = null;
  frames: (() => void)[] = [];
  /** Lets all that waits for a frame have one. */
  draw() { while (this.frames.length) for (const run of this.frames.splice(0)) run(); }
  /** For what is as high as what it has. */
  heightOf: ((element: PlainElement) => number | null) | null = null;
  hasFocus() { return true; }
  createElement(name: string) { return new PlainElement(name, this); }
  createElementNS(_: string, name: string) { return new PlainElement(name, this); }
  createTextNode(text: string) { return new PlainText(text); }
  createDocumentFragment() { return new PlainElement('fragment', this); }
  addEventListener() {}
  removeEventListener() {}
  queryCommandSupported() { return false; }
  getElementsByTagName() { return []; }
}

/** Nothing on this page changes its size or its parts by itself. */
class Watcher {
  observe() {}
  unobserve() {}
  disconnect() {}
}

/** Puts a new page in a window of this size in the place of the one there is. Returns how to go back too. */
function enter(size: { width: number; height: number }): [PlainPage, () => void] {
  const all = globalThis as unknown as Record<string, unknown>;
  const window = all.window as Record<string, unknown>;
  const page = new PlainPage();
  page.defaultView = window;
  const ofAll: Record<string, unknown> = { document: page, HTMLElement: PlainElement, Element: PlainElement, Node: PlainElement, MutationObserver: Watcher, ResizeObserver: Watcher };
  const ofWindow: Record<string, unknown> = { document: page, innerWidth: size.width, innerHeight: size.height, MouseEvent: PlainMouseEvent, KeyboardEvent: Watcher, scrollX: 0, scrollY: 0, window, getComputedStyle: () => ({ getPropertyValue: () => '0' }), requestAnimationFrame: (run: () => void) => page.frames.push(run), cancelAnimationFrame() {} };
  const swap = (target: Record<string, unknown>, own: Record<string, unknown>) => {
    const before = Object.fromEntries(Object.keys(own).map((name) => [name, target[name]]));
    Object.assign(target, own);
    return () => { Object.assign(target, before); };
  };
  const back = [swap(all, ofAll), swap(window, ofWindow)];
  return [page, () => { for (const restore of back) restore(); }];
}

/** Runs something on a new page in a window of this size. */
export function onPage<T>(size: { width: number; height: number }, run: (page: PlainPage) => T): T {
  const [page, leave] = enter(size);
  try {
    return run(page);
  } finally {
    leave();
  }
}

/** The same for what waits for a timer. */
export async function whileOnPage<T>(size: { width: number; height: number }, run: (page: PlainPage) => Promise<T>): Promise<T> {
  const [page, leave] = enter(size);
  try {
    return await run(page);
  } finally {
    leave();
  }
}
