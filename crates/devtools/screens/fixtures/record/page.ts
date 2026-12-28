// What the inspection server reads in a page: the stores, the lag recorder and the snapshot.
import '../../../../../scripts/port-record-page';
import * as react from 'react';
import { DevtoolsBootstrap } from '../../../../../src/devtools/renderer/install';
import {
  getRendererLagReport,
  startRendererLagRecorder,
  stopRendererLagRecorder,
  takeRendererLagRecords,
} from '../../../../../src/devtools/renderer/lag-recorder';
import {
  PREVIEW_STORES,
  buildPreviewSnapshot,
  describeActiveElement,
  extractTransient,
  readStoreState,
  summarizeBacklog,
  summarizeBoard,
  summarizeSession,
} from '../../../../../src/devtools/renderer/state-mirror';
import {
  getByPath,
  parseStatePath,
  readStoreStateFrom,
  sanitizeForSerialization,
} from '../../../../../src/devtools/renderer/store-state';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';

const nested = {
  tasks: [{ id: 'one', labels: ['a', 'b'] }, { id: 'two', labels: [] }],
  gates: new Map<string, unknown>([['task-1', { open: true }], ['length', 7]]),
  hidden: new Set(['x', 'y']),
  title: 'Board',
  nothing: null,
  'a key': { inside: 1 },
  'dotted.key': 2,
  '0': 'zero',
};

const paths = [
  '', 'tasks', 'tasks[0]', 'tasks[1].id', 'tasks.0.labels[1]', 'tasks[2]', 'tasks[01]', 'tasks.+1', 'tasks.length', 'tasks.push',
  'gates.task-1.open', 'gates["task-1"]', "gates['task-1'].open", 'gates.missing', 'gates.length', 'gates.size', 'hidden', 'hidden.0',
  'hidden.size', 'title', 'title.length', 'nothing', 'nothing.more', "['a key'].inside", '["a key"]', 'dotted.key', '["dotted.key"]',
  'constructor', '..tasks..', '[0]', '[]', '[[0]]', '["a]"].b', '[""]', "['a\"b']", '["a\'b"]', '[0', 'a[b]', '[٣]', 'é["ü"]ß',
];

const many = (count: number) => Array.from({ length: count }, (_, index) => index);

const sixDeep = (value: unknown) => ({ one: { two: { three: { four: { five: value, six: { seven: value } } } } } });

const deep = { one: { two: { three: { four: { five: { six: { seven: 1 } }, text: 'kept', list: [[]] } } } } };

type Step =
  | { do: 'start' | 'stop' | 'hide' | 'show' | 'report' | 'take' | 'supported' }
  | { do: 'tick'; late: number; times?: number }
  | { do: 'frames'; entries: unknown[] };

