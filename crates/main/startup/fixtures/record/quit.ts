// How the sessions end, and how the app does.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import type { ExitSequenceStep } from '../../../../../src/shared/types';
import { DeferredKillRegistry } from '../../../../../src/main/pty/lifecycle/deferred-kill';
import { safeKillPty } from '../../../../../src/main/pty/lifecycle/pty-kill';
import { createBeforeQuitHandler } from '../../../../../src/main/pty/shutdown/before-quit-handler';
import { drainPtyExitCallbacks, type PtyExitDrainResult } from '../../../../../src/main/pty/shutdown/exit-callback-drain';
import { killAllSessions, type ShutdownSession } from '../../../../../src/main/pty/shutdown/session-shutdown';
import { gracefulPtyShutdown } from '../../../../../src/main/pty/shutdown/session-suspend';
import { createSignalExitHandler } from '../../../../../src/main/pty/shutdown/signal-exit';

const settle = async (): Promise<void> => { for (let turn = 0; turn < 10; turn += 1) await Promise.resolve(); };

/** Runs the work on mocked timers that start at 0, one millisecond after the other. */
async function onTimers<T>(work: (pass: (milliseconds: number) => Promise<void>) => Promise<T>): Promise<T> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  try {
    return await work(async (milliseconds) => {
      await settle();
      for (let passed = 0; passed < milliseconds; passed += 1) {
        mock.timers.tick(1);
        await settle();
      }
    });
  } finally {
    mock.timers.reset();
  }
}

const exitDrain = ([pids, killedCount, deferredCount]: [number[], number, number], gone: Record<string, number>): Promise<unknown> => onTimers(async (pass) => {
  const log: string[] = [];
  const probes: unknown[] = [];
  let result: PtyExitDrainResult | null = null;
  void drainPtyExitCallbacks({
    pids,
    killedCount,
    deferredCount,
    isProcessAlive: (pid) => { probes.push([Date.now(), pid]); return gone[pid] === undefined || Date.now() < gone[pid]; },
    log: (line) => { log.push(line); },
  }).then((answer) => { result = answer; });
  await pass(4000);
  return { result, log, probes };
});

interface QuitSettings { cleanedUpEarlier?: boolean; osShutdown?: boolean; pids?: number[]; killedCount?: number }

/** The part both ways share. `src/main/index.ts` gives the grace when Windows does not end the app. */
function quitApp(settings: QuitSettings, allowGrace: boolean) {
  const done: string[] = [];
  let cleanedUp = settings.cleanedUpEarlier === true;
  let endDrain: (() => void) | null = null;
  return {
    done,
    drained: async () => { endDrain?.(); endDrain = null; await settle(); },
    dependencies: {
      performShutdown: () => { done.push(`shutdown ${allowGrace}`); const isFirst = !cleanedUp; cleanedUp = true; return isFirst; },
      getPtyKillReport: () => { done.push('report'); return { pids: settings.pids ?? [11], killedCount: settings.killedCount ?? 1, deferredCount: 0 }; },
      drainPtyExitCallbacks: (report: { killedCount: number }) => {
        done.push(`drain ${report.killedCount}`);
        return new Promise<PtyExitDrainResult>((resolve) => { endDrain = () => resolve({ timedOut: false, elapsedMs: 0, lingeringPids: [], unprobedKillCount: 0 }); });
      },
      hideAllWindows: () => { done.push('hide'); },
      log: (line: string) => { done.push(line); },
    },
  };
}

async function beforeQuit(settings: QuitSettings, steps: string[]): Promise<string[]> {
  const { done, drained, dependencies } = quitApp(settings, settings.osShutdown !== true);
  const handler = createBeforeQuitHandler({ ...dependencies, isOsInitiatedShutdown: () => settings.osShutdown === true, requestQuit: () => { done.push('quit'); } });
  for (const step of steps) {
    if (step === 'quit') {
      let isHeld = false;
      handler({ preventDefault: () => { isHeld = true; } });
      if (isHeld) done.push('hold');
    } else await drained();
  }
  return done;
}

async function signalExit(settings: QuitSettings, steps: string[]): Promise<string[]> {
  const { done, drained, dependencies } = quitApp(settings, false);
  const handler = createSignalExitHandler({ ...dependencies, writeQueuedLogs: () => { done.push('write logs'); }, exit: () => { done.push('exit'); } });
  for (const step of steps) {
    if (step === 'signal') handler();
    else await drained();
  }
  return done;
}

