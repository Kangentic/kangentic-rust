/** Where the keyboard and dictated text go. A case is a scene (the page, the windows, the sessions) and steps in it. */
import type { ActivityState, Session } from '../../../../../../src/shared/types';
import { useAnnouncementsStore } from '../../../../../../src/renderer/stores/announcements-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import type { TransientSessionEntry } from '../../../../../../src/renderer/stores/session-store/transient-session-slice';
import * as guard from '../../../../../../src/renderer/utils/agent-input-focus-guard';
import { createDictationSink, type DictationSink } from '../../../../../../src/renderer/utils/dictation-sink';
import * as dictation from '../../../../../../src/renderer/utils/dictation-target';
import { focusTopBoardTerminal } from '../../../../../../src/renderer/utils/focus-top-board-terminal';
import { createOverlayEntry } from '../../../../../../src/renderer/utils/overlay-gate';
import * as arrival from '../../../../../../src/renderer/utils/terminal-arrival-focus';
import * as textTarget from '../../../../../../src/renderer/utils/text-target';
import { isLayerMounted, markLayerMounted } from '../../../../../../src/renderer/window-manager/store/layer-mount-registry';
import * as managers from '../../../../../../src/renderer/window-manager/store/window-store';
import { onPage, type FakeNode, type FakePage, type OpenPage } from './fake-page';
import { constant, each, seeded } from './helpers';
import { mountHook } from './hooks';
import { withMain } from './page';
import { session } from './samples';

const next = seeded(4242);
const pick = <Value>(values: readonly Value[]): Value => values[next(values.length)];
const many = <Value>(count: number, make: () => Value): Value[] => Array.from({ length: count }, make);
const settled = async () => { for (let turn = 0; turn < 12; turn += 1) await Promise.resolve(); };

// ---- The windows and the sessions ----

const layerManagers = {
  board: managers.boardWindowManager,
  command: managers.commandWindowManager,
  monitor: managers.monitorWindowManager,
  knowledgeGraph: managers.knowledgeGraphWindowManager,
  workflows: managers.workflowsWindowManager,
};
type LayerName = keyof typeof layerManagers;
const layerNames = Object.keys(layerManagers) as LayerName[];

interface FakeWindow { id: string; kind: string; anchor: string; zIndex: number; parked?: boolean; retainedProjectId?: string }
interface Layer { mounted: boolean; focusedWindowId: string | null; windows: Record<string, FakeWindow> }
interface Scene {
  layers: Partial<Record<LayerName, Layer>>;
  sessions: Session[];
  sessionActivity: Record<string, ActivityState>;
  activeSessionId: string | null;
  commandBarVisible: boolean;
  transientSessions: Record<string, TransientSessionEntry>;
  projectId: string | null;
}

const unmarks: (() => void)[] = [];
/** Puts the app's stores in this state. */
function enter(scene: Scene) {
  unmarks.splice(0).forEach((unmark) => unmark());
  for (const name of layerNames) {
    const layer = scene.layers[name] ?? { mounted: false, focusedWindowId: null, windows: {} };
    layerManagers[name].store.setState({ windows: layer.windows as never, focusedWindowId: layer.focusedWindowId });
    if (layer.mounted) unmarks.push(markLayerMounted(layerManagers[name]));
    if (isLayerMounted(layerManagers[name]) !== layer.mounted) throw new Error(`${name} is not as asked`);
  }
  const { sessions, sessionActivity, activeSessionId, commandBarVisible, transientSessions } = scene;
  useSessionStore.setState({ sessions, sessionActivity, activeSessionId, commandBarVisible, transientSessions });
  useProjectStore.setState({ currentProject: (scene.projectId ? { id: scene.projectId } : null) as never });
}

