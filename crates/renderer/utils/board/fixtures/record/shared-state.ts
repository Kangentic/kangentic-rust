/**
 * The originals that keep state for the whole window. Each case is a list of steps, most of them drawn from a
 * fixed seed, and its answer is what can be seen after every step.
 */
import type { ActivityReason, GitBranchChoice } from '../../../../../../src/shared/types';
import * as reasons from '../../../../../../src/renderer/utils/activity-reason-start';
import * as navigation from '../../../../../../src/renderer/utils/browser-navigation-registry';
import { createChunkLoader } from '../../../../../../src/renderer/utils/chunk-loader';
import * as focused from '../../../../../../src/renderer/utils/focused-terminals';
import * as branches from '../../../../../../src/renderer/utils/git-branches';
import * as overlays from '../../../../../../src/renderer/utils/overlay-gate';
import * as anchors from '../../../../../../src/renderer/utils/terminal-anchor-registry';
import * as captures from '../../../../../../src/renderer/utils/terminal-capture-registry';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { onPage, type FakePage } from './fake-page';
import { each, seeded } from './helpers';
import { mountHook } from './hooks';
import { withMain } from './page';

type Step = [string, ...unknown[]];
const next = seeded(23);
const pick = <Value>(values: readonly Value[]): Value => values[next(values.length)];
/** Scripts of random steps. */
const scripts = (count: number, length: number, step: () => Step): Step[][] => Array.from({ length: count }, () => Array.from({ length }, step));
const settled = async () => { for (let turn = 0; turn < 12; turn += 1) await Promise.resolve(); };

// ---- Overlays ----

function overlayGate(steps: Step[]) {
  const entries = new Map<unknown, overlays.OverlayEntry>();
  let calls = 0;
  const listener = mountHook(overlays.useAnyOverlayOpen, () => { calls += 1; });
  const seen = steps.map(([action, name]) => {
    if (action === 'new') { entries.get(name)?.close(); entries.set(name, overlays.createOverlayEntry()); }
    const entry = entries.get(name);
    if (action === 'open') entry?.open();
    if (action === 'close') entry?.close();
    if (action === 'deactivate') entry?.deactivate();
    return [overlays.isAnyOverlayOpen(), [...entries].filter(([, other]) => other.isTop()).map(([other]) => other).sort(), calls];
  });
  listener.unmount();
  for (const entry of entries.values()) entry.close();
  return seen;
}
const names = ['a', 'b', 'c', 'd'];

/** Listeners that come and go while the gate tells them. `does` is what one does to another, once. */
function overlayListeners(steps: Step[]) {
  const { subscribe } = overlays as unknown as { subscribe: (listener: () => void) => () => void };
  const slots = new Map<unknown, () => void>();
  const entry = overlays.createOverlayEntry();
  let called: unknown[] = [];
  const listen = (name: unknown, does?: unknown, other?: unknown) => slots.set(name, subscribe(() => {
    called.push(name);
    if (does === 'leave') { slots.get(other)?.(); slots.delete(other); }
    if (does === 'join' && !slots.has(other)) listen(other);
  }));
  const seen = steps.map(([action, name, does, other]) => {
    called = [];
    if (action === 'listen') listen(name, does, other);
    if (action === 'open') entry.open();
    if (action === 'close') entry.close();
    return called;
  });
  for (const leave of slots.values()) leave();
  entry.close();
  return seen;
}

// ---- Browser panes ----

function browserNavigation(steps: Step[]) {
  const panes = new Map<unknown, { isActive: boolean; contents: number | null; release: () => void; target: navigation.BrowserNavigationTarget }>();
  const nameOf = (target: navigation.BrowserNavigationTarget | null) => [...panes].find(([, pane]) => pane.target === target)?.[0] ?? null;
  const seen = steps.map(([action, name, value]) => {
    if (action === 'add') {
      panes.get(name)?.release();
      const pane = { isActive: false, contents: null as number | null, release: () => {}, target: null as never };
      const target = { isActive: () => pane.isActive, webContentsId: () => pane.contents, canGoBack: () => true, canGoForward: () => true, goBack: () => {}, goForward: () => {} };
      Object.assign(pane, { target, release: navigation.registerBrowserNavigationTarget(target) });
      panes.delete(name);
      panes.set(name, pane);
    }
    const pane = panes.get(name);
    if (action === 'release' && pane) { pane.release(); panes.delete(name); }
    if (action === 'active' && pane) pane.isActive = value as boolean;
    if (action === 'contents' && pane) pane.contents = value as number | null;
    return [navigation.resolveBrowserNavigationTarget(), ...[1, 2, 3].map(navigation.resolveBrowserNavigationTargetForGuest)].map(nameOf);
  });
  for (const pane of panes.values()) pane.release();
  return seen;
}

