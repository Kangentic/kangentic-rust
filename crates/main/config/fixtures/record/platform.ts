// The App Nap activity, Stay awake and the quiet minimize, over stand-ins for the system's calls, the timers and the
// session manager. Each list of steps records, per step, everything that happened.
import { EventEmitter } from 'node:events';
import * as activityModule from '../../../../../src/main/platform/app-nap-activity';
import { AppNapHolder, APP_NAP_TAIL_MS, attachToSessionManager } from '../../../../../src/main/platform/app-nap-holder';
import * as napMain from '../../../../../src/main/platform/app-nap-main';
import { showMinimizedInactive } from '../../../../../src/main/platform/show-minimized-inactive';
import * as blockerModule from '../../../../../src/main/platform/stay-awake-blocker';
import { applyStayAwakeSetting, setStayAwakeHolder, startStayAwakeOnce, stayAwakeReporter } from '../../../../../src/main/platform/stay-awake-main';
import { runStateTags, setAppNapActivitySource } from '../../../../../src/main/analytics/run-state-tags';

type Json = unknown;
type Step = [string, ...Json[]];
type Events = Json[];

/** What each step did, step by step. */
async function record(steps: Step[], events: Events, work: Record<string, (...values: never[]) => Json>): Promise<Json> {
  const recorded: Json[] = [];
  for (const [name, ...values] of steps) {
    const answer = await work[name](...values as never[]);
    for (let round = 0; round < 3; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
    recorded.push([answer ?? null, events.splice(0)]);
  }
  return recorded;
}

const reporterInto = (events: Events) => ({
  report: (error: Error, { tags }: { tags: { stage: string } }) => { events.push(['report', error.name, tags.stage]); return true; },
});

/** libobjc, by the prototypes the original binds. `broken` names the calls that fail. */
function objcOver(events: Events, broken: Set<string>) {
  const { OBJC_PROTOTYPES: prototypes } = activityModule;
  let lastText = '';
  const calls: Record<string, (...values: Json[]) => Json> = {
    [prototypes.getClass]: (name) => `class ${name}`,
    [prototypes.registerSelector]: (name) => name,
    [prototypes.poolPush]: () => 'pool',
    [prototypes.poolPop]: () => undefined,
    [prototypes.sendObject]: (receiver) => receiver,
    [prototypes.sendString]: (_receiver, _selector, text) => { lastText = String(text); return 'reason'; },
    [prototypes.sendBegin]: (_receiver, _selector, options) => {
      events.push(['begin', options, lastText]);
      return broken.has('begin') ? null : 'token';
    },
    [prototypes.sendVoid]: (_receiver, selector) => {
      if (selector !== 'endActivity:') return;
      events.push(['end']);
      if (broken.has('end')) throw new Error('end failed');
    },
  };
  return { load: () => ({ func: (definition: string) => calls[definition] }) };
}

/** Each step is `begin`, `end`, `check`, or `broken` with the calls that fail from then on. */
async function appNapActivity(platform: NodeJS.Platform, steps: Step[]): Promise<Json> {
  const events: Events = [];
  let broken = new Set<string>();
  const live = { has: (name: string) => broken.has(name) } as Set<string>;
  const activity = activityModule.createAppNapActivity({
    platform,
    loadKoffi: async () => objcOver(events, live) as never,
    reporter: reporterInto(events) as never,
    onStateChange: (state) => events.push(['state', state]),
  });
  await activity.prepare();
  const start = events.splice(0);
  return [start, await record(steps, events, {
    broken: (...names: string[]) => { broken = new Set(names); },
    begin: () => { activity.begin(); return activity.state(); },
    end: () => { activity.end(); return activity.state(); },
    check: () => activity.selfCheck(),
  })];
}

/** Timers that run when `wait` lets their time pass. */
function heldTimers() {
  let now = 0;
  let last = 0;
  let timers: { id: number; at: number; work: () => void }[] = [];
  const { setTimeout, clearTimeout } = globalThis;
  Object.assign(globalThis, {
    setTimeout: (work: () => void, delay: number) => { timers.push({ id: ++last, at: now + delay, work }); return last; },
    clearTimeout: (id: number) => { timers = timers.filter((timer) => timer.id !== id); },
  });
  return {
    wait(time: number) {
      now += time;
      const due = timers.filter((timer) => timer.at <= now);
      timers = timers.filter((timer) => timer.at > now);
      for (const timer of due) timer.work();
    },
    restore: () => Object.assign(globalThis, { setTimeout, clearTimeout }),
  };
}

/** `emit` is an event of the session manager, and `follower` says whether the other process can be told. */
async function appNapHolder(steps: Step[]): Promise<Json> {
  const events: Events = [];
  const timers = heldTimers();
  try {
    let isFollowing = true;
    Object.assign(napMain.appNapReporter, reporterInto(events));
    const activity = napMain.mirrorAppNapHold({ begin: () => events.push(['begin']), end: () => events.push(['end']) }, (held) => {
      if (!isFollowing) throw new TypeError('gone');
      events.push(['told', held]);
    });
    const holder = new AppNapHolder({ activity, reporter: reporterInto(events) as never });
    const sessions = new EventEmitter();
    const detach = attachToSessionManager(holder, sessions);
    return await record(steps, events, {
      emit: (name: string, ...values: Json[]) => { sessions.emit(name, ...values); },
      follower: (can: boolean) => { isFollowing = can; },
      wait: (time: number) => timers.wait(time),
      detach,
      dispose: () => holder.dispose(),
    });
  } finally {
    timers.restore();
  }
}

type Answer = activityModule.AppNapCheckResult | null | 'fails' | 'absent';

async function appNapSelfChecks(main: activityModule.AppNapCheckResult, ptyHost: Answer, retrievalWorker: Answer): Promise<Json> {
  const events: Events = [];
  Object.assign(napMain.appNapReporter, reporterInto(events));
  const requester = (name: string, answer: Answer) => (answer === 'absent' ? null : async (timeout: number) => {
    events.push(['ask', name, timeout]);
    if (answer === 'fails') throw new RangeError('no answer');
    return answer;
  });
  napMain.setPtyHostAppNapCheckRequester(requester('pty host', ptyHost) as never);
  await napMain.runAppNapSelfChecks({ selfCheck: async () => main }, (line) => events.push(['log', line]), requester('retrieval worker', retrievalWorker));
  return events;
}

/** kernel32, by the prototypes the original binds, and Electron's blocker behind it. */
async function powerRequests(steps: Step[]): Promise<Json> {
  const events: Events = [];
  let broken = new Set<string>();
  const { KERNEL32_PROTOTYPES: prototypes } = blockerModule;
  const answer = (name: string, ...values: Json[]) => { events.push([name, ...values]); return broken.has(name) ? 0 : 1; };
  const calls: Record<string, (...values: never[]) => Json> = {
    [prototypes.createRequest]: (context: { Reason: { SimpleReasonString: Buffer } }) =>
      (answer('create', context.Reason.SimpleReasonString.toString('utf16le').replace('\0', '')) ? 'request' : null),
    [prototypes.setRequest]: () => answer('set'),
    [prototypes.clearRequest]: () => answer('clear'),
    [prototypes.closeHandle]: () => answer('close'),
  };
  let lastId = 0;
  const blocker = blockerModule.createStayAwakeBlocker({
    platform: 'win32',
    powerSaveBlocker: { start: () => { events.push(['fallback started']); return ++lastId; }, stop: () => { events.push(['fallback stopped']); } },
    reporter: reporterInto(events) as never,
    loadKoffi: async () => ({ load: () => ({ func: (definition: string) => calls[definition] }), struct: () => null, union: () => null }) as never,
  });
  return record(steps, events, {
    broken: (...names: string[]) => { broken = new Set(names); },
    hold: async () => {
      blocker.hold();
      for (let round = 0; round < 3; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
      return blocker.state();
    },
    release: () => { blocker.release(); return blocker.state(); },
  });
}

/** `list` is what the session manager answers from then on. `start` opens the window again. */
async function stayAwake(enabled: boolean, sessions: Json[], steps: Step[]): Promise<Json> {
  const events: Events = [];
  Object.assign(stayAwakeReporter, reporterInto(events));
  const { log } = console;
  console.log = (line: string) => { events.push(['log', line]); };
  try {
    let list = sessions;
    const manager = Object.assign(new EventEmitter(), { listSessions: () => { events.push(['listed']); return list; } });
    setStayAwakeHolder(null);
    const start = () => startStayAwakeOnce({
      sessionManager: manager as never,
      isEnabled: () => enabled,
      createBlocker: () => { events.push(['built']); return { hold: () => events.push(['hold']), release: () => events.push(['release']), state: () => 'none' } as never; },
    });
    applyStayAwakeSetting(!enabled);
    const holder = start();
    const begun = events.splice(0);
    return [begun, await record(steps, events, {
      list: (next: Json[]) => { list = next; },
      emit: (name: string, ...values: Json[]) => { manager.emit(name, ...values); return holder.isHeld(); },
      setting: (on: boolean) => { applyStayAwakeSetting(on); return holder.isHeld(); },
      start: () => start() === holder,
    })];
  } finally {
    console.log = log;
  }
}

/** Only the plain minimize. The recorder refuses native code, so the original's own test covers Windows. */
async function minimized(isDestroyed: boolean): Promise<Json> {
  const events: Events = [];
  await showMinimizedInactive({ isDestroyed: () => isDestroyed, minimize: () => events.push('minimize') } as never);
  return events;
}

const RUNNING = { pid: 1, shell: 'sh', cwd: '/w', startedAt: '2026-12-23T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, taskId: 't', projectId: 'p' };
const session = (id: string, status: string, more: object = {}) => ({ id, status, ...RUNNING, ...more });
const shellPane = { transient: true, shellFor: { kind: 'task', taskId: 't' } };
const changed = (id: string, status: string, more: object = {}): Step => ['emit', 'session-changed', id, session(id, status, more)];
const active = (id: string, activity: string): Step => ['emit', 'activity', id, activity];
const activities = ['thinking', 'idle', 'permission'];

const passed = { outcome: 'passed', errorName: null };
const failed = { outcome: 'failed', errorName: 'TypeError' };
const unsupported = { outcome: 'unsupported', errorName: null };
const answers: Answer[] = [passed, failed, unsupported, { outcome: 'failed', errorName: null }, null, 'fails', 'absent'] as Answer[];

export default {
  'app-nap-states': {
    call: (value: Json) => activityModule.isProcessAppNapState(value),
    inputs: ['held', 'none', 'unsupported', 'failed', 'unreported', 'Held', '', 'other', null, 1, true].map((value) => [value]),
  },
  'app-nap-activity': {
    call: appNapActivity,
    inputs: [
      ['darwin', [['begin'], ['begin'], ['check'], ['end'], ['end'], ['check'], ['begin'], ['end']]],
      ['darwin', [['broken', 'begin'], ['begin'], ['broken'], ['begin'], ['end'], ['check']]],
      ['darwin', [['begin'], ['broken', 'end'], ['end'], ['broken'], ['begin'], ['check']]],
      ['darwin', [['begin'], ['broken', 'begin'], ['check'], ['broken'], ['check'], ['end'], ['begin']]],
      ['darwin', [['broken', 'end'], ['check'], ['begin']]],
      ['linux', [['begin'], ['check'], ['end']]],
      ['win32', [['begin'], ['check'], ['end']]],
    ],
  },
  'app-nap-holder': {
    call: appNapHolder,
    inputs: [
      ...activities.map((activity) => [[active('a', activity), ['wait', APP_NAP_TAIL_MS]]]),
      [[active('a', 'idle'), active('a', 'thinking'), active('a', 'thinking'), active('a', 'idle'), ['wait', APP_NAP_TAIL_MS - 1], ['wait', 1], ['wait', APP_NAP_TAIL_MS]]],
      [[active('a', 'thinking'), active('b', 'thinking'), active('a', 'idle'), ['wait', APP_NAP_TAIL_MS], active('b', 'idle'), ['wait', APP_NAP_TAIL_MS]]],
      // A turn inside the tail calls the end off, and the next tail is a whole one.
      [[active('a', 'thinking'), active('a', 'idle'), ['wait', 100_000], active('b', 'thinking'), ['wait', APP_NAP_TAIL_MS], active('b', 'idle'), ['wait', 100_000], active('c', 'idle'), ['wait', 19_999], ['wait', 1]]],
      [[active('a', 'thinking'), ['emit', 'exit', 'a', 0], ['wait', APP_NAP_TAIL_MS], active('a', 'thinking'), ['emit', 'session-removed', 'a'], ['wait', APP_NAP_TAIL_MS], ['emit', 'exit', 'gone', 0]]],
      [[['follower', false], active('a', 'thinking'), active('a', 'idle'), ['wait', APP_NAP_TAIL_MS], ['follower', true], active('a', 'thinking')]],
      [[active('a', 'thinking'), active('a', 'idle'), ['dispose'], ['wait', APP_NAP_TAIL_MS], active('a', 'thinking')]],
      [[active('a', 'thinking'), ['detach'], active('a', 'idle'), ['emit', 'exit', 'a', 0], ['emit', 'session-removed', 'a'], ['wait', APP_NAP_TAIL_MS]]],
    ],
  },
  'app-nap-self-checks': {
    call: appNapSelfChecks,
    inputs: [...[passed, { ...failed, errorName: 'Error' }, unsupported].map((main) => [main, passed, passed]), ...answers.flatMap((answer) => [[passed, answer, passed], [passed, passed, answer]])],
  },
  // Alone, because a failure of one process marks every later report.
  'app-nap-process-failure': {
    call: async (ptyHost: Answer, retrievalWorker: Answer) => {
      setAppNapActivitySource(null);
      setAppNapActivitySource(() => 'held');
      const before = runStateTags(0).app_nap_activity;
      await appNapSelfChecks(failed as never, ptyHost, retrievalWorker);
      return [before, runStateTags(0).app_nap_activity];
    },
    inputs: [[unsupported, null], ['absent', passed], [passed, 'fails']],
  },
  'stay-awake-power-requests': {
    call: powerRequests,
    inputs: [
      [[['release'], ['hold'], ['hold'], ['release'], ['release'], ['hold'], ['release']]],
      [[['broken', 'create'], ['hold'], ['broken'], ['hold'], ['release'], ['release'], ['hold']]],
      [[['broken', 'set'], ['hold'], ['release']]],
      [[['broken', 'set', 'close'], ['hold'], ['release']]],
      [[['hold'], ['broken', 'clear'], ['release'], ['hold'], ['release']]],
      [[['hold'], ['broken', 'clear', 'close'], ['release'], ['broken'], ['hold']]],
      [[['hold'], ['release'], ['broken', 'set'], ['hold'], ['release']]],
    ],
  },
  'stay-awake-holder': {
    call: stayAwake,
    inputs: [
      [true, [], [...['queued', 'running', 'running', 'suspended', 'running', 'exited'].map((status) => changed('a', status)), changed('b', 'exited')]],
      [true, [], [changed('a', 'running'), changed('b', 'running'), changed('a', 'suspended'), changed('b', 'suspended')]],
      [true, [session('a', 'running'), session('b', 'exited')], [['start'], changed('a', 'exited'), ['start']]],
      [false, [session('a', 'running')], [['setting', true], ['setting', true], ['setting', false], changed('b', 'running'), ['setting', true]]],
      // A late exit of a terminal that was replaced leaves the hold, because the list still has the new one.
      [true, [], [['list', [session('a', 'running')]], changed('a', 'running'), ['emit', 'exit', 'a', 0], ['list', []], ['emit', 'session-removed', 'a']]],
      [true, [session('a', 'running')], [['list', []], ['emit', 'pty-host-lost'], ['list', [session('b', 'running')]], ['emit', 'pty-host-restarted'], ['emit', 'activity', 'b', 'idle']]],
      [true, [session('a', 'running', shellPane)], [changed('a', 'running', shellPane), ['emit', 'exit', 'a', 0], changed('c', 'running', { transient: true })]],
    ],
  },
  'show-minimized-elsewhere': { platform: 'linux', call: minimized, inputs: [[false], [true]] },
};
