// The helpers of a terminal that keep state, driven by steps on a fake clock.
import { electronAPI, settle, withClock } from './page';
import * as React from 'react';
import { beginBoardDrag, endBoardDrag, resetCoalescerForHmr } from '../../../../../../src/renderer/lib/session-update-coalescer';
import { createIncomingWriteQueue, writeChunkedToTerminal } from '../../../../../../src/renderer/utils/incoming-write-queue';
import { isTerminalParked, onTerminalReveal, syncParkedTerminals } from '../../../../../../src/renderer/utils/parked-terminals';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { registerTerminalFind, setTerminalFindOpen, useTerminalFindControl } from '../../../../../../src/renderer/utils/terminal-find-registry';
import * as findRegistry from '../../../../../../src/renderer/utils/terminal-find-registry';
import { scheduleFontApply } from '../../../../../../src/renderer/utils/terminal-font-apply';
import { enqueueTerminalInit, pendingTerminalInitCount, resetTerminalInitQueue } from '../../../../../../src/renderer/utils/terminal-init-queue';
import * as layout from '../../../../../../src/renderer/utils/terminal-layout-transition';
import { registerMountedTerminal } from '../../../../../../src/renderer/utils/terminal-mount-registry';
import { createTerminalRepaintWait } from '../../../../../../src/renderer/utils/terminal-repaint-wait';
import { msSinceTerminalKeydown, noteTerminalKeydown, resetTerminalTyping } from '../../../../../../src/renderer/utils/terminal-typing';
import * as webgl from '../../../../../../src/renderer/utils/terminal-webgl';
import { createWriteBatcher } from '../../../../../../src/renderer/utils/write-batcher';
import { seeded, type Random } from './random';

const random = seeded(81);
export const scripts = <Step>(count: number, length: number, make: (random: Random) => Step) =>
  Array.from({ length: count }, () => Array.from({ length }, () => make(random)));

/** Runs steps and answers each with what `run` says and what was written down during it. */
export async function drive<Step>(steps: Step[], log: string[], run: (step: Step) => unknown) {
  const results = [];
  for (const step of steps) {
    log.length = 0;
    const state = await run(step);
    results.push({ log: [...log], state });
  }
  return results;
}

