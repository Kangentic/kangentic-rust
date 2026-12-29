/**
 * `@tanstack/virtual-core` as a table, the Import dialog and the monitor use it: after each of a list of things the page
 * tells it, which rows it draws, where it scrolls to, and whether it asks for a drawing. The element is a fake that
 * says what a step says it does. `tests/measured_rows.rs` plays the same steps.
 */
import { elementScroll, observeElementOffset, observeElementRect, Virtualizer } from '@tanstack/virtual-core';

type Kind = 'table' | 'dialog' | 'monitor';
/** The first id, how many follow, which ones a filter leaves out (each so many, 0 for none), and whether they stand the other way round. */
type Listed = [number, number, number, boolean];
type Step =
  /** With whether the element gets the height of all rows, and how far it scrolls then. */
  | ['draw', Listed, boolean, number]
  | ['mount', number, number, number]
  | ['measure', [number, number][], number]
  | ['scroll' | 'rest', number, number]
  | ['outer', number]
  /** Another element comes, scrolled to here and this high. The next drawing has it. */
  | ['element', number, number];

interface Node { isConnected: boolean; offsetHeight: number; getAttribute: () => string }
interface Watch { tell: (entries: object[]) => void; ofElement: boolean }

const estimateOf = (kind: Kind, id: number) => (kind === 'table' ? 45 : kind === 'dialog' ? 64 : [36, 72, 120][id % 3]);
const idsOf = ([first, count, leftOut, isTurned]: Listed) => {
  const ids = Array.from({ length: count }, (_, index) => first + index).filter((id) => leftOut === 0 || id % leftOut !== 0);
  return isTurned ? ids.reverse() : ids;
};

