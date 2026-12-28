import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import { parsePushClearPlaintext, parsePushEnvelopePlaintext, type PushClearEntry } from '../../../../../packages/protocol/src/index';
import { PATHS } from '../../../../../src/main/config/paths';
import { mobileBridgeReporter } from '../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { sanitizeDeviceName } from '../../../../../src/main/mobile-bridge/pairing/pairing-service';
import { createExpoWakeChannel } from '../../../../../src/main/mobile-bridge/push/expo-push-client';
import { PushClearLedger, type OutstandingNotification } from '../../../../../src/main/mobile-bridge/push/push-clear-ledger';
import {
  PushNotifier,
  collectConnectedDeviceIds,
  describeThrownSend,
  redactPushTokens,
  truncateText,
  type PushNotifierOptions,
} from '../../../../../src/main/mobile-bridge/push/push-notifier';
import { PushRegistrationStore, type PushRegistration, type PushRegistrationEntry } from '../../../../../src/main/mobile-bridge/push/push-registration-store';
import { SpawnStallWatcher } from '../../../../../src/main/mobile-bridge/push/spawn-stall-watcher';
import type { WakeMessage, WakeResult } from '../../../../../src/main/mobile-bridge/push/wake-channel';
import { __resetSpawnProgressForTest, clearSpawnProgress, emitSpawnProgress } from '../../../../../src/main/transition-engine/spawn-progress';

/** A step of a state machine: its name, then its arguments. */
type Step = [string, ...unknown[]];

const START = Date.parse('2026-01-01T23:30:00.000Z');
const HOUR = 60 * 60_000;

/** Lets every promise that can go on do so. `setImmediate` stays real. */
const settle = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

/** Moves the clock in steps, because a mocked timer reads the time the whole tick ends at. */
async function wait(milliseconds: number, stepMs: number): Promise<void> {
  for (let left = milliseconds; left > 0; left -= stepMs) {
    mock.timers.tick(Math.min(left, stepMs));
    await settle();
  }
}

async function withTimers<Result>(work: () => Promise<Result>): Promise<Result> {
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: START });
  try {
    return await work();
  } finally {
    mock.timers.reset();
  }
}

/** Keeps what would be reported: the error's name, its cause's name, the tags and the fingerprint. */
function keepReports(): unknown[] {
  const reports: unknown[] = [];
  mobileBridgeReporter.report = (error, options) => {
    const { name, cause } = error as Error;
    reports.push({ name, cause: cause instanceof Error ? cause.name : null, tags: options?.tags ?? {}, fingerprint: options?.fingerprint ?? null });
    return true;
  };
  return reports;
}

// ---------------------------------------------------------------- the notifier

const TASK = { projectId: 'project-1', taskId: 'task-1', taskTitle: 'Café ☕ sync', swimlaneId: 'lane-1' };
const OTHER_TASK = { projectId: 'project-1', taskId: 'task-2', taskTitle: 'Usage page', swimlaneId: 'lane-1' };
const TERMINAL = { projectId: 'project-1', taskId: 'made-up', taskTitle: 'Audit flags', sessionKind: 'command-terminal' };
const registration = (deviceId: string, more: Record<string, unknown> = {}): Record<string, unknown> => ({
  deviceId,
  expoPushToken: `ExponentPushToken[${deviceId}]`,
  pushKeyHex: 'ab'.repeat(32),
  platform: 'android',
  registeredAt: '2026-01-01T00:00:00.000Z',
  ...more,
});
const ANDROID = registration('android-1', { acceptsClears: true });
const IOS = registration('ios-1', { platform: 'ios', acceptsClears: true });
/** A phone with keys of its own. The test opens each message with the keys of the phone it is for. */
const OTHER_PHONE = registration('other-phone', { pushKeyHex: 'cd'.repeat(32), acceptsClears: true, categories: ['input-required', 'session-failed'] });
const PENDING_PROMPT = { activity: 'permission', permissionPending: true, permissionWaitKind: null };

interface Send { at: number; message: Record<string, unknown> }

/**
 * Drives one notifier. What is sealed goes into the message as the phone reads it, so the recording shows it.
 * An answer is `ok`, `gone`, `failed`, `throws` or `later`, which the `answer` step settles.
 */
