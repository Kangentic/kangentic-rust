/**
 * `@tanstack/virtual-core` as the conversation uses it, in a page made of numbers.
 *
 * The page has an element that scrolls, rows with a height of their own, frames, and a size watch that tells a frame
 * later. `tests/recorded/virtual_list.rs` has the same page. A drawing comes after the step that asked for it, as in
 * the port, never inside of it.
 */
import { Virtualizer, elementScroll, observeElementOffset, observeElementRect } from '@tanstack/virtual-core';

/** What a list shows: `count` rows from row `first` on, without the ones in `gone`. */
interface Listed { first: number; count: number; gone?: number[]; top?: boolean; bottom?: boolean; paged: boolean }
type Step = ['list', Listed] | ['user' | 'push', number] | ['frames', number] | ['end', boolean] | ['grow', number, number] | ['outer', number] | ['at', number];
interface World {
  estimates: number[];
  heights: number[];
  outer: number;
  /** The page scrolls in steps of this size, as a screen at 125% does. */
  pixel: number;
}

const FRAME_MS = 16;

function virtualList({ estimates, heights: startHeights, outer, pixel }: World, steps: Step[]): unknown[] {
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
  const listeners: Array<() => void> = [];
  const element = {
    ownerDocument: { defaultView: page },
    clientWidth: 100,
    clientHeight: outer,
    scrollTop: 0,
    get scrollHeight() { return Math.max(content, this.clientHeight); },
    scrollTo({ top, behavior }: { top: number; behavior?: string }) {
      lines.push(['to', top, behavior === 'smooth']);
      glide = behavior === 'smooth' ? limit(top) : null;
      if (glide === null) moveTo(top);
    },
    addEventListener: (name: string, run: () => void) => { if (name === 'scroll') listeners.push(run); },
    removeEventListener: () => {},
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
      getScrollElement: () => element as unknown as Element,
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
    now += FRAME_MS;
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
      listed = values[0] as Listed;
      rows = Array.from({ length: listed.count }, (_, index) => listed.first + index).filter((row) => !listed.gone?.includes(row));
      draw();
      drawAll();
    } else if (name === 'user' || name === 'push') {
      // A push is a scroll whose event comes with the next frame, after what the steps between do.
      glide = null;
      moveTo(element.scrollTop + (values[0] as number));
      if (name === 'user') frame();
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
    answers.push([element.scrollTop, list.scrollOffset, lines]);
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

const some = (count: number, kind: 'whole' | 'paged') => Array.from({ length: count }, (_, index) => scene(index + 1, kind));
const flat = { estimates: Array.from({ length: ROWS }, () => 64), heights: Array.from({ length: ROWS }, () => 64), outer: 400, pixel: 1 };

export default {
  'virtual-list': {
    call: virtualList,
    inputs: [
      // Nothing, one row, and a list that fits.
      [flat, [['list', { first: 0, count: 0, paged: true }], ['at', 0], ['frames', 2], ['list', { first: 0, count: 1, paged: true }], ['at', 5], ['frames', 2]]],
      [flat, [['list', { first: 0, count: 3, paged: false }], ['frames', 2], ['end', true], ['frames', 3], ['grow', 1, 500], ['frames', 3], ['end', false], ['frames', 3], ['grow', 1, 20], ['frames', 12]]],
      [flat, [['list', { first: 40, count: 30, top: true, paged: true }], ['frames', 1], ['user', 500], ['frames', 12], ['list', { first: 20, count: 50, top: true, paged: true }], ['frames', 2], ['list', { first: 0, count: 70, paged: true }], ['frames', 2], ['list', { first: 60, count: 2, paged: true }], ['frames', 12]]],
      // A turn that grows for longer than the way to the end may take, and one that a scroll leaves.
      ...[4].map((step): [World, Step[]] => [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ...Array.from({ length: 330 }, (_, index): Step[] => [['grow', 59, 64 + (index + 1) * step], ['frames', 1]]).flat(), ['push', -300], ['frames', 12]]]),
      ...[-2, -40, 3].map((push): [World, Step[]] => [flat, [['list', { first: 0, count: 60, paged: false }], ['frames', 2], ['end', false], ['frames', 1], ['push', push], ['frames', 1], ['push', push], ['grow', 58, 90], ['frames', 12], ['grow', 58, 20], ['frames', 1], ['end', false], ['grow', 59, 300], ['frames', 12]]]),
      ...some(40, 'whole'),
      ...some(60, 'paged'),
      ...Array.from({ length: 80 }, (_, index) => busyScene(index + 1)),
    ],
  },
};
