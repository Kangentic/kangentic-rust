/**
 * Plays the same clicks and keys in the page of an original and in the port's, and writes down after each step what
 * shows, where it stands and what was asked for. `scripts/port-walk-compare.mjs` compares the two. TypeScript, because
 * a browser runs it. Never copy it into a crate: a step it lacks goes in here.
 *
 * A crate has three files of its own:
 * - `examples/original/walks.ts` exports `walks: Walk[]`.
 * - `examples/original/index.html` and `main.tsx` draw the originals and put a `Stage` in `window.stage`.
 *   `node scripts/port-walk-serve.mjs <free port>` serves them.
 * - `examples/pages/stage.rs` does the same with the port's components.
 * Each draws a walk inside one element with `data-walk`. `crates/ui-dialogs/examples` is the one to look at.
 *
 * In either page, at the same size:
 * 1. `kangentic_browser_eval` of this. It answers at once, because the tool gives up on a call after 20 seconds.
 *      (async () => {
 *        const { start } = await import('http://localhost:<port>/scripts/port-walk.ts');
 *        const { walks } = await import('http://localhost:<port>/crates/<crate>/examples/original/walks.ts');
 *        return start(walks);
 *      })()
 * 2. `kangentic_browser_wait` for `html[data-walked=yes]`. It takes about a second for seven steps.
 * 3. `kangentic_browser_eval` of `window.recording`, with `saveToFile`.
 * Load the page again before the next recording: an original keeps answers between walks, in caches of its modules.
 */

/**
 * What the user does next. An element is named by its `data-testid`, by its text after `text:`, or by a selector
 * after `css:`. `@1` at the end is the second one of that name.
 */
export type Step =
  /** The mouse goes down, moves the focus unless it is kept from that, goes up and clicks. `holds` is a key held meanwhile. */
  | { click: string; holds?: 'Mod' | 'Shift' }
  /** Two clicks, and the browser's word that they were one double click. */
  | { doubleClick: string }
  /** The mouse goes down on it, or on nothing for `page`. */
  | { press: string }
  /** The right button goes down on its middle, and asks for a menu. */
  | { rightClick: string }
  | { hover: string }
  /** The mouse moves on it. Its tip shows after a `wait` of 500. */
  | { moveOn: string }
  /**
   * The mouse goes down on its middle, moves that far from there, and goes up. `button` is 1 for the middle one. With
   * `on` the element hears it that took the mouse for itself, and a move counts from its middle. `isFree` is a move
   * with no button down. `at` is where on the element a button goes down, counted from its middle. With
   * `isReal` what lies on top there hears it, as with a real mouse, and not the element that is named. That and `holds`, a
   * key held meanwhile, are for a step with no `button`.
   */
  | { down: string; button?: number; at?: [x: number, y: number] }
  | { down: string; at?: [x: number, y: number]; isReal?: true; holds?: 'Shift' }
  | { moveTo: [x: number, y: number]; on?: string; isFree?: true }
  /** The mouse that is down moves to the middle of this one. */
  | { moveInto: string }
  | { up: true; on?: string }
  /** A button of the mouse goes up on it: 3 goes back and 4 goes forward. */
  | { release: string; button: number }
  /** Into what has the focus. */
  | { type: string }
  /** On what has the focus, such as `Mod+s`. A key that is held down repeats. */
  | { key: string; repeats?: true }
  /** One key right after the other, while what the first one started still moves. */
  | { keys: string[] }
  /** The key is let go. A `key` says nothing of it, and what has the keyboard by then hears it. */
  | { keyUp: string }
  | { focus: string }
  /** Tab moves the focus there. Only from such a focus does the keyboard drag. */
  | { tabTo: string }
  | { choose: [select: string, value: string] }
  /** This list goes to this place. */
  | { scroll: [list: string, top: number] }
  /** The wheel turns over its middle. That moves nothing by itself. */
  | { wheel: [x: number, y: number]; on: string; mod?: true }
  /** Marks all of its text and copies it. What lands in the clipboard is heard. */
  | { copy: string }
  | { paste: File[] | string }
  /** What is selected in the field that has the focus. */
  | { select: [start: number, end: number] }
  /** What is dragged says which files it carries, or nothing. */
  | { drag: 'over' | 'leave'; on: string; carries?: File[] }
  | { drop: File[]; on: string }
  /** Something of the app changes meanwhile. The stage knows what. */
  | { set: State }
  | { answers: Answers }
  | { wait: number };

interface File { name: string; type: string; base64: string }

/** By the name of the method in `window.electronAPI`, `after` milliseconds. One with no answer waits for good. */
export type Answers = Record<string, ({ ok: unknown } | { error: string }) & { after?: number }>;

/** What the stores hold, by names the two stages of a crate agree on. */
export type State = Record<string, unknown>;