const sessionIds = ['a', 'b', 'c', 'd'];
const taskOf = { a: 't1', b: 't1', c: 't2', d: 't3' } as Record<string, string>;
const someWindow = (name: LayerName, id: string): FakeWindow => {
  const kind = name === 'command' ? 'command-terminal' : name === 'knowledgeGraph' || next(6) === 0 ? 'conversation' : 'task-detail';
  const taskId = pick(['t1', 't2', 't3', 't9']);
  const isKeyedByProject = name === 'monitor' || name === 'workflows';
  return {
    id,
    kind,
    anchor: name === 'command' ? pick(['slot-1', 'slot-2', 'slot-3']) : isKeyedByProject && next(4) > 0 ? `p1:${taskId}` : taskId,
    zIndex: next(4),
    ...pick<Partial<FakeWindow>>([{}, {}, {}, {}, { parked: true }, { parked: false }, { retainedProjectId: 'p2' }]),
  };
};
const someLayer = (name: LayerName): Layer => ({
  mounted: next(4) > 0,
  focusedWindowId: pick([null, null, 'w1', 'w2', 'gone']),
  windows: Object.fromEntries(['w1', 'w2'].map((id) => [id, someWindow(name, id)])),
});
const entry = (projectId: string, slot: string, sessionId: string): [string, TransientSessionEntry] => [`${projectId}::${slot}`, { projectId, slot, sessionId, branch: null }];
const someScene = (): Scene => ({
  layers: Object.fromEntries(layerNames.filter(() => next(3) === 0).map((name) => [name, someLayer(name)])),
  sessions: sessionIds.map((id) => session(id, { taskId: taskOf[id], status: pick(['running', 'running', 'queued', 'suspended', 'exited']), startedAt: `2026-01-01T00:00:0${next(3)}.000Z`, transient: id === 'd' ? true : undefined })),
  sessionActivity: Object.fromEntries(sessionIds.map((id) => [id, pick(['thinking', 'idle', 'permission'] as const)])),
  activeSessionId: pick([null, '__all__', ...sessionIds]),
  commandBarVisible: next(2) === 0,
  transientSessions: Object.fromEntries([entry('p1', 'slot-1', 'd'), entry('p2', 'slot-2', 'a'), entry('p1', 'slot-3', 'gone')]),
  projectId: pick(['p1', 'p1', 'p1', 'p2', null]),
});
/** A scene where only the bottom panel has a terminal. */
const calmScene = (): Scene => ({ layers: {}, sessions: [], sessionActivity: {}, activeSessionId: null, commandBarVisible: false, transientSessions: {}, projectId: 'p1' });

/** Scenes where a slot, a window or a session has an empty id, which the original takes for none. */
const layer = (id: string, kind: string, anchor: string): Layer => ({ mounted: true, focusedWindowId: id, windows: { [id]: { id, kind, anchor, zIndex: 0 } } });
const unnamedScenes: Scene[] = [
  { ...calmScene(), sessions: [session('a')], commandBarVisible: true, layers: { command: layer('w1', 'command-terminal', '') }, transientSessions: Object.fromEntries([entry('p1', '', 'a')]) },
  { ...calmScene(), sessions: [session('a', { taskId: 't1' })], layers: { board: layer('', 'task-detail', 't1') } },
  { ...calmScene(), sessions: [session('', { taskId: 't1' })], layers: { board: layer('w1', 'task-detail', 't1') } },
];

// ---- The page ----

const typing = 'input, textarea, select, [contenteditable="true"]';
const nodes: FakeNode[] = [
  { id: 'body', tag: 'BODY' },
  { id: 'input', tag: 'INPUT', type: 'text', matches: [typing], value: 'note', selection: [4, 4] },
  { id: 'password', tag: 'INPUT', type: 'password', matches: [typing] },
  { id: 'editor', tag: 'DIV', editable: true, matches: [typing] },
  { id: 'xterm', tag: 'TEXTAREA', type: 'textarea', classes: ['xterm-helper-textarea'], matches: [typing] },
  { id: 'guest', tag: 'WEBVIEW' },
  { id: 'button', tag: 'BUTTON' },
];

