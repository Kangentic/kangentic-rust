/** Scenarios for the sessions. */
import type { Data, Part, Scenario, Step } from './stage';
import { opened } from './projects';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { cancelSync, useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { peekReasonStart } from '../../../../../../src/renderer/utils/activity-reason-start';

export const sessionStores: Record<string, Part> = {
  sessions: {
    store: useSessionStore,
    rows: { sessions: 'id' },
    ordered: ['_sessionByTaskId'],
    actions: {
      cancelSync,
      batchUsage: ((entries: [string, never][]) => { useSessionStore.getState().batchUpdateUsage(new Map(entries)); }) as never,
      reasonStart: peekReasonStart as never,
    },
    reset: cancelSync,
  },
  board: { store: useBoardStore },
};

const session = (id: string, taskId: string, more: Data = {}): Data => ({
  id, taskId, projectId: 'alpha', pid: 1, status: 'running', shell: 'pwsh', cwd: 'C:\\work\\alpha', startedAt: '2026-05-01T07:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, ...more,
});
/** `resetsAt` 0 is a reset nobody knows, so the clock of the scenario does not matter. */
const limit = (id: string, usedPercentage: number): Data => ({ id, label: id, iconKind: 'session', usedPercentage, resetsAt: 0 });
const usage = (usedPercentage: number, ...rateLimits: Data[]): Data => ({
  contextWindow: { usedPercentage, usedTokens: 1, cacheTokens: 0, totalInputTokens: 1, totalOutputTokens: 1, contextWindowSize: 200 },
  cost: { totalCostUsd: 0, totalDurationMs: 0 }, model: { id: 'opus', displayName: 'Opus' }, ...(rateLimits.length > 0 ? { rateLimits } : {}),
});
const event = (ts: number): Data => ({ ts, type: 'tool_start', tool: 'Bash' });
const tool = (currentTool: string): Data => ({ kind: 'tool', pendingCount: 1, currentTool });
const trail = (text: string): Data[] => [{ uuid: text, ts: 1, text }];

const act = (action: string, ...given: unknown[]): Step => ({ do: `sessions.${action}`, with: given });
const answer = (method: string, value?: unknown, nth?: number): Step => ({ answer: `sessions.${method}`, value, nth });
const fail = (method: string, message = 'Error: busy'): Step => ({ fail: `sessions.${method}`, message });
const put = (...sessions: Data[]): Step[] => sessions.map((row) => act('upsertSession', row));

/** The calls of one sync besides the list, with what each answers when nothing is said. */
const caches = { getUsage: {}, getActivity: {}, getActivityReasons: {}, getEventsCache: {}, getFirstOutput: {}, getSpawnProgress: {}, getMessageTrails: {} };
type Cached = Partial<Record<keyof typeof caches, unknown>>;
const cacheAnswer = (method: string, value: unknown, nth?: number): Step => ({ answer: method === 'getSpawnProgress' ? 'tasks.getSpawnProgress' : `sessions.${method}`, value, nth });
const cached = (values: Cached = {}): Step[] => Object.entries({ ...caches, ...values }).map(([method, value]) => cacheAnswer(method, value));
const synced = (list: unknown[], values: Cached = {}): Step[] => [act('syncSessions'), answer('list', list), ...cached(values)];

/** Something of everything the state holds for a session. */
const filled = (id: string): Step[] => [
  act('updateUsage', id, usage(10)), act('updateActivity', id, 'thinking', tool('Read')), act('updateMessageTrail', id, trail('kept')), act('addEvent', id, event(1)), act('markFirstOutput', id),
];

const sync: Scenario[] = [
  {
    about: 'the first list arrives with everything known of it',
    before: opened(),
    steps: [
      ...synced([session('s1', 't1'), session('s2', 't2', { status: 'suspended', projectId: 'beta' }), session('s3', 't1', { status: 'exited' })], {
        getUsage: { s1: usage(10, limit('5h', 40)), s2: usage(20, limit('5h', 30), limit('7d', 5)) }, getActivity: { s1: 'thinking' }, getActivityReasons: { s1: tool('Read') }, getEventsCache: { s1: [event(1), event(2)] },
        getFirstOutput: { s1: true }, getSpawnProgress: { t1: 'Starting agent...', t3: 'Fetching latest...' }, getMessageTrails: { s1: trail('one') },
      }),
      act('reasonStart', 's1', tool('Read')), act('getRunningCount'), act('getQueuedCount'),
    ],
  },
  {
    about: 'the main process decides which sessions are left',
    before: [...opened(), ...put(session('s1', 't1'), session('s2', 't2', { projectId: 'beta' }), session('s3', 't3')), ...filled('s1'), ...filled('s2'), ...filled('s3'), act('setActiveSession', 's3'),
      act('setSpawnProgress', 't1', 'Late'), act('setSpawnProgress', 't4', 'Newer'), act('setSpawnProgress', 't5', 'Stranded'), ...['t1', 't4', 't5'].map((id) => act('setPendingCommandLabel', id, '/go'))],
    steps: [
      ...synced([session('s1', 't1', { status: 'queued' }), session('s2', 't2', { projectId: 'beta' }), session('s3', 't3', { status: 'exited' })], {
        getUsage: { s1: usage(99) }, getActivity: { s1: 'idle', s9: 'idle' }, getActivityReasons: { s1: { kind: 'idle', since: 5 } }, getFirstOutput: { s2: false }, getSpawnProgress: { t1: 'Old', t4: 'Old' }, getMessageTrails: { s1: trail('older') },
      }),
      ...synced([session('s1', 't1')]),
    ],
  },
  {
    about: 'a call that fails leaves what the state holds',
    before: [...put(session('s1', 't1')), ...filled('s1'), act('setSpawnProgress', 't1', 'Late'), act('setSpawnProgress', 't2', 'Starting')],
    steps: [
      act('syncSessions'), ...Object.keys(caches).map((method): Step => ({ fail: method === 'getSpawnProgress' ? 'tasks.getSpawnProgress' : `sessions.${method}` })), answer('list', [session('s1', 't1')]),
      act('syncSessions'), ...cached(), fail('list'), act('syncSessions'), { fail: 'sessions.list' }, ...cached(),
    ],
  },
  {
    about: 'an empty list takes the rows of before off',
    before: [...put(session('s1', 't1'), session('s2', 't2', { status: 'suspended' }))],
    steps: synced([]),
  },
  {
    about: 'a newer sync, or a cancel, ends the one before it',
    before: opened(),
    steps: [
      act('syncSessions'), act('syncSessions'), answer('list', [session('new', 't1')], 1), ...Object.entries(caches).map(([method, value]) => cacheAnswer(method, value, 1)), answer('list', [session('old', 't1')]), ...cached(),
      act('syncSessions'), act('cancelSync'), answer('list', []), ...cached(), act('cancelSync'),
    ],
  },
  {
    about: 'sessions change, come and go while the main process is asked',
    before: [...put(session('s1', 't1'), session('s2', 't2'), session('s3', 't3')), ...filled('s1'), ...filled('s2')],
    steps: [
      act('syncSessions'), act('removeSession', 's1'), act('updateSessionStatus', 's2', { status: 'exited', exitCode: 3 }), ...put(session('s4', 't4')), ...filled('s4'), ...put(session('s5', 't5')),
      answer('list', [session('s1', 't1'), session('s2', 't2'), session('s3', 't3'), session('s5', 't5', { pid: 9 }), session('s6', 't6')]),
      ...cached({ getUsage: { s1: usage(1), s2: usage(2) }, getActivity: { s1: 'thinking', s2: 'idle' }, getEventsCache: { s1: [event(1)] }, getFirstOutput: { s1: true }, getMessageTrails: { s1: trail('gone') } }),
    ],
  },
  {
    about: 'the Command Terminals of a list take their slots again',
    before: opened(),
    steps: synced([session('c1', 'c1', { transient: true, commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main' }), session('s1', 't1')]),
  },
];

const actions: Scenario[] = [
  {
    about: 'sessions start, stop and go on',
    before: [...opened(), ...put(session('s1', 't1'), session('s2', 't2'), session('s3', 't1', { status: 'exited' }))],
    steps: [
      act('spawnSession', { taskId: 't1', projectId: 'alpha', command: 'agent', cwd: 'C:\\work\\alpha' }), answer('spawn', session('s4', 't1')), act('spawnSession', { taskId: 't1', projectId: 'alpha', command: 'agent', cwd: '/' }), fail('spawn'),
      act('killSession', 's4'), answer('kill'), act('killSession', 'gone'), answer('kill'), act('killSession', 's2'), fail('kill'),
      act('resumeSession', 't1'), answer('resume', null), act('resumeSession', 't1', 'Go on', 'beta'), answer('resume', session('s5', 't1')), act('resumeSession', 't1'), fail('resume'),
      act('resetSession', 't2'), answer('reset'), act('resetSession', 't1', 'beta'), fail('reset'),
      act('resumeOnOpen', 't1'), answer('resumeOnOpen'), act('resumeOnOpen', 't1', 'beta'), fail('resumeOnOpen'),
    ],
  },
  {
    about: 'a pause shows at once',
    before: [...opened(), ...put(session('s1', 't1'), session('s2', 't2', { status: 'suspended', suspendedBy: 'system' }), session('s3', 't3', { status: 'suspended' }))],
    steps: [
      act('suspendSession', 't1'), answer('suspend'), act('suspendSession', 't2', 'beta'), answer('suspend'), act('suspendSession', 't3'), answer('suspend'),
      act('upsertSession', session('s1', 't1')), act('suspendSession', 't1'), fail('suspend', 'Error: refused'), answer('reconcile', session('s1', 't1')), act('suspendSession', 't1', 'beta'), fail('suspend', 'Error: refused'), { fail: 'sessions.reconcile' },
    ],
  },
  {
    about: 'the session that runs for a task is asked for',
    before: [...put(session('s1', 't1'), session('s2', 't2')), act('setSpawnProgress', 't1', 'One'), act('setSpawnProgress', 't2', 'Two')],
    steps: [
      act('reconcileSession', 't1'), answer('reconcile', null), act('reconcileSession', 't1'), answer('reconcile', session('s1', 't1', { pid: 2 })), act('setSpawnProgress', 't1', 'Again'), act('reconcileSession', 't1', 'beta'), answer('reconcile', session('s9', 't1')), act('reconcileSession', 't2'), fail('reconcile'),
    ],
  },
  {
    about: 'the main process pushes a session',
    before: [act('setSpawnProgress', 't1', 'One'), act('setSpawnProgress', 't2', 'Two')],
    steps: [
      ...put(session('s1', 't1', { status: 'suspended' }), session('s1', 't1'), session('s2', 't2', { status: 'queued' }), session('s3', 't1'), session('s2', 't2', { status: 'exited' })), act('getRunningCount'), act('getQueuedCount'),
      act('updateSessionStatus', 's3', { status: 'exited', exitCode: 1 }), act('updateSessionStatus', 'gone', { status: 'exited' }), act('setActiveSession', 's3'), ...filled('s3'), act('removeSession', 's3'), act('removeSession', 's3'), act('reasonStart', 's3', tool('Read')), act('updateActivity', 's8', 'idle'), act('removeSession', 's8'),
    ],
  },
  {
    about: 'usage, activity and events add up',
    steps: [
      act('updateUsage', 's1', usage(1)), act('updateUsage', 's1', usage(2, limit('5h', 40))), { wait: 1000 }, act('updateUsage', 's2', usage(3, limit('5h', 30))), act('updateUsage', 's2', usage(3, limit('5h', 41), limit('7d', 1))),
      act('batchUsage', [['s1', usage(4, limit('5h', 60))], ['s3', usage(5, limit('5h', 50))], ['s2', usage(6)]]), act('batchUsage', [['s1', usage(4)]]), act('batchUsage', []),
      act('updateActivity', 's1', 'thinking'), act('updateActivity', 's1', 'thinking', tool('Read')), { wait: 1000 }, act('updateActivity', 's1', 'thinking', tool('Read')), act('reasonStart', 's1', tool('Read')), act('updateActivity', 's1', 'idle', { kind: 'idle', since: 7 }), act('updateActivity', 's1', 'permission'),
      act('addEvent', 's1', event(1)), act('batchAddEvents', [{ sessionId: 's1', event: event(2) }, { sessionId: 's2', event: event(3) }, { sessionId: 's1', event: event(4) }]), act('batchAddEvents', []), act('clearEvents', 's1'), act('clearEvents', 'gone'),
      act('markFirstOutput', 's1'), act('markFirstOutput', 's1'), act('updateMessageTrail', 's1', trail('one')), act('updateMessageTrail', 's1', []),
      act('setSpawnProgress', 't1', 'One'), act('setSpawnProgress', 't1', null), act('setSpawnProgress', 't1', null), act('setPendingCommandLabel', 't1', '/go'), act('clearPendingCommandLabel', 't1'),
      act('setQueueSnapshot', { columns: [], global: [] }), act('syncQueueSnapshot'), answer('getQueueSnapshot', { columns: [], global: [] }), act('syncQueueSnapshot'), fail('getQueueSnapshot'),
    ],
  },
  {
    about: 'only the newest events are kept',
    before: [act('batchAddEvents', Array.from({ length: 499 }, (_, index) => ({ sessionId: 's1', event: { ts: index, type: 'idle' } })))],
    steps: [act('batchAddEvents', [500, 501, 502].map((ts) => ({ sessionId: 's1', event: event(ts) }))), act('addEvent', 's1', event(503))],
  },
  {
    about: 'the person chooses a session in the bottom panel',
    settings: { lastActiveTaskByProject: { beta: 't9' } },
    before: [...opened(), ...put(session('s1', 't1'), session('s2', 't2', { projectId: 'beta' }), session('s3', 't3', { transient: true }))],
    steps: [act('selectActiveSession', 's1'), act('selectActiveSession', 's1'), act('selectActiveSession', 's2'), act('selectActiveSession', 's3'), act('selectActiveSession', '__all__'), act('selectActiveSession', 'gone'), act('selectActiveSession', null)],
  },
  { about: 'a session is chosen with no project open', before: put(session('s1', 't1')), steps: [act('selectActiveSession', 's1')] },
  {
    about: 'a window opens on a task',
    before: [...opened(), { do: 'updater.openPage' }],
    steps: [
      act('setDetailTaskId', 't1'), { do: 'updater.openPage' }, act('setDetailTaskId', 't2', { initialEdit: true }), act('setDetailTaskId', 't3', { artifactsView: true }), act('takeArtifactsViewRequest', 't1'), act('takeArtifactsViewRequest', 't3'), { do: 'updater.openPage' }, act('setDetailTaskId', null, { initialEdit: true, artifactsView: true }),
      act('requestTaskEdit', 't4'), act('claimDialogSession', 's1'), act('claimDialogSession', 's2'), act('claimDialogSession', 's1'), act('releaseDialogSession', 's1'), act('releaseDialogSession', 's1'),
    ],
  },
  {
    about: 'a conversation opens, again and on a tab',
    steps: [
      act('setConversationSessionId', null, { swimlaneId: 'lane' }), act('setConversationSessionId', 's1', { swimlaneId: 'lane' }), act('setConversationSessionId', 's1'), act('setConversationSessionId', 's2'), act('setConversationSessionId', null), act('setConversationSessionId', 's2'),
      act('setPendingTuiAnchor', { sessionId: 's1', visibleLines: ['one'], atBottom: false }), act('setPendingTuiAnchor', null),
    ],
  },
];

/** Numbers that are the same in every run. */
function dice(seed: number): (sides: number) => number {
  let state = seed;
  return (sides) => {
    state = (Math.imul(state, 1103515245) + 12345) >>> 0;
    return (state >>> 8) % sides;
  };
}

/** Pushes in any order, with syncs under way whose answers come in any order and tell of any moment. */
function anyOrder(seed: number): Scenario {
  const roll = dice(seed);
  const pick = <T,>(list: readonly T[]): T => list[roll(list.length)];
  const ids = ['s1', 's2', 's3', 's4', 's5'];
  const row = (id = pick(ids)): Data => session(id, pick(['t1', 't2', 't3']), { status: pick(['running', 'queued', 'exited', 'suspended']), projectId: pick(['alpha', 'beta']), pid: roll(9) });
  const some = (value: () => unknown): Data => Object.fromEntries(ids.filter(() => roll(2) === 0).map((id) => [id, value()]));
  const pushes: (() => Step)[] = [
    () => act('upsertSession', row()), () => act('upsertSession', row()), () => act('removeSession', pick(ids)), () => act('updateSessionStatus', pick(ids), { status: 'exited', exitCode: roll(3) }),
    () => act('updateUsage', pick(ids), usage(roll(100), limit('5h', roll(100)))), () => act('updateActivity', pick(ids), pick(['thinking', 'idle']), tool(pick(['Read', 'Bash']))), () => act('addEvent', pick(ids), event(roll(100))),
    () => act('setSpawnProgress', pick(['t1', 't2', 't3', 't4']), pick(['Starting', null])), () => act('setPendingCommandLabel', pick(['t1', 't2', 't3', 't4']), '/go'), () => act('setActiveSession', pick(ids)), () => act('markFirstOutput', pick(ids)), () => act('updateMessageTrail', pick(ids), trail(`m${roll(9)}`)),
  ];
  const answers: Record<string, () => unknown> = {
    list: () => ids.filter(() => roll(3) > 0).map((id) => row(id)), getUsage: () => some(() => usage(roll(100), limit('5h', roll(100)))), getActivity: () => some(() => pick(['thinking', 'idle'])), getActivityReasons: () => some(() => tool('Grep')),
    getEventsCache: () => some(() => [event(roll(100))]), getFirstOutput: () => some(() => true), getMessageTrails: () => some(() => trail('cached')),
    getSpawnProgress: () => Object.fromEntries(['t1', 't2', 't3', 't4'].filter(() => roll(2) === 0).map((id) => [id, 'Cached'])),
  };
  const steps: Step[] = [];
  let waiting: string[] = [];
  const settleOne = (): void => {
    const name = pick(waiting);
    waiting.splice(waiting.indexOf(name), 1);
    steps.push(cacheAnswer(name, answers[name]()));
  };
  for (let turn = 0; turn < 40; turn += 1) {
    if (waiting.length === 0 && roll(4) === 0) {
      steps.push(act('syncSessions'));
      waiting = Object.keys(answers);
    } else if (waiting.length > 0 && roll(2) === 0) settleOne();
    else steps.push(pick(pushes)());
  }
  while (waiting.length > 0) settleOne();
  return { about: `pushes and syncs in any order, ${seed}`, steps };
}

export const sessionScenarios = { 'sessions-sync': sync, sessions: actions, 'sessions-any-order': [1, 2, 3, 4, 5, 6, 7, 8].map(anyOrder) };
