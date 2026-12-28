// The flags and files of the start and the quit.
import { mock } from 'node:test';
import { BACKGROUND_LAUNCH_ARG, DEV_RESTART_BACKGROUND_LINE } from '../../../../../src/main/background-launch';
import {
  beginBoot, disposeBootSettle, isBootSettled, noteAgentStarting, noteWindowLoaded, resetBootSettleForTests, trackBootWork, whenBootSettled,
} from '../../../../../src/main/boot-settle';
import { defaultDeveloperFlag, type DeveloperFlagKey } from '../../../../../src/main/developer-flag-defaults';
import { noteQuitBy, quitByNoted, resetQuitBy } from '../../../../../src/main/quit-cause';
import { safeWriteJson } from '../../../../../src/main/safe-write';
import { decideSecondInstanceAction, shouldCreateWindowOnActivate } from '../../../../../src/main/startup-gate';
import { endPhase, finishStartupTimer, initStartupTimer, mark, phase, setStartupTimelineSink } from '../../../../../src/main/startup-timer';
import { provideElectron } from './electron';

const BOTH = [false, true];

function quitCause(steps: string[]): string[] {
  resetQuitBy();
  const seen = [quitByNoted()];
  for (const step of steps) {
    if (step === 'reset') resetQuitBy();
    else noteQuitBy(step as 'update' | 'os');
    seen.push(quitByNoted());
  }
  return seen;
}

type TimerStep = [time: number, action: string, label: string];

function startupTimer(isPackaged: boolean, steps: TimerStep[]): unknown {
  provideElectron({ app: { isPackaged } });
  const realNow = performance.now;
  const realLog = console.log;
  const logged: unknown[] = [];
  const told: unknown[] = [];
  try {
    console.log = (text: unknown) => { logged.push(text); };
    for (const [time, action, label] of steps) {
      performance.now = () => time;
      if (action === 'init') initStartupTimer(time);
      if (action === 'mark') mark(label);
      if (action === 'phase') phase(label);
      if (action === 'end') endPhase(label);
      if (action === 'listen') setStartupTimelineSink((timeline) => { told.push(timeline); });
      if (action === 'deaf') setStartupTimelineSink(null);
      if (action === 'finish') finishStartupTimer();
    }
    return { logged, told };
  } finally {
    setStartupTimelineSink(null);
    performance.now = realNow;
    console.log = realLog;
  }
}

const TIMER_STEPS: TimerStep[] = [
  [100.4, 'init', ''], [100.4, 'finish', ''], [120.9, 'mark', 'app_ready'], [130, 'phase', 'restoreShellEnv'], [140, 'phase', 'inner'],
  [150.5, 'end', 'never began'], [152.5, 'end', 'restoreShellEnv'], [152.6, 'end', 'restoreShellEnv'], [160, 'listen', ''],
  [12_345.5, 'mark', 'a label that is a good deal longer than the column it is printed in'], [12_346, 'finish', ''], [12_347, 'finish', ''],
  [12_348, 'end', 'inner'], [12_349, 'mark', 'again'], [12_350, 'deaf', ''], [12_351, 'finish', ''],
  [13_000, 'phase', 'twice'], [13_010, 'phase', 'twice'], [13_030, 'end', 'twice'], [13_040, 'finish', ''],
];

type BootStep = [action: string, time: number];

async function bootSettle(steps: BootStep[]): Promise<unknown[]> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  const work: Array<{ resolve: () => void; reject: (error: Error) => void }> = [];
  const waits: boolean[] = [];
  const seen: unknown[] = [];
  try {
    for (const [action, time] of steps) {
      if (action === 'begin') beginBoot();
      if (action === 'load') noteWindowLoaded();
      if (action === 'agent') noteAgentStarting();
      if (action === 'work') trackBootWork(new Promise<void>((resolve, reject) => { work.push({ resolve, reject }); }));
      if (action === 'done') {
        const ended = work.shift();
        if (time === 0) ended?.resolve();
        else ended?.reject(new Error('the work failed'));
      }
      if (action === 'wait') {
        const place = waits.push(false) - 1;
        void whenBootSettled().then(() => { waits[place] = true; });
      }
      if (action === 'dispose') disposeBootSettle();
      if (action === 'pass') mock.timers.tick(time);
      for (let turn = 0; turn < 5; turn += 1) await Promise.resolve();
      seen.push([isBootSettled(), [...waits]]);
    }
    return seen;
  } finally {
    resetBootSettleForTests();
    mock.timers.reset();
  }
}