// ---- Arriving terminals ----

const hosts = '[data-terminal-host]';
/** A terminal in its pane, and something over a part of the window. */
const coveredBy = (cover: FakeNode | null, terminal: Partial<FakeNode> = {}, pane: Partial<FakeNode> = {}): FakePage => ({
  nodes: [
    { id: 'body', tag: 'BODY', rect: [0, 0, 1000, 800] },
    { id: 'pane', tag: 'DIV', parent: 'body', matches: [hosts], rect: [100, 100, 400, 400], ...pane },
    { id: 'terminal', tag: 'DIV', parent: 'pane', rect: [110, 110, 380, 380], ...terminal },
    { id: 'textarea', tag: 'TEXTAREA', type: 'textarea', parent: 'terminal' },
    ...(cover ? [cover] : []),
  ],
  active: 'body',
});
const over = (rect: FakeNode['rect'], parent = 'body'): FakeNode => ({ id: 'cover', tag: 'DIV', parent, rect });
const probes = [[300, 300], [205, 205], [395, 205], [205, 395], [395, 395]];
const visiblePages: FakePage[] = [
  coveredBy(null),
  coveredBy(over([0, 0, 1000, 800])),
  coveredBy(over([0, 0, 1000, 800], 'pane')),
  coveredBy(over([0, 0, 300, 800])),
  coveredBy(over([200, 0, 800, 800])),
  coveredBy(over([0, 0, 1000, 350])),
  coveredBy(over([205, 205, 191, 191])),
  coveredBy(over([200, 200, 201, 201])),
  coveredBy(null, { rect: [110, 110, 0, 380] }),
  coveredBy(null, { rect: [110, 110, 380, 0] }),
  coveredBy(null, { rect: [5000, 110, 380, 380] }),
  coveredBy(over([0, 0, 1000, 800], 'pane'), {}, { matches: [] }),
  // Each of the five places that are looked at, with the other four covered.
  ...probes.map((open) => ({ ...coveredBy(null), nodes: [...coveredBy(null).nodes, ...probes.filter((probe) => probe !== open).map(([x, y]): FakeNode => ({ ...over([x - 5, y - 5, 10, 10]), id: `cover-${x}-${y}` }))] })),
];

const sites = ['tab-init', 'deferred-init', 'mount-replay', 'reload', 'replay-watchdog', 'replay-error'] as const;
type ArrivalStep = ['scene', Scene] | ['focus', string | null] | ['tick', number] | ['claim', string | null] | ['claimed', string] | ['arrive', string | null, typeof sites[number], string | null];
const arrivalPage: FakePage = {
  ...coveredBy(null),
  nodes: [...coveredBy(null).nodes, { id: 'hidden', tag: 'DIV', parent: 'body', rect: [650, 100, 200, 200] }, over([600, 0, 400, 800]), { id: 'input', tag: 'INPUT', type: 'text', matches: [typing] }],
};
const arrivalStep = (): ArrivalStep => pick<() => ArrivalStep>([
  () => ['scene', next(2) === 0 ? calmScene() : someScene()],
  () => ['focus', pick([null, 'body', 'input', 'terminal'])],
  () => ['tick', pick([1, 499, 500, 501, 20_000, 30_000, 30_001])],
  () => ['claim', pick([null, 'a', 'b', 'c'])],
  () => ['claimed', pick(['a', 'b', 'c'])],
  () => ['arrive', pick([null, 'a', 'b', 'c', 'd']), pick(sites), pick([null, null, 'terminal', 'hidden'])],
  () => ['arrive', pick(['a', 'b', 'c', 'd']), pick(sites), null],
])();