interface Key { key: string; ctrlKey?: boolean; altKey?: boolean; metaKey?: boolean; altGraph?: boolean }
type InitStep = ['enqueue', string] | ['cancel', number] | ['key', Key] | ['pointer'] | ['drag', boolean] | ['wait', number] | ['frame'];
function driveInitQueue(steps: InitStep[]) {
  return withClock(async (clock) => {
    const pointerListeners = new Set<() => void>();
    const before = { addEventListener: globalThis.addEventListener, removeEventListener: globalThis.removeEventListener };
    Object.assign(globalThis, {
      addEventListener: (type: string, listener: () => void) => { if (type === 'pointerdown') pointerListeners.add(listener); },
      removeEventListener: (type: string, listener: () => void) => { if (type === 'pointerdown') pointerListeners.delete(listener); },
    });
    const log: string[] = [];
    const cancels: (() => void)[] = [];
    const results = await drive(steps, log, async (step) => {
      if (step[0] === 'enqueue') cancels.push(enqueueTerminalInit(() => { log.push(step[1]); }));
      else if (step[0] === 'cancel') cancels[step[1]]?.();
      else if (step[0] === 'key') noteTerminalKeydown({ ...step[1], getModifierState: () => step[1].altGraph ?? false });
      else if (step[0] === 'pointer') pointerListeners.forEach((listener) => listener());
      else if (step[0] === 'drag') (step[1] ? beginBoardDrag : endBoardDrag)();
      else if (step[0] === 'wait') clock.advance(step[1]);
      else await clock.drawFrame();
      const sinceKey = msSinceTerminalKeydown();
      return [pendingTerminalInitCount(), Number.isFinite(sinceKey) ? sinceKey : null];
    });
    resetTerminalInitQueue();
    resetTerminalTyping();
    resetCoalescerForHmr();
    Object.assign(globalThis, before);
    return results;
  });
}
const keys: Key[] = [
  { key: 'a' }, { key: 'a' }, { key: 'Enter' }, { key: 'Shift' }, { key: 'AltGraph' }, { key: 'c', ctrlKey: true }, { key: 'v', metaKey: true }, { key: 'ArrowLeft', altKey: true },
  { key: '@', altKey: true }, { key: '\u{1f680}', altKey: true }, { key: '@', altKey: true, ctrlKey: true, altGraph: true }, { key: '@', altKey: true, ctrlKey: true },
];
const typed = (times: number, gap: number): InitStep[] => Array.from({ length: times }, (): InitStep[] => [['key', { key: 'x' }], ['wait', gap], ['frame']]).flat();
const initScripts: InitStep[][] = [
  [['enqueue', 'one'], ['enqueue', 'two'], ['enqueue', 'three'], ['frame'], ['frame'], ['frame'], ['frame']],
  [['enqueue', 'one'], ['enqueue', 'two'], ['drag', true], ['frame'], ['drag', false], ['frame'], ['frame'], ['frame']],
  [['drag', true], ['enqueue', 'one'], ['frame'], ['drag', false], ['frame'], ['frame']],
  [['key', { key: 'a' }], ['enqueue', 'one'], ['enqueue', 'two'], ['frame'], ['wait', 499], ['frame'], ['wait', 1], ['frame'], ['frame']],
  [['key', { key: 'a' }], ['enqueue', 'held'], ...typed(36, 100)],
  [['key', { key: 'a' }], ['enqueue', 'held'], ...typed(110, 30)],
  [['key', { key: 'a' }], ['enqueue', 'held'], ...typed(330, 20)],
  [['key', { key: 'a' }], ['enqueue', 'one'], ['frame'], ['pointer'], ['wait', 500], ['frame']],
  ...['Control', 'Alt', 'Meta', 'CapsLock'].map((key): InitStep[] => [['key', { key: 'a' }], ['enqueue', 'one'], ['wait', 400], ['key', { key }], ['wait', 100], ['frame'], ['wait', 500], ['frame']]),
];

