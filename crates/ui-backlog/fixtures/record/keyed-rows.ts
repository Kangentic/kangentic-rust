// The rows the Import dialog draws of a long list, and where it scrolls to, after each of a list of things the
// page tells it. It is what `ui-common` records of a table, with rows that are known by an id. The steps are made
// up at random, but the same each time. The element is a fake that says what a step says it does.
import { elementScroll, observeElementOffset, observeElementRect, Virtualizer } from '@tanstack/virtual-core';

export type Step =
  /** The first id, how many ids follow, which ones a filter leaves out, whether the list is shown, and how far the page scrolls. */
  | ['draw', number, number, number, boolean, number]
  | ['mount', number, number, number]
  | ['measure', [number, number][], number]
  | ['scroll' | 'rest', number, number]
  | ['outer', number];

type Row = { isConnected: boolean; offsetHeight: number; getAttribute: () => string };

/** Every so many ids one is left out. With 0 all stay. */
const idsOf = (first: number, count: number, leftOut: number) => Array.from({ length: count }, (_, index) => first + index)
  .filter((id) => leftOut === 0 || id % leftOut !== 0);

export function keyedRows(outer: number, steps: Step[]): unknown[] {
  const listeners: Record<string, () => void> = {};
  const observers: ((entries: object[]) => void)[] = [];
  const rows = new Map<number, Row>();
  let ids: number[] = [];
  let rest: (() => void) | null = null;
  let wrote: number[] = [];
  let max = 0;
  let isTold = false;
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
  // As the dialog calls it: `getItemKey` is a new function at each draw.
  const options = () => {
    const drawn = ids;
    return {
      count: drawn.length,
      getScrollElement: () => element as unknown as Element,
      estimateSize: () => 64,
      getItemKey: (index: number) => drawn[index],
      overscan: 10,
      observeElementRect,
      observeElementOffset,
      scrollToFn: elementScroll,
      onChange: () => { isTold = true; },
    };
  };
  const list = new Virtualizer<Element, Element>(options());

  return steps.map((step) => {
    wrote = [];
    isTold = false;
    let shown: unknown = null;
    if (step[0] === 'draw') {
      ids = idsOf(step[1], step[2], step[3]);
      max = step[5];
      list.setOptions(options());
      const items = list.getVirtualItems();
      if (step[4]) shown = { first: items[0]?.index ?? null, starts: items.map((item) => item.start), total: list.getTotalSize() };
      for (const [id, row] of rows) {
        if (step[4] && ids.includes(id)) continue;
        row.isConnected = false;
        rows.delete(id);
      }
      list.measureElement(null);
      list._willUpdate();
    } else if (step[0] === 'mount') {
      const id = step[1];
      max = step[3];
      const old = rows.get(id);
      if (old) old.isConnected = false;
      list.measureElement(null);
      const row = { isConnected: true, offsetHeight: step[2], getAttribute: () => String(ids.indexOf(id)) };
      rows.set(id, row);
      list.measureElement(row as unknown as Element);
    } else if (step[0] === 'measure') {
      max = step[2];
      observers[observers.length - 1](step[1].map(([id, height]) => ({ target: rows.get(id), borderBoxSize: [{ blockSize: height }] })));
    } else if (step[0] === 'outer') {
      element.clientHeight = step[1];
      observers[0]([]);
    } else {
      element.scrollTop = step[1];
      max = step[2];
      if (step[0] === 'scroll') listeners.scroll();
      else rest?.();
    }
    return { wrote, shown, isTold };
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
  let first = 100;
  let count = whole(0, 3) === 0 ? whole(0, 3) : whole(5, 60);
  let leftOut = 0;
  let isShown = whole(0, 2) > 0;
  const mounted = new Set<number>();
  // About as far as the page would scroll. Now and then it is not as high yet as the rows are.
  const max = () => (whole(0, 4) === 0 ? whole(0, 40) : Math.max(count * whole(50, 80) - 300, 0));
  const draw = (): Step => {
    const ids = idsOf(first, count, leftOut);
    for (const id of mounted) if (!isShown || !ids.includes(id)) mounted.delete(id);
    return ['draw', first, count, leftOut, isShown, max()];
  };
  let isScrolling = false;
  const list: Step[] = [draw(), draw()];
  while (list.length < 60) {
    const kind = whole(0, 9);
    const ids = idsOf(first, count, leftOut);
    if (kind < 2) {
      const change = whole(0, 5);
      if (change === 0) leftOut = whole(0, 1) === 0 ? 0 : whole(2, 5);
      if (change === 1) {
        const added = whole(0, 5);
        first -= added;
        count += added;
      }
      if (change === 2) count = Math.max(count + whole(-20, 20), 0);
      if (change === 3) isShown = !isShown;
      list.push(draw());
    } else if (kind < 5 && ids.length > 0 && isShown) {
      const id = ids[whole(0, ids.length - 1)];
      mounted.add(id);
      list.push(['mount', id, whole(30, 110), max()]);
    } else if (kind < 7 && mounted.size > 0) {
      const some = [...mounted].filter(() => whole(0, 1) === 0);
      list.push(['measure', some.map((id): [number, number] => [id, whole(30, 110)]), max()]);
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

/** How far the page is from where the list asked it to go. */
const beside = [0, 0.4, 1.49, 1.5, 2, -1.49, -1.5];
/** The page tells of the list's own scrolling. A row above that is 36 higher than thought makes it go to 1036. */
const echoed = beside.map((by): [number, Step[]] => [300, [
  ['draw', 100, 40, 0, true, 2260], ['draw', 100, 40, 0, true, 2260], ['scroll', 1000, 2260], ['rest', 1000, 2260], ['mount', 102, 100, 2260], ['scroll', 1036 + by, 2296], ['rest', 1036 + by, 2296], ['mount', 103, 100, 2296],
]]);
/** The page is not high enough for that yet, and is a moment later. */
const cutShort = beside.map((by): [number, Step[]] => [300, [
  ['draw', 100, 40, 0, true, 1000], ['draw', 100, 40, 0, true, 1000], ['scroll', 1000, 1000], ['rest', 1000, 1000], ['mount', 102, 100, 1000], ['scroll', 1000 + by, 1000], ['rest', 1000 + by, 1000], ['draw', 100, 40, 0, true, 1000],
  ['measure', [[102, 110]], 1200], ['draw', 100, 40, 0, true, 1200],
]]);

export const keyedInputs = [...Array.from({ length: 40 }, (_, seed): [number, Step[]] => [100 + seed * 17, steps(seed + 1)]), ...echoed, ...cutShort];
