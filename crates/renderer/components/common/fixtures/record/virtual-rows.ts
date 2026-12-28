// The rows DataTable draws of a long table, and where it scrolls to, after each of a list of things the page
// tells it. The steps are made up at random, but the same each time. The element is a fake that says what a
// step says it does.
import { elementScroll, observeElementOffset, observeElementRect, Virtualizer } from '@tanstack/virtual-core';

export type Step =
  | ['draw', number, number]
  | ['mount', number, number, number]
  | ['measure', [number, number][], number]
  | ['scroll' | 'rest', number, number]
  | ['outer', number];

type Row = { isConnected: boolean; offsetHeight: number; getAttribute: () => string };

export function virtualRows(outer: number, steps: Step[]): unknown[] {
  const listeners: Record<string, () => void> = {};
  const observers: ((entries: object[]) => void)[] = [];
  const rows = new Map<number, Row>();
  let rest: (() => void) | null = null;
  let wrote: number[] = [];
  let max = 0;
  let redraws = 0;
  const window = {
    performance: { now: () => 0 },
    setTimeout: (call: () => void) => { rest = call; return 1; },
    clearTimeout: () => { rest = null; },
    requestAnimationFrame: () => 1,
    cancelAnimationFrame: () => {},
    ResizeObserver: class {
      constructor(call: (entries: object[]) => void) { observers.push(call); }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  };
  const element = {
    ownerDocument: { defaultView: window },
    clientHeight: outer,
    clientWidth: 100,
    scrollTop: 0,
    get scrollHeight() { return max + this.clientHeight; },
    addEventListener: (name: string, call: () => void) => { listeners[name] ??= call; },
    removeEventListener: () => {},
    scrollTo: ({ top }: { top: number }) => { wrote.push(top); },
  };
  const options = {
    count: 0,
    getScrollElement: () => element as unknown as Element,
    estimateSize: () => 45,
    overscan: 10,
    enabled: true,
    observeElementRect,
    observeElementOffset,
    scrollToFn: elementScroll,
    onChange: () => { redraws += 1; },
  };
  const table = new Virtualizer<Element, Element>(options);

  return steps.map((step) => {
    wrote = [];
    redraws = 0;
    let shown: unknown = null;
    if (step[0] === 'draw') {
      max = step[2];
      table.setOptions({ ...options, count: step[1] });
      const items = table.getVirtualItems();
      if (items.length > 0) {
        const last = items[items.length - 1];
        shown = { first: items[0].index, last: last.index, before: items[0].start, after: table.getTotalSize() - last.end };
      }
      table._willUpdate();
    } else if (step[0] === 'mount') {
      max = step[3];
      const old = rows.get(step[1]);
      if (old) old.isConnected = false;
      table.measureElement(null);
      const row = { isConnected: true, offsetHeight: step[2], getAttribute: () => String(step[1]) };
      rows.set(step[1], row);
      table.measureElement(row as unknown as Element);
    } else if (step[0] === 'measure') {
      max = step[2];
      observers[observers.length - 1](step[1].map(([index, height]) => ({ target: rows.get(index), borderBoxSize: [{ blockSize: height }] })));
    } else if (step[0] === 'outer') {
      element.clientHeight = step[1];
      observers[0]([]);
    } else {
      element.scrollTop = step[1];
      max = step[2];
      if (step[0] === 'scroll') listeners.scroll();
      else rest?.();
    }
    return { wrote, shown, redraws: redraws > 0 };
  });
}

/** Numbers from 0 to 1 that are the same each time. */
function numbers(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state / 2147483648;
  };
}

function steps(seed: number): Step[] {
  const next = numbers(seed);
  const whole = (from: number, to: number) => from + Math.floor(next() * (to - from + 1));
  let count = whole(0, 3) === 0 ? whole(0, 3) : whole(5, 200);
  const mounted = new Set<number>();
  // About as far as the page would scroll. Now and then it is not as high yet as the rows are.
  const max = () => (whole(0, 4) === 0 ? whole(0, 40) : Math.max(count * whole(40, 60) - 300, 0));
  let isScrolling = false;
  const list: Step[] = [['draw', count, max()], ['draw', count, max()]];
  while (list.length < 60) {
    const kind = whole(0, 9);
    if (kind === 0) {
      if (whole(0, 3) === 0) {
        count = Math.max(count + whole(-20, 20), 0);
        for (const index of mounted) if (index >= count) mounted.delete(index);
      }
      list.push(['draw', count, max()]);
    } else if (kind < 4 && count > 0) {
      const index = whole(0, count - 1);
      mounted.add(index);
      list.push(['mount', index, whole(20, 90), max()]);
    } else if (kind < 6 && mounted.size > 0) {
      const some = [...mounted].filter(() => whole(0, 1) === 0);
      list.push(['measure', some.map((index): [number, number] => [index, whole(20, 90)]), max()]);
    } else if (kind < 8) {
      const end = max();
      list.push(['scroll', whole(0, 2) === 0 ? end : next() * end, end]);
      isScrolling = true;
    } else if (kind === 8 && isScrolling) {
      const end = max();
      list.push(['rest', whole(0, 2) === 0 ? end : next() * end, end]);
      isScrolling = false;
    } else if (kind === 9 && whole(0, 2) === 0) {
      list.push(['outer', whole(0, 5) === 0 ? 0 : whole(100, 900)]);
    }
  }
  return list;
}

export const virtualInputs = Array.from({ length: 40 }, (_, seed): [number, Step[]] => [100 + seed * 17, steps(seed + 1)]);