async function runNotifier(steps: Step[]): Promise<unknown> {
  return withTimers(async () => {
    const sends: Send[] = [];
    const removed: string[] = [];
    const held: string[] = [];
    const reports = keepReports();
    const sessions = new EventEmitter();
    const boardListeners = new Set<(event: never) => void>();
    let registrations: Array<Record<string, unknown>> = [ANDROID];
    let connected: string[] = [];
    let enabled = true;
    /** What is said of one session or task. Any other gets the value for all. */
    const snapshots = new Map<string, unknown>();
    const contexts = new Map<string, unknown>();
    const placements = new Map<string, unknown>();
    let snapshot: unknown = PENDING_PROMPT;
    let snapshotFollows = true;
    let context: unknown = TASK;
    let placement: unknown = { swimlaneId: 'lane-1', archived: false, lastMoveOrigin: null };
    let stepSession: unknown = false;
    let hold = false;
    let release: (() => void) | null = null;
    let hasKey = true;
    let sealFails = false;
    let answers: string[] = [];
    const waiting: Array<(answer: string) => void> = [];

    const answerWith = (answer: string): WakeResult => {
      if (answer === 'gone') return { delivered: false, reason: 'device-not-registered' };
      if (answer === 'failed') return { delivered: false, reason: 'send-failed', detail: 'Expo push API responded 500' };
      if (answer === 'throws') throw new Error('socket reset');
      return { delivered: true };
    };
    const seal = (_key: unknown, _device: unknown, plaintext: unknown): string => {
      if (sealFails) throw new Error('no random bytes');
      return JSON.stringify(plaintext);
    };
    const options = {
      sessionManager: Object.assign(sessions, { getActivityStatsSnapshot: (sessionId: string) => snapshots.get(sessionId) ?? snapshot }),
      registrationStore: {
        list: () => registrations,
        remove: (deviceId: string) => {
          removed.push(deviceId);
          registrations = registrations.filter((entry) => entry.deviceId !== deviceId);
        },
      },
      boardEvents: {
        onBoardChanged: (listener: (event: never) => void) => {
          boardListeners.add(listener);
          return () => boardListeners.delete(listener);
        },
      },
      isBridgeEnabled: () => enabled,
      getConnectedDeviceIds: () => new Set(connected),
      resolveTaskContext: (sessionId: string) => contexts.get(sessionId) ?? context,
      resolveTaskContextByTaskId: (taskId: string) => contexts.get(taskId) ?? context,
      readTaskPlacement: (_projectId: string, taskId: string) => {
        if (placement === 'throws') throw new Error('database is locked');
        return placements.get(taskId) ?? placement;
      },
      getDeviceStaticPublicKey: (deviceId: string) => (hasKey ? new Uint8Array(32).fill(deviceId === 'other-phone' ? 7 : 9) : null),
      isWorkflowStepSession: (sessionId: string) => stepSession === true || stepSession === sessionId,
      holdForDesignAgent: (sessionId: string, sendNotice: () => void) => {
        if (!hold) return false;
        held.push(sessionId);
        release = sendNotice;
        return true;
      },
      sealEnvelope: seal,
      sealClear: seal,
      wakeChannel: {
        send: async (message: WakeMessage) => {
          const { blob, ...rest } = message;
          sends.push({ at: Date.now() - START, message: { ...rest, sealed: message.dataKey === 'clear' ? parsePushClearPlaintext(JSON.parse(blob)) : parsePushEnvelopePlaintext(JSON.parse(blob)) } });
          const answer = answers.shift() ?? 'ok';
          if (answer !== 'later') return answerWith(answer);
          return answerWith(await new Promise<string>((resolve) => waiting.push(resolve)));
        },
      },
    } as unknown as PushNotifierOptions;
    const notifier = new PushNotifier(options);
    notifier.start();

    for (const [what, first, second, third] of steps) {
      if (what === 'activity') {
        if (snapshotFollows) snapshots.set(first as string, { activity: second, permissionPending: second === 'permission', permissionWaitKind: third ?? null });
        sessions.emit('activity', first, second, { kind: 'idle' });
      }
      if (what === 'snapshot') { snapshotFollows = false; snapshots.clear(); snapshot = first; }
      if (what === 'exit') sessions.emit('exit', first, second, third ?? undefined);
      if (what === 'plan-exit') sessions.emit('plan-exit', first);
      if (what === 'turn-ended') sessions.emit('turn-ended', { projectId: first, taskId: second, turnStartedAt: third === null ? null : START + (third as number) });
      if (what === 'session-changed') sessions.emit('session-changed', first, second);
      if (what === 'board') for (const listener of boardListeners) listener({ projectId: 'project-1', change: first, ids: second } as never);
      if (what === 'stalled') notifier.notifyTaskStalled(first as string);
      if (what === 'workflow-task') notifier.notifyWorkflowTask(first as never);
      if (what === 'workflow-complete') notifier.notifyWorkflowComplete(first as never);
      if (what === 'automation') notifier.notifyAutomation(first as never);
      if (what === 'registrations') registrations = first as typeof registrations;
      if (what === 'connected') connected = first as string[];
      if (what === 'enabled') enabled = first as boolean;
      if (what === 'context') context = first;
      if (what === 'context-of') contexts.set(first as string, second);
      if (what === 'placement') placement = first;
      if (what === 'placement-of') placements.set(first as string, second);
      if (what === 'step-session') stepSession = first;
      if (what === 'hold') hold = first as boolean;
      if (what === 'release') (release as unknown as () => void)();
      if (what === 'key') hasKey = first as boolean;
      if (what === 'seal-fails') sealFails = first as boolean;
      if (what === 'answers') answers = first as string[];
      if (what === 'answer') waiting.splice(first as number, 1)[0]!(second as string);
      if (what === 'dispose') notifier.dispose();
      if (what === 'wait') await wait(first as number, (second as number | undefined) ?? 500);
      await settle();
    }
    notifier.dispose();
    return { sends, removed, held, reports };
  });
}

const activity = (session: string, ...states: string[]): Step[] => states.map((state) => ['activity', session, state]);
/** A prompt in session `session-1` that reaches the phone. */
const prompt: Step[] = [...activity('session-1', 'permission'), ['wait', 2000]];
const answered: Step = ['activity', 'session-1', 'thinking'];
const settled: Step[] = [...activity('session-1', 'thinking', 'idle'), ['wait', 45_000]];
const runningSession = (more: Record<string, unknown> = {}): Record<string, unknown> => ({
  id: 'session-2', taskId: 'task-1', projectId: 'project-1', pid: 1, status: 'running', shell: 'bash', cwd: '/repo', startedAt: '2026-01-01T00:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null, accountId: null, ...more,
});
const automation = { projectId: 'project-1', taskId: 'task-1', taskTitle: 'Café ☕ sync', title: 'Cap retries', body: 'Blocked' };
/** Many prompts of tasks of their own, all answered at once. */
const manyAnswered = (count: number, title: string): Step[] => [
  ...Array.from({ length: count }, (_, index): Step[] => [
    ['context', { ...TASK, taskId: `task-with-a-longer-id-${index}`, taskTitle: title }],
    ['plan-exit', `session-with-a-longer-id-${index}`],
  ]).flat(),
  ['board', 'task-deleted', Array.from({ length: count }, (_, index) => `task-with-a-longer-id-${index}`)],
];