type LayoutStep = ['change', string | null, number] | ['move', string, number] | ['fit', string | null] | ['frame', number] | ['wait', number] | ['hidden', boolean];
const places = ['A', 'A/1', 'A/2', 'B', 'B/1', 'gone', 'gone/1'];
function driveLayout(steps: LayoutStep[]) {
  return withClock(async (clock) => {
    const boxes: Record<string, number> = { A: 0, B: 0, gone: 0 };
    const elements = Object.fromEntries(places.map((place) => [place, {
      place,
      isConnected: !place.startsWith('gone'),
      dataset: {},
      tagName: 'DIV',
      contains: (other: { place: string }) => other.place === place || other.place.startsWith(`${place}/`),
      closest: () => elements[place.split('/')[0]],
      querySelectorAll: () => [{ getBoundingClientRect: () => ({ left: 0, top: boxes[place], width: 100, height: 50 }) }],
    }])) as unknown as Record<string, HTMLElement>;
    const page = { visibilityState: 'visible' };
    Object.assign(globalThis, { document: page });
    const at = (place: string | null) => (place === null ? null : elements[place]);
    const log: string[] = [];
    const results = await drive(steps, log, async (step) => {
      if (step[0] === 'change') {
        layout.runTerminalLayoutChange(layout.terminalLayoutScopeOf(at(step[1])), () => {
          log.push('changed');
          if (step[1] !== null) boxes[step[1].split('/')[0]] = step[2];
        });
      } else if (step[0] === 'move') boxes[step[1]] = step[2];
      else if (step[0] === 'fit') layout.noteTerminalFitInLanding(at(step[1]));
      else if (step[0] === 'frame') {
        await clock.advanceSettled(step[1]);
        await clock.drawFrame();
      } else if (step[0] === 'wait') await clock.advanceSettled(step[1]);
      else page.visibilityState = step[1] ? 'hidden' : 'visible';
      return [null, ...places].filter((place) => layout.isTerminalLayoutLandingFor(at(place)));
    });
    (layout as unknown as { landings: Map<unknown, unknown> }).landings.clear();
    delete (globalThis as Record<string, unknown>).document;
    return results;
  });
}
const drawn = (times: number, gap: number): LayoutStep[] => Array.from({ length: times }, () => ['frame', gap]);
const layoutScripts: LayoutStep[][] = [
  [['change', 'A/1', 1], ...drawn(40, 16)],
  [['change', 'A/1', 1], ['fit', 'A/2'], ...drawn(14, 16)],
  [['change', 'A', 1], ['fit', 'A/1'], ...Array.from({ length: 50 }, (_unused, index): LayoutStep[] => [['move', 'A', index], ['frame', 16]]).flat()],
  [['change', 'A', 1], ...drawn(10, 100)],
  [['change', 'A', 1], ['wait', 4900], ['wait', 200], ['wait', 200]],
  [['change', 'A', 1], ['hidden', true], ['wait', 5100], ['change', 'B', 1], ['hidden', false], ['change', 'B', 2], ['change', null, 0], ['change', 'gone/1', 3]],
  [['change', 'A', 1], ...drawn(5, 16), ['change', 'A/2', 2], ['change', 'B', 2], ['fit', 'A/1'], ['fit', 'B'], ['fit', null], ...drawn(20, 16)],
];

type FrameStep = ['count'] | ['finish', number, boolean] | ['next'] | ['frame', number] | ['wait', number];
function driveFrames(steps: FrameStep[]) {
  return withClock((clock) => {
    const log: string[] = [];
    const counts: (layout.HiddenFrameCount | null)[] = [];
    let shownAt: number | null = null;
    return drive(steps, log, async (step) => {
      let hidden: number | null = null;
      if (step[0] === 'count') counts.push(layout.countHiddenFrames());
      else if (step[0] === 'finish') {
        hidden = counts[step[1]]?.finish(step[2] ? shownAt : null) ?? null;
        if (step[1] < counts.length) counts[step[1]] = null;
      } else if (step[0] === 'next') void layout.nextFrame().then((time) => { shownAt = time; log.push(`next ${time}`); });
      else if (step[0] === 'frame') {
        await clock.advanceSettled(step[1]);
        await clock.drawFrame();
      } else await clock.advanceSettled(step[1]);
      return hidden;
    });
  });
}

type RepaintStep = ['begin'] | ['resize'] | ['output', string] | ['release'] | ['dispose'] | ['wait', number];
const frameEnd = 'text\x1b[?2026l';
function driveRepaint(steps: RepaintStep[]) {
  return withClock((clock) => {
    const log: string[] = [];
    const wait = createTerminalRepaintWait();
    let begun = 0;
    return drive(steps, log, async (step) => {
      if (step[0] === 'begin') {
        const index = begun++;
        void wait.begin().then(() => log.push(`landed ${index} at ${clock.now()}`));
      } else if (step[0] === 'resize') wait.notePtyResize();
      else if (step[0] === 'output') wait.noteOutput(step[1]);
      else if (step[0] === 'release') wait.release();
      else if (step[0] === 'dispose') wait.dispose();
      else await clock.advanceSettled(step[1]);
      await settle();
    });
  });
}
const repaintScripts: RepaintStep[][] = [
  [['begin'], ['wait', 599], ['wait', 1]],
  [['begin'], ['resize'], ['wait', 189], ['wait', 1]],
  [['begin'], ['resize'], ['wait', 60], ['output', 'console'], ['wait', 80], ['output', frameEnd], ['wait', 19], ['wait', 1]],
  [['begin'], ['resize'], ['wait', 89], ['output', frameEnd], ['wait', 1], ['output', frameEnd], ['output', frameEnd], ['wait', 20]],
  [['begin'], ['resize'], ...Array.from({ length: 30 }, (): RepaintStep[] => [['output', 'x'], ['wait', 20]]).flat()],
  [['begin'], ['resize'], ['wait', 100], ['begin'], ['output', frameEnd], ['wait', 100], ['resize'], ['wait', 190]],
  [['resize'], ['output', frameEnd], ['release'], ['begin'], ['release'], ['begin'], ['dispose'], ['wait', 1000]],
];

