/**
 * `@tanstack/virtual-core` as the conversation uses it, in a page made of numbers.
 *
 * The page has an element that scrolls, rows with a height of their own, frames, and a size watch that tells a frame
 * later. `tests/recorded.rs` has the same page. A drawing comes after the step that asked for it, as in
 * the port, never inside of it.
 *
 * The second recording plays it as WebKit, where the library listens to the wheel.
 */
import { Virtualizer, approxEqual, elementScroll, observeElementOffset, observeElementRect } from '@tanstack/virtual-core';
// The library keeps its first answer about the browser. This is its own way to ask again.
import { _resetIOSDetectionForTests, isWebKit } from '../../../../node_modules/@tanstack/virtual-core/dist/esm/ios-gesture.js';
import { classifyScrollEvent, externalRetiresCommand } from '../../../../node_modules/@tanstack/virtual-core/dist/esm/scroll-classifier.js';
import { measured } from './measured-rows';

/** What a list shows: `count` rows from row `first` on, without the ones in `gone`. With `turns` the wheel turns meanwhile,
 * and the page tells of a scroll by `scrolls`. */
interface Listed { turns?: boolean; scrolls?: number; first: number; count: number; gone?: number[]; top?: boolean; bottom?: boolean; paged: boolean }
type Step = ['list', Listed] | ['user' | 'push' | 'wheel' | 'bounce', number] | ['frames', number] | ['end', boolean] | ['grow', number, number] | ['outer', number] | ['at', number] | ['replace' | 'away' | 'back'] | ['guess', number, number];
interface World {
  estimates: number[];
  heights: number[];
  outer: number;
  /** The page scrolls in steps of this size, as a screen at 125% does. */
  pixel: number;
  /** How far the element scrolls beyond the rows, such as for a padding of its own. */
  tail?: number;
  /** How long a frame takes, when it is not `FRAME_MS`. */
  tick?: number;
}

const FRAME_MS = 16;