// The original keeps one recorder for as long as its page lives, so this is one long run.
function playRecorder(steps: Step[]): unknown[] {
  let elapsed = 1000.25;
  let wall = Date.parse('2026-01-02T03:04:05.678Z');
  let isSupported = false;
  let tick: (() => void) | null = null;
  let tell: ((list: { getEntries: () => unknown[] }) => void) | null = null;
  const said: unknown[] = [];
  const page = globalThis as unknown as { document: { hidden: boolean } };
  page.document.hidden = false;
  const RealDate = Date;
  class HeldDate extends RealDate {
    constructor(...values: [] | [number]) {
      super(values.length === 0 ? wall : values[0]);
    }
    static now(): number {
      return wall;
    }
  }
  class Observer {
    static get supportedEntryTypes(): string[] {
      return isSupported ? ['long-animation-frame'] : ['longtask'];
    }
    constructor(callback: NonNullable<typeof tell>) {
      tell = callback;
    }
    observe(options: unknown): void {
      said.push({ observe: options });
    }
    disconnect(): void {
      tell = null;
      said.push('disconnect');
    }
  }
  const put = (name: string, value: unknown) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  put('Date', HeldDate);
  put('performance', { now: () => elapsed, timeOrigin: 1767322800000.5 });
  put('PerformanceObserver', Observer);
  put('setInterval', (call: () => void, milliseconds: number) => {
    said.push({ every: milliseconds });
    tick = call;
    return 1;
  });
  put('clearInterval', () => {
    tick = null;
    said.push('clear');
  });
  for (const step of steps) {
    if (step.do === 'start') startRendererLagRecorder();
    else if (step.do === 'stop') stopRendererLagRecorder();
    else if (step.do === 'hide' || step.do === 'show') page.document.hidden = step.do === 'hide';
    else if (step.do === 'supported') isSupported = true;
    else if (step.do === 'report') said.push(structuredClone(getRendererLagReport()));
    else if (step.do === 'take') said.push(structuredClone(takeRendererLagRecords()));
    else if (step.do === 'frames') tell?.({ getEntries: () => step.entries });
    else {
      for (let index = 0; index < (step.times ?? 1); index += 1) {
        elapsed += 100 + step.late + index;
        wall += 100 + step.late + index;
        tick?.();
      }
    }
  }
  put('Date', RealDate);
  return said;
}

const script = (duration: number, sourceURL: string, more = {}) => ({ duration, sourceURL, ...more });

const recorderSteps: Step[] = [
  { do: 'report' },
  { do: 'start' },
  { do: 'frames', entries: [{ startTime: 1, duration: 90 }] },
  { do: 'tick', late: 0.4 },
  { do: 'tick', late: 74.9 },
  { do: 'tick', late: 75 },
  { do: 'tick', late: 200.5 },
  { do: 'tick', late: -30 },
  { do: 'report' },
  { do: 'start' },
  { do: 'hide' },
  { do: 'tick', late: 900.4 },
  { do: 'report' },
  { do: 'show' },
  { do: 'tick', late: 500 },
  { do: 'tick', late: 80 },
  { do: 'report' },
  { do: 'take' },
  { do: 'take' },
  { do: 'stop' },
  { do: 'stop' },
  { do: 'tick', late: 300 },
  { do: 'report' },
  { do: 'supported' },
  { do: 'start' },
  { do: 'report' },
  { do: 'frames', entries: [
    { startTime: 1000.75, duration: 200, blockingDuration: 150.5, renderStart: 1140, styleAndLayoutStart: 1175.2, scripts: [] },
    { startTime: 2000, duration: 120.4, renderStart: 0, styleAndLayoutStart: 0, scripts: [
      script(4.4, 'noise.ts'), script(4.5, 'edge.ts'), script(30, 'first.ts'), script(30.2, 'second.ts'),
      { duration: 80, sourceURL: 'heavy.ts', sourceFunctionName: 'initTerminal', invokerType: 'user-callback', invoker: 'FrameRequestCallback', forcedStyleAndLayoutDuration: 12.5 },
      script(10, 'a.ts'), script(20, 'b.ts'), { duration: 60 },
    ] },
  ] },
  { do: 'report' },
  { do: 'take' },
  { do: 'stop' },
  { do: 'frames', entries: [{ startTime: 1, duration: 90 }] },
  { do: 'start' },
  { do: 'report' },
  { do: 'frames', entries: many(210).map((index) => ({ startTime: index, duration: 60 + index })) },
  { do: 'tick', late: 100, times: 250 },
  { do: 'report' },
  { do: 'take' },
  // Fewer scripts than a frame keeps, one of them too short.
  { do: 'frames', entries: [{ startTime: 9000, duration: 70, scripts: [script(4.4, 'noise.ts'), script(4.5, 'edge.ts'), script(30, 'first.ts')] }] },
  { do: 'take' },
  // A hidden page that is on time.
  { do: 'hide' },
  { do: 'tick', late: 10 },
  { do: 'report' },
  // The first sample after a new start still knows that the page was hidden before.
  { do: 'stop' },
  { do: 'show' },
  { do: 'start' },
  { do: 'tick', late: 100 },
  { do: 'report' },
];