const notifierInputs: Step[][] = [
  // Prompts.
  prompt,
  [['registrations', [IOS]], ...prompt],
  [...activity('session-1', 'permission'), ['snapshot', { activity: 'idle', permissionPending: false }], ['wait', 5000]],
  [...activity('session-1', 'permission'), ['snapshot', null], ['wait', 5000]],
  [...activity('session-1', 'permission', 'idle'), ['wait', 60_000]],
  [...activity('session-1', 'permission'), ['wait', 1000], ...activity('session-1', 'permission'), ['wait', 1000], ['wait', 5000]],
  [['activity', 'session-1', 'permission', 'approval'], ['wait', 2000]],
  [['activity', 'session-1', 'permission', 'question'], ['wait', 2000]],
  [...activity('session-1', 'permission', 'thinking', 'permission'), ['wait', 1999, 1], ['wait', 1, 1]],
  // Turns.
  settled,
  [...activity('session-1', 'idle'), ['wait', 50_000]],
  [...activity('session-1', 'thinking', 'idle'), ['wait', 15_000], ...activity('session-1', 'thinking', 'idle'), ['wait', 15_000], ...activity('session-1', 'thinking', 'idle'), ['wait', 45_000]],
  [...activity('session-1', 'thinking', 'idle', 'permission'), ['wait', 90_000]],
  [...activity('session-1', 'thinking', 'idle'), ['exit', 'session-1', 0, true], ['wait', 90_000]],
  [...activity('session-1', 'thinking', 'idle'), ['snapshot', { activity: 'thinking', permissionPending: false }], ['wait', 45_000]],
  [...activity('session-1', 'thinking', 'idle'), ['snapshot', null], ['wait', 45_000]],
  [['step-session', true], ...settled],
  [['hold', true], ...settled, ['release'], ['wait', 1000]],
  [['hold', true], ...settled, ['dispose'], ['release']],
  [['registrations', [IOS]], ...settled],
  // Ends, plans, starts and workflows.
  [['exit', 'session-1', 0, true], ['exit', 'session-2', 1, false], ['exit', 'session-3', -1]],
  // A program that Windows ended has a code above the signed ones.
  [['exit', 'session-1', 3221225786]],
  [['plan-exit', 'session-1']],
  [['stalled', 'task-1'], ['stalled', 'task-1'], ['plan-exit', 'task-1']],
  [['registrations', [IOS]], ['stalled', 'task-1'], ['plan-exit', 's'], ['exit', 's', 2], ['workflow-complete', { projectId: 'project-1', workflowId: 'w', title: 'Budgets', taskCount: 2 }]],
  [
    ['workflow-complete', { projectId: 'project-1', workflowId: 'workflow-1', title: 'Usage budgets', taskCount: 9 }],
    ['workflow-complete', { projectId: 'project-1', workflowId: 'workflow-1', title: 'Usage budgets', taskCount: 9 }],
    ['workflow-complete', { projectId: 'project-1', workflowId: 'workflow-2', title: 'Relay', taskCount: 1 }],
    ['workflow-complete', { projectId: 'project-1', workflowId: 'workflow-3', title: 'Empty', taskCount: 0 }],
  ],
  [['workflow-task', { ...TASK, detail: 'Workflow stalled: no step check.' }], ['workflow-task', { ...TASK, detail: 'Again.' }], ['wait', 30_000], ['workflow-task', { projectId: 'project-1', taskId: 'task-1', taskTitle: 'T', detail: 'Later.' }]],
  [['context', null], ...prompt, ['stalled', 'task-1'], ['exit', 'session-1', 1]],
  [['context', TERMINAL], ...prompt, ['exit', 'terminal-1', 1]],
  // The phone's own state.
  [['connected', ['android-1']], ...prompt, ['exit', 'session-1', 1]],
  [['registrations', [ANDROID, IOS]], ['connected', ['ios-1']], ['plan-exit', 'session-1']],
  [['registrations', [registration('a', { categories: ['turn-complete'] }), registration('b', { categories: [] }), registration('c')]], ...prompt],
  [['enabled', false], ...prompt, ['stalled', 'task-1'], ['automation', automation], ['enabled', true], ['stalled', 'task-1']],
  [['key', false], ['plan-exit', 'session-1'], ['key', true], ['plan-exit', 'session-1']],
  [['seal-fails', true], ['plan-exit', 'session-1'], ['seal-fails', false], ['plan-exit', 'session-1']],
  // The cooldown.
  [['exit', 'session-1', 1], ['wait', 29_999, 1000], ['exit', 'session-1', 2], ['wait', 1, 1], ['exit', 'session-1', 3]],
  [['answers', ['failed']], ['plan-exit', 'session-1'], ['plan-exit', 'session-1']],
  [['answers', ['throws']], ['plan-exit', 'session-1'], ['plan-exit', 'session-1']],
  [['answers', ['later']], ['plan-exit', 'session-1'], ['wait', 31_000], ['plan-exit', 'session-1'], ['answer', 0, 'failed'], ['plan-exit', 'session-1']],
  [['answers', ['gone']], ['registrations', [ANDROID, IOS]], ['plan-exit', 'session-1'], ['wait', 31_000], ['plan-exit', 'session-1']],
  // The user's own notice.
  [['automation', automation], ['automation', { ...automation, title: 'Second' }], ...prompt],
  [['registrations', [registration('a', { categories: ['turn-complete'], acceptsClears: true }), IOS]], ['connected', ['ios-1']], ['automation', automation]],
  [['automation', { ...automation, title: 'T'.repeat(500), body: 'The reviewer asked for a rethrow of the last error. '.repeat(200) }]],
  [['automation', { ...automation, title: '😀'.repeat(201), body: '😀 é\n'.repeat(900) }]],
  [['automation', { ...automation, title: '', body: '' }]],
  [['automation', { ...automation, taskTitle: 'x'.repeat(4000), body: 'No room is left for this.' }]],
  [['automation', automation], ['placement', { swimlaneId: 'lane-2', archived: false, lastMoveOrigin: 'agent' }], ['board', 'task-updated', ['task-1']], ['wait', 10_000]],
  // Clears.
  [...prompt, answered, ['wait', 4500], ['wait', 500]],
  [['registrations', [IOS]], ...prompt, answered, ['wait', 5000]],
  [...settled, answered, ['wait', 5000]],
  [...settled, ...activity('session-1', 'permission'), ['wait', 5000]],
  [...prompt, ['exit', 'session-1', 1], ['wait', 6000]],
  [['plan-exit', 'session-1'], ...activity('session-1', 'idle', 'thinking'), ['placement', { swimlaneId: 'lane-2', archived: false, lastMoveOrigin: 'auto-move' }], ['board', 'task-updated', ['task-1']], ['turn-ended', 'project-1', 'task-1', 0], ['turn-ended', 'project-1', 'task-1', null], ['wait', 6000], ['turn-ended', 'project-1', 'other', 5000], ['turn-ended', 'project-1', 'task-1', 5000], ['wait', 6000]],
  [['plan-exit', 'session-1'], ...prompt, ['placement', { swimlaneId: 'lane-2', archived: false, lastMoveOrigin: 'auto-move' }], ['board', 'task-updated', ['task-1']], ['wait', 6000], ['placement', { swimlaneId: 'lane-3', archived: false, lastMoveOrigin: 'renderer' }], ['board', 'task-updated', ['task-1']], ['wait', 6000]],
  [['exit', 'session-1', 1], ['stalled', 'task-1'],
    ['session-changed', 'session-2', runningSession({ transient: true })], ['session-changed', 'session-2', runningSession({ status: 'queued' })],
    ['session-changed', 'session-2', runningSession({ workflowId: 'workflow-1' })], ['session-changed', 'session-2', runningSession({ taskId: 'other' })], ['session-changed', 'session-2', runningSession({ projectId: 'other' })],
    ['wait', 6000], ['session-changed', 'session-1', runningSession({ id: 'session-1', workflowId: '' })], ['wait', 6000], ['session-changed', 'session-2', runningSession()], ['wait', 6000]],
  [...prompt, ['board', 'task-updated', ['task-1']], ['board', 'task-created', ['task-1']], ['wait', 6000], ['placement', { swimlaneId: 'lane-2', archived: false, lastMoveOrigin: null }], ['board', 'task-updated', ['other', 'task-1']], ['wait', 6000]],
  [...prompt, ['placement', { swimlaneId: 'lane-1', archived: true, lastMoveOrigin: 'renderer' }], ['board', 'task-updated', ['task-1']], ['wait', 6000]],
  [...prompt, ['placement', null], ['board', 'task-updated', ['task-1']], ['wait', 6000]],
  [...prompt, ['board', 'task-deleted', ['task-1']], ['wait', 6000]],
  [['context', TERMINAL], ...prompt, ['placement', null], ['board', 'task-updated', ['made-up']], ['wait', 6000], ['board', 'task-deleted', ['made-up']], ['wait', 6000]],
  [...prompt, ['placement', 'throws'], ['board', 'task-updated', ['task-1']], ['wait', 6000]],
  [...prompt, ['plan-exit', 'session-1'], answered, ['wait', 3000], ['board', 'task-deleted', ['task-1']], ['wait', 6000]],
  [['plan-exit', 'session-1'], ['wait', 40_000], ['plan-exit', 'session-1'], ['board', 'task-deleted', ['task-1']], ['wait', 6000]],
  [...manyAnswered(40, 'T'), ['wait', 20_000]],
  [['registrations', [IOS]], ...manyAnswered(40, 'T'), ['wait', 3 * HOUR, 60_000]],
  [...manyAnswered(40, 'T'), ['context', { ...TASK, taskTitle: 'A long title '.repeat(120) }], ['plan-exit', 'session-1'], ['wait', 20_000]],
  [['registrations', [registration('android-1')]], ...prompt, answered, ['wait', 6000], ...prompt],
  [...prompt, ['connected', ['android-1']], answered, ['connected', []], ['wait', 6000]],
  [...prompt, answered, ['connected', ['android-1']], ['wait', 6000], ['connected', []], ['wait', 30_000], ...prompt],
  // A phone that was connected when the alert was due.
  [['connected', ['android-1']], ...prompt, ['connected', []], ['wait', 60_000], ['placement', { swimlaneId: 'done', archived: true, lastMoveOrigin: 'renderer' }], ['board', 'task-updated', ['task-1']], ['wait', 6000]],
  [['connected', ['android-1']], ...prompt, answered, ['connected', []], ...prompt],
  [['connected', ['android-1']], ...prompt, answered, ['wait', 6000], ['connected', []], ['wait', 6000]],
  [['registrations', [registration('a'), registration('b', { acceptsClears: true, categories: ['plan-complete'] })]], ['connected', ['a', 'b']], ...prompt, ['connected', []], answered, ['wait', 6000]],
  [['context', TERMINAL], ['connected', ['android-1']], ...prompt, ['connected', []], answered, ['wait', 6000]],
  [['connected', ['android-1']], ['workflow-complete', { projectId: 'project-1', workflowId: 'w', title: 'W', taskCount: 1 }], ['connected', []], ['board', 'task-deleted', ['']], ['wait', 6000]],
  [...prompt, ['connected', ['android-1']], answered, ...prompt, ['connected', []], ['wait', 5000], answered, ['wait', 6000]],
  // What a flush finds.
  [...prompt, answered, ['enabled', false], ['wait', 6000], ['enabled', true], ['wait', 30_000], ...prompt],
  [...prompt, answered, ['registrations', []], ['wait', 6000], ['registrations', [ANDROID]], ['wait', 30_000], ...prompt],
  [...prompt, answered, ['registrations', [registration('android-1')]], ['wait', 6000]],
  [...prompt, answered, ['key', false], ['wait', 6000], ['key', true], ['wait', 30_000], ...prompt],
  [...prompt, answered, ['seal-fails', true], ['wait', 6000], ['seal-fails', false], ['wait', 30_000], ...prompt],
  // Sends that do not arrive.
  [['answers', ['later']], ...prompt, answered, ['wait', 6000], ['answer', 0, 'ok'], ['wait', 6000]],
  [['answers', ['failed']], ...prompt, answered, ['wait', 6000]],
  [['answers', ['throws']], ...prompt, answered, ['wait', 6000]],
  [['answers', ['later']], ...prompt, ['answer', 0, 'gone'], ['registrations', [ANDROID]], answered, ['wait', 40_000], ...prompt],
  [['stalled', 'task-1'], ['wait', 31_000], ['answers', ['failed']], ['stalled', 'task-1'], ['session-changed', 'session-2', runningSession()], ['wait', 6000]],
  [['plan-exit', 'session-1'], ['wait', 31_000], ['answers', ['throws']], ['plan-exit', 'session-1'], ['turn-ended', 'project-1', 'task-1', 1000], ['wait', 6000]],
  [...prompt, ['answers', ['failed']], answered, ['wait', 40_000], ...prompt],
  [...prompt, ['answers', ['gone']], answered, ['wait', 6000]],
  [...prompt, ['answers', ['throws']], answered, ['wait', 6000]],
  // iOS: a clear stays until an alert carries it, and one goes alone every 20 minutes at most.
  [['registrations', [IOS]], ...prompt, answered, ['wait', 40_000], ...prompt, answered, ['wait', 25 * 60_000, 5000], ...prompt],
  [['registrations', [IOS]], ...prompt, answered, ['wait', 5000], ['plan-exit', 'session-1'], ['board', 'task-deleted', ['task-1']], ['wait', 19 * 60_000, 5000], ['wait', 2 * 60_000, 5000]],
  [['registrations', [IOS]], ...prompt, ['answers', ['failed']], answered, ['wait', 5000], ['plan-exit', 'session-1'], ['board', 'task-deleted', ['task-1']], ['wait', 6000]],
  [['registrations', [IOS]], ...prompt, ['answers', ['throws']], answered, ['wait', 5000], ['plan-exit', 'session-1'], ['board', 'task-deleted', ['task-1']], ['wait', 6000]],
  [['registrations', [IOS]], ...prompt, answered, ['wait', 5000], ['wait', 25 * HOUR, 60_000], ...prompt],
  [...prompt, ['wait', 25 * HOUR, 60_000], ['plan-exit', 'session-9'], answered, ['wait', 6000]],
  [...prompt, answered, ['dispose'], ['wait', 10_000]],
  [['answers', ['later']], ...prompt, ['dispose'], ['answer', 0, 'gone']],
  // Two agents and two phones at once, each with facts of its own.
  [
    ['context-of', 'session-2', OTHER_TASK], ['context-of', 'task-2', OTHER_TASK], ['registrations', [ANDROID, OTHER_PHONE]],
    ['activity', 'session-1', 'permission', 'approval'], ['activity', 'session-2', 'permission', 'question'], ['wait', 2000],
    ['placement-of', 'task-2', { swimlaneId: 'lane-2', archived: false, lastMoveOrigin: 'renderer' }], ['board', 'task-updated', ['task-1', 'task-2']], ['wait', 6000],
    ['step-session', 'session-2'], ...activity('session-1', 'thinking', 'idle'), ...activity('session-2', 'thinking', 'idle'), ['wait', 45_000],
    ['stalled', 'task-2'], ['exit', 'session-2', 1], ['wait', 6000],
  ],
  [...activity('session-1', 'permission'), ['dispose'], ['wait', 5000], ['stalled', 'task-1'], ['automation', automation], ['workflow-task', { ...TASK, detail: '' }], ['workflow-complete', { projectId: 'p', workflowId: 'w', title: 'W', taskCount: 1 }]],
];