const signalCases = {
  call: signalExit,
  inputs: [
    [{}, ['signal', 'drained']], [{}, ['signal', 'signal', 'drained', 'signal']], [{ pids: [], killedCount: 0 }, ['signal', 'signal']], [{ pids: [], killedCount: 2 }, ['signal', 'drained']],
    [{ killedCount: 0 }, ['signal', 'drained']], [{ cleanedUpEarlier: true }, ['signal']],
  ] as Array<[QuitSettings, string[]]>,
};

/** A terminal that notes what is done to it. `pid` is null for one on another computer. */
function terminal(name: string, pid: number | null, isGone: boolean, note: (what: string) => void) {
  return {
    pid,
    write: (data: string) => { note(`write ${name} ${JSON.stringify(data)}`); },
    sealUserInput: () => { note(`seal ${name}`); },
    kill: () => { note(`kill ${name}`); if (isGone) throw Object.assign(new Error('kill ESRCH'), { code: 'ESRCH' }); },
  } as never;
}

interface Ending { steps: ExitSequenceStep[]; closeIsGraceful?: boolean; isGone?: boolean; exitsAt?: number[] }

const gracefulEnd = (ending: Ending): Promise<unknown> => onTimers(async (pass) => {
  const done: unknown[] = [];
  const note = (what: string): void => { done.push([Date.now(), what]); };
  const emitter = new EventEmitter();
  for (const time of ending.exitsAt ?? []) setTimeout(() => { note('exit'); emitter.emit('exit', 'other'); emitter.emit('exit', 'session'); }, time);
  void gracefulPtyShutdown({
    ptyRef: terminal('a', 11, ending.isGone === true, note),
    exitSequence: ending.steps,
    consoleCloseIsGraceful: ending.closeIsGraceful,
    emitter,
    sessionId: 'session',
    clearPty: () => { note('clear'); },
    killPty: safeKillPty,
  }).then(() => { note('ended'); });
  await pass(4000);
  return { done, listeners: emitter.listenerCount('exit') };
});

interface Row { id: string; pid?: number | null; noTerminal?: boolean; startedAgo?: number; altScreenAgo?: number; closeIsGraceful?: boolean; isGone?: boolean; steps?: ExitSequenceStep[]; listeners?: number }

const NOW = Date.parse('2026-08-01T10:00:00.000Z');

/** `parked` are terminals that an earlier end left with their grace. */
const killAll = (rows: Row[], parked: Row[], allowGrace: boolean): Promise<unknown> => onTimers(async (pass) => {
  mock.timers.setTime(NOW);
  const done: unknown[] = [];
  const note = (what: string): void => { done.push([Date.now() - NOW, what]); };
  const listenersOf = (row: Row) => Array.from({ length: row.listeners ?? 0 }, (_, index) => ({ dispose: () => { note(`dispose ${row.id}.${index}`); } }));
  const deferredKills = new DeferredKillRegistry({ killPty: safeKillPty });
  for (const row of parked) {
    deferredKills.schedule({ sessionId: row.id, ptyRef: terminal(row.id, row.pid ?? null, row.isGone === true, note), pid: row.pid ?? null, ptyDisposables: listenersOf(row) } as never);
  }
  await pass(500);
  const sessions = new Map<string, ShutdownSession>(rows.map((row) => [row.id, {
    id: row.id,
    taskId: 'task',
    pty: row.noTerminal ? null : terminal(row.id, row.pid ?? null, row.isGone === true, note),
    status: 'running',
    startedAt: new Date(Date.now() - (row.startedAgo ?? 100_000)).toISOString(),
    exitSequence: row.steps ?? ['\u0003'],
    consoleCloseIsGraceful: row.closeIsGraceful,
    altScreenEnteredAt: row.altScreenAgo === undefined ? undefined : Date.now() - row.altScreenAgo,
    ptyDisposables: listenersOf(row) as never,
  }]));
  const report = killAllSessions({
    sessions,
    sessionQueue: { clear: () => { note('clear queue'); } } as never,
    sessionFiles: { detachPreservingFiles: (id: string) => { note(`keep files ${id}`); }, detachAndDelete: (id: string) => { note(`delete files ${id}`); } } as never,
    firstOutputTracker: { clear: () => { note('clear first output'); } } as never,
    killPty: safeKillPty,
  }, { allowGrace, deferredKills });
  note('returned');
  await pass(3000);
  return { report, done: done.filter(([, what]) => !(what as string).startsWith('clear ')) , rows: sessions.size };
});

const PAUSED: ExitSequenceStep[] = ['\u001b', { delayMs: 120 }, '\u0003', '/exit\r', { delayMs: 30 }, { delayMs: 10 }, 'x', { delayMs: 5 }];