function virtualList({ estimates: startEstimates, heights: startHeights, outer, pixel, tail = 0, tick = FRAME_MS }: World, steps: Step[]): unknown[] {
  const estimates = [...startEstimates];
  const heights = [...startHeights];
  let lines: unknown[] = [];
  let now = 0;
  let nextId = 0;
  let frames = new Map<number, () => void>();
  const timers = new Map<number, { at: number; run: () => void }>();
  const watches: Array<{ tell: (entries: unknown[]) => void; seen: Set<object>; news: Set<object> }> = [];
  class FakeResizeObserver {
    private watch;
    constructor(tell: (entries: unknown[]) => void) {
      this.watch = { tell, seen: new Set<object>(), news: new Set<object>() };
      watches.push(this.watch);
    }
    observe(node: object) { this.watch.seen.add(node); this.watch.news.add(node); }
    unobserve(node: object) { this.watch.seen.delete(node); this.watch.news.delete(node); }
    disconnect() { this.watch.seen.clear(); this.watch.news.clear(); }
  }
  const page = {
    ResizeObserver: FakeResizeObserver,
    performance: { now: () => now },
    requestAnimationFrame: (run: () => void) => { nextId += 1; frames.set(nextId, run); return nextId; },
    cancelAnimationFrame: (id: number) => { frames.delete(id); },
    setTimeout: (run: () => void, delay: number) => { nextId += 1; timers.set(nextId, { at: now + delay, run }); return nextId; },
    clearTimeout: (id: number) => { timers.delete(id); },
  };
  let content = 0;
  let glide: number | null = null;
  let hasScrolled = false;
  const listeners = new Set<() => void>();
  const wheelListeners = new Set<() => void>();
  let isInPage = true;
  const element = {
    ownerDocument: { defaultView: page },
    clientWidth: 100,
    clientHeight: outer,
    scrollTop: 0,
    get scrollHeight() { return Math.max(content + tail, this.clientHeight); },
    scrollTo({ top, behavior }: { top: number; behavior?: string }) {
      lines.push(['to', top, behavior === 'smooth']);
      glide = behavior === 'smooth' ? limit(top) : null;
      if (glide === null) moveTo(top);
    },
    addEventListener: (name: string, run: () => void) => {
      if (name === 'scroll') listeners.add(run);
      if (name === 'wheel') wheelListeners.add(run);
    },
    removeEventListener: (_name: string, run: () => void) => { listeners.delete(run); wheelListeners.delete(run); },
  };
  const limit = (top: number) => Math.min(Math.round(Math.max(top, 0) / pixel) * pixel, element.scrollHeight - element.clientHeight);
  function moveTo(top: number) {
    const next = limit(top);
    if (next === element.scrollTop) return;
    element.scrollTop = next;
    hasScrolled = true;
  }

  let rows: number[] = [];
  let listed: Listed = { first: 0, count: 0, paged: false };
  let mustDraw = true;
  interface Node { row: number; index: number; isConnected: boolean; offsetHeight: number; getAttribute: () => string }
  const nodes = new Map<number, Node>();
  const options = () => {
    const shown = rows;
    return {
      count: shown.length,
      getScrollElement: () => (isInPage ? element as unknown as Element : null),
      estimateSize: (index: number) => estimates[shown[index]],
      getItemKey: (index: number) => `row-${shown[index]}`,
      overscan: 8,
      paddingStart: listed.top ? 48 : 0,
      paddingEnd: listed.bottom ? 48 : 0,
      anchorTo: listed.paged ? 'end' as const : undefined,
      scrollEndThreshold: listed.paged ? -1 : undefined,
      observeElementRect, observeElementOffset, scrollToFn: elementScroll,
      onChange: () => { mustDraw = true; },
    };
  };
  const list = new Virtualizer<Element, Element, string>(options());
  const draw = () => {
    mustDraw = false;
    list.setOptions(options());
    const items = list.getVirtualItems();
    const total = list.getTotalSize();
    lines.push(['drawn', items[0]?.index ?? null, items.at(-1)?.index ?? null, items[0]?.start ?? null, total]);
    content = total;
    moveTo(element.scrollTop);
    const drawn = new Map(items.map((item) => [rows[item.index], item.index]));
    for (const [row, node] of [...nodes]) {
      const index = drawn.get(row);
      if (index !== undefined) {
        node.index = index;
        continue;
      }
      node.isConnected = false;
      nodes.delete(row);
      list.measureElement(null);
    }
    for (const [row, index] of drawn) {
      if (nodes.has(row)) continue;
      const node: Node = { row, index, isConnected: true, offsetHeight: heights[row], getAttribute: () => String(node.index) };
      nodes.set(row, node);
      list.measureElement(node as unknown as Element);
    }
    if (listed.turns) {
      listed.turns = false;
      for (const run of wheelListeners) run();
    }
    if (listed.scrolls) {
      moveTo(element.scrollTop + listed.scrolls);
      listed.scrolls = 0;
      hasScrolled = false;
      for (const run of listeners) run();
    }
    list._willUpdate();
  };
  const drawAll = () => { for (let turn = 0; turn < 20 && mustDraw; turn += 1) draw(); };
  const tellScrolled = () => {
    if (!hasScrolled) return;
    hasScrolled = false;
    for (const run of listeners) run();
    drawAll();
  };
  const frame = () => {
    now += tick;
    for (const [id, timer] of [...timers]) {
      if (timer.at > now || !timers.delete(id)) continue;
      timer.run();
      drawAll();
    }
    if (glide !== null) {
      const left = limit(glide) - element.scrollTop;
      const to = Math.abs(left) < 4 ? limit(glide) : element.scrollTop + Math.trunc(left / 3);
      if (to === limit(glide)) glide = null;
      moveTo(to);
    }
    tellScrolled();
    const due = frames;
    frames = new Map();
    for (const run of due.values()) run();
    drawAll();
    for (const { tell, seen, news } of [...watches]) {
      const entries = [...news].filter((node) => seen.has(node)).map((node) => (node === element
        ? { target: node }
        : { target: node, borderBoxSize: [{ blockSize: (node as Node).isConnected ? heights[(node as Node).row] : 0 }] }));
      news.clear();
      if (entries.length > 0) tell(entries);
      drawAll();
    }
  };
  const answers: unknown[] = [];
  for (const [name, ...values] of steps) {
    if (name === 'list') {
      listed = { ...values[0] as Listed };
      rows = Array.from({ length: listed.count }, (_, index) => listed.first + index).filter((row) => !listed.gone?.includes(row));
      draw();
      drawAll();
    } else if (name === 'user' || name === 'push') {
      // A push is a scroll whose event comes with the next frame, after what the steps between do.
      glide = null;
      moveTo(element.scrollTop + (values[0] as number));
      if (name === 'user') frame();
    } else if (name === 'replace' || name === 'away' || name === 'back') {
      // The element leaves the page, another one with the same rows comes, or both at once.
      if (name !== 'back') {
        isInPage = false;
        list._willUpdate();
        glide = null;
        element.scrollTop = 0;
        hasScrolled = false;
      }
      if (name !== 'away') {
        isInPage = true;
        list._willUpdate();
        drawAll();
      }
    } else if (name === 'guess') {
      // Another estimate for this row, which the next list has.
      estimates[values[0] as number] = values[1] as number;
    } else if (name === 'wheel') {
      for (const run of wheelListeners) run();
      drawAll();
      glide = null;
      moveTo(element.scrollTop + (values[0] as number));
      frame();
    } else if (name === 'bounce') {
      // This far beyond the top, or beyond the end. The next drawing brings it back.
      const beyond = values[0] as number;
      glide = null;
      element.scrollTop = beyond < 0 ? beyond : element.scrollHeight - element.clientHeight + beyond;
      hasScrolled = true;
      frame();
    } else if (name === 'frames') {
      for (let count = 0; count < (values[0] as number); count += 1) frame();
    } else if (name === 'end') {
      list.scrollToEnd({ behavior: values[0] ? 'smooth' : 'auto' });
    } else if (name === 'grow') {
      const row = values[0] as number;
      heights[row] = values[1] as number;
      const node = nodes.get(row);
      if (node) for (const watch of watches) if (watch.seen.has(node)) watch.news.add(node);
    } else if (name === 'outer') {
      element.clientHeight = values[0] as number;
      moveTo(element.scrollTop);
      for (const watch of watches) if (watch.seen.has(element)) watch.news.add(element);
    } else {
      const item = list.getVirtualItemForOffset(values[0] as number);
      lines.push(['item', item ? [item.index, item.start, item.size] : null]);
    }
    answers.push([element.scrollTop, list.scrollOffset, list.isScrolling, lines]);
    lines = [];
  }
  return answers;
}

