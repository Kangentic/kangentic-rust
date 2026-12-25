// Runs what a phone asks for against the made-up app of app.ts. `src/tests/phone.rs` has the same for the port.
import { EventEmitter } from 'node:events';
import { mock } from 'node:test';
import { encodeMessage, type BridgeMessage, type CapabilityVerb } from '../../../../packages/protocol/src/index';
import { DEFAULT_CONFIG } from '../../../../src/shared/types';
import { PATHS } from '../../../../src/main/config/paths';
import { BoardEventBus, type BoardChange } from '../../../../src/main/mobile-bridge/board-event-bus';
import { CapabilityRouter, mobileVerbReporter, type CapabilityHandler } from '../../../../src/main/mobile-bridge/capability-router';
import { handleReadBoard } from '../../../../src/main/mobile-bridge/handlers/read-board';
import { handleReadDiff } from '../../../../src/main/mobile-bridge/handlers/read-diff';
import { handleSendPullRequestProblems, resetPullRequestChecksForTest } from '../../../../src/main/mobile-bridge/handlers/pull-request-checks';
import { mobileBridgeReporter } from '../../../../src/main/mobile-bridge/mobile-bridge-report';
import { PushRegistrationStore } from '../../../../src/main/mobile-bridge/push/push-registration-store';
import { QueuePlaceFeed } from '../../../../src/main/mobile-bridge/queue-place-feed';
import type { BridgeSession } from '../../../../src/main/mobile-bridge/session/bridge-session';
import { SubscriptionRegistry } from '../../../../src/main/mobile-bridge/session/subscription-registry';
import { SpawnProgressFeed } from '../../../../src/main/mobile-bridge/spawn-progress-feed';
import { PRResolverTransientError, PRResolverUnavailableError, PRSignInRequiredError } from '../../../../src/main/pr/shared/pr-errors';
import { clearSpawnProgress, createProgressCallback, getInFlightSpawnProgress } from '../../../../src/main/transition-engine/spawn-progress';
import { app, note, type World } from './app';

export type Step = [string, unknown?, unknown?, unknown?];

const START_MS = 1_000_000;

/** Lets everything that waits for nothing go on. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 50; turn += 1) await Promise.resolve();
}

function failureOf(kind: string, text: string): Error {
  if (kind === 'sign-in') return new PRSignInRequiredError(text);
  if (kind === 'unavailable') return new PRResolverUnavailableError(text);
  if (kind === 'transient') return new PRResolverTransientError(text);
  return new TypeError(text);
}

export async function runPhone(world: World, granted: string[], steps: Step[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  Object.assign(app, { world: { ...world }, log: [], startMs: START_MS, waiting: [] });
  PATHS.configDir = '/config';
  mobileBridgeReporter.report = (error, options) => {
    note({ report: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  mobileVerbReporter.report = (error, options) => {
    note({ fails: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  const watched = new Map<string, Set<() => void>>();
  const sessionManager = Object.assign(new EventEmitter(), {
    listSessions: () => app.world.sessions ?? [],
    getSession: (id: string) => app.world.sessions?.find((session) => session.id === id),
    getActivityCache: () => app.world.activity ?? {},
    getActivityReason: (id: string) => app.world.reasons?.[id] ?? null,
    listColumnHolders: () => app.world.holders ?? [],
    listColumnClaims: (projectId: string) => new Set(app.world.claims?.[projectId] ?? []),
  });
  const boardEvents = new BoardEventBus();
  const context = {
    projectRepo: {
      list: () => app.world.projects ?? [],
      getById: (id: string) => app.world.projects?.find((project) => project.id === id),
    },
    projectGroupRepo: { list: () => app.world.groups ?? [] },
    configManager: { getEffectiveConfig: (path?: string) => ({ ...DEFAULT_CONFIG, ...app.world.settings?.[path ?? 'none'] }) },
    boardEvents,
    sessionManager,
  } as never;
  const diffWatcher = {
    subscribe: (folder: string, onChange: () => void) => {
      note({ watches: folder });
      const listeners = watched.get(folder) ?? new Set();
      listeners.add(onChange);
      watched.set(folder, listeners);
      return () => {
        note({ watchesNoMore: folder });
        listeners.delete(onChange);
      };
    },
  } as never;
  const words = new SpawnProgressFeed({ resolveProjectIdForTask: () => 'p1' });
  const places = new QueuePlaceFeed({ sessionManager: sessionManager as never, readSnapshot: () => app.world.queue ?? { columns: [], global: [] } });
  words.start();
  places.start();
  const registrations = new PushRegistrationStore();
  const session = {
    deviceId: 'phone-1',
    isEstablished: true,
    relayDialId: null,
    capabilities: new Set(granted),
    sendMessage: (message: BridgeMessage) => {
      const { byteLength } = encodeMessage(message);
      note({ tells: byteLength > 100_000 ? 'something large' : message });
    },
  };
  const subscriptions = new SubscriptionRegistry();
  const router = new CapabilityRouter();
  const phone = session as unknown as BridgeSession;
  const handlers: Partial<Record<CapabilityVerb, CapabilityHandler>> = {
    'read-board': (request) => handleReadBoard(request, phone, context, subscriptions, words, places, registrations),
    'read-diff': (request) => handleReadDiff(request, phone, context, subscriptions, diffWatcher),
    // Only this part of it is recorded here.
    'send-user-message': (request) => handleSendPullRequestProblems(request, request.payload as never, context),
  };
  for (const [verb, handler] of Object.entries(handlers)) router.register(verb as CapabilityVerb, handler);
  const window = { isDestroyed: () => false, webContents: { isDestroyed: () => false, send: () => undefined } } as never;

  let requests = 0;
  for (const [what, first, second, third] of steps) {
    if (what === 'asks') {
      requests += 1;
      const requestId = `r${requests}`;
      const request = { type: 'capability-request', requestId, verb: first as CapabilityVerb, payload: second } as never;
      void router.dispatch(request, phone).then((answer) => { note({ answers: answer }); });
    } else if (what === 'now') Object.assign(app.world, first);
    else if (what === 'wait') {
      for (let passed = 0; passed < (first as number); passed += 100) {
        mock.timers.tick(100);
        await settle();
      }
    } else if (what === 'gives') app.waiting.shift()?.resolve(first);
    else if (what === 'fails') app.waiting.shift()?.reject(failureOf(first as string, second as string));
    else if (what === 'board') boardEvents.emitBoardChanged({ projectId: first as string, change: second as BoardChange, ids: third as string[] });
    else if (what === 'board-large') boardEvents.emitBoardChanged({ projectId: 'p1', change: 'task-updated', ids: ['x'.repeat(first as number)] });
    else if (what === 'words') createProgressCallback(window, first as string)(second as string);
    else if (what === 'queue-changed') sessionManager.emit('queue-changed');
    else if (what === 'files-change') for (const listener of [...(watched.get(first as string) ?? [])]) listener();
    else if (what === 'link') session.isEstablished = first as boolean;
    else if (what === 'keys') note({ keys: [...subscriptions.keys()].sort() });
    else if (what === 'leaves') subscriptions.dispose();
    else throw new Error(`no step is called ${what}`);
    await settle();
  }
  subscriptions.dispose();
  words.dispose();
  places.dispose();
  for (const taskId of Object.keys(getInFlightSpawnProgress())) clearSpawnProgress(window, taskId);
  resetPullRequestChecksForTest();
  mock.timers.reset();
  return app.log;
}