// ---------------------------------------------------------------- the ledger

function runLedger(steps: Step[]): unknown {
  const ledger = new PushClearLedger();
  const replacedRecords: Array<OutstandingNotification | undefined> = [];
  const byTask = (taskId: unknown) => (notification: OutstandingNotification): boolean => notification.identity.taskId === taskId;
  const pick = (deviceId: unknown, atMost: unknown) =>
    ledger.pickForMessage(deviceId as string, (entries: PushClearEntry[]) => entries.length <= ((atMost as number | undefined) ?? 99));
  return steps.map(([what, first, second, third, fourth]) => {
    const [device, task] = [first as string, second as string];
    const identity = { category: 'input-required' as const, projectId: 'project-1', taskId: task, sessionId: `session-${task}` };
    if (what === 'record') {
      const replaced = ledger.recordDispatched(device, task, identity, third as number, (fourth as string | undefined) ?? 'lane-1');
      replacedRecords.push(replaced);
      return replaced ?? null;
    }
    if (what === 'bound') return ledger.recordDispatched(device, task, identity, third as number, undefined, { boundAtResolution: true }) ?? null;
    if (what === 'forget') return ledger.forgetIfUnchanged(device, task, third as number, replacedRecords[fourth as number]) ?? null;
    if (what === 'resolve') return ledger.resolve(byTask(first), () => new Set(third as string[] | undefined), second as number);
    if (what === 'rebaseline') return ledger.rebaseline(byTask(first), second as string) ?? null;
    if (what === 'outstanding') return ledger.outstandingForTask((second as string | undefined) ?? 'project-1', first as string);
    if (what === 'pick') return pick(first, second);
    if (what === 'sent') return ledger.markStandaloneSent(device, pick(first, undefined).picked.filter(({ key }) => key === task), third as number) ?? null;
    if (what === 'stale-sent') return ledger.markStandaloneSent(device, [{ key: task, entry: { ...identity, notifiedAt: third as number } }], 1) ?? null;
    if (what === 'remove') return ledger.removeIfUnchanged(device, [{ key: task, entry: { ...identity, notifiedAt: third as number } }]) ?? null;
    if (what === 'prune') return ledger.prune(first as number) ?? null;
    if (what === 'drop-pending') return ledger.dropPending(device) ?? null;
    if (what === 'drop-device') return ledger.dropDevice(device) ?? null;
    return ledger.clear() ?? null;
  });
}