const clock = Date.now;
// Each case starts long after the last one, whose claim and grant the module still holds.
let caseStart = 0;
function arrivals(data: FakePage, steps: ArrivalStep[]) {
  caseStart += 1_000_000_000;
  let now = caseStart;
  Date.now = () => now;
  try {
    return onPage(data, (page) => {
      enter(calmScene());
      arrival.claimArrivalFocus(null);
      return steps.map((step) => {
        if (step[0] === 'scene') { enter(step[1]); return arrival.windowFocusFingerprint(); }
        if (step[0] === 'focus') { page.active = page.maybe(step[1]); return arrival.focusIsInTypingSurface(); }
        if (step[0] === 'tick') { now += step[1]; return null; }
        if (step[0] === 'claim') { arrival.claimArrivalFocus(step[1]); return null; }
        if (step[0] === 'claimed') return arrival.isArrivalClaimed(step[1]);
        return arrival.mayTakeArrivalFocus(step[1], step[2], page.maybe(step[3]));
      });
    });
  } finally {
    Date.now = clock;
  }
}

const claims = [null, { sessionId: 'a', fingerprint: 'here', at: 1000 }, { sessionId: 'b', fingerprint: 'here', at: 1000 }, { sessionId: 'a', fingerprint: 'there', at: 1000 }];
const decisionInputs = many(300, (): arrival.ArrivalFocusInput => ({
  sessionId: 'a',
  terminalVisible: next(5) > 0,
  claim: pick(claims),
  now: pick([1000, 31_000, 31_001]),
  windowFocusFingerprint: 'here',
  focusedWindowTerminal: pick([null, null, { sessionId: 'a' }, { sessionId: 'b' }, { sessionId: null }]),
  focusIsInTypingSurface: next(3) === 0,
  lastGrant: pick([null, { sessionId: 'a', at: 31_000 }, { sessionId: 'b', at: 31_000 }, { sessionId: 'b', at: 30_500 }, { sessionId: 'b', at: 500 }]),
}));

// A terminal with no session yet, which has an empty id here.
const unnamedArrivals: ArrivalStep[] = [['claim', 'a'], ['claimed', 'a'], ['claim', ''], ['claimed', 'a'], ['arrive', '', 'reload', null], ['claim', 'b'], ['arrive', '', 'reload', 'hidden'], ['arrive', 'a', 'reload', null], ['claimed', 'b']];

// ---- The board's top terminal ----

const helper = (testId: string) => `[data-testid="${testId}"] .xterm-helper-textarea`;
const boardPage = (active: string, isCovered: boolean): FakePage => ({
  nodes: [
    { id: 'body', tag: 'BODY', rect: [0, 0, 1000, 800] },
    { id: 'input', tag: 'INPUT', type: 'text', matches: [typing] },
    ...(['window-frame-w1', 'window-frame-w2', 'terminal-panel-container'].flatMap((testId, index): FakeNode[] => [
      { id: `xterm-${index}`, tag: 'DIV', parent: 'body', matches: ['.xterm'], rect: [index * 300, 0, 200, 200] },
      { id: `text-${index}`, tag: 'TEXTAREA', type: 'textarea', parent: `xterm-${index}`, matches: [helper(testId)] },
    ])),
    { id: 'text-w3', tag: 'TEXTAREA', type: 'textarea', parent: 'body', matches: [helper('window-frame-w3')] },
    ...(isCovered ? [{ id: 'cover', tag: 'DIV', parent: 'body', rect: [0, 0, 1000, 800] } as FakeNode] : []),
  ],
  active,
});
interface TopCase { page: FakePage; windows: FakeWindow[]; focusedWindowId: string | null; isOverlayOpen: boolean; isAppPageShowing: boolean; commandBarVisible: boolean }
const topCases = many(150, (): TopCase => ({
  page: boardPage(pick(['body', 'body', 'body', 'input']), next(6) === 0),
  windows: ['w1', 'w2', 'w3', 'w4'].filter(() => next(3) === 0).map((id) => ({
    id, kind: 'task-detail', anchor: id, zIndex: next(3), ...pick<Partial<FakeWindow>>([{}, {}, { parked: true }, { retainedProjectId: 'p2' }]),
  })),
  focusedWindowId: pick([null, 'w1', 'w2', 'gone']),
  isOverlayOpen: next(8) === 0,
  isAppPageShowing: next(8) === 0,
  commandBarVisible: next(8) === 0,
}));
function topTerminal(input: TopCase) {
  const frames: (() => void)[] = [];
  Object.assign(globalThis, { requestAnimationFrame: (frame: () => void) => frames.push(frame) });
  const { windows, focusedWindowId } = input;
  enter({ ...calmScene(), commandBarVisible: input.commandBarVisible, layers: { board: { mounted: true, focusedWindowId, windows: Object.fromEntries(windows.map((managed) => [managed.id, managed])) } } });
  useAnnouncementsStore.setState({ pageOpen: input.isAppPageShowing });
  const overlay = createOverlayEntry();
  if (input.isOverlayOpen) overlay.open();
  try {
    return onPage(input.page, (page) => {
      focusTopBoardTerminal();
      if (page.log.length > 0) throw new Error('it did not wait for the frame');
      frames.forEach((frame) => frame());
      return page.log;
    });
  } finally {
    overlay.close();
    useAnnouncementsStore.setState({ pageOpen: false });
  }
}