/** Numbers that look random and are the same each time. */
const numbers = (seed: number) => {
  let state = seed;
  return (below: number): number => {
    state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff;
    return (state >> 8) % below;
  };
};
const ROWS = 90;

/** A reader who scrolls, reads history and follows new turns, as far as `kind` lets them. */
function scene(seed: number, kind: 'whole' | 'paged'): [World, Step[]] {
  const pick = numbers(seed * 7919 + 13);
  const estimates = Array.from({ length: ROWS }, () => 64 + pick(12) * 20);
  const heights = estimates.map((estimate) => (pick(3) === 0 ? estimate : 40 + pick(400)));
  const world = { estimates, heights, outer: 300 + pick(4) * 100, pixel: seed % 2 ? 1 : 0.8 };
  const isPaged = kind === 'paged';
  let first = isPaged ? 45 + pick(20) : 0;
  let end = isPaged ? 80 : 5 + pick(60);
  let gone: number[] = [];
  const list = (): Step => ['list', { first, count: end - first, paged: isPaged, ...(gone.length > 0 ? { gone } : {}), ...(isPaged && first > 0 ? { top: true } : {}), ...(isPaged && end < 85 && seed % 3 === 0 ? { bottom: true } : {}) }];
  const steps: Step[] = [list(), ['frames', 2]];
  if (pick(3) > 0) steps.push(['end', false], ['frames', 3]);
  for (let count = 0; count < 26; count += 1) {
    const choice = pick(16);
    if (choice < 4) steps.push([pick(2) ? 'user' : 'push', (pick(2) ? 1 : -1) * (pick(2) ? 1 + pick(6) : 20 + pick(700))]);
    else if (choice < 6) steps.push(['user', -(100 + pick(1500))]);
    else if (choice < 7) steps.push(['frames', 12]);
    else if (choice < 8) steps.push(['end', pick(4) === 0]);
    else if (choice < 9) steps.push(['end', true], ['frames', 1 + pick(6)]);
    else if (choice < 11 && end < ROWS) {
      end += 1;
      steps.push(list(), ...(pick(2) ? [['end', true] as Step] : []));
    } else if (choice < 13 && first > 0) {
      first = Math.max(0, first - 1 - pick(20));
      steps.push(list());
    } else if (choice === 13) steps.push(['grow', first + pick(end - first), 30 + pick(500)]);
    else if (choice === 14) {
      if (pick(3) === 0) steps.push(['outer', 200 + pick(5) * 100]);
      else {
        gone = pick(2) ? [first + pick(end - first)] : [];
        steps.push(list());
      }
    } else steps.push(['at', pick(8000)]);
    if (pick(2)) steps.push(['frames', 1 + pick(3)]);
  }
  steps.push(['frames', 12]);
  return [world, steps];
}

/** Much at once near the end: what the page answers to a scroll of the list comes after rows changed again. */
function busyScene(seed: number): [World, Step[]] {
  const pick = numbers(seed * 104729 + 7);
  const estimates = Array.from({ length: ROWS }, () => 64 + pick(6) * 20);
  const heights = estimates.map((estimate) => (pick(2) === 0 ? estimate : 40 + pick(300)));
  const world = { estimates, heights, outer: 300 + pick(3) * 100, pixel: pick(2) ? 1 : 0.8 };
  const paged = pick(2) === 0;
  let first = 20;
  let end = 50;
  const list = (): Step => ['list', { first, count: end - first, paged }];
  const steps: Step[] = [list(), ['frames', 2], ['end', pick(3) === 0]];
  for (let count = 0; count < 40; count += 1) {
    const choice = pick(12);
    if (choice < 3) steps.push(['end', pick(3) === 0]);
    else if (choice < 5) steps.push(['push', (pick(3) ? -1 : 1) * (pick(2) ? 1 + pick(4) : 10 + pick(300))]);
    else if (choice < 8) steps.push(['grow', end - 1 - pick(6), 20 + pick(400)]);
    else if (choice === 8) {
      end = Math.min(ROWS, Math.max(first + 2, end + pick(9) - 4));
      steps.push(list());
    } else if (choice === 9) {
      first = Math.max(0, Math.min(end - 2, first + pick(9) - 5));
      steps.push(list());
    } else steps.push(['frames', 1 + pick(2)]);
    if (pick(3) === 0) steps.push(['frames', 1]);
    if (pick(12) === 0) steps.push(['frames', 11]);
  }
  steps.push(['frames', 12]);
  return [world, steps];
}