export interface Walk {
  name: string;
  /** Which component. */
  draw: string;
  props?: Record<string, unknown>;
  /** As wide as this. */
  width?: number;
  state?: State;
  answers?: Answers;
  steps?: Step[];
  /**
   * It is about scrolling, sizes or a pointer that is held. A page nobody looks at tells of those once a second. When one
   * walk of a list has this, the page tells of them at the pace of the walks, a smooth scroll arrives at once, and a drag
   * reaches the element that holds the pointer.
   */
  moves?: boolean;
  /**
   * An element whose inside is compared elsewhere, by its selector, such as an editor of a library. Of its inside only what
   * the second selector finds is written down: the class, the place in whole pixels and the text, from the top down.
   */
  parts?: Record<string, string>;
  /** The first look is this many milliseconds later. For an original that loads something first. */
  starts?: number;
}

/** What a page gives. Everything crosses as JSON, because one of the two pages is not made of JavaScript. */
export interface Stage {
  /** Draws the component of a walk from fresh stores, or nothing for `null`. */
  show(walk: string): void;
  set(state: string): void;
  answers(answers: string): void;
  /** What it asked, told and reported since the last call, and the toasts that show. */
  heard(): string;
}

const stageOf = () => (window as unknown as { stage: Stage }).stage;

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&nbsp;': '\u00a0', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|nbsp|amp);/g, (entity) => ENTITIES[entity]);

/** On a layer that is still fading in, which ends by the clock and not by a step. The recorded markup has them. */
const FADES = new Set(['overlay-backdrop-in', 'overlay-content-in', 'overlay-popover-in']);

/** Where a drawing has its lines, circles and dots. */
const DRAWN_AT = new Set(['d', 'cx', 'cy', 'x', 'y', 'width', 'height', 'patternTransform']);