// ---- An agent in the Browser pane ----

const drivenPage = (active: string): FakePage => ({
  nodes: [
    { id: 'body', tag: 'BODY' },
    { id: 'terminal', tag: 'TEXTAREA', type: 'textarea', classes: ['xterm-helper-textarea'], parent: 'body' },
    { id: 'input', tag: 'INPUT', type: 'text', value: 'ab', selection: [1, 1], parent: 'body' },
    { id: 'card', tag: 'DIV', parent: 'body' },
    { id: 'inside-card', tag: 'SPAN', parent: 'card' },
    { id: 'drawing', tag: 'svg', svg: true, parent: 'body' },
    { id: 'pane', tag: 'DIV', parent: 'body' },
    { id: 'note', tag: 'INPUT', type: 'text', value: '', selection: [0, 0], parent: 'pane' },
    { id: 'pane-button', tag: 'BUTTON', parent: 'pane' },
    { id: 'guest', tag: 'WEBVIEW', parent: 'pane' },
    { id: 'other-guest', tag: 'WEBVIEW', parent: 'body' },
    { id: 'editor', tag: 'DIV', editable: true, parent: 'body' },
  ],
  active,
});
const places = ['body', 'terminal', 'terminal', 'input', 'card', 'inside-card', 'drawing', 'note', 'pane-button', 'guest', 'guest', 'other-guest'];
type GuardStep = ['agent', boolean] | ['wait', number] | ['key', string] | ['gesture', boolean, string | null] | ['focus', string] | ['leave', string] | ['terminal', string];
const oftenNot = (...steps: GuardStep[]): GuardStep[] => (next(3) === 0 ? steps : []);
const often = (...steps: GuardStep[]): GuardStep[] => (next(4) > 0 ? steps : []);
/** One run of an agent's input: it starts, takes the keyboard more often than not, and ends. */
const drive = (): GuardStep[] => [
  ...oftenNot(['terminal', pick(['a', 'b', 'x'])]),
  ...often(['focus', pick(places)]),
  ['agent', true],
  ...oftenNot(['key', pick(['x', '\x7f', '\r'])]),
  ...often(['focus', pick(['guest', 'guest', 'pane-button', 'note', 'card', 'other-guest'])]),
  ...often(['key', pick(['y', '\x7f'])]),
  ...oftenNot(['gesture', next(4) > 0, pick([null, ...places])]),
  ...(next(8) === 0 ? [['leave', pick(['terminal', 'input', 'card'])] as GuardStep] : []),
  ...oftenNot(['agent', false], ['wait', pick([0, 100])], ['agent', true]),
  ...often(['agent', false]),
  ['wait', pick([0, 0, 1, 149])],
  ...oftenNot(['focus', 'guest']),
  ...oftenNot(['key', 'z']),
  ['wait', pick([1, 149, 150])],
  ...oftenNot(['focus', 'guest'], ['wait', 150]),
  ...oftenNot(['key', 'w']),
];