/** A reader with a wheel, or two fingers on a touchpad: many small turns, while rows are measured and history comes. */
function wheelScene(seed: number): [World, Step[]] {
  const pick = numbers(seed * 15485863 + 29);
  const estimates = Array.from({ length: ROWS }, () => 64 + pick(10) * 20);
  const heights = estimates.map((estimate) => (pick(4) === 0 ? estimate : 40 + pick(350)));
  const world = { estimates, heights, outer: 300 + pick(4) * 100, pixel: seed % 2 ? 1 : 0.8 };
  const paged = pick(4) > 0;
  let first = paged ? 20 + pick(40) : 0;
  let end = first + (pick(6) === 0 ? 2 : 8 + pick(20));
  const list = (): Step => ['list', { first, count: end - first, paged, ...(paged && first > 0 && seed % 3 ? { top: true } : {}) }];
  const steps: Step[] = [list(), ['frames', 2]];
  if (pick(3) > 0) steps.push(['end', false], ['frames', 3]);
  for (let count = 0; count < 24; count += 1) {
    const choice = pick(14);
    if (choice < 5) {
      const turn = (pick(4) ? -1 : 1) * (20 + pick(260));
      for (let turns = 1 + pick(14); turns > 0; turns -= 1) {
        steps.push(['wheel', turn]);
        if (pick(9) === 0) steps.push(['grow', first + pick(end - first), 30 + pick(400)]);
      }
    } else if (choice < 7 && first > 0) {
      first = Math.max(0, first - 1 - pick(12));
      steps.push(list());
    } else if (choice === 7) steps.push(['end', pick(2) === 0]);
    else if (choice === 8) steps.push(['bounce', (pick(3) ? -1 : 1) * (2 + pick(80))]);
    else if (choice === 9) steps.push(['bounce', pick(2) ? -30 : 30], ['grow', first + pick(end - first), 30 + pick(400)], ['bounce', -12]);
    else if (choice === 10) steps.push(['grow', first + pick(end - first), 20 + pick(400)]);
    else if (choice === 11) steps.push([pick(2) ? 'push' : 'user', (pick(2) ? 1 : -1) * pick(500)]);
    else if (choice === 12 && end < ROWS) {
      end += 1;
      steps.push(list(), ...(pick(2) ? [['end', true] as Step] : []));
    } else steps.push(['frames', 10]);
    if (pick(3) === 0) steps.push(['frames', 1 + pick(3)]);
  }
  steps.push(['frames', 24]);
  return [world, steps];
}

/** An element that bounces at its ends while the list is told to go to the end, and rows change. */
function bounceScene(seed: number): [World, Step[]] {
  const pick = numbers(seed * 6700417 + 3);
  const estimates = Array.from({ length: ROWS }, () => 64 + pick(8) * 20);
  const heights = estimates.map((estimate) => (pick(3) === 0 ? estimate : 30 + pick(300)));
  const world = { estimates, heights, outer: 300 + pick(5) * 100, pixel: pick(2) ? 1 : 0.8 };
  const paged = pick(3) > 0;
  let first = 20;
  let count = 1 + pick(14);
  const list = (): Step => ['list', { first, count, paged, ...(pick(3) === 0 ? { turns: true } : {}) }];
  const steps: Step[] = [list(), ['frames', 2], ['end', false], ['frames', 3]];
  for (let turn = 0; turn < 30; turn += 1) {
    const choice = pick(12);
    if (choice < 3) steps.push(['bounce', (pick(2) ? 1 : -1) * (2 + pick(60))]);
    else if (choice < 5) steps.push(['end', pick(2) === 0]);
    else if (choice < 8) steps.push(['grow', first + pick(count), 20 + pick(350)]);
    else if (choice === 8) {
      const more = Math.min(first, pick(6));
      first -= more;
      count += more;
      steps.push(list());
    } else if (choice === 9) {
      count = Math.max(1, Math.min(ROWS - first, count + pick(12) - 6));
      steps.push(list());
    } else if (choice === 10) steps.push(['wheel', (pick(2) ? 1 : -1) * pick(200)]);
    else if (pick(4) === 0) steps.push(['replace']);
    if (pick(2)) steps.push(['frames', 1 + pick(2)]);
    if (pick(10) === 0) steps.push(['frames', 12]);
  }
  steps.push(['frames', 24]);
  return [world, steps];
}