// ---- Terminal anchors ----

const anchorPage: FakePage = {
  nodes: [
    { id: 'wide', tag: 'DIV', rect: [0, 0, 100, 50] }, { id: 'other', tag: 'DIV', rect: [10, 10, 5, 5] }, { id: 'flat', tag: 'DIV', rect: [0, 0, 100, 0] },
    { id: 'thin', tag: 'DIV', rect: [0, 0, 0, 9] }, { id: 'gone', tag: 'DIV', rect: [0, 0, 100, 50], connected: false },
  ],
};
function terminalAnchors(page: FakePage, steps: Step[]) {
  return onPage(page, (open) => {
    const slots = new Map<unknown, () => void>();
    const seen = steps.map(([action, slot, session, node]) => {
      slots.get(slot)?.();
      slots.delete(slot);
      if (action === 'add') slots.set(slot, anchors.registerTerminalAnchor(session as string | null, open.maybe(node as string | null)));
      return ['one', 'two', '', null].map((id) => (anchors.resolveTerminalAnchorElement(id) as { node?: { id: string } } | null)?.node?.id ?? null);
    });
    for (const release of slots.values()) release();
    return seen;
  });
}

// ---- Activity reasons ----

const allReasons: (ActivityReason | null | undefined)[] = [
  null, undefined, { kind: 'idle', since: 1 }, { kind: 'permission', since: 1 }, { kind: 'tool', pendingCount: 1, currentTool: 'Bash' }, { kind: 'tool', pendingCount: 2, currentTool: 'Bash' },
  { kind: 'tool', pendingCount: 1, currentTool: 'Read' }, { kind: 'tool', pendingCount: 1, currentTool: null }, { kind: 'tool', pendingCount: 1, currentTool: '' },
  { kind: 'subagent', depth: 1 }, { kind: 'subagent', depth: 2 }, { kind: 'background-shell', count: 1, ids: [] }, { kind: 'turn-active' },
];
function reasonStarts(steps: Step[]) {
  reasons.resetReasonStarts();
  return steps.map(([action, session, reason, now]) => {
    if (action === 'note') return reasons.noteReasonStart(session as string, reason as ActivityReason, now as number);
    if (action === 'peek') return reasons.peekReasonStart(session as string, reason as ActivityReason);
    if (action === 'forget') reasons.forgetReasonStarts(session as string[]);
    else reasons.resetReasonStarts();
    return null;
  });
}
let clock = 0;

/** What the hook's timers are set to, and the start each one settles. */
function reasonWaits(startTimes: number[], now: number) {
  const { setTimeout: realSetTimeout } = globalThis;
  const { now: realNow } = Date;
  const timers: { run: () => void; wait: number }[] = [];
  Object.assign(globalThis, { setTimeout: (run: () => void, wait: number) => timers.push({ run, wait }) });
  Date.now = () => now;
  try {
    const mounted = mountHook(() => reasons.useSettledReasonStarts(startTimes));
    return timers.map(({ run, wait }) => {
      const before = mounted.states[0] as Set<number>;
      run();
      return [[...(mounted.states[0] as Set<number>)].find((start) => !before.has(start)), wait];
    });
  } finally {
    globalThis.setTimeout = realSetTimeout;
    Date.now = realNow;
  }
}

// ---- Terminals in view ----

function terminalsInView(steps: Step[]) {
  const slots = new Map<unknown, () => void>();
  const leave = (slot: unknown) => { slots.get(slot)?.(); slots.delete(slot); };
  let called: unknown[] = [];
  const listen = (slot: unknown, session: string, leaves: unknown, joins: unknown) => slots.set(slot, focused.onTerminalRefocus(session, () => {
    called.push(slot);
    if (leaves !== null) leave(leaves);
    if (joins !== undefined && !slots.has(joins)) listen(joins, session, null, undefined);
  }));
  const seen = steps.map(([action, first, session, leaves, joins]) => {
    called = [];
    if (action === 'listen') {
      leave(first);
      // A listener may take another one off while it runs, or bring one.
      listen(first, session as string, leaves, joins);
    }
    if (action === 'leave') leave(first);
    if (action === 'sync') focused.syncFocusedTerminals(new Set(first as string[]));
    return [called, ['a', 'b', 'c'].map(focused.isTerminalFocused)];
  });
  for (const slot of [...slots.keys()]) leave(slot);
  focused.syncFocusedTerminals(new Set());
  return seen;
}

