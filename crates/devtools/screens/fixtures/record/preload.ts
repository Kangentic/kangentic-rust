// What a page keeps for the inspection server: the changes of its elements, its components, and what was drawn last.
import '../../../../../scripts/port-record-page';
import { installMutationObserver } from '../../../../../src/devtools/preload/mutation-observer';
import { installRenderTracker, reactTree, recentRenders } from '../../../../../src/devtools/preload/react-fiber-walker';

interface Changed {
  id?: string;
  testId?: string | null;
  tag?: string;
  text?: boolean;
  type: string;
  added?: number;
  removed?: number;
  attribute?: string;
}

class FakeNode {
  static TEXT_NODE = 3;
  constructor(public nodeType: number, public nodeName: string) {}
}

class FakeElement extends FakeNode {
  tagName: string;
  id: string;
  testId: string | null;
  constructor(changed: Changed) {
    super(1, changed.tag ?? 'DIV');
    this.tagName = this.nodeName;
    this.id = changed.id ?? '';
    this.testId = changed.testId ?? null;
  }
  getAttribute(name: string): string | null {
    return name === 'data-testid' ? this.testId : null;
  }
}

type MutationStep = { at: number; records?: Changed[]; times?: number; ask?: number[] };

function playMutations(steps: MutationStep[]): unknown[] {
  let now = 0;
  let tell: (records: unknown[]) => void = () => {};
  const said: unknown[] = [];
  class Observer {
    constructor(callback: typeof tell) {
      tell = callback;
    }
    observe(_: unknown, options: unknown): void {
      said.push(options);
    }
  }
  Object.assign(globalThis, { MutationObserver: Observer, Element: FakeElement, Node: FakeNode });
  Object.assign((globalThis as unknown as { document: object }).document, { readyState: 'complete' });
  const realNow = Date.now;
  Date.now = () => now;
  const since = installMutationObserver();
  for (const step of steps) {
    now = step.at;
    for (let index = 0; index < (step.times ?? 1); index += 1) {
      if (step.records) {
        tell(step.records.map((changed) => ({
          target: changed.text ? new FakeNode(3, '#text') : new FakeElement(changed),
          type: changed.type,
          addedNodes: Array.from({ length: changed.added ?? 0 }),
          removedNodes: Array.from({ length: changed.removed ?? 0 }),
          attributeName: changed.attribute ?? null,
        })));
      }
    }
    for (const window of step.ask ?? []) said.push(structuredClone(since(window)));
  }
  Date.now = realNow;
  return said;
}

interface Drawn {
  name: string;
  children?: Drawn[];
}

interface Fiber {
  type: { displayName: string } | string;
  return: Fiber | null;
  child: Fiber | null;
  sibling: Fiber | null;
}

// Each component draws one element around what is in it, as most do.
function fiberOf(drawn: Drawn): Fiber {
  const component: Fiber = { type: { displayName: drawn.name }, return: null, child: null, sibling: null };
  const element: Fiber = { type: 'div', return: component, child: null, sibling: null };
  component.child = element;
  let last: Fiber | null = null;
  for (const child of drawn.children ?? []) {
    const fiber = fiberOf(child);
    fiber.return = element;
    if (last) last.sibling = fiber;
    else element.child = fiber;
    last = fiber;
  }
  return component;
}

function treeOf(drawn: Drawn, maxDepth: number): unknown {
  Object.assign(globalThis, { Element: FakeElement });
  const element = new FakeElement({ type: '' });
  Object.assign(element, { __reactFiber$x: fiberOf(drawn).child });
  Object.assign((globalThis as unknown as { document: object }).document, { querySelector: () => element });
  return reactTree('#root', maxDepth);
}

// How many of the last drawings come back, oldest first, of `count` that are told apart by their length.
function rendersOf(count: number, limits: number[]): unknown {
  const hook: { onCommitFiberRoot?: (id: number, root: unknown) => void } = {};
  (globalThis as unknown as { window: Record<string, unknown> }).window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = hook;
  const ring = installRenderTracker();
  ring.length = 0;
  for (let index = 0; index < count; index += 1) {
    hook.onCommitFiberRoot?.(1, { current: { type: { displayName: `Part${index}` }, actualDuration: index + 0.5 } });
  }
  return limits.map((limit) => recentRenders(limit));
}

const board: Drawn = {
  name: 'app',
  children: [
    { name: 'Header' },
    { name: 'Board', children: [{ name: 'Lane', children: [{ name: 'Card' }, { name: 'Card' }] }, { name: 'Lane' }] },
    { name: 'Footer', children: [{ name: 'Button' }] },
  ],
};

export default {
  'page-mutations': {
    call: playMutations,
    inputs: [
      [[
        { at: 1000, ask: [5000] },
        { at: 2000, records: [
          { id: 'main', testId: 'other', type: 'childList', added: 2, removed: 1 },
          { testId: 'task-card', type: 'attributes', attribute: 'class' },
          { testId: '', tag: 'BUTTON', type: 'attributes', attribute: 'disabled' },
          { text: true, type: 'childList' },
        ] },
        { at: 2500, records: [{ tag: 'svg', type: 'attributes', attribute: 'viewBox' }], ask: [0, 1, 499, 500, 5000, -10, -5000] },
        { at: 2501, ask: [0, 1] },
      ]],
      [[{ at: 1, records: [{ id: 'first', type: 'childList' }] }, { at: 2, records: [{ id: 'later', type: 'childList' }], times: 999 }, { at: 3, ask: [10] }]],
      [[{ at: 1, records: [{ id: 'first', type: 'childList' }] }, { at: 2, records: [{ id: 'later', type: 'childList' }], times: 1000 }, { at: 3, ask: [10] }]],
    ],
  },
  'component-tree': { call: treeOf, inputs: [0, 1, 2, 3, 20, -1].map((depth) => [board, depth]) },
  'recent-renders': {
    call: rendersOf,
    now: '2026-01-02T03:04:05.678Z',
    inputs: [[0, [50, 0]], [4, [1, 3, 4, 50, 0, -1, -9]], [103, [1, 100, 200]]],
  },
};