const WINDOWS = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36 Edg/142.0.0.0';
const MAC = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)';
const LINUX = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15';

/** Runs in a browser with this name, and in the one from before again after it. */
function asBrowser<Answer>(userAgent: string, run: () => Answer): Answer {
  const before = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { userAgent, platform: 'test', maxTouchPoints: 0 } });
  _resetIOSDetectionForTests();
  try {
    return run();
  } finally {
    if (before) Object.defineProperty(globalThis, 'navigator', before);
    _resetIOSDetectionForTests();
  }
}

/** So many times more scenes than the ones that are kept. */
const TIMES = Math.max(Math.round(Number(process.env.PORT_SAMPLES ?? 25) / 25), 1);
const scenes = (count: number, scene: (seed: number) => [World, Step[]], first = 1) => Array.from({ length: count * TIMES }, (_, index) => scene(index + first));
const some = (count: number, kind: 'whole' | 'paged') => scenes(count, (seed) => scene(seed, kind));
const flat = { estimates: Array.from({ length: ROWS }, () => 64), heights: Array.from({ length: ROWS }, () => 64), outer: 400, pixel: 1 };

/** Rows with a height unlike their estimate. */
const uneven = { ...flat, heights: flat.heights.map((height, row) => height + (row % 3) * 40) };
const history = (first: number, count: number, change: Partial<Listed> = {}): Step => ['list', { first, count, paged: true, ...change }];
const whole = (count: number): Step => ['list', { first: 0, count, paged: false }];
/** The reader pulls the list back to where it was in the frame in which it comes to rest. It had just set out for the new end. */
const pulledBack: Step[] = [whole(60), ['frames', 2], ['end', false], ['frames', 9], ['grow', 59, 164], ['frames', 1], ['end', false], ['push', -100]];
/** Lists without their element, an element without a height, and lists that change only a little. */
const odd: [World, Step[]][] = [
  // Rows come above the place the list keeps while its element is away.
  [uneven, [history(40, 30), ['frames', 2], ['end', false], ['frames', 3], ['away'], history(20, 50), ['end', false], ['at', 700], history(18, 53), ['back'], ['frames', 12], ['user', -300], ['frames', 12]]],
  [uneven, [history(30, 40), ['frames', 2], ['user', 900], ['frames', 12], ['away'], history(10, 60), history(10, 62), ['back'], ['end', true], ['frames', 12]]],
  [uneven, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['user', 1500], ['frames', 12], ['away'], ['list', { first: 0, count: 61, paged: false }], ['back'], ['frames', 12]]],
  // The element has no height for a while, and rows that have none.
  [uneven, [history(20, 40), ['frames', 2], ['user', 800], ['outer', 0], ['frames', 2], history(15, 45), ['frames', 2], ['end', false], ['frames', 2], ['outer', 400], ['frames', 12]]],
  [uneven, [history(20, 40), ['frames', 2], ['user', 800], ['frames', 2], ['grow', 30, 0], ['grow', 31, 0], ['frames', 3], ['user', -600], ['frames', 12], ['grow', 30, 90], ['frames', 3]]],
  [flat, [...pulledBack, ['frames', 12]]],
  [flat, [...pulledBack, whole(61), ['frames', 12]]],
  // The reader is at rows without a height when history comes, and one of them is gone then.
  [flat, [history(20, 40), ['frames', 2], ['user', 256], ['frames', 12], ['grow', 24, 0], ['grow', 25, 0], ['frames', 3], history(10, 50), ['frames', 12]]],
  [flat, [history(20, 40), ['frames', 2], ['user', 256], ['frames', 12], ['grow', 24, 0], ['grow', 25, 0], ['frames', 3], history(10, 50, { gone: [24, 25] }), ['frames', 12]]],
  [flat, [history(20, 40), ['frames', 2], ['user', 256], ['frames', 12], ['grow', 24, 0], ['grow', 25, 0], ['frames', 3], history(10, 50, { gone: [26] }), ['frames', 12]]],
  // Only the space above or below the rows changes.
  [uneven, [history(20, 40, { top: true }), ['frames', 2], ['user', 800], ['frames', 12], history(20, 40), ['frames', 2], history(20, 40, { bottom: true }), ['frames', 2], ['end', false], ['frames', 3], history(20, 40, { top: true, bottom: true }), ['frames', 12]]],
  // Only an estimate changes: of a row that was never drawn, of one that was, and of one that is.
  [uneven, [history(20, 60), ['frames', 2], ['user', 1200], ['frames', 12], ['guess', 75, 500], history(20, 60), ['frames', 2], ['guess', 21, 500], history(20, 60), ['frames', 2], ['guess', 34, 500], history(20, 60), ['frames', 2], ['end', false], ['frames', 12]]],
];