type MountStep = ['mount', string | null] | ['unmount', number] | ['turn'];
async function driveMounted(steps: MountStep[]) {
  const log: string[] = [];
  electronAPI.sessions = { setMounted: (mounted: string[]) => { log.push(mounted.join(' ')); } };
  const leaves: ((() => void) | null)[] = [];
  const results = [];
  for (const step of steps) {
    log.length = 0;
    if (step[0] === 'mount') leaves.push(registerMountedTerminal(step[1]));
    else if (step[0] === 'unmount') {
      leaves[step[1]]?.();
      if (step[1] < leaves.length) leaves[step[1]] = null;
    } else await settle();
    results.push([...log]);
  }
  leaves.forEach((leave) => leave?.());
  await settle();
  return results;
}

type BatchStep = ['schedule', string] | ['flush'] | ['turn'];
async function driveBatcher(steps: BatchStep[]) {
  const log: string[] = [];
  const batcher = createWriteBatcher((payload) => { log.push(payload); });
  const results = [];
  for (const step of steps) {
    log.length = 0;
    if (step[0] === 'schedule') batcher.schedule(step[1]);
    else if (step[0] === 'flush') batcher.flush();
    else await settle();
    results.push([...log]);
  }
  return results;
}

type ParkStep = ['sync', string[]] | ['listen', string] | ['leave', number];
async function driveParked(steps: ParkStep[]) {
  const log: string[] = [];
  const leaves: ((() => void) | null)[] = [];
  const results = await drive(steps, log, (step) => {
    if (step[0] === 'sync') syncParkedTerminals(new Set(step[1]));
    else if (step[0] === 'listen') {
      const index = leaves.length;
      leaves.push(onTerminalReveal(step[1], () => { log.push(`${index} ${step[1]}`); }));
    } else {
      leaves[step[1]]?.();
      if (step[1] < leaves.length) leaves[step[1]] = null;
    }
    return ['a', 'b', 'c'].filter(isTerminalParked);
  });
  leaves.forEach((leave) => leave?.());
  syncParkedTerminals(new Set());
  return results;
}

/** Calls a hook outside a component, with the few React functions it uses. */
export function callHook<Result>(hook: () => Result): Result {
  const internals = (React as unknown as Record<string, { H: unknown }>).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
  const before = internals.H;
  internals.H = {
    useSyncExternalStore: (_subscribe: unknown, read: () => unknown) => read(),
    useCallback: (callback: unknown) => callback,
    useDebugValue: () => {},
  };
  try {
    return hook();
  } finally {
    internals.H = before;
  }
}
type FindStep = ['register', string] | ['leave', number] | ['open', string, boolean] | ['toggle', string | null] | ['subscribe'] | ['unsubscribe', number];
async function driveFind(steps: FindStep[]) {
  const log: string[] = [];
  const leaves: ((() => void) | null)[] = [];
  const unsubscribes: ((() => void) | null)[] = [];
  const { subscribe } = findRegistry as unknown as { subscribe(listener: () => void): () => void };
  const leave = (list: ((() => void) | null)[], index: number) => {
    list[index]?.();
    if (index < list.length) list[index] = null;
  };
  const control = (id: string | null) => callHook(() => useTerminalFindControl(id));
  const results = await drive(steps, log, (step) => {
    if (step[0] === 'register') {
      const index = leaves.length;
      leaves.push(registerTerminalFind(step[1], () => { log.push(`toggle ${index}`); }));
    } else if (step[0] === 'leave') leave(leaves, step[1]);
    else if (step[0] === 'open') setTerminalFindOpen(step[1], step[2]);
    else if (step[0] === 'toggle') control(step[1]).toggle();
    else if (step[0] === 'subscribe') {
      const index = unsubscribes.length;
      unsubscribes.push(subscribe(() => { log.push(`changed ${index}`); }));
    } else leave(unsubscribes, step[1]);
    return ['a', 'b', null].map((id) => { const { available, open } = control(id); return { available, open }; });
  });
  leaves.forEach((release) => release?.());
  unsubscribes.forEach((release) => release?.());
  return results;
}