const cleaned = (key: string, value: string) => {
  // Counted from the first drag area of the page.
  if (/^Dnd\w+-\d+$/.test(value)) return value.replace(/\d+$/, 'N');
  if (key === 'class') return value.split(/\s+/).filter((name) => name && !FADES.has(name)).join(' ');
  if (key === 'src' && value.startsWith('blob:')) return 'blob:';
  // Vite and Dioxus each have an address of their own for a picture of the app.
  if (key === 'src' && /\/assets\/[^?]*\.\w+$/.test(value)) return value.replace(/^.*\//, '').replace(/-dxh\w+(?=\.\w+$)/, '');
  // Measured in the page, so the last digits differ from one run to the next.
  const rounded = value.replace(/\d+\.\d{3,}/g, (measured) => Number(measured).toFixed(2));
  if (DRAWN_AT.has(key)) return rounded;
  if (key !== 'style') return value;
  // A sortable row keeps its transition for a while after a drag. With nothing to move it shows nothing.
  return (/(^|; )transform:/.test(rounded) ? rounded : rounded.replace(/(; )?transition: transform[^;]*/, '')).replace(/;+$/, '');
};

/** Each tag with its attributes in one order, and each text. */
const pieces = (html: string): string[] => (html.replace(/<!--.*?-->/g, '').match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .filter(([, key]) => key !== 'data-dioxus-id')
    .map(([, key, value]) => `${key.toLowerCase()}=${cleaned(key, plain(value))}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});

const POPOVER = '[data-dismissable-layer], [data-tooltip]';
const DIALOG = '[data-base-dialog]';
const LAYERS = `${POPOVER}, ${DIALOG}`;
const rank = (element: Element) => (element.matches(DIALOG) ? 2 : element.matches(POPOVER) ? 1 : 0);
/** What stands on the stage, then the popovers, then the dialogs: where a layer is in the page is no part of its look. */
const drawn = (): Element[] => {
  const all = [...(document.querySelector('[data-walk]')?.children ?? []), ...document.querySelectorAll(LAYERS)];
  return [...new Set(all)].sort((one, other) => rank(one) - rank(other));
};
/** `parts` of the walk that plays. */
let parts: Record<string, string> = {};
const partsWithin = (element: Element) => Object.entries(parts).flatMap(([whole, part]) => [...element.querySelectorAll(whole)].map((found) => ({ found, part })));
/** What is written down of the inside of those: only what shows of it. */
const partsShown = (element: Element): string[] => partsWithin(element).flatMap(({ found, part }) => {
  const frame = found.getBoundingClientRect();
  return [...found.querySelectorAll(part)].flatMap((inner) => {
    const { x, y, width, height } = inner.getBoundingClientRect();
    if (width * height === 0 || y + height <= frame.y || y >= frame.bottom || getComputedStyle(inner).visibility === 'hidden') return [];
    return [{ x: Math.round(x - frame.x), y: Math.round(y - frame.y), name: inner.getAttribute('class') ?? '', text: plain(inner.textContent ?? '') }];
  }).sort((one, other) => one.y - other.y || one.x - other.x || (one.name < other.name ? -1 : 1)).map(({ x, y, name, text }) => `part ${x},${y} | ${name} | ${text}`);
});
/** The markup of one of those, without the ones inside it. */
const alone = (element: Element): string => {
  const copy = element.cloneNode(true) as Element;
  for (const layer of copy.querySelectorAll(LAYERS)) layer.remove();
  for (const { found } of partsWithin(copy)) found.replaceChildren();
  // Monaco counts its viewers here.
  for (const counted of copy.querySelectorAll('[data-keybinding-context]')) counted.removeAttribute('data-keybinding-context');
  // React writes the text of one here too, and Dioxus does not.
  for (const field of copy.querySelectorAll('textarea')) field.textContent = '';
  // As the browser writes it, however it was given.
  for (const styled of [copy, ...copy.querySelectorAll('[style]')]) {
    // The port's marks rest outside the picture, which the original's do not. It changes no box and no picture.
    if (styled instanceof SVGElement && styled.style.getPropertyValue('content-visibility')) {
      styled.style.removeProperty('content-visibility');
      if (styled.style.length === 0) styled.removeAttribute('style');
    }
    if ((styled instanceof HTMLElement || styled instanceof SVGElement) && styled.hasAttribute('style')) styled.setAttribute('style', styled.style.cssText);
  }
  return copy.outerHTML;
};
const within = (element: Element): Element[] => [element, ...element.querySelectorAll('*')].filter((inner) => {
  const layer = inner.closest(LAYERS);
  if (layer && layer !== element && element.contains(layer)) return false;
  return !Object.keys(parts).some((whole) => inner.parentElement?.closest(whole));
});

const find = (name: string): HTMLElement => {
  const [, called = name, place = '0'] = /^(.*?)(?:@(\d+))?$/s.exec(name) ?? [];
  const selector = called.startsWith('css:') ? called.slice(4) : called.startsWith('text:') ? 'button, label, a, [role]' : `[data-testid="${called}"]`;
  const all = [...document.querySelectorAll<HTMLElement>(selector)]
    .filter((element) => !called.startsWith('text:') || element.textContent?.trim() === called.slice(5));
  const element = all[Number(place)];
  if (!element) throw new Error(`there is no ${name}`);
  return element;
};

/** The timers and frames the page waits for. */
const waiting = new Map<number, { at: number; call: () => void }>();
/** The frames it waits for while walks move, which come in a frame's own place. */
const frames = new Map<number, FrameRequestCallback>();
let lastWait = 1_000_000;
const FRAME_MS = 8;
const realNow = performance.now.bind(performance);
/** What `performance.now()` answers once walks play. */
let pageNow = 0;

/**
 * A page nobody looks at has one frame a second and runs its timers as rarely. Here both pages get theirs while a walk
 * waits, each at its time. The clock goes on by one frame each turn of `settle`, so what comes first is the same in every
 * run, however long the page takes to draw. By the real clock, 6 of 521 looks differed between two runs of one page while
 * other programs built.
 */
const tellTime = () => {
  const page = window as unknown as { toldTime?: true } & Record<string, unknown>;
  if (page.toldTime) return;
  page.toldTime = true;
  pageNow = Math.ceil(realNow());
  performance.now = () => pageNow;
  const wait = (milliseconds: number, call: () => void) => {
    lastWait += 1;
    waiting.set(lastWait, { at: performance.now() + milliseconds, call });
    return lastWait;
  };
  const forget = (native: (id?: number) => void) => (id?: number) => {
    if (id === undefined || !(waiting.delete(id) || frames.delete(id))) native.call(window, id);
  };
  page.setTimeout = (call: (...given: unknown[]) => void, milliseconds = 0, ...given: unknown[]) => wait(milliseconds, () => call(...given));
  page.requestAnimationFrame = (call: FrameRequestCallback) => {
    if (!isMoving) return wait(8, () => call(performance.now()));
    lastWait += 1;
    frames.set(lastWait, call);
    return lastWait;
  };
  page.requestIdleCallback = (call: IdleRequestCallback) => wait(FRAME_MS, () => call({ didTimeout: false, timeRemaining: () => FRAME_MS }));
  // It waits for an idle moment, which such a page has after a second at the earliest. In a worker it does not.
  OffscreenCanvas.prototype.convertToBlob = async function (this: OffscreenCanvas, options) {
    const { width, height } = this;
    const canvas = Object.assign(document.createElement('canvas'), { width, height });
    canvas.getContext('2d')?.drawImage(this, 0, 0);
    return (await fetch(canvas.toDataURL(options?.type))).blob();
  };
  page.clearTimeout = forget(window.clearTimeout);
  page.cancelIdleCallback = forget(window.cancelIdleCallback as (id?: number) => void);
  page.cancelAnimationFrame = forget(window.cancelAnimationFrame as (id?: number) => void);
};
const runDue = () => {
  const due = [...waiting].filter(([, { at }]) => at <= performance.now()).sort(([, one], [, other]) => one.at - other.at);
  for (const [id, { call }] of due) if (waiting.delete(id)) call();
};

/** How large its content is, as a `ResizeObserver` counts. */
const contentOf = (element: Element) => {
  if (!element.isConnected) return { width: 0, height: 0 };
  const style = getComputedStyle(element);
  const without = (whole: number, ...sides: string[]) => sides.reduce((rest, side) => rest - (parseFloat(side) || 0), whole);
  const { offsetWidth, offsetHeight, clientWidth, clientHeight } = element as HTMLElement;
  const width = without(offsetWidth, style.borderLeftWidth, style.borderRightWidth);
  const height = without(offsetHeight, style.borderTopWidth, style.borderBottomWidth);
  // The bars of one that scrolls are no part of it. `client` sizes are whole numbers, and nothing for an inline element.
  const barOf = (overflow: string, whole: number, client: number) => (/auto|scroll/.test(overflow) ? Math.max(0, Math.round(whole - client)) : 0);
  return {
    width: without(width - barOf(style.overflowY, width, clientWidth), style.paddingLeft, style.paddingRight),
    height: without(height - barOf(style.overflowX, height, clientHeight), style.paddingTop, style.paddingBottom),
  };
};

/** One of the browser's own classes with these values. The port asks what class it got. */
const madeOf = <T extends object>(kind: { prototype: T }, values: Partial<T>): T =>
  Object.create(kind.prototype, Object.fromEntries(Object.entries(values).map(([name, value]) => [name, { value }]))) as T;

/** Everything that watches sizes. */
const watching = new Set<WatchedSizes>();
/** The page's `ResizeObserver` while walks move. An element that is watched already is not told of again, as in Chromium. */
class WatchedSizes {
  private readonly known = new Map<Element, string>();
  constructor(private readonly call: ResizeObserverCallback) {}
  observe(element: Element) {
    if (!this.known.has(element)) this.known.set(element, '0 0');
    watching.add(this);
  }
  unobserve(element: Element) { this.known.delete(element); }
  disconnect() {
    this.known.clear();
    watching.delete(this);
  }
  tell() {
    const entries = [...this.known].flatMap(([element, known]) => {
      const { width, height } = contentOf(element);
      const size = `${width} ${height}`;
      if (size === known) return [];
      this.known.set(element, size);
      const { offsetWidth = 0, offsetHeight = 0 } = element.isConnected ? element as HTMLElement : {};
      const sizeOf = (inlineSize: number, blockSize: number) => [madeOf(ResizeObserverSize, { inlineSize, blockSize })];
      return [madeOf(ResizeObserverEntry, {
        target: element, contentRect: new DOMRect(0, 0, width, height),
        contentBoxSize: sizeOf(width, height), borderBoxSize: sizeOf(offsetWidth, offsetHeight),
        // A terminal's canvas is made this large.
        devicePixelContentBoxSize: sizeOf(Math.round(width * devicePixelRatio), Math.round(height * devicePixelRatio)),
      })];
    });
    if (entries.length > 0) this.call(entries, this as unknown as ResizeObserver);
  }
}

/** Each element somebody hears scroll, and where it was. */
const scrolling = new Map<Element, string>();
/** The element that holds the pointer. */
let holdsPointer: Element | null = null;
let isMoving = false;
const placeOf = ({ scrollLeft, scrollTop }: Element) => `${scrollLeft} ${scrollTop}`;

/** See `moves` of a walk. */
const tellMoves = () => {
  if (isMoving) return;
  isMoving = true;
  window.ResizeObserver = WatchedSizes as unknown as typeof ResizeObserver;
  // The page's own ones come late, so only those of `tellFrame` count.
  window.addEventListener('scroll', (event) => { if (event.isTrusted) event.stopImmediatePropagation(); }, true);
  const hears = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (this: EventTarget, name: string, ...given: [EventListenerOrEventListenerObject | null, (AddEventListenerOptions | boolean)?]) {
    if (name === 'scroll' && this instanceof Element && !scrolling.has(this)) scrolling.set(this, placeOf(this));
    hears.call(this, name, ...given);
  };
  const page = Element.prototype;
  const scrollTo = page.scrollTo as (this: Element, options: ScrollToOptions) => void;
  page.scrollTo = function (this: Element, given?: ScrollToOptions | number, top?: number) {
    scrollTo.call(this, { ...(typeof given === 'object' ? given : { left: given, top }), behavior: 'instant' });
  } as typeof page.scrollTo;
  page.setPointerCapture = function (this: Element) { holdsPointer = this; };
  page.releasePointerCapture = () => { holdsPointer = null; };
  page.hasPointerCapture = function (this: Element) { return holdsPointer === this; };
};
/** What waits for the code that runs now to end, and what that leaves waiting. */
const microtasks = async () => { for (let hop = 0; hop < 50; hop += 1) await null; };
/** What a browser does in a frame, in its order: the scrolls, the frames somebody asked for, the sizes. */
const tellFrame = async () => {
  for (const [element, known] of [...scrolling]) {
    const place = placeOf(element);
    if (!element.isConnected) scrolling.delete(element);
    else if (place !== known) {
      scrolling.set(element, place);
      element.dispatchEvent(new Event('scroll'));
    }
  }
  await microtasks();
  for (const [id, call] of [...frames]) {
    if (!frames.delete(id)) continue;
    call(performance.now());
    await microtasks();
  }
  for (const sizes of [...watching]) {
    sizes.tell();
    await microtasks();
  }
};

/**
 * A message comes at once in a page nobody looks at, too. One channel for all of them: with a new one for each turn,
 * whose memory JavaScript does not count, a page grew by 57 MB a second and to 13.6 GB in one recording.
 */
const channel = new MessageChannel();
const turning: (() => void)[] = [];
channel.port1.onmessage = () => turning.shift()?.();
const turn = () => new Promise<void>((resolve) => {
  turning.push(resolve);
  channel.port2.postMessage(null);
});
/** Until both have drawn. */
const settle = async (milliseconds: number) => {
  const start = realNow();
  for (let gone = FRAME_MS; gone < milliseconds + FRAME_MS; gone += FRAME_MS) {
    // Both libraries draw within a few messages. What comes from elsewhere, such as a module, needs its time too.
    for (let turns = 0; turns < 4 || realNow() < start + gone; turns += 1) await turn();
    pageNow += FRAME_MS;
    runDue();
    await microtasks();
    if (isMoving) await tellFrame();
  }
  for (let turns = 0; turns < 4; turns += 1) await turn();
};

/** A window that is not in front moves its focus and tells nobody. This tells it, at the same moment as a browser. */
const tellFocus = () => {
  const page = HTMLElement.prototype as HTMLElement & { tells?: true };
  if (page.tells) return;
  page.tells = true;
  for (const name of ['focus', 'blur'] as const) {
    const native = page[name];
    page[name] = function (this: HTMLElement, ...given: []) {
      const before = document.activeElement;
      native.apply(this, given);
      const after = document.activeElement;
      if (document.hasFocus() || before === after) return;
      const tell = (element: Element | null, relatedTarget: Element | null, names: [string, string]) => {
        if (!element || element === document.body) return;
        const other = relatedTarget === document.body ? null : relatedTarget;
        element.dispatchEvent(new FocusEvent(names[0], { relatedTarget: other }));
        element.dispatchEvent(new FocusEvent(names[1], { relatedTarget: other, bubbles: true }));
      };
      tell(before, after, ['blur', 'focusout']);
      tell(after, before, ['focus', 'focusin']);
    };
  }
};

const focused = () => (document.activeElement ?? document.body) as HTMLElement;

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), textarea:not(:disabled), select:not(:disabled), a[href], [tabindex]';
const press = (target: HTMLElement, held: MouseEventInit = {}) => {
  const mouse = { ...held, bubbles: true, cancelable: true, button: 0, detail: 1, view: window };
  target.dispatchEvent(new PointerEvent('pointerdown', { ...mouse, pointerType: 'mouse' }));
  if (!target.dispatchEvent(new MouseEvent('mousedown', mouse))) return;
  const focusable = target.closest<HTMLElement>(FOCUSABLE);
  if (focusable) focusable.focus();
  else focused().blur();
};

const click = (target: HTMLElement, holds?: 'Mod' | 'Shift') => {
  const held = { ctrlKey: holds === 'Mod', shiftKey: holds === 'Shift' };
  press(target, held);
  target.dispatchEvent(new PointerEvent('pointerup', { ...held, bubbles: true, cancelable: true, pointerType: 'mouse' }));
  target.dispatchEvent(new MouseEvent('mouseup', { ...held, bubbles: true, cancelable: true, view: window }));
  if (!target.isConnected || target.closest('button:disabled')) return;
  if (holds) target.dispatchEvent(new MouseEvent('click', { ...held, bubbles: true, cancelable: true, detail: 1, view: window }));
  else target.click();
};

/** Where the mouse went down. */
let pressedAt = { x: 0, y: 0 };
const middleOf = (element: Element) => {
  const { x, y, width, height } = element.getBoundingClientRect();
  return { x: x + width / 2, y: y + height / 2 };
};
const mouse = (over: EventTarget, what: 'down' | 'move' | 'up', x = 0, y = 0, shiftKey = false) => {
  const target = holdsPointer ?? over;
  // A browser says which window it is, and some libraries hear the rest of a press there.
  const at = { clientX: pressedAt.x + x, clientY: pressedAt.y + y, buttons: what === 'up' ? 0 : 1, shiftKey, bubbles: true, cancelable: true, view: window };
  target.dispatchEvent(new PointerEvent(`pointer${what}`, { ...at, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  target.dispatchEvent(new MouseEvent(`mouse${what}`, at));
  if (what === 'up') holdsPointer = null;
};
/** The same on one element, as a browser tells it: a move names no button. */
const mouseOn = (target: Element, what: 'down' | 'move' | 'up', button: number, x: number, y: number, isFree = false) => {
  const middle = middleOf(target);
  const buttons = what === 'up' || isFree ? 0 : button === 1 ? 4 : 1;
  const at = { clientX: middle.x + x, clientY: middle.y + y, buttons, button: what === 'move' ? -1 : button, bubbles: true, cancelable: true };
  target.dispatchEvent(new PointerEvent(`pointer${what}`, { ...at, pointerId: 1, isPrimary: true, pointerType: 'mouse' }));
  if (what === 'up') holdsPointer = null;
};
/** The button that is down, and where the mouse is from the middle of what took it. */
let heldButton = 0;
let movedTo: [number, number] = [0, 0];

/** Some libraries, such as Monaco, read only this old number of a key. */
const numberOf = (key: string): number => {
  const named: Record<string, number> = { Backspace: 8, Tab: 9, Enter: 13, Escape: 27, ' ': 32, PageUp: 33, PageDown: 34, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Delete: 46 };
  if (/^[a-z0-9]$/i.test(key)) return key.toUpperCase().charCodeAt(0);
  return /^F\d+$/.test(key) ? 111 + Number(key.slice(1)) : (named[key] ?? 0);
};
const pressKey = (combo: string, repeat: boolean) => {
  const names = combo.split('+');
  const key = names.pop() ?? '';
  const target = focused();
  const code = key === ' ' ? 'Space' : /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : key;
  const goesOn = target.dispatchEvent(new KeyboardEvent('keydown', {
    key, code, keyCode: numberOf(key), bubbles: true, cancelable: true, repeat, ctrlKey: names.includes('Mod'), shiftKey: names.includes('Shift'), altKey: names.includes('Alt'),
  }));
  // What a browser does with a key nothing kept from it.
  if (goesOn && key === 'Enter' && names.length === 0) {
    if (target instanceof HTMLButtonElement) target.click();
    else if (target instanceof HTMLInputElement) target.form?.querySelector<HTMLButtonElement>('button:not([type="button"])')?.click();
  }
};

const carrying = (given: File[] | string) => {
  const carried = new DataTransfer();
  if (typeof given === 'string') {
    carried.setData('text/plain', given);
    return carried;
  }
  for (const { name, type, base64 } of given) carried.items.add(new window.File([Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0))], name, { type }));
  return carried;
};
const dragged = (over: string, name: string, dataTransfer: DataTransfer) => find(over).dispatchEvent(new DragEvent(name, { dataTransfer, bubbles: true, cancelable: true }));

/** What a step put in the clipboard. */
const copied: string[] = [];
const copy = (from: HTMLElement) => {
  getSelection()?.selectAllChildren(from);
  const clipboardData = new DataTransfer();
  from.dispatchEvent(new ClipboardEvent('copy', { clipboardData, bubbles: true, cancelable: true }));
  getSelection()?.removeAllRanges();
  copied.push(clipboardData.getData('text/plain'));
};

const act = async (step: Step) => {
  if ('click' in step) click(find(step.click), step.holds);
  else if ('doubleClick' in step) {
    const target = find(step.doubleClick);
    click(target);
    click(target);
    target.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2, view: window }));
  } else if ('press' in step) press(step.press === 'page' ? document.body : find(step.press));
  else if ('rightClick' in step) {
    const target = find(step.rightClick);
    const { x, y } = middleOf(target);
    const at = { clientX: Math.round(x), clientY: Math.round(y), button: 2, bubbles: true, cancelable: true };
    target.dispatchEvent(new PointerEvent('pointerdown', { ...at, pointerType: 'mouse' }));
    target.dispatchEvent(new MouseEvent('mousedown', at));
    target.dispatchEvent(new PointerEvent('contextmenu', { ...at, pointerType: 'mouse' }));
  } else if ('moveOn' in step) {
    const target = find(step.moveOn);
    const { x, y } = middleOf(target);
    const at = { clientX: x, clientY: y, bubbles: true, cancelable: true, pointerType: 'mouse' };
    for (const name of ['pointerover', 'mouseover']) target.dispatchEvent(new PointerEvent(name, at));
    // React makes these two of the ones above. The port hears them.
    for (const name of ['pointerenter', 'mouseenter']) target.dispatchEvent(new PointerEvent(name, { ...at, bubbles: false }));
    for (const name of ['pointermove', 'mousemove']) target.dispatchEvent(new PointerEvent(name, at));
  } else if ('hover' in step) {
    const target = find(step.hover);
    // React makes its `onMouseEnter` of the first one.
    for (const name of ['pointerover', 'mouseover']) target.dispatchEvent(new PointerEvent(name, { bubbles: true, cancelable: true, pointerType: 'mouse' }));
    for (const name of ['pointerenter', 'mouseenter']) target.dispatchEvent(new PointerEvent(name, { pointerType: 'mouse' }));
  } else if ('down' in step) {
    pressedAt = middleOf(find(step.down));
    heldButton = ('button' in step ? step.button : undefined) ?? 0;
    movedTo = step.at ?? [0, 0];
    if ('button' in step) mouseOn(find(step.down), 'down', heldButton, ...movedTo);
    else {
      const { isReal = false, holds = null } = step as { isReal?: true; holds?: 'Shift' };
      const over = isReal ? document.elementFromPoint(pressedAt.x + movedTo[0], pressedAt.y + movedTo[1]) : find(step.down);
      if (!over) throw new Error(`${step.down} stands outside the window`);
      mouse(over, 'down', ...movedTo, holds === 'Shift');
    }
  } else if ('moveTo' in step && step.on) {
    movedTo = step.moveTo;
    mouseOn(find(step.on), 'move', heldButton, ...step.moveTo, step.isFree);
  } else if ('moveTo' in step) mouse(document.body, 'move', ...step.moveTo);
  else if ('moveInto' in step) {
    const { x, y } = middleOf(find(step.moveInto));
    mouse(document.body, 'move', x - pressedAt.x, y - pressedAt.y);
  }
  else if ('up' in step && step.on) mouseOn(find(step.on), 'up', heldButton, ...movedTo);
  else if ('up' in step) mouse(document.body, 'up');
  else if ('release' in step) find(step.release).dispatchEvent(new MouseEvent('mouseup', { button: step.button, bubbles: true, cancelable: true }));
  else if ('type' in step) {
    const field = focused();
    if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) throw new Error('no field has the focus');
    const kind = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(kind.prototype, 'value')?.set?.call(field, step.type);
    field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  } else if ('key' in step) pressKey(step.key, step.repeats ?? false);
  else if ('keyUp' in step) focused().dispatchEvent(new KeyboardEvent('keyup', { key: step.keyUp, bubbles: true, cancelable: true }));
  else if ('keys' in step) {
    for (const key of step.keys) {
      pressKey(key, false);
      await settle(20);
    }
  } else if ('focus' in step) find(step.focus).focus();
  else if ('tabTo' in step) {
    const target = find(step.tabTo);
    // At once: what comes later than the key was not moved by it.
    pressKey('Tab', false);
    target.focus();
  }
  else if ('choose' in step) {
    const select = find(step.choose[0]) as HTMLSelectElement;
    select.value = step.choose[1];
    select.dispatchEvent(new Event('change', { bubbles: true }));
  } else if ('scroll' in step) {
    const list = find(step.scroll[0]);
    list.scrollTop = step.scroll[1];
    // The page tells of it when it draws next, which can be a second from now.
    if (!isMoving) list.dispatchEvent(new Event('scroll'));
  } else if ('wheel' in step) {
    const { x, y } = middleOf(find(step.on));
    const [deltaX, deltaY] = step.wheel;
    // The older numbers of a real wheel point the other way, and some libraries read those. A made event has them wrong by itself.
    const older = { wheelDeltaX: -1.2 * deltaX, wheelDeltaY: -1.2 * deltaY };
    find(step.on).dispatchEvent(new WheelEvent('wheel', { clientX: x, clientY: y, deltaX, deltaY, ...older, ctrlKey: step.mod, bubbles: true, cancelable: true }));
  } else if ('copy' in step) copy(find(step.copy));
  else if ('paste' in step) focused().dispatchEvent(new ClipboardEvent('paste', { clipboardData: carrying(step.paste), bubbles: true, cancelable: true }));
  else if ('select' in step) {
    const field = focused();
    if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) throw new Error('no field has the focus');
    field.setSelectionRange(...step.select);
    // React and the port both look at the caret then.
    field.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  } else if ('drop' in step) dragged(step.on, 'drop', carrying(step.drop));
  else if ('drag' in step) dragged(step.on, step.drag === 'over' ? 'dragover' : 'dragleave', carrying(step.carries ?? []));
  else if ('set' in step) stageOf().set(JSON.stringify(step.set));
  else if ('answers' in step) stageOf().answers(JSON.stringify(step.answers));
};

/** Takes every fade to its end and says so, as the next frame would. A wheel that turns goes to its start. */
const still = () => {
  for (const animation of document.getAnimations()) {
    if (animation.effect?.getComputedTiming().endTime === Infinity) {
      animation.pause();
      animation.currentTime = 0;
      continue;
    }
    const target = animation.effect instanceof KeyframeEffect ? animation.effect.target : null;
    animation.finish();
    if (animation instanceof CSSAnimation) target?.dispatchEvent(new AnimationEvent('animationend', { animationName: animation.animationName, bubbles: true }));
  }
  // The browser takes the focus away from what is inert when it draws next, and that can be a second from now.
  if (focused().closest('[inert]')) focused().blur();
};

const STYLES = [
  'color', 'backgroundColor', 'borderTopColor', 'borderTopWidth', 'borderTopLeftRadius', 'boxShadow', 'fontSize', 'fontWeight', 'fontFamily', 'lineHeight', 'opacity', 'cursor',
  'display', 'visibility', 'overflowX', 'overflowY', 'pointerEvents', 'zIndex', 'textOverflow', 'whiteSpace', 'transform', 'rotate', 'outlineStyle',
] as const;

/** Which element has the focus: its place among what is drawn, and its name. */
const whereFocus = (all: Element[]) => {
  const active = document.activeElement;
  if (!active || active === document.body) return null;
  return [all.indexOf(active), active.tagName.toLowerCase(), active.getAttribute('data-testid') ?? active.getAttribute('aria-label')];
};

const look = () => {
  still();
  const layers = drawn();
  const all = layers.flatMap(within);
  const markup = layers.flatMap((element) => {
    // React keeps the attribute in step with what is typed. The property is what shows in both.
    for (const field of element.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) {
      if (field instanceof HTMLInputElement && field.type === 'checkbox') field.toggleAttribute('checked', field.checked);
      else if (field.type !== 'radio') field.setAttribute('value', field.value);
    }
    // An option of React's has no attribute for what is chosen. The property is what shows here too.
    for (const option of element.querySelectorAll('option')) option.removeAttribute('selected');
    return [...pieces(alone(element)), ...partsShown(element)];
  });
  const boxes = all.map((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    const style = getComputedStyle(element);
    const chosen = element instanceof HTMLSelectElement ? `chosen=${element.value} ` : '';
    const scrolled = `${element.scrollTop},${element.scrollHeight}`;
    return [element.tagName.toLowerCase(), chosen, ...[x, y, width, height].map((side) => side.toFixed(1)), scrolled, ...STYLES.map((name) => style[name])].join(' ').replace('matrix(1, 0, 0, 1, 0, 0)', 'none');
  });
  const heard = JSON.parse(stageOf().heard()) as unknown;
  const texts = copied.splice(0);
  return { heard: texts.length > 0 ? [heard, { copied: texts }] : heard, focus: whereFocus(all), markup, boxes };
};

/** Every walk with `named` in its name. Each piece of markup and each box is written once, and a step has their places. */
export async function record(walks: Walk[], named = '') {
  tellFocus();
  tellTime();
  if (walks.some(({ moves }) => moves)) tellMoves();
  const places = new Map<string, number>();
  const place = (piece: string) => {
    if (!places.has(piece)) places.set(piece, places.size);
    return places.get(piece);
  };
  const recorded = [];
  for (const walk of walks.filter(({ name }) => name.includes(named))) {
    const steps: unknown[] = [];
    parts = walk.parts ?? {};
    const see = async (milliseconds: number) => {
      await settle(milliseconds);
      still();
      await settle(20);
      const { markup, boxes, ...seen } = look();
      steps.push({ ...seen, markup: markup.map(place), boxes: boxes.map(place) });
    };
    try {
      focused().blur();
      stageOf().show(JSON.stringify(walk));
      await see(walk.starts ?? 60);
      for (const step of walk.steps ?? []) {
        await act(step);
        await see('wait' in step ? step.wait : 60);
      }
    } catch (error) {
      steps.push({ failed: String(error) });
    }
    recorded.push({ name: walk.name, did: walk.steps ?? [], steps });
    stageOf().show('null');
    await settle(20);
  }
  return { window: [innerWidth, innerHeight], pieces: [...places.keys()], walks: recorded };
}

/** Records on its own, puts the text of it in `window.recording`, and marks the page when it is there. */
export function start(walks: Walk[], named = ''): string {
  const page = document.documentElement;
  if (page.dataset.walked) throw new Error('this page has played walks already, so load it again first');
  page.dataset.walked = 'no';
  const keep = (text: string) => {
    Object.assign(window, { recording: text });
    page.dataset.walked = 'yes';
  };
  record(walks, named).then((recording) => keep(JSON.stringify(recording)), (error: unknown) => keep(String(error)));
  return `${walks.filter(({ name }) => name.includes(named)).length} walks started`;
}

/** Leaves a walk standing after its first steps, for a picture of it. */
export async function pose(walks: Walk[], name: string, steps = Infinity) {
  tellFocus();
  tellTime();
  const walk = walks.find((each) => each.name === name);
  if (!walk) throw new Error(`there is no walk ${name}`);
  if (walk.moves) tellMoves();
  stageOf().show(JSON.stringify(walk));
  await settle(60);
  for (const step of (walk.steps ?? []).slice(0, steps)) {
    await act(step);
    await settle('wait' in step ? step.wait : 60);
  }
  still();
}