/** The row at the place of `at` has this height. */
const withRow = (world: World, at: number, height: number): World => ({ ...world, estimates: world.estimates.with(at, height), heights: world.heights.with(at, height) });
/** At the end of 60 rows, and all is at rest. */
const atEnd: Step[] = [whole(60), ['frames', 2], ['end', false], ['frames', 12]];
/** Where a decision of the list goes one way at a number and the other way beside it. */
const close: [World, Step[]][] = [
  // As many rows as before, with another one at both ends, at the last or at the first, while the list glides to its end.
  ...[history(15, 40), history(20, 41, { gone: [30] }), history(19, 41, { gone: [30] })].flatMap((next): [World, Step[]][] => [
    [uneven, [history(20, 40), ['frames', 2], ['end', true], ['frames', 2], next, ['frames', 12]]],
    [uneven, [history(20, 40), ['frames', 2], ['user', 700], ['frames', 12], next, ['frames', 12]]],
  ]),
  [flat, [history(0, 0), ['frames', 2], history(0, 0), ['frames', 2], history(0, 1), history(0, 0), ['frames', 2]]],
  // A row that was never drawn is guessed a little higher, and then more than a little.
  [flat, [history(20, 60), ['frames', 2], ['user', 2400], ['frames', 12], ['guess', 36, 64.005], history(20, 60), ['frames', 2], ['guess', 36, 64.03], history(20, 60), ['frames', 2]]],
  // Many low rows are in view while the list glides, and only the ones near the end are measured.
  ...[400, 420, 440].map((outer): [World, Step[]] => [{ estimates: flat.heights.map(() => 20), heights: flat.heights.map((_, row) => 20 + (row % 3) * 7), outer, pixel: 1 }, [whole(90), ['frames', 2], ['end', true], ['frames', 30], ['user', -500], ['frames', 12], ['end', true], ['grow', 70, 90], ['frames', 30]]]),
  // The end moves away while the list glides: as far as the view is high, less far, and farther.
  ...[100, 136, 199, 200, 201, 300].map((height): [World, Step[]] => [withRow(flat, 60, height), [...atEnd, ['user', -300], ['frames', 12], ['end', true], whole(61), ['frames', 14]]]),
  // The same in an element that has no height by then.
  ...[-270, -300, -330, -900].map((by): [World, Step[]] => [flat, [...atEnd, ['user', by], ['frames', 12], ['end', true], ['outer', 0], ['frames', 1], ['grow', 59, 80], ['frames', 4], ['outer', 400], ['frames', 12]]]),
  // The way to the end takes 5000 ms to the millisecond.
  [{ ...flat, tick: 20 }, [whole(60), ['frames', 2], ['end', false], ...Array.from({ length: 254 }, (_, index): Step[] => [['grow', 59, 65 + index], ['frames', 1]]).flat(), ['frames', 12]]],
  // The element is this far beyond its end, or before its start, when a row above the view grows.
  ...[-1, -0.5, 0, 0.5, 1, 1.25, 2].map((beyond): [World, Step[]] => [flat, [...atEnd, ['grow', 50, 114], ['bounce', beyond], ['frames', 12]]]),
  // The reader is where a row starts that turns out higher, and where one ends that grows.
  ...[1919, 1920, 1921].map((by): [World, Step[]] => [{ ...flat, heights: flat.heights.map((height, row) => (row < 30 ? height : 100)) }, [whole(60), ['frames', 2], ['user', by], ['frames', 12], ['grow', 29, 90], ['frames', 12]]]),
  // A row above grows again while the reader scrolls down, and up.
  ...[300, -300].map((by): [World, Step[]] => [flat, [whole(60), ['frames', 2], ['user', 1900], ['frames', 12], ['user', by], ['grow', Math.floor((1900 + by) / 64) - 3, 100], ['frames', 1], ['grow', Math.floor((1900 + by) / 64) - 3, 130], ['frames', 1], ['frames', 12]]]),
  // Two rows above the view grow together with one in it.
  [flat, [whole(60), ['frames', 2], ['user', 650], ['frames', 12], ['grow', 8, 164], ['grow', 9, 164], ['grow', 11, 114], ['frames', 12]]],
  // The page is lower than asked, by a pixel and a half, when it says so, and the wheel turns.
  [withRow(flat, 59, 1.5), [whole(60), ['frames', 2], ['end', false], whole(59), whole(60), ['wheel', 0], ['frames', 12]]],
  // The list has grown meanwhile, so the page is not where it could be.
  [flat, [whole(60), ['frames', 2], ['end', false], whole(58), whole(59), ['wheel', 0], ['frames', 12]]],
  // History comes or goes above a reader at the top, or a pixel from it, while the wheel turns.
  ...[0, 1, 2].flatMap((at) => [0, 300].map((by): [World, Step[]] => [flat, [history(20, 40), ['frames', 2], ['user', at], ['frames', 12], history(10, 50, { turns: true }), ['wheel', by], ['wheel', 0], ['wheel', 0], ['wheel', 0], ['frames', 12]]])),
  ...[640, 641, 642].map((at): [World, Step[]] => [flat, [history(20, 40), ['frames', 2], ['user', at], ['frames', 12], history(30, 30, { turns: true }), ['wheel', 0], ['wheel', 0], ['wheel', 0], ['frames', 12]]]),
  // What the list still has to scroll is kept while it glides, and then so few rows are left that all of them fit.
  ...[114, 264].flatMap((height) => [1, 4, 6, 7].map((count): [World, Step[]] => [flat, [...atEnd, ['grow', 50, height], ['bounce', 30], ['end', true], whole(count), ['frames', 12]]])),
  // The list has just glided to its end when history comes twice before the next frame.
  [flat, [history(20, 40), ['frames', 2], ['end', false], ['frames', 12], ['end', true], ['frames', 1], history(10, 50), history(5, 55), ['frames', 12]]],
  // What is left of the list is a little higher than the view. The reader goes to its top, and then all of it fits.
  [withRow(flat, 38, 17), [history(20, 40), ['frames', 2], ['user', 960], ['frames', 12], history(32, 7), ['frames', 2], ['user', -1], history(32, 6), ['frames', 12]]],
  // The list jumps to its end and gets lower twice, then higher, before the page tells of the jump.
  ...[[56, 50, 54], [56, 40, 44], [50, 40, 57]].flatMap((counts) => [0, 640].map((at): [World, Step[]] => [{ ...flat, heights: flat.heights.map(() => 84) }, [
    whole(60), ['frames', 2], ['user', at], ['frames', 12], ['end', false],
    ...counts.map((count, index): Step => ['list', { first: index + 1, count, paged: false }]), ['frames', 12],
  ]])),
];
/** The scenes in an element that scrolls a little farther than its rows. */
const tailed = (scene: (seed: number) => [World, Step[]]) => (seed: number): [World, Step[]] => {
  const [world, steps] = scene(seed);
  return [{ ...world, tail: [0.5, 0.6, 1, 30, 200][seed % 5] }, steps];
};