export default {
  'exit-drain': {
    call: exitDrain,
    inputs: [
      [[[], 0, 0], {}], [[[0], 0, 0], {}], [[[0], 1, 0], {}], [[[], 3, 0], {}], [[[11, 22], 2, 0], { 11: 0, 22: 0 }], [[[11, 22, 11], 2, 0], { 11: 0, 22: 90 }], [[[11, 22], 2, 0], { 11: 0 }],
      [[[11, 22, 33], 3, 0], { 22: 0 }], [[[11], 0, 0], { 11: 25 }], [[[11], 3, 0], { 11: 100 }], [[[11], 1, 1], { 11: 1500 }], [[[11], 1, 2], {}], [[[11], 1, 0], { 11: 1400 }], [[[11], 1, 0], { 11: 1390 }],
      [[[11], 1, 0], { 11: 1500 }], [[[11], 2, 0], { 11: 1200 }],
    ] as Array<[[number[], number, number], Record<string, number>]>,
  },
  'before-quit': {
    call: beforeQuit,
    inputs: [
      [{}, ['quit', 'drained', 'quit', 'quit']], [{}, ['quit', 'quit', 'quit', 'drained', 'quit']], [{ pids: [], killedCount: 0 }, ['quit', 'quit']], [{ pids: [], killedCount: 1 }, ['quit', 'drained', 'quit']],
      [{ killedCount: 0 }, ['quit', 'drained', 'quit']], [{ osShutdown: true }, ['quit', 'quit']], [{ osShutdown: true, cleanedUpEarlier: true }, ['quit', 'quit']],
      [{ cleanedUpEarlier: true }, ['quit', 'drained', 'quit']], [{ cleanedUpEarlier: true, pids: [], killedCount: 0 }, ['quit']],
    ] as Array<[QuitSettings, string[]]>,
  },
  'signal-exit-win32': { platform: 'win32', ...signalCases },
  'signal-exit-linux': { platform: 'linux', ...signalCases },
  'graceful-end': {
    call: gracefulEnd,
    inputs: ([
      { steps: ['\u0003', '/exit\r'], exitsAt: [300] }, { steps: ['\u0003', '/exit\r'], exitsAt: [1700] }, { steps: ['\u0003'], exitsAt: [] }, { steps: ['\u0003'], isGone: true }, { steps: PAUSED, exitsAt: [130] },
      { steps: PAUSED }, { steps: [] }, { steps: [{ delayMs: 5 }], exitsAt: [1500] }, { steps: ['\u0003'], exitsAt: [1501] }, { steps: ['\u0003'], closeIsGraceful: true, exitsAt: [400] },
      { steps: ['\u0003'], closeIsGraceful: true, isGone: true }, { steps: ['\u0003'], closeIsGraceful: true },
    ] as Ending[]).map((ending): [Ending] => [ending]),
  },
  'kill-all-sessions': {
    timeZone: 'UTC',
    call: killAll,
    inputs: ([
      [[], []],
      [[{ id: 'a', pid: 11, listeners: 2 }, { id: 'none', noTerminal: true, listeners: 1 }, { id: 'zero', pid: 0 }, { id: 'gone', pid: 12, isGone: true }], []],
      [[{ id: 'host', listeners: 1, startedAgo: 0 }, { id: 'a', pid: 11, startedAgo: 1000, steps: PAUSED, listeners: 1 }], []],
      [[{ id: 'young', pid: 11, startedAgo: 59_999 }, { id: 'old', pid: 12, startedAgo: 60_000 }, { id: 'drew', pid: 13, startedAgo: 0, altScreenAgo: 12_000 }, { id: 'draws', pid: 14, altScreenAgo: 11_999 }], []],
      [[{ id: 'closes', pid: 11, startedAgo: 0, closeIsGraceful: true, listeners: 1 }, { id: 'zero', pid: 0, startedAgo: 0 }], []],
      [[{ id: 'a', pid: 11, startedAgo: 0 }], [{ id: 'p', pid: 21, listeners: 2 }, { id: 'q', pid: 0 }]],
      [[], [{ id: 'p', pid: 21, isGone: true, listeners: 1 }]],
      [[{ id: 'gone', pid: 11, isGone: true, listeners: 1 }, { id: 'gone-too', pid: 12, startedAgo: 0, isGone: true }, { id: 'lives', pid: 13, listeners: 1 }, { id: 'young', pid: 14, startedAgo: 0 }], [{ id: 'p', pid: 21, isGone: true }, { id: 'q', pid: 22 }]],
    ] as Array<[Row[], Row[]]>).flatMap(([rows, parked]): Array<[Row[], Row[], boolean]> => [[rows, parked, true], [rows, parked, false]]),
  },
};