// ---- Terminal text ----

interface FakeTerminal { cols: number; rows: number; viewportY: number; lines: (string | null)[] }
const readViewport = ({ cols, rows, viewportY, lines }: FakeTerminal) => captures.readViewportLines({
  cols, rows,
  buffer: { active: { viewportY, getLine: (row) => (typeof lines[row] === 'string' ? { translateToString: (trimRight, start, end) => (trimRight ? lines[row]!.slice(start, end) : 'not trimmed') } : undefined) } },
});
function terminalCaptures(steps: Step[]) {
  const readers = new Map<unknown, captures.TerminalCaptureReader>([1, 2, 3].map((id) => [id, () => {
    if (id === 3) throw new Error('the terminal is gone');
    return { visibleLines: [String(id)], atBottom: true };
  }]));
  const seen = steps.map(([action, session, reader]) => {
    if (action === 'add') captures.registerTerminalCapture(session as string, readers.get(reader)!);
    else captures.unregisterTerminalCapture(session as string, readers.get(reader));
    return ['a', 'b', '', null].map((id) => captures.captureTerminalScrollback(id)?.visibleLines[0] ?? null);
  });
  for (const session of ['a', 'b', '']) captures.unregisterTerminalCapture(session);
  return seen;
}

// ---- Loads ----

type Load = { state: unknown };
/** Watches a load, so a step can say what it has come to. */
function watch(loads: Load[], promise: Promise<unknown>): void {
  const load: Load = { state: null };
  loads.push(load);
  promise.then((value) => { load.state = { ok: value }; }, (error: Error) => { load.state = { error: error.message }; });
}
function pendingRequest<Value>(requests: { land: (value: Value) => void; fail: (error: Error) => void }[]): Promise<Value> {
  return new Promise((land, fail) => { requests.push({ land, fail }); });
}

async function chunkLoads(steps: Step[]) {
  const requests: { land: (value: string) => void; fail: (error: Error) => void }[] = [];
  const loader = createChunkLoader(() => pendingRequest(requests));
  const loads: Load[] = [];
  const seen: unknown[] = [];
  for (const [action, value] of steps) {
    if (action === 'start') loader.start();
    if (action === 'load') watch(loads, loader.load());
    if (action === 'land') requests.splice(0).forEach((request) => request.land(value as string));
    if (action === 'fail') requests.splice(0).forEach((request) => request.fail(new Error(value as string)));
    await settled();
    seen.push([requests.length, loader.peek(), loads.map((load) => load.state)]);
  }
  return seen;
}

async function gitBranches(steps: Step[]) {
  branches.invalidateGitBranchesCache();
  const { now: realNow } = Date;
  let time = 1_000_000;
  Date.now = () => time;
  const asked: unknown[] = [];
  const requests: { land: (value: GitBranchChoice[]) => void; fail: (error: Error) => void }[] = [];
  const loads: Load[] = [];
  const seen: unknown[] = [];
  try {
    await withMain({ git: { listBranches: (...values: never[]) => { asked.push(values.length === 0 ? null : values[0]); return pendingRequest(requests); } } }, async () => {
      for (const [action, value, name] of steps) {
        if (action === 'project') useProjectStore.setState({ currentProject: value === null ? null : { id: value } } as never);
        if (action === 'fetch') watch(loads, branches.fetchGitBranches(value as string | null));
        if (action === 'advance') time += value as number;
        if (action === 'invalidate') branches.invalidateGitBranchesCache();
        if (action === 'land') requests[value as number]?.land([{ name: name as string, local: true }]);
        if (action === 'fail') requests[value as number]?.fail(new Error(name as string));
        await settled();
        seen.push([[...asked], loads.map((load) => load.state)]);
      }
    });
  } finally {
    Date.now = realNow;
    useProjectStore.setState({ currentProject: null });
  }
  return seen;
}
let branchName = 0;
function branchStep(): Step {
  const action = pick(['project', 'fetch', 'fetch', 'fetch', 'advance', 'land', 'land', 'invalidate', 'fail']);
  if (action === 'project') return [action, pick([null, 'one', 'two'])];
  if (action === 'fetch') return [action, pick([null, null, 'one', 'two'])];
  if (action === 'advance') return [action, pick([1, 14_999, 15_000])];
  if (action === 'invalidate') return [action];
  branchName += 1;
  return [action, next(4), `${action}-${branchName}`];
}