/** What the list knows when the page tells of a scroll. The element scrolls as far as `max`, and the list is `hold` beyond it. */
interface Told {
  offset: number; isScrolling: boolean; max: number; hold: number; before: number;
  write: { target: number; smooth: boolean; lowMaxes: number[] } | null; clampedMax: number | null; ownWriteAt: number | null;
  way: { phase: 'instant' | 'smooth' | 'smoothLanded' | 'smoothFinishing'; lastTarget: number } | null;
}
function whatScrolled({ offset, isScrolling, max, hold, before, write, clampedMax, ownWriteAt, way }: Told): [string, boolean] {
  const kind = classifyScrollEvent({ offset, isScrolling, elementMax: isScrolling ? max : null, holdOffset: hold, scrollOffset: before, pendingWrite: write, clampedMaxAtWrite: clampedMax, ownWriteAt });
  const command = way && { index: 1, align: 'end' as const, toEnd: true, startedAt: 0, stableFrames: 0, behavior: 'auto' as const, phase: way.phase, lastTargetOffset: way.lastTarget };
  return [kind, externalRetiresCommand({ kind, offset, command, target: () => Math.max(max + hold, 0), prevOffset: before, maxOffset: () => max + hold })];
}
/** Numbers beside each other, so that each comparison is seen from both of its sides. */
function told(seed: number): Told {
  const pick = numbers(seed * 611953 + 5);
  const max = [0, 100, 640][pick(3)];
  const hold = [0, 0, 40, -60][pick(4)];
  const beside = (value: number) => value + [0, 0, 0.5, 0.75, 1, 1.25, 1.5, 2, 300][pick(9)] * (pick(2) ? 1 : -1);
  const offset = beside(max + hold);
  const place = () => beside([offset, max + hold, max][pick(3)]);
  const maybe = <Value>(value: () => Value) => (pick(2) ? value() : null);
  return {
    offset, isScrolling: pick(3) > 0, max, hold, before: pick(4) ? place() : offset,
    write: maybe(() => ({ target: place(), smooth: pick(4) === 0, lowMaxes: Array.from({ length: pick(3) }, place) })),
    clampedMax: maybe(place), ownWriteAt: maybe(place),
    way: pick(4) ? { phase: (['instant', 'instant', 'smooth', 'smoothLanded', 'smoothFinishing'] as const)[pick(5)], lastTarget: place() } : null,
  };
}

/** Whether a scroll to `target` went less far than it was meant to, in an element that scrolls as far as `max`. The method is private. */
function clampedBy(target: number, max: number): boolean {
  const list = new Virtualizer<Element, Element>({ count: 0, getScrollElement: () => null, estimateSize: () => 1, scrollToFn: () => {}, observeElementRect: () => {}, observeElementOffset: () => {} });
  const inside = list as unknown as { _elementMaxScrollOffset: () => number; _clampedBy: (target: number) => unknown };
  inside._elementMaxScrollOffset = () => max;
  return inside._clampedBy(target) !== null;
}