const queue = (device: string, task: string, notifiedAt: number, now: number): Step[] => [['record', device, task, notifiedAt], ['resolve', task, now]];
const DAY = 24 * HOUR;
const ledgerInputs: Step[][] = [
  [...queue('a', 't1', 2000, 100), ['record', 'a', 't1', 1000], ['resolve', 't1', 200], ['pick', 'a'], ['outstanding', 't1']],
  [...queue('a', 't1', 2000, 100), ['record', 'a', 't1', 2000], ['resolve', 't1', 200], ['pick', 'a']],
  [...queue('a', 't1', 1000, 100), ['record', 'a', 't1', 2000], ['resolve', 't1', 200], ['pick', 'a']],
  [['bound', 'a', 't1', 1000], ['outstanding', 't1'], ['resolve', 't1', 5000], ['pick', 'a']],
  [['bound', 'a', 't1', 5000], ['resolve', 't1', 4000], ['pick', 'a']],
  [...queue('a', 't1', 2000, 3000), ['bound', 'a', 't1', 1000], ['resolve', 't1', 6000], ['pick', 'a']],
  [['record', 'a', 't1', 1000], ['record', 'b', 't1', 1001], ['record', 'c', 't2', 1002], ['resolve', 't1', 100, ['a']], ['pick', 'a'], ['pick', 'b'], ['outstanding', 't1'], ['outstanding', 't2'], ['resolve', 't1', 200], ['pick', 'c']],
  [...queue('a', 't1', 1000, 100), ['remove', 'a', 't1', 1000], ['pick', 'a'], ['remove', 'b', 't1', 1]],
  [...queue('a', 't1', 1000, 100), ...queue('a', 't1', 2000, 200), ['remove', 'a', 't1', 1000], ['pick', 'a']],
  [...queue('a', 't1', 1000, 100), ...queue('a', 't2', 1001, 200), ['pick', 'a'], ['sent', 'a', 't2', 300], ['pick', 'a'], ['stale-sent', 'a', 't1', 999], ['stale-sent', 'b', 't1', 999], ['pick', 'a']],
  [['record', 'a', 'at', 9 * DAY], ['record', 'a', 'before', 9 * DAY - 1], ['record', 'a', 'fresh', 10 * DAY], ['prune', 10 * DAY], ['outstanding', 'at'], ['outstanding', 'before'], ['outstanding', 'fresh']],
  [...queue('a', 'at', 1, 9 * DAY), ...queue('a', 'before', 10 * DAY, 9 * DAY - 1), ...queue('a', 'fresh', 1, 10 * DAY), ['prune', 10 * DAY], ['pick', 'a']],
  [...queue('a', 'sent-old', 1000, 100), ...queue('a', 'unsent-old', 1001, 200), ...queue('a', 'unsent-new', 1002, 300), ...queue('a', 'sent-new', 1003, 400), ...queue('a', 'same-time', 1004, 300),
    ['sent', 'a', 'sent-old', 500], ['sent', 'a', 'sent-new', 500], ['pick', 'a'], ['pick', 'a', 0], ['pick', 'a', 1], ['pick', 'a', 2], ['pick', 'a', 3], ['pick', 'a', 4], ['pick', 'none']],
  [...queue('a', 't1', 1, 1), ['sent', 'a', 't1', 2], ['pick', 'a', 0]],
  [['record', 'a', 't1', 1000, 'old'], ['record', 'a', 't1', 2000, 'new'], ['forget', 'a', 't1', 2000, 1], ['outstanding', 't1'], ['resolve', 't1', 300], ['pick', 'a']],
  [['record', 'a', 't1', 1000], ['forget', 'a', 't1', 1000, 0], ['outstanding', 't1'], ['forget', 'b', 't1', 1000, 0]],
  [['record', 'a', 't1', 1000], ['record', 'a', 't1', 2000], ['record', 'a', 't1', 3000], ['forget', 'a', 't1', 2000, 1], ['outstanding', 't1']],
  [['record', 'a', 't1', 1000], ['record', 'a', 't2', 1001], ['record', 'b', 't1', 1002], ['rebaseline', 't1', 'lane-2'], ['outstanding', 't1'], ['outstanding', 't2'], ['outstanding', 't1', 'project-2']],
  [...queue('a', 't1', 1, 1), ['record', 'a', 't2', 2], ['drop-pending', 'a'], ['pick', 'a'], ['outstanding', 't2'], ['drop-device', 'a'], ['outstanding', 't2']],
  [...queue('a', 't1', 1, 1), ['record', 'a', 't2', 2], ['clear'], ['pick', 'a'], ['outstanding', 't2']],
];