const BOOTS: BootStep[][] = [
  [['wait', 0], ['load', 0], ['agent', 0], ['work', 0], ['done', 0]],
  [['begin', 0], ['wait', 0], ['pass', 3000], ['load', 0], ['pass', 14_999], ['wait', 0], ['pass', 1], ['wait', 0]],
  [['begin', 0], ['wait', 0], ['load', 0], ['work', 0], ['work', 0], ['pass', 20_000], ['done', 0], ['done', 1]],
  [['begin', 0], ['wait', 0], ['load', 0], ['work', 0], ['pass', 5000], ['done', 1], ['pass', 9999], ['pass', 1]],
  [['begin', 0], ['wait', 0], ['load', 0], ['pass', 12_000], ['agent', 0], ['pass', 9000], ['agent', 0], ['pass', 9999], ['pass', 1]],
  [['begin', 0], ['agent', 0], ['pass', 2000], ['load', 0], ['wait', 0], ['pass', 14_999], ['pass', 1]],
  [['begin', 0], ['wait', 0], ['pass', 89_999], ['pass', 1], ['load', 0], ['agent', 0], ['pass', 100_000]],
  [['begin', 0], ['load', 0], ['work', 0], ['wait', 0], ['pass', 90_000], ['done', 0], ['work', 0]],
  [['begin', 0], ['load', 0], ['wait', 0], ['pass', 10_000], ['begin', 0], ['load', 0], ['pass', 4999], ['pass', 1], ['begin', 0]],
  [['begin', 0], ['wait', 0], ['load', 0], ['dispose', 0], ['wait', 0], ['pass', 200_000]],
  [['begin', 0], ['work', 0], ['dispose', 0], ['agent', 0], ['load', 0], ['done', 0], ['wait', 0], ['pass', 200_000]],
];

export default {
  'quit-cause': {
    call: quitCause,
    inputs: [[[]], [['update']], [['os']], [['update', 'os']], [['os', 'update']], [['update', 'reset', 'os']]],
  },
  activate: {
    call: shouldCreateWindowOnActivate,
    inputs: BOTH.flatMap((shuttingDown) => BOTH.flatMap((startupComplete) => [0, 1, 3].map((openWindowCount) => [{ shuttingDown, startupComplete, openWindowCount }]))),
  },
  'second-instance': {
    call: decideSecondInstanceAction,
    inputs: BOTH.flatMap((hasLiveWindow) => BOTH.flatMap((shuttingDown) => BOTH.map((startupComplete) => [{ hasLiveWindow, shuttingDown, startupComplete }]))),
  },
  'developer-flag': {
    call: defaultDeveloperFlag,
    inputs: (['activityDebugOverlay', 'persistConsoleLogs', 'recordIpcTraffic', 'previewInspectionServer', 'previewEvalEnabled', 'stallProfiler'] as DeveloperFlagKey[])
      .flatMap((key) => BOTH.flatMap((isDevBuild) => BOTH.map((isPreview) => [key, isDevBuild, isPreview]))),
  },
  'launch-words': { call: () => [BACKGROUND_LAUNCH_ARG, DEV_RESTART_BACKGROUND_LINE], inputs: [[]] },
  'startup-timer': { call: startupTimer, inputs: [[false, TIMER_STEPS], [true, TIMER_STEPS]] },
  'boot-settle': { call: bootSettle, inputs: BOOTS.map((steps) => [steps]) },
  'safe-write-json': {
    call: (path: string, value: unknown) => safeWriteJson(path, value, 'test-state'),
    files: { '/data/state.json': '{"old":true}' },
    inputs: [
      ['/data/state.json', {}],
      ['/data/state.json', []],
      ['/data/deep/er/state.json', { name: 'Grüße 🎉', list: [1, 2.5, { a: null }], empty: {}, none: [], quote: '"\\\n\u0001' }],
      ['/data/state.json', null],
      ['/data/state.json', 'text'],
      ['/data/state.json', { b: 1, a: 2, 10: 'ten', 2: 'two', big: 1e21, small: 1e-7 }],
    ],
  },
};