/** The user types in an editor made of ordinary elements when the agent takes the keyboard. */
const editorDrive: GuardStep[] = [['agent', true], ['focus', 'guest'], ['key', 'x'], ['key', '\x7f'], ['agent', false], ['wait', 0], ['key', 'y'], ['wait', 150]];

const guestId = 7;
async function guardInPane(data: FakePage, hasPane: boolean, steps: GuardStep[]) {
  const timers = new Map<number, { at: number; run: () => void }>();
  const real = { setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout };
  let now = 0;
  let agentInput = (_webContentsId: number, _active: boolean) => {};
  let userKey = (_webContentsId: number, _bytes: string) => {};
  enter({ ...calmScene(), sessions: [session('a'), session('b'), session('x', { status: 'exited' })] });
  dictation.noteTerminalFocus('x');
  return withMain({
    browser: {
      onAgentInput: (listener: typeof agentInput) => { agentInput = listener; return () => {}; },
      onUserKeyDuringDrive: (listener: typeof userKey) => { userKey = listener; return () => {}; },
    },
    sessions: { write: async (sessionId: string, bytes: string) => { log().push(['write', sessionId, bytes]); } },
  }, () => onPage(data, (page) => {
    log = () => page.log;
    const mounted = mountHook(() => guard.useAgentInputFocusGuard({ paneRef: { current: hasPane ? page.maybe('pane') : null }, guestWebContentsIdRef: { current: guestId } }));
    let lastTimer = 0;
    Object.assign(globalThis, {
      setTimeout: (run: () => void, delay: number) => { lastTimer += 1; timers.set(lastTimer, { at: now + delay, run }); return lastTimer; },
      clearTimeout: (id: number) => timers.delete(id),
    });
    try {
      return steps.map((step) => {
        const before = page.log.length;
        if (step[0] === 'agent') { agentInput(guestId + 1, !step[1]); agentInput(guestId, step[1]); }
        if (step[0] === 'key') {
          userKey(guestId + 1, step[1]);
          // An editor has no `value`, so the original throws at a key for one. In the app nothing catches that,
          // and nothing comes of it.
          try { userKey(guestId, step[1]); } catch (error) { if (!(error instanceof TypeError) || data.active !== 'editor') throw error; }
        }
        if (step[0] === 'gesture') page.listeners.get('keydown')?.({ isTrusted: step[1], target: page.maybe(step[2]) });
        if (step[0] === 'focus') page.active = page.maybe(step[1]);
        if (step[0] === 'leave') page.find(step[1]).node.connected = false;
        if (step[0] === 'terminal') dictation.noteTerminalFocus(step[1]);
        if (step[0] === 'wait') {
          now += step[1];
          const due = [...timers].filter(([, timer]) => timer.at <= now).sort(([left, first], [right, second]) => first.at - second.at || left - right);
          for (const [id, timer] of due) if (timers.delete(id)) timer.run();
        }
        return page.log.slice(before);
      });
    } finally {
      Object.assign(globalThis, real);
      mounted.unmount();
    }
  }));
}
let log = (): unknown[][] => [];

// ---- Dictated text ----