// ---------------------------------------------------------------- Expo's service

type Answer = { status: number; json?: unknown; unreadable?: true } | { error: string };

async function runExpo(message: WakeMessage, answers: Answer[]): Promise<unknown> {
  return withTimers(async () => {
    const calls: unknown[] = [];
    const channel = createExpoWakeChannel(async (url, init) => {
      calls.push({ at: Date.now() - START, url, ...init });
      const answer = answers[calls.length - 1]!;
      if ('error' in answer) throw new Error(answer.error);
      return {
        ok: answer.status >= 200 && answer.status < 300,
        status: answer.status,
        json: async () => {
          if (answer.unreadable) throw new Error('Unexpected token');
          return answer.json;
        },
      };
    });
    const sending = channel.send(message);
    await settle();
    await wait(6000, 1000);
    return { calls, result: await sending };
  });
}

const alert: WakeMessage = { token: 'ExponentPushToken[abc]', title: 'Kangentic', body: 'Agent needs your attention', blob: 'sealed', dataKey: 'blob', priority: 'high', mutableContent: true, contentAvailable: false };
const { title: _title, body: _body, ...silent } = alert;
const expoAnswers: Answer[][] = [
  [{ status: 200, json: { data: { status: 'ok', id: 'ticket-1' } } }],
  [{ status: 200, json: { data: [{ status: 'ok' }, { status: 'error' }] } }],
  [{ error: 'socket hang up' }, { status: 200, json: { data: { status: 'ok' } } }],
  [{ error: 'socket hang up' }, { error: 'getaddrinfo ENOTFOUND' }],
  [{ status: 200, json: { data: { status: 'error', message: 'not registered', details: { error: 'DeviceNotRegistered' } } } }],
  [{ status: 400, json: { data: [{ details: { error: 'DeviceNotRegistered' } }] } }],
  [{ status: 500, json: { errors: [{ code: 'INTERNAL' }] } }],
  [{ status: 502, unreadable: true }],
  [{ status: 200, unreadable: true }],
  [{ status: 200, json: { data: { status: 'error', message: 'MessageTooBig', details: { error: 'Other' } } } }],
  [{ status: 200, json: { data: { status: 'error', details: { error: 'MessageRateExceeded' } } } }],
  [{ status: 200, json: { data: { status: 'error', message: '' } } }],
  [{ status: 200, json: { data: { status: 'error', message: null, details: null } } }],
  [{ status: 200, json: null }],
  [{ status: 200, json: 'ok' }],
  [{ status: 200, json: { data: [] } }],
];