export default {
  'clamped-by': { call: clampedBy, inputs: [-1, 0, 0.25, 0.5, 0.75, 1, 300].flatMap((beyond) => [[beyond, 0], [640 + beyond, 640]]) },
  'is-about': { call: approxEqual, inputs: [0, 1, 1.01, 1.02, 40].flatMap((by) => [[by, 0], [0, by], [500 - by, 500]]) },
  'what-scrolled': { call: whatScrolled, inputs: [
    ...Array.from({ length: 400 * TIMES }, (_, seed) => [told(seed + 1)]),
    // Meant to go beyond the end by a little less than half a pixel, by half a pixel, and by a little more.
    ...[0.25, 0.5, 0.75].map((beyond) => [{ offset: 98.75, isScrolling: true, max: 100, hold: 0, before: 0, write: { target: 100 + beyond, smooth: false, lowMaxes: [] }, clampedMax: null, ownWriteAt: null, way: null } satisfies Told]),
  ] },
  'measured-rows': measured,
  'virtual-list': {
    call: virtualList,
    inputs: [
      // Nothing, one row, and a list that fits.
      [flat, [['list', { first: 0, count: 0, paged: true }], ['at', 0], ['frames', 2], ['list', { first: 0, count: 1, paged: true }], ['at', 5], ['frames', 2]]],
      [flat, [['list', { first: 0, count: 3, paged: false }], ['frames', 2], ['end', true], ['frames', 3], ['grow', 1, 500], ['frames', 3], ['end', false], ['frames', 3], ['grow', 1, 20], ['frames', 12]]],
      [flat, [['list', { first: 40, count: 30, top: true, paged: true }], ['frames', 1], ['user', 500], ['frames', 12], ['list', { first: 20, count: 50, top: true, paged: true }], ['frames', 2], ['list', { first: 0, count: 70, paged: true }], ['frames', 2], ['list', { first: 60, count: 2, paged: true }], ['frames', 12]]],
      // The page tells of a scroll while rows have come above the reader, and the list did not say so to the page yet.
      ...[-7, 5, 300].map((scrolls): [World, Step[]] => [flat, [['list', { first: 20, count: 40, paged: true }], ['frames', 2], ['user', 500], ['frames', 12], ['list', { first: 10, count: 50, paged: true, scrolls }], ['frames', 12]]]),
      // A turn that grows for longer than the way to the end may take, and one that a scroll leaves.
      ...[4].map((step): [World, Step[]] => [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ...Array.from({ length: 330 }, (_, index): Step[] => [['grow', 59, 64 + (index + 1) * step], ['frames', 1]]).flat(), ['push', -300], ['frames', 12]]]),
      ...[-2, -40, 3].map((push): [World, Step[]] => [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ['frames', 1], ['push', push], ['frames', 1], ['push', push], ['grow', 58, 90], ['frames', 12], ['grow', 58, 20], ['frames', 1], ['end', false], ['grow', 59, 300], ['frames', 12]]]),
      ...odd,
      ...some(40, 'whole'),
      ...some(60, 'paged'),
      ...scenes(80, busyScene),
      ...close,
      ...scenes(20, tailed(busyScene), 201),
      ...scenes(20, tailed(bounceScene), 201),
    ],
  },
  'virtual-list-in-webkit': {
    call: (world: World, steps: Step[]) => asBrowser(MAC, () => virtualList(world, steps)),
    inputs: [
      // On the way to the end the wheel turns, a row above grows and one in view gets as much smaller.
      [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ['grow', 50, 114], ['grow', 59, 14], ['wheel', 0], ['frames', 12]]],
      // A row above grows while the element bounces. Then to the end: rows leave and come back before the page answers.
      [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ['frames', 12], ['grow', 50, 114], ['bounce', 30], ['end', false], ['list', { first: 0, count: 58, paged: false }], ['list', { first: 0, count: 60, paged: false }], ['frames', 1], ['frames', 12]]],
      // The same, and a row comes when the list has just glided to the end.
      [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ['frames', 12], ['grow', 50, 114], ['bounce', 30], ['end', true], ['frames', 1], ['list', { first: 0, count: 61, paged: false }], ['frames', 12]]],
      ...odd,
      ...scenes(120, wheelScene),
      ...scenes(20, busyScene, 101),
      ...scenes(160, bounceScene),
      ...close,
      ...scenes(20, tailed(bounceScene), 301),
    ],
  },
  'is-webkit': {
    call: (userAgent: string) => asBrowser(userAgent, isWebKit),
    inputs: [WINDOWS, MAC, LINUX, 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0', 'Mozilla/5.0 (Linux; Android 16) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Mobile Safari/537.36', ''].map((userAgent) => [userAgent]),
  },
};