type QueueStep = ['push', string] | ['parsed'] | ['kick'] | ['reset'] | ['settled'] | ['terminal', boolean] | ['drop', boolean] | ['hold', boolean] | ['turn'];
async function driveQueue(chunkSize: number, steps: QueueStep[]) {
  const log: string[] = [];
  const written: (() => void)[] = [];
  const state = { terminal: true, drop: false, hold: false };
  const terminal = { write: (data: string, done: () => void) => { log.push(`write ${data}`); written.push(done); } };
  const queue = createIncomingWriteQueue({
    getTerminal: () => (state.terminal ? terminal as never : null),
    shouldDrop: () => state.drop,
    shouldHold: () => state.hold,
    ack: (length) => { log.push(`ack ${length}`); },
    onSliceParsed: (length) => { log.push(`parsed ${length}`); },
    chunkSize,
  });
  let waits = 0;
  let settled: number[] = [];
  const results = [];
  for (const step of steps) {
    log.length = 0;
    if (step[0] === 'push') queue.push(step[1]);
    else if (step[0] === 'parsed') written.shift()?.();
    else if (step[0] === 'kick') queue.kick();
    else if (step[0] === 'reset') log.push(`dropped ${queue.reset()}`);
    else if (step[0] === 'settled') {
      const index = waits++;
      void queue.settled().then(() => settled.push(index));
    } else if (step[0] === 'turn') await settle();
    else state[step[0]] = step[1];
    results.push({ log: [...log], state: settled });
    settled = [];
  }
  return results;
}
function driveReplay(data: string, chunkSize: number, asksBeforeAbort: number | null) {
  const log: string[] = [];
  const written: (() => void)[] = [];
  let asks = 0;
  writeChunkedToTerminal(
    { write: (slice: string, done: () => void) => { log.push(`write ${slice}`); written.push(done); } } as never,
    data,
    () => { log.push('done'); },
    chunkSize,
    () => { asks += 1; return asksBeforeAbort !== null && asks > asksBeforeAbort; },
  );
  while (written.length > 0) written.shift()?.();
  return log;
}

type FontStep = [needsLoad: boolean, load: 'loads' | 'fails', cancel: boolean];
async function driveFontApply([needsLoad, load, cancel]: FontStep) {
  const log: string[] = [];
  const stop = scheduleFontApply(needsLoad, () => { log.push('load'); return load === 'loads' ? Promise.resolve() : Promise.reject(new Error('no such font')); }, () => { log.push('apply'); });
  log.push('scheduled');
  if (cancel) stop();
  await settle();
  return log;
}

type WebglStep =
  | ['attach', string] | ['detach', number] | ['lose', number] | ['make', 'works' | 'fails' | 'does not load'] | ['wait', number]
  | ['plan', string[], string[]] | ['font', string] | ['reserve', string] | ['unreserve', number] | ['graphics', boolean, boolean] | ['listen'] | ['unlisten', number];