// ---------------------------------------------------------------- the registrations file

const REGISTRATIONS = '/data/mobile-push-registrations.json';
const stored: PushRegistration = { expoPushToken: 'ExponentPushToken[abc]', pushKeyHex: 'ab'.repeat(32), platform: 'android', registeredAt: '2026-01-01T00:00:00.000Z' };

/** The fields the app knows, in one order. The file shows that the others are kept. */
const knownFields = ({ deviceId, expoPushToken, pushKeyHex, platform, registeredAt, categories, acceptsClears }: PushRegistrationEntry): PushRegistrationEntry =>
  ({ deviceId, expoPushToken, pushKeyHex, platform, registeredAt, categories, acceptsClears });

function runRegistrations(_file: string | null, steps: Step[]): unknown {
  PATHS.configDir = '/data';
  const reports = keepReports();
  let store = new PushRegistrationStore();
  const answers = steps.map(([what, first, second]) => {
    if (what === 'list') return store.list().map(knownFields);
    if (what === 'state') return store.registrationState(first as string);
    if (what === 'upsert') return store.upsert(first as string, second as PushRegistration) ?? null;
    if (what === 'restart') { store = new PushRegistrationStore(); return null; }
    return store.remove(first as string) ?? null;
  });
  return { answers, reports };
}

const afterCorrupt: Step[] = [['list'], ['state', 'device-1'], ['upsert', 'device-1', stored], ['restart'], ['list']];
const registrationInputs: Array<[string | null, Step[]]> = [
  [null, [['list'], ['state', 'device-1'], ['remove', 'device-1'], ['upsert', 'device-1', stored], ['upsert', 'device-2', { ...stored, platform: 'ios', categories: ['turn-complete', 'session-failed'], acceptsClears: true }], ['list'], ['state', 'device-1'], ['restart'], ['list']]],
  [null, [['upsert', 'device-1', stored], ['upsert', 'device-2', stored], ['upsert', 'device-1', { ...stored, expoPushToken: 'ExponentPushToken[new]', categories: undefined }], ['list'], ['remove', 'device-2'], ['remove', 'ghost'], ['list']]],
  [JSON.stringify({ 'device-1': stored }), [['list'], ['state', 'device-1'], ['state', 'device-2'], ['remove', 'device-1'], ['list']]],
  [JSON.stringify({
    good: stored,
    'later-field': { platform: 'ios', later: { kept: true }, ...stored, acceptsClears: false },
    'no-token': { ...stored, expoPushToken: undefined },
    'number-token': { ...stored, expoPushToken: 5 },
    'bad-key': { ...stored, pushKeyHex: 'not-hex' },
    'upper-key': { ...stored, pushKeyHex: 'AB'.repeat(32) },
    'long-key': { ...stored, pushKeyHex: 'ab'.repeat(33) },
    'line-end-key': { ...stored, pushKeyHex: `${'ab'.repeat(32)}\n` },
    'bad-platform': { ...stored, platform: 'windows' },
    'no-date': { ...stored, registeredAt: null },
    'bad-category': { ...stored, categories: ['turn-complete', 'other'] },
    'null-categories': { ...stored, categories: null },
    'no-categories': { ...stored, categories: [] },
    'bad-clears': { ...stored, acceptsClears: 'yes' },
    'null-clears': { ...stored, acceptsClears: null },
    'not-object': 'nope',
    list: [stored],
    empty: null,
  }), [['list'], ['upsert', 'device-1', stored]]],
  ['{}', [['list'], ['state', 'device-1']]],
  // An id inside an entry wins over the entry's own name.
  [JSON.stringify({ 'outer-1': { deviceId: 'inner-1', ...stored }, 'outer-2': stored }), [['list'], ['state', 'outer-1'], ['state', 'inner-1'], ['remove', 'inner-1'], ['remove', 'outer-1'], ['list']]],
  ...[`\uFEFF${JSON.stringify({ 'device-1': stored })}`, '', '  \n', '\uFEFF', '\0'.repeat(64), '{"device-1": {"expoPushToken": "Expo', '[{"device-1": ', '{not json}', '[]', 'null', '42', '"text"', ' {"a": 1} x', '{"a": "\0'].map((file): [string, Step[]] => [file, afterCorrupt]),
];