type SinkStep = ['write', string] | ['submit', string, boolean] | ['clear'] | ['answer'] | ['leave'];
const said = ['one', 'one two', 'one 🚀', '', '  '];
const sinkStep = (): SinkStep => pick<() => SinkStep>([
  () => ['write', pick(said)],
  () => ['write', pick(said)],
  () => ['submit', pick(said), next(3) > 0],
  () => ['clear'],
  () => ['answer'],
  () => (next(4) === 0 ? ['leave'] : ['clear']),
])();
const form = (...fields: FakeNode[]): FakePage => ({ nodes: [{ id: 'body', tag: 'BODY' }, { id: 'form', tag: 'FORM', parent: 'body', matches: ['form'] }, ...fields] });
const prose = (fields: Partial<FakeNode>): FakeNode => ({ id: 'field', tag: 'INPUT', type: 'text', value: 'say ', selection: [4, 4], parent: 'form', ...fields });
interface SinkCase { page: FakePage; kind: 'terminal' | 'input' | 'contenteditable' | 'guest' | 'refused'; guestAnchor?: { baseValue: string; anchorStart: number; anchorEnd: number; richText: boolean }; steps: SinkStep[] }
const guestPage = form({ id: 'field', tag: 'WEBVIEW', answer: true });
const sinkShapes: [number, Omit<SinkCase, 'steps'>][] = [
  [25, { page: form(), kind: 'terminal' }],
  [15, { page: form(prose({})), kind: 'input' }],
  [5, { page: form(prose({ selection: [1, 3] })), kind: 'input' }],
  [5, { page: form(prose({ selection: null })), kind: 'input' }],
  [5, { page: form(prose({ parent: 'body' })), kind: 'input' }],
  [5, { page: form(prose({ tag: 'TEXTAREA', type: 'textarea' })), kind: 'input' }],
  [10, { page: form(prose({ tag: 'DIV', editable: true })), kind: 'contenteditable' }],
  [4, { page: { ...form(prose({ tag: 'DIV', editable: true })), refusesText: true }, kind: 'contenteditable' }],
  [2, { page: guestPage, kind: 'guest', guestAnchor: { baseValue: 'ab', anchorStart: 1, anchorEnd: 2, richText: false } }],
  [2, { page: guestPage, kind: 'guest', guestAnchor: { baseValue: '', anchorStart: 0, anchorEnd: 0, richText: true } }],
  [1, { page: guestPage, kind: 'guest' }],
  [1, { page: guestPage, kind: 'refused' }],
];
const sinkCases = sinkShapes.flatMap(([count, shape]) => many(count, (): SinkCase => ({ ...shape, steps: many(shape.kind === 'guest' ? 5 : 8, sinkStep) })));

// Enter is pressed only in a form with no second field to fill in.
const { FORM_FIELD_SELECTOR } = textTarget as unknown as { FORM_FIELD_SELECTOR: string };
const ownField = prose({ matches: [FORM_FIELD_SELECTOR] });
for (const others of [[], [{ id: 'other', tag: 'INPUT', type: 'text', parent: 'form', matches: [FORM_FIELD_SELECTOR] }], [{ id: 'other', tag: 'INPUT', type: 'checkbox', parent: 'form' }]]) {
  sinkCases.push({ page: form(ownField, ...others), kind: 'input', steps: [['write', 'one'], ['submit', 'one two', true], ['submit', 'one', false]] });
}

async function sink({ page: data, kind, guestAnchor, steps }: SinkCase) {
  const answers: (() => void)[] = [];
  return withMain({
    dictation: {
      liveWrite: (sessionId: string, text: string) => { log().push(['live', sessionId, text]); },
      submit: (sessionId: string, text: string, eraseCount: number) => {
        log().push(['submit', sessionId, text, eraseCount]);
        return new Promise<void>((resolve) => answers.push(resolve));
      },
    },
  }, () => onPage(data, async (page: OpenPage) => {
    log = () => page.log;
    const element = data.nodes.some((node) => node.id === 'field') ? page.maybe('field') : null;
    const target = { kind, sessionId: 'a', element, webview: element, reason: 'password' } as unknown as dictation.DictationTarget;
    const made: DictationSink | null = createDictationSink(target, { onSubmitStarted: () => page.log.push(['started']), onSubmitSettled: () => page.log.push(['settled']), guestAnchor });
    if (!made) return null;
    const seen: unknown[] = [];
    for (const step of steps) {
      const before = page.log.length;
      if (step[0] === 'write') made.write(step[1]);
      if (step[0] === 'submit') made.submit(step[1], step[2]);
      if (step[0] === 'clear') made.clear();
      if (step[0] === 'answer') answers.shift()?.();
      if (step[0] === 'leave' && element) page.find('field').node.connected = false;
      await settled();
      seen.push(page.log.slice(before));
    }
    return seen;
  }));
}