function driveWebgl(attachBudget: number, retryDelaysMs: number[] | null, steps: WebglStep[]) {
  return withClock(async (clock) => {
    const log: string[] = [];
    const warn = console.warn;
    console.warn = (text: string) => { log.push(text); };
    resetRendererFailureReports();
    setRendererFailureSink((error, tags, contexts) => { log.push(`report ${tags.area} ${tags.op} ${error.name} ${JSON.stringify(contexts)}`); });
    webgl.setTerminalGraphicsSupport({ softwareRendering: false, webglAvailable: true, webglFeatureStatus: 'enabled' });
    let making = 'works';
    const losers: (() => void)[] = [];
    const detaches: ((() => void) | null)[] = [];
    const unreserves: ((() => void) | null)[] = [];
    const unlistens: ((() => void) | null)[] = [];
    const leave = (list: ((() => void) | null)[], index: number) => {
      list[index]?.();
      if (index < list.length) list[index] = null;
    };
    const createAddon = () => {
      if (making === 'fails') throw new Error('no context');
      const index = losers.length;
      log.push(`make ${index}`);
      return {
        onContextLoss: (handler: () => void) => { losers.push(handler); },
        dispose: () => { log.push(`dispose ${index}`); },
        clearTextureAtlas: () => { log.push(`clear ${index}`); },
      };
    };
    const terminal = { loadAddon: () => { if (making === 'does not load') throw new Error('not loaded'); } };
    const results = await drive(steps, log, (step) => {
      if (step[0] === 'attach') {
        detaches.push(webgl.attachWebglRenderer(terminal as never, step[1], {
          createAddon, attachBudget, retryDelaysMs: retryDelaysMs ?? undefined, onRendererChange: (renderer) => { log.push(`${step[1]} draws with ${renderer}`); },
        }));
      } else if (step[0] === 'detach') leave(detaches, step[1]);
      else if (step[0] === 'lose') losers[step[1]]?.();
      else if (step[0] === 'make') making = step[1];
      else if (step[0] === 'wait') clock.advance(step[1]);
      else if (step[0] === 'plan') webgl.applyWebglAttachmentPlan({ attachKeys: new Set(step[1]), suspendKeys: new Set(step[2]) });
      else if (step[0] === 'font') webgl.notifyFontChanged(step[1]);
      else if (step[0] === 'reserve') unreserves.push(webgl.reserveWebglContext(step[1]));
      else if (step[0] === 'unreserve') leave(unreserves, step[1]);
      else if (step[0] === 'graphics') webgl.setTerminalGraphicsSupport({ softwareRendering: step[1], webglAvailable: step[2], webglFeatureStatus: 'disabled_off' });
      else if (step[0] === 'listen') {
        const index = unlistens.length;
        unlistens.push(webgl.onWebglAttachmentsChanged(() => { log.push(`changed ${index}`); }));
      } else leave(unlistens, step[1]);
      return { report: webgl.getTerminalRendererReport(), reserved: webgl.getWebglReservationCount() };
    });
    for (const list of [detaches, unreserves, unlistens]) list.forEach((release) => release?.());
    setRendererFailureSink(null);
    console.warn = warn;
    return results;
  });
}
const sessions = ['a', 'b', 'c', 'd'];
const webglStep = ({ below, pick }: Random): WebglStep => {
  const kind = below(24);
  if (kind < 6) return ['attach', pick(sessions)];
  if (kind < 8) return ['detach', below(6)];
  if (kind < 11) return ['lose', below(8)];
  if (kind < 13) return ['make', pick(['works', 'works', 'fails', 'does not load'])];
  if (kind < 17) return ['wait', pick([10, 99, 100, 200, 400])];
  if (kind < 20) return ['plan', sessions.filter(() => below(2) === 0), sessions.filter(() => below(3) === 0)];
  if (kind < 21) return ['font', pick(sessions)];
  if (kind < 22) return pick<WebglStep>([['reserve', 'graph'], ['reserve', 'other'], ['unreserve', 0], ['unreserve', 1]]);
  if (kind < 23) return pick<WebglStep>([['listen'], ['listen'], ['unlisten', 0], ['unlisten', 1]]);
  return pick<WebglStep>([['graphics', false, true], ['graphics', false, true], ['graphics', true, true], ['graphics', false, false]]);
};
const webglScripts: [number, number[] | null, WebglStep[]][] = [
  [8, null, [['make', 'fails'], ['attach', 'a'], ...[2000, 10000, 30000, 30000, 60000, 120000, 120000, 120000].map((ms): WebglStep => ['wait', ms]), ['make', 'works'], ['wait', 120000], ['lose', 0], ['wait', 2000]]],
  [8, [], [['make', 'does not load'], ['attach', 'a'], ['wait', 1999], ['wait', 1]]],
  [1, [100, 200], [['attach', 'a'], ['attach', 'b'], ['listen'], ['lose', 0], ['reserve', 'graph'], ['wait', 100], ['unreserve', 0], ['plan', ['b'], ['a']], ['plan', ['a'], ['b']]]],
  [1, [100, 200], [['attach', 'a'], ['lose', 0], ['reserve', 'graph'], ['wait', 100], ['wait', 200], ['unreserve', 0], ['wait', 200]]],
  [2, [100], [['graphics', true, true], ['attach', 'a'], ['graphics', false, true], ['attach', 'a'], ['detach', 0], ['font', 'a'], ['detach', 1]]],
  [2, [100], [['attach', 'a'], ['attach', 'a'], ['detach', 0], ['lose', 1], ['wait', 100], ['font', 'a'], ['detach', 1]]],
];