// ---------------------------------------------------------------- the rest

async function runStallWatcher(steps: Step[]): Promise<unknown> {
  return withTimers(async () => {
    __resetSpawnProgressForTest();
    const stalls: unknown[] = [];
    const watcher = new SpawnStallWatcher({ onStall: (taskId) => stalls.push([taskId, Date.now() - START]) });
    const window = { isDestroyed: () => false, webContents: { send: () => undefined } } as never;
    watcher.start();
    for (const [what, first] of steps) {
      if (what === 'preparing') emitSpawnProgress(window, first as string, 'fetching');
      if (what === 'done') clearSpawnProgress(window, first as string);
      if (what === 'wait') await wait(first as number, 500);
      if (what === 'dispose') watcher.dispose();
    }
    watcher.dispose();
    return stalls;
  });
}

const recordings = {
  'push-notifier': { call: runNotifier, inputs: notifierInputs.map((steps) => [steps]) },
  'push-clear-ledger': { call: runLedger, inputs: ledgerInputs.map((steps) => [steps]) },
  'expo-push': {
    call: runExpo,
    inputs: [
      ...expoAnswers.map((answers) => [alert, answers]),
      [silent, expoAnswers[0]],
      [{ ...silent, blob: 'clear', dataKey: 'clear', priority: 'normal', mutableContent: false }, expoAnswers[0]],
      [{ ...silent, blob: 'clear', dataKey: 'clear', priority: 'normal', mutableContent: false, contentAvailable: true }, expoAnswers[0]],
      [{ ...alert, title: '', body: 'Überprüfung 😀 "quoted"' }, expoAnswers[0]],
    ],
  },
  'push-registrations': {
    call: runRegistrations,
    files: (file: string | null) => ({ '/data/other.txt': '', ...(file === null ? {} : { [REGISTRATIONS]: file }) }),
    inputs: registrationInputs,
  },
  'spawn-stall-watcher': {
    call: runStallWatcher,
    inputs: [
      [[['preparing', 'a'], ['wait', 7500], ['wait', 500], ['wait', 20_000]]],
      [[['preparing', 'a'], ['wait', 6000], ['preparing', 'a'], ['wait', 2000]]],
      [[['preparing', 'a'], ['wait', 5000], ['done', 'a'], ['wait', 5000], ['done', 'b'], ['preparing', 'a'], ['wait', 8000]]],
      [[['preparing', 'a'], ['wait', 4000], ['preparing', 'b'], ['wait', 8000]]],
      [[['preparing', 'a'], ['dispose'], ['dispose'], ['wait', 8000], ['preparing', 'b'], ['wait', 8000]]],
    ],
  },
  'sanitize-device-name': {
    call: sanitizeDeviceName,
    inputs: [
      [''], ['   '], ['Test Phone'], ['  My\u0007Phone  '], ['My\u007fPhone'], ['\u0007\u0007\u007f'], ['a'.repeat(100)], [`${'a'.repeat(63)}😀tail`], ['😀'.repeat(70)],
      ['\uFEFFPhone\u00A0'], ['\u0085Phone\u0085'], ['a\tb\nc'], ['\u202EGnirts'], [` ${'b'.repeat(63)}  c`],
    ],
  },
  'redact-push-tokens': {
    call: redactPushTokens,
    inputs: [
      ['"ExpoPushToken[xyz]" is not a registered push notification recipient'], ['token was ExponentPushToken[abc123]'], ['ExponentPushToken[a] and ExponentPushToken[a] again'],
      ['socket reset'], [''], ['ExponentPushToken['], ['ExponentPushToken[]'], ['ExponentPushToken[a\nb]'], ['expoPushToken[a]'],
    ],
  },
  'describe-thrown-send': { call: (message: string) => describeThrownSend(message), inputs: [['refused for ExponentPushToken[abc]'], ['refused']] },
  'truncate-text': { call: truncateText, inputs: [['abc', 3], ['abcd', 3], ['abcd', 2], ['abcd', 0], ['', 0], ['😀😀😀😀😀', 4], ['abcdefgh', 5]] },
  'connected-device-ids': {
    call: (states: Array<[string, string]>) => [...collectConnectedDeviceIds(states.map(([deviceId, connectionState]) => [deviceId, { connectionState }] as never))],
    inputs: [[[]], [[['a', 'connected'], ['b', 'offline'], ['c', 'connected'], ['d', 'reconnecting'], ['e', 'connecting'], ['f', 'idle'], ['g', 'closed']]]],
  },
};

export default recordings;