export default {
  'overlay-gate': { call: overlayGate, inputs: each(scripts(40, 14, () => [pick(['new', 'open', 'open', 'close', 'deactivate']), pick(names)])) },
  'overlay-listeners': {
    call: overlayListeners,
    inputs: each<Step[]>([
      [['listen', 'a', 'leave', 'b'], ['listen', 'b'], ['listen', 'c'], ['open'], ['close']], [['listen', 'a'], ['listen', 'b', 'leave', 'a'], ['open'], ['close']],
      [['listen', 'a', 'leave', 'a'], ['listen', 'b'], ['open'], ['close']], [['listen', 'a', 'join', 'c'], ['listen', 'b'], ['open'], ['open'], ['close'], ['close']],
    ]),
  },
  'browser-navigation': {
    call: browserNavigation,
    inputs: each(scripts(40, 14, () => {
      const action = pick(['add', 'add', 'release', 'active', 'active', 'contents', 'contents']);
      return [action, pick(names), action === 'active' ? next(2) === 0 : action === 'contents' ? pick([null, 1, 2, 3]) : null];
    })),
  },
  'terminal-anchors': {
    call: terminalAnchors,
    inputs: scripts(40, 12, () => [pick(['add', 'add', 'release']), next(5), pick(['one', 'one', 'two', '', null]), pick(['wide', 'wide', 'other', 'flat', 'thin', 'gone', null])]).map((steps): [FakePage, Step[]] => [anchorPage, steps]),
  },
  'reason-signature': { call: reasons.reasonSignature, inputs: each(allReasons) },
  'reason-starts': {
    call: reasonStarts,
    inputs: each(scripts(30, 16, () => {
      const action = pick(['note', 'note', 'note', 'note', 'peek', 'peek', 'forget', 'reset']);
      clock += 1;
      return action === 'forget' ? [action, pick([['a'], ['b', 'a'], []])] : action === 'reset' ? [action] : [action, pick(['a', 'b']), pick(allReasons) ?? null, clock];
    })),
  },
  'reason-waits': { call: reasonWaits, inputs: [[[], 5], [[5000, 1000, 5000], 6000], [[0], 10_000], [[0, 2], 10_001], [[90_000], 1]] },
  'terminals-in-view': {
    call: terminalsInView,
    inputs: each(scripts(40, 14, () => {
      const action = pick(['listen', 'listen', 'leave', 'sync', 'sync', 'sync']);
      if (action === 'sync') return [action, ['a', 'b', 'c'].filter(() => next(2) === 0).sort(() => next(3) - 1)];
      return [action, next(4), pick(['a', 'b']), pick([null, null, 0, 1, 2, 3])];
    }).concat([[['listen', 0, 'a', null, 1], ['listen', 2, 'a', null], ['sync', ['a']], ['sync', []], ['sync', ['a']], ['leave', 0], ['leave', 1], ['leave', 2], ['sync', []], ['listen', 3, 'a', null], ['sync', ['a']]]])),
  },
  'compute-refocused': { call: (previous: string[], after: string[]) => focused.computeRefocused(new Set(previous), new Set(after)), inputs: [[[], ['b', 'a']], [['a'], ['c', 'a', 'b']], [['a'], []]] },
  'read-viewport-lines': {
    call: readViewport,
    inputs: each<FakeTerminal>([{ cols: 5, rows: 3, viewportY: 1, lines: ['zero', 'one is long', 'two  ', null] }, { cols: 2, rows: 0, viewportY: 0, lines: [] }, { cols: 9, rows: 2, viewportY: 7, lines: ['far'] }]),
  },
  'terminal-captures': { call: terminalCaptures, inputs: each(scripts(30, 10, () => [pick(['add', 'add', 'remove']), pick(['a', 'b']), next(3) + 1]).map((steps) => steps.map(([action, session, reader]): Step => [action, session, action === 'remove' && next(3) === 0 ? null : reader])).concat([[['add', '', 1], ['add', 'a', 2]]])) },
  'chunk-loads': {
    call: chunkLoads,
    inputs: each<Step[]>([
      [['load'], ['load'], ['land', 'x'], ['load'], ['start']], [['start'], ['land', 'x'], ['load']], [['start'], ['fail', 'offline'], ['load'], ['start'], ['load']], [['load'], ['fail', 'offline'], ['load']],
    ]),
  },
  'git-branches': { call: gitBranches, inputs: each(scripts(60, 14, branchStep).map((steps): Step[] => [['project', 'one'], ...steps])) },
};