export default {
  'terminal-init-queue': {
    call: driveInitQueue,
    inputs: [...initScripts, ...scripts<InitStep>(150, 26, ({ below, pick }) => {
      const kind = below(20);
      if (kind < 5) return ['enqueue', pick(['one', 'two', 'three', 'four'])];
      if (kind < 6) return ['cancel', below(5)];
      if (kind < 9) return ['key', pick(keys)];
      if (kind < 10) return ['pointer'];
      if (kind < 12) return ['drag', below(2) === 0];
      if (kind < 15) return ['wait', pick([10, 39, 40, 100, 499, 500, 1000])];
      return ['frame'];
    })].map((steps) => [steps]),
  },
  'terminal-layouts': {
    call: driveLayout,
    inputs: [...layoutScripts, ...scripts<LayoutStep>(120, 40, ({ below, pick }) => {
      const kind = below(20);
      if (kind < 2) return ['change', pick([null, 'A', 'A/1', 'B/1', 'gone']), below(3)];
      if (kind < 3) return ['move', pick(['A', 'B']), below(3)];
      if (kind < 5) return ['fit', pick([null, 'A/1', 'A/2', 'B/1', 'gone/1'])];
      if (kind < 18) return ['frame', pick([16, 16, 33, 60, 120])];
      if (kind < 19) return ['wait', pick([49, 50, 200, 1000])];
      return ['hidden', below(3) === 0];
    })].map((steps) => [steps]),
  },
  'terminal-frames': {
    call: driveFrames,
    inputs: scripts<FrameStep>(60, 18, ({ below, pick }) => {
      const kind = below(12);
      if (kind < 2) return ['count'];
      if (kind < 5) return ['finish', below(3), below(4) > 0];
      if (kind < 7) return ['next'];
      if (kind < 11) return ['frame', pick([0, 16, 50])];
      return ['wait', pick([49, 50])];
    }).map((steps) => [steps]),
  },
  'terminal-repaint-wait': {
    call: driveRepaint,
    inputs: [...repaintScripts, ...scripts<RepaintStep>(150, 24, ({ below, pick }) => {
      const kind = below(16);
      if (kind < 3) return ['begin'];
      if (kind < 5) return ['resize'];
      if (kind < 9) return ['output', pick(['x', frameEnd, '\x1b[?2026h'])];
      if (kind < 10) return pick<RepaintStep>([['release'], ['dispose']]);
      return ['wait', pick([1, 19, 20, 40, 65, 90, 100, 190])];
    })].map((steps) => [steps]),
  },
  'terminal-mounts': {
    call: driveMounted,
    inputs: scripts<MountStep>(60, 16, ({ below, pick }) => {
      const kind = below(9);
      if (kind < 4) return ['mount', pick(['a', 'b', 'c', null, ''])];
      if (kind < 7) return ['unmount', below(6)];
      return ['turn'];
    }).map((steps) => [steps]),
  },
  'write-batcher': {
    call: driveBatcher,
    inputs: scripts<BatchStep>(40, 10, ({ below, pick }) => {
      const kind = below(6);
      return kind < 3 ? ['schedule', pick(['a', 'b', '', '\x1b[A'])] : kind < 4 ? ['flush'] : ['turn'];
    }).map((steps) => [steps]),
  },
  'parked-terminals': {
    call: driveParked,
    inputs: scripts<ParkStep>(60, 14, ({ below, pick }) => {
      const kind = below(8);
      if (kind < 4) return ['sync', ['a', 'b', 'c'].filter(() => below(2) === 0)];
      return kind < 7 ? ['listen', pick(['a', 'b', 'c'])] : ['leave', below(5)];
    }).map((steps) => [steps]),
  },
  'terminal-find-registry': {
    call: driveFind,
    inputs: [[['register', ''], ['toggle', '']] as FindStep[], ...scripts<FindStep>(80, 16, ({ below, pick }) => {
      const kind = below(12);
      if (kind < 3) return ['register', pick(['a', 'b'])];
      if (kind < 5) return ['leave', below(4)];
      if (kind < 8) return ['open', pick(['a', 'b']), below(2) === 0];
      if (kind < 10) return ['toggle', pick(['a', 'b', null])];
      return below(3) > 0 ? ['subscribe'] : ['unsubscribe', below(3)];
    })].map((steps) => [steps]),
  },
  'incoming-write-queue': {
    call: driveQueue,
    inputs: scripts<QueueStep>(300, 24, ({ below, pick }) => {
      const kind = below(20);
      if (kind < 6) return ['push', pick(['', 'a', 'abcdef', 'x\u{1f680}y', '\u{1f680}\u{1f680}\u{1f680}', 'é\u65e5\n'])];
      if (kind < 11) return ['parsed'];
      if (kind < 12) return ['kick'];
      if (kind < 13) return ['reset'];
      if (kind < 14) return ['settled'];
      if (kind < 16) return ['turn'];
      return [pick(['terminal', 'drop', 'hold'] as const), below(3) === 0];
    }).map((steps, index) => [2 + (index % 5), steps.map((step): QueueStep => (step[0] === 'terminal' ? ['terminal', !step[1]] : step))]),
  },
  'write-chunked': {
    call: driveReplay,
    inputs: ['', 'abc', 'abcd', 'abcde', 'ab\u{1f680}\u{1f680}c\u{1f680}', 'x'.repeat(20)].flatMap((data) => [2, 3, 4].flatMap((size) => [null, 0, 1, 2, 3].map((asks) => [data, size, asks]))),
  },
  'font-apply': {
    call: (needsLoad: boolean, load: 'loads' | 'fails', cancel: boolean) => driveFontApply([needsLoad, load, cancel]),
    inputs: [true, false].flatMap((needsLoad) => ['loads', 'fails'].flatMap((load) => [true, false].map((cancel) => [needsLoad, load, cancel]))),
  },
  'terminal-webgl': {
    call: driveWebgl,
    inputs: [...webglScripts, ...scripts(250, 26, webglStep).map((steps, index) => [1 + (index % 3), [100, 200], steps])],
  },
};