function measuredRows(kind: Kind, outer: number, steps: Step[]): unknown[] {
  let watches: Watch[] = [];
  const nodes = new Map<number, Node>();
  let ids: number[] = [];
  let rest: (() => void) | null = null;
  let wrote: number[] = [];
  let max = 0;
  let isTold = false;
  const window = {
    performance: { now: () => 0 },
    setTimeout: (run: () => void) => { rest = run; return 1; },
    clearTimeout: () => { rest = null; },
    requestAnimationFrame: () => 1,
    cancelAnimationFrame: () => {},
    ResizeObserver: class {
      private watch: Watch;
      constructor(tell: (entries: object[]) => void) {
        this.watch = { tell, ofElement: false };
        watches.push(this.watch);
      }
      observe(target: object) { this.watch.ofElement = target === element; }
      unobserve() { if (this.watch.ofElement) this.disconnect(); }
      disconnect() { watches = watches.filter((watch) => watch !== this.watch); }
    },
  };
  const elementAt = (scrollTop: number, clientHeight: number) => {
    const listeners = new Set<() => void>();
    return {
      ownerDocument: { defaultView: window },
      clientHeight,
      clientWidth: 100,
      scrollTop,
      listeners,
      get scrollHeight() { return max + this.clientHeight; },
      addEventListener: (name: string, run: () => void) => { if (name === 'scroll') listeners.add(run); },
      removeEventListener: (_name: string, run: () => void) => { listeners.delete(run); },
      scrollTo: ({ top }: { top: number }) => { wrote.push(top); },
    };
  };
  let element = elementAt(0, outer);
  const options = () => {
    const drawn = ids;
    return {
      count: drawn.length,
      getScrollElement: () => element as unknown as Element,
      estimateSize: (index: number) => estimateOf(kind, drawn[index]),
      overscan: kind === 'monitor' ? 6 : 10,
      // A table knows its rows by their place, which are its ids here.
      ...(kind === 'table' ? {} : { getItemKey: (index: number) => drawn[index] }),
      observeElementRect, observeElementOffset, scrollToFn: elementScroll,
      onChange: () => { isTold = true; },
    };
  };
  const list = new Virtualizer<Element, Element>(options());
  // The library also asks for a drawing when a scroll starts or rests, or its element goes, with the same rows in view.
  // The monitor needs none.
  let noted = JSON.stringify(list.range);
  const look = list['maybeNotify'];
  list['maybeNotify'] = Object.assign(() => {
    const wasTold = isTold;
    look();
    const now = JSON.stringify(list.range);
    if (kind === 'monitor' && now === noted) isTold = wasTold;
    noted = now;
  }, look);
  const leave = (stays: (id: number) => boolean) => {
    for (const [id, node] of nodes) {
      if (stays(id)) continue;
      node.isConnected = false;
      nodes.delete(id);
    }
    list.measureElement(null);
  };
  return steps.map((step) => {
    wrote = [];
    isTold = false;
    let shown: unknown = null;
    if (step[0] === 'draw') {
      ids = idsOf(step[1]);
      max = step[3];
      list.setOptions(options());
      const items = list.getVirtualItems();
      noted = JSON.stringify(list.range);
      shown = { first: items[0]?.index ?? null, starts: items.map((item) => item.start), total: step[2] ? list.getTotalSize() : null };
      leave((id) => ids.includes(id));
      list._willUpdate();
    } else if (step[0] === 'mount') {
      const id = step[1];
      max = step[3];
      const old = nodes.get(id);
      if (old) old.isConnected = false;
      list.measureElement(null);
      const node = { isConnected: true, offsetHeight: step[2], getAttribute: () => String(ids.indexOf(id)) };
      nodes.set(id, node);
      list.measureElement(node as unknown as Element);
    } else if (step[0] === 'measure') {
      max = step[2];
      const entries = step[1].map(([id, height]) => ({ target: nodes.get(id), borderBoxSize: [{ blockSize: height }] }));
      watches.find((watch) => !watch.ofElement)?.tell(entries);
    } else if (step[0] === 'outer') {
      element.clientHeight = step[1];
      watches.find((watch) => watch.ofElement)?.tell([]);
    } else if (step[0] === 'element') {
      leave(() => false);
      element = elementAt(step[1], step[2]);
      rest = null;
    } else {
      element.scrollTop = step[1];
      max = step[2];
      if (step[0] === 'scroll') for (const run of element.listeners) run();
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

function randomSteps(kind: Kind, seed: number): Step[] {
  const next = numbers(seed);
  const whole = (from: number, to: number) => from + Math.floor(next() * (to - from + 1));
  let first = kind === 'table' ? 0 : 100;
  let count = whole(0, 3) === 0 ? whole(0, 3) : whole(5, 90);
  let leftOut = 0;
  let isTurned = false;
  let isScrolling = false;
  let mounted = new Set<number>();
  const height = () => (whole(0, 12) === 0 ? 0 : whole(20, 130));
  // About as far as the page would scroll. Now and then it is not as high yet as the rows are.
  const max = () => (whole(0, 4) === 0 ? whole(0, 40) : Math.max(count * whole(40, 90) - 300, 0));
  const listed = (): Listed => [first, count, leftOut, isTurned];
  const draw = (): Step => {
    const ids = idsOf(listed());
    mounted = new Set([...mounted].filter((id) => ids.includes(id)));
    return ['draw', listed(), kind !== 'dialog' || whole(0, 3) > 0, max()];
  };
  const list: Step[] = [draw(), draw()];
  while (list.length < 60) {
    const choice = whole(0, 19);
    const ids = idsOf(listed());
    if (choice < 4) {
      const change = whole(0, 5);
      if (change === 0 && kind !== 'table') leftOut = whole(0, 1) === 0 ? 0 : whole(2, 5);
      if (change === 1 && kind !== 'table') {
        const added = whole(0, 5);
        first -= added;
        count += added;
      }
      if (change === 2) count = Math.max(count + whole(-20, 20), 0);
      if (change === 3 && kind !== 'table') isTurned = !isTurned;
      list.push(draw());
    } else if (choice < 10 && ids.length > 0) {
      const id = ids[whole(0, ids.length - 1)];
      mounted.add(id);
      list.push(['mount', id, height(), max()]);
    } else if (choice < 14 && mounted.size > 0) {
      const some = [...mounted].filter(() => whole(0, 1) === 0);
      list.push(['measure', some.map((id): [number, number] => [id, height()]), max()]);
    } else if (choice < 16) {
      const end = max();
      list.push(['scroll', whole(0, 2) === 0 ? end : next() * end, end]);
      isScrolling = true;
    } else if (choice < 18 && isScrolling) {
      const end = max();
      list.push(['rest', whole(0, 2) === 0 ? end : next() * end, end]);
      isScrolling = false;
    } else if (choice === 18 && whole(0, 2) === 0) {
      list.push(['outer', whole(0, 5) === 0 ? 0 : whole(100, 900)]);
    } else if (choice === 19 && whole(0, 3) === 0) {
      mounted.clear();
      isScrolling = false;
      list.push(['element', whole(0, 1) * whole(0, 900), whole(100, 900)], draw());
    }
  }
  return list;
}

const rows: Listed = [100, 40, 0, false];
/** How far the page is from where the list asked it to go. */
const beside = [0, 0.4, 1.49, 1.5, 2, -1.49, -1.5];
/** The page tells of the list's own scrolling. A row above that is 36 higher than thought makes it go to 1036. */
const echoed = beside.map((by): [Kind, number, Step[]] => ['dialog', 300, [
  ['draw', rows, true, 2260], ['draw', rows, true, 2260], ['scroll', 1000, 2260], ['rest', 1000, 2260], ['mount', 102, 100, 2260],
  ['scroll', 1036 + by, 2296], ['rest', 1036 + by, 2296], ['mount', 103, 100, 2296],
]]);
/** The page is not high enough for that yet, and is a moment later. */
const cutShort = beside.map((by): [Kind, number, Step[]] => ['dialog', 300, [
  ['draw', rows, true, 1000], ['draw', rows, true, 1000], ['scroll', 1000, 1000], ['rest', 1000, 1000], ['mount', 102, 100, 1000],
  ['scroll', 1000 + by, 1000], ['rest', 1000 + by, 1000], ['draw', rows, true, 1000], ['measure', [[102, 110]], 1200], ['draw', rows, true, 1200],
]]);
/** How much higher the page has to be, and how much too low, to count. */
const nearly = [0.4, 0.5, 0.6, 1].flatMap((by): [Kind, number, Step[]][] => [
  ['dialog', 300, [['draw', rows, true, 1036 - by], ['draw', rows, true, 1036 - by], ['scroll', 1000, 1036 - by], ['rest', 1000, 1036 - by], ['mount', 102, 100, 1036 - by], ['draw', rows, true, 1036]]],
  ['dialog', 300, [['draw', rows, true, 1000], ['draw', rows, true, 1000], ['scroll', 1000, 1000], ['rest', 1000, 1000], ['mount', 102, 100, 1000], ['draw', rows, true, 1000 + by], ['draw', rows, true, 1100]]],
]);
const KINDS: Kind[] = ['table', 'dialog', 'monitor'];
/** A list that is scrolled and then fits, in a page that scrolls this far. */
const fits = [0, 0.5, 0.6].flatMap((left) => KINDS.map((kind): [Kind, number, Step[]] => {
  const start = kind === 'table' ? 0 : 100;
  const [many, two]: Listed[] = [[start, 40, 0, false], [start, 2, 0, false]];
  return [kind, 300, [
    ['draw', many, true, 1500], ['draw', many, true, 1500], ['scroll', 900, 1500], ['rest', 900, 1500], ['mount', start + 1, 90, 1500],
    ['draw', two, true, left], ['draw', two, true, left], ['scroll', 0, left], ['rest', 0, left], ['draw', many, true, 1500],
  ]];
}));
/** Nothing, one row, an element that comes while the list scrolls or scrolled already, and very many rows. */
const edges = KINDS.flatMap((kind): [Kind, number, Step[]][] => {
  const start = kind === 'table' ? 0 : 100;
  const [none, one, many, most]: Listed[] = [[start, 0, 0, false], [start, 1, 0, false], [start, 40, 0, false], [start, 20000, 0, false]];
  return [
    [kind, 300, [['draw', none, true, 0], ['draw', none, true, 0], ['outer', 0], ['outer', 500], ['scroll', 0, 0], ['draw', one, true, 0], ['mount', start, 700, 400], ['draw', one, true, 400], ['scroll', 400, 400]]],
    [kind, 300, [['draw', many, true, 1500], ['draw', many, true, 1500], ['scroll', 700, 1500], ['scroll', 700, 1500], ['mount', start + 3, 90, 1500], ['element', 0, 400], ['draw', many, true, 1500], ['mount', start + 3, 80, 1500], ['draw', many, true, 1500], ['scroll', 30, 1500], ['rest', 30, 1500]]],
    [kind, 300, [['draw', many, true, 1500], ['draw', many, true, 1500], ['scroll', 700, 1500], ['rest', 700, 1500], ['element', 500, 200], ['draw', many, true, 1500], ['mount', start + 1, 200, 1500], ['draw', many, true, 1500]]],
    [kind, 900, [['draw', most, true, 899100], ['draw', most, true, 899100], ['scroll', 500000.5, 899100], ['rest', 500000.5, 899100], ['mount', start + 9000, 1, 899100], ['draw', most, true, 899100]]],
  ];
});

const SAMPLES = Number(process.env.PORT_SAMPLES ?? 25);
const random = KINDS.flatMap((kind) => Array.from({ length: SAMPLES }, (_, seed): [Kind, number, Step[]] => [kind, 100 + (seed % 40) * 17, randomSteps(kind, seed + 1)]));

/** The list scrolls itself on the way down and on the way up, and the page says that it is there. It is still the same way. */
const sameWay = [[1000], [1500, 1000], [500, 1000]].map((places): [Kind, number, Step[]] => ['dialog', 300, [
  ['draw', rows, true, 2260], ['draw', rows, true, 2260], ...places.map((place): Step => ['scroll', place, 2260]), ['mount', 102, 100, 2260], ['measure', [[102, 100]], 2260],
  ['scroll', 1036, 2296], ['measure', [[102, 110]], 2296], ['scroll', 1036, 2306], ['measure', [[102, 90]], 2306], ['rest', 1036, 2306],
]]);
/** Two rows above the view grow together with one in it. */
const together: [Kind, number, Step[]] = ['dialog', 300, [
  ['draw', rows, true, 2260], ['draw', rows, true, 2260], ['scroll', 650, 2260], ['rest', 650, 2260], ['mount', 108, 64, 2260], ['mount', 109, 64, 2260], ['mount', 111, 64, 2260],
  ['measure', [[108, 164], [109, 164], [111, 114]], 2260], ['draw', rows, true, 2510],
]];
/** The list asked to go farther than the page could, the reader went to the top, and then all rows fit. */
const atTop: [Kind, number, Step[]] = ['dialog', 300, [
  ['draw', rows, true, 1], ['draw', rows, true, 1], ['scroll', 1, 1], ['rest', 1, 1], ['mount', 100, 100, 1], ['scroll', 0, 1], ['rest', 0, 1],
  ['draw', [100, 2, 0, false], true, 0], ['draw', [100, 2, 0, false], true, 0],
]];

export const measured = { call: measuredRows, inputs: [...echoed, ...cutShort, ...nearly, ...fits, ...edges, ...random, ...sameWay, together, atTop] };