const isFunction = (value: unknown) => typeof value === 'function';
const kindOf = (value: unknown) => {
  if (value instanceof Map) return 'map';
  if (value instanceof Set) return 'set';
  if (Array.isArray(value)) return 'list';
  return value !== null && typeof value === 'object' ? 'object' : 'plain';
};

// The answer of `__kangenticPreviewSnapshot` in a page that just started. Its functions are not sent.
function firstSnapshot(scrollY: number, pageHeight: number | null, focused: string | null): unknown {
  const page = globalThis as unknown as { window: Record<string, unknown>; document: Record<string, unknown> };
  const { body } = page.document;
  page.window.scrollY = scrollY;
  Object.assign(page.document, { body: pageHeight === null ? null : { scrollHeight: pageHeight }, activeElement: focused === null ? null : { tagName: focused } });
  // An element of another window is no `Element` here, so it has a tag and no selector.
  Object.assign(globalThis, { Element: class {} });
  const snapshot = buildPreviewSnapshot();
  Object.assign(page.document, { body, activeElement: null });
  // Which fields the whole stores have is in `store-fields`.
  const { project, config, toast, ...rest } = snapshot as unknown as Record<string, object>;
  return { ...rest, order: Object.keys(snapshot), whole: [project, config, toast].map((state) => typeof state) };
}

type ToastStep = { add?: string; title?: string; dismiss?: string; end?: boolean };

// What the ring has of the toasts, with the bootstrap mounted as React mounts it.
function playToasts(steps: ToastStep[]): unknown {
  const inside = (react as unknown as { __CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE: { H: unknown } }).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
  let end = () => {};
  const before = inside.H;
  inside.H = { useEffect: (effect: () => () => void) => { end = effect(); } };
  DevtoolsBootstrap();
  inside.H = before;
  for (const step of steps) {
    if (step.end) end();
    const { toasts } = useToastStore.getState();
    if (step.dismiss) useToastStore.setState({ toasts: toasts.filter(({ id }) => id !== step.dismiss) });
    if (step.add) useToastStore.setState({ toasts: [...toasts, { id: step.add, title: step.title, message: `Message ${step.add}`, variant: 'info' }] } as never);
  }
  end();
  useToastStore.setState({ toasts: [] });
  return structuredClone(buildPreviewSnapshot().recentToasts);
}

// The fields of a store as it starts, without its functions, each with how it is kept.
function storeFields(name: string): Record<string, unknown> {
  const state = PREVIEW_STORES[name].getState() as Record<string, unknown>;
  const fields = Object.entries(state).filter(([, value]) => !isFunction(value)).sort(([left], [right]) => (left < right ? -1 : 1));
  return Object.fromEntries(fields.map(([field, value]) => [field, { kind: kindOf(value), value: sanitizeForSerialization(value) ?? null }]));
}

interface Focused { tag: string; id: string; testId: string | null; isBody?: boolean }

function describeElement(focused: Focused): string | null {
  class FakeElement {
    tagName = focused.tag;
    id = focused.id;
    getAttribute(name: string): string | null {
      return name === 'data-testid' ? focused.testId : null;
    }
  }
  const element = new FakeElement();
  Object.assign(globalThis, { Element: FakeElement });
  const page = globalThis as unknown as { document: Record<string, unknown> };
  const { body } = page.document;
  Object.assign(page.document, { activeElement: element, body: focused.isBody ? element : body });
  const described = describeActiveElement();
  Object.assign(page.document, { activeElement: null, body });
  return described;
}