export default {
  'dictation-target': {
    call: (scene: Scene, active: string | null, lastFocused: string, isPopOut: boolean) => {
      Object.assign(globalThis, { location: { hash: '' } });
      return withMain({ popOut: { getDescriptor: () => (isPopOut ? { kind: 'stats', params: {} } : null) as never } }, () => onPage({ nodes, active }, () => {
        enter(scene);
        // The module holds the last one, so every case says its own. `gone` stands for none.
        dictation.noteTerminalFocus(lastFocused);
        dictation.noteTerminalFocus(null);
        dictation.noteTerminalFocus('');
        const target = dictation.resolveDictationTarget() as unknown as { kind: string; sessionId?: string; element?: { node: FakeNode }; webview?: { node: FakeNode } } | null;
        return [
          target && [target.kind, target.sessionId ?? target.element?.node.id ?? target.webview?.node.id ?? null],
          dictation.resolveFocusedWindowTerminal(),
          dictation.getLastFocusedTerminalSessionId(),
        ];
      }));
    },
    inputs: [
      ...[...nodes.map((node) => node.id), null].map((active): [Scene, string | null, string, boolean] => [someScene(), active, 'a', false]),
      ...many(240, (): [Scene, string | null, string, boolean] => [someScene(), pick([null, 'body', 'xterm', 'button']), pick(['gone', 'a', 'b', 'c']), next(4) === 0]),
      ...unnamedScenes.map((scene): [Scene, string | null, string, boolean] => [scene, null, 'gone', false]),
    ],
  },
  'dictation-sink': { call: sink, inputs: each(sinkCases) },

  'resolve-arrival-focus': { call: arrival.resolveArrivalFocus, inputs: each(decisionInputs) },
  'arriving-terminal-visible': { call: (page: FakePage) => onPage(page, (open) => arrival.isArrivingTerminalVisible(open.maybe('terminal'))), inputs: each(visiblePages) },
  'arrival-focus-steps': { call: arrivals, inputs: many(120, (): [FakePage, ArrivalStep[]] => [arrivalPage, many(12, arrivalStep)]).concat([[arrivalPage, unnamedArrivals]]) },
  'arrival-focus-times': constant([arrival.ARRIVAL_CLAIM_TTL_MS, arrival.ARRIVAL_BURST_MS]),
  'top-board-terminal': { call: topTerminal, inputs: each(topCases) },

  'arm-focus-guard': {
    call: guard.shouldArmFocusGuard,
    inputs: each([0, 1].flatMap((has) => [0, 1].flatMap((body) => [0, 1].flatMap((inside) => [0, 1].map((text) => ({ hasActiveElement: !!has, activeIsBody: !!body, activeInsidePane: !!inside, activeIsTextTarget: !!text })))))),
  },
  'restore-stolen-focus': {
    call: guard.shouldRestoreStolenFocus,
    inputs: each([0, 1].flatMap((connected) => [0, 1].flatMap((target) => [0, 1].flatMap((guest) => [0, 1].map((inside) => ({ restoreTargetConnected: !!connected, activeIsRestoreTarget: !!target, activeIsGuest: !!guest, activeInsidePane: !!inside })))))),
  },
  'agent-input-focus-guard': {
    call: guardInPane,
    inputs: many(250, (): [FakePage, boolean, GuardStep[]] => [drivenPage(pick(places)), next(8) > 0, [...drive(), ...drive()]]).concat([[drivenPage('editor'), true, editorDrive]]),
  },
  'agent-input-guard-tail': constant(guard.AGENT_INPUT_GUARD_TAIL_MS),
};