export default {
  'state-path-parts': { call: parseStatePath, inputs: paths.map((path) => [path]) },
  'state-by-path': {
    call: (value: unknown, path: string) => {
      const found = getByPath(value, path);
      return found.found ? { value: sanitizeForSerialization(found.value) } : null;
    },
    // `push` is a function of the list's prototype, and no path finds it.
    inputs: paths.map((path) => [nested, path]),
  },
  'state-as-json': {
    call: (value: unknown) => sanitizeForSerialization(value),
    inputs: [
      [nested], [deep], [null], ['text'], [1.5], [false], [[]], [{}], [many(100)], [many(101)], [{ list: many(250) }],
      [new Set(many(100))], [new Set(many(103))], [new Map(many(100).map((index) => [`k${index}`, index]))],
      [sixDeep(new Map([['a', 1]]))], [sixDeep(new Set(['a']))],
      [new Map(many(140).map((index) => [`k${index}`, { index }]))], [Object.fromEntries(many(130).map((index) => [`k${index}`, index]))],
    ],
  },
  'state-of-a-store': {
    call: (name: string, path?: string | null) => readStoreStateFrom({
      session: { getState: () => ({ ids: ['one'] }) },
      board: { getState: () => nested },
      bad: { getState: () => { throw new Error('boom'); } },
    }, name, path),
    inputs: [
      ['board'], ['board', null], ['board', ''], ['board', 'tasks[0].id'], ['board', 'tasks.length'], ['board', 'nope.more'], ['board', 'nothing'], ['nope'], ['nope', ''], ['nope', 'a.b'],
      ['bad'], ['bad', ''], ['bad', 'a'],
    ],
  },
  'store-names': { call: () => readStoreState('none').available, inputs: [[]] },
  'store-fields': { call: storeFields, inputs: Object.keys(PREVIEW_STORES).map((name) => [name]) },
  'lag-recorder': { call: playRecorder, inputs: [[recorderSteps]] },
  'snapshot-board': {
    call: summarizeBoard,
    inputs: [[{}], [{ tasks: [1, 2], swimlanes: [], archivedTasks: [3], activeView: 'board', boardConfig: { a: 1 } }], [{ tasks: 'no' }]],
  },
  'snapshot-session': {
    call: summarizeSession,
    inputs: [
      [{ sessions: [1, 2], activeSessionId: 's', detailTaskId: null, dialogSessionIds: ['s'], scrollToEventKey: 'k', latestRateLimits: { a: 1 } }],
      [{}],
      [{ sessions: [], activeSessionId: null, detailTaskId: 't', dialogSessionIds: [], scrollToEventKey: null, latestRateLimits: null }],
    ],
  },
  'snapshot-backlog': {
    call: summarizeBacklog,
    inputs: [[{ items: [1], selectedIds: new Set(['a', 'b']), hydrated: true, showNewDialog: false }], [{ items: [], selectedIds: new Set() }]],
  },
  'snapshot-transient': { call: extractTransient, inputs: [[{ transientSessions: { a: { id: 1 } } }], [{ transientSessions: {} }]] },
  'active-element': {
    call: describeElement,
    inputs: [
      [{ tag: 'BUTTON', id: 'save', testId: 'other' }], [{ tag: 'BUTTON', id: '', testId: 'save-button' }], [{ tag: 'TEXTAREA', id: '', testId: '' }],
      [{ tag: 'INPUT', id: '', testId: null }], [{ tag: 'BODY', id: 'page', testId: null, isBody: true }],
    ],
  },
  'first-snapshot': { call: firstSnapshot, now: '2026-01-02T03:04:05.678Z', inputs: [[0, null, null], [120.5, 900, null], [0, 800, 'IFRAME']] },
  // After every other one, because it starts the page's one lag recorder.
  'recent-toasts': {
    call: playToasts,
    now: '2026-01-02T03:04:05.678Z',
    inputs: [
      [[{ add: 'one', title: 'First' }, { add: 'two' }, { dismiss: 'one' }, { add: 'three' }, { end: true }, { add: 'four' }]],
      [many(55).map((index) => ({ add: `t${index}` }))],
    ],
  },
};
