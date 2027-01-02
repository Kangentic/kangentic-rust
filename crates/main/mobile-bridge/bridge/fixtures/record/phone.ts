// Runs what a phone asks for against the made-up app of app.ts. `src/tests/phone.rs` has the same for the port.
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';
import { promises as files } from 'node:fs';
import { mock } from 'node:test';
import { encodeMessage, type BridgeMessage, type CapabilityResponseMessage, type CapabilityVerb } from '../../../../../../packages/protocol/src/index';
import { DEFAULT_CONFIG } from '../../../../../../src/shared/types';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { PATHS } from '../../../../../../src/main/config/paths';
import { BoardEventBus, type BoardChange } from '../../../../../../src/main/mobile-bridge/board-event-bus';
import { CapabilityRouter, mobileVerbReporter, type CapabilityHandler } from '../../../../../../src/main/mobile-bridge/capability-router';
import { handleAnswerPermissionPrompt } from '../../../../../../src/main/mobile-bridge/handlers/answer-permission-prompt';
import { handleBoardTool } from '../../../../../../src/main/mobile-bridge/handlers/board-tool';
import { handleCommandTerminal } from '../../../../../../src/main/mobile-bridge/handlers/command-terminal';
import { handleInteractiveTerminal } from '../../../../../../src/main/mobile-bridge/handlers/interactive-terminal';
import { handleMoveTask } from '../../../../../../src/main/mobile-bridge/handlers/move-task';
import { handlePauseSession } from '../../../../../../src/main/mobile-bridge/handlers/pause-session';
import { handleReadBoard } from '../../../../../../src/main/mobile-bridge/handlers/read-board';
import { handleReadDiff } from '../../../../../../src/main/mobile-bridge/handlers/read-diff';
import { handleReadStream } from '../../../../../../src/main/mobile-bridge/handlers/read-stream';
import { resetPullRequestChecksForTest } from '../../../../../../src/main/mobile-bridge/handlers/pull-request-checks';
import { handleRegisterPush } from '../../../../../../src/main/mobile-bridge/handlers/register-push';
import { handleSendUserMessage } from '../../../../../../src/main/mobile-bridge/handlers/send-user-message';
import { handleStartSession } from '../../../../../../src/main/mobile-bridge/handlers/start-session';
import { handleUploadAttachment } from '../../../../../../src/main/mobile-bridge/handlers/upload-attachment';
import { mobileBridgeReporter } from '../../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { PushRegistrationStore } from '../../../../../../src/main/mobile-bridge/push/push-registration-store';
import { QueuePlaceFeed } from '../../../../../../src/main/mobile-bridge/queue-place-feed';
import { takeRequestSpans } from '../../../../../../src/main/mobile-bridge/request-spans';
import type { BridgeSession } from '../../../../../../src/main/mobile-bridge/session/bridge-session';
import { SubscriptionRegistry } from '../../../../../../src/main/mobile-bridge/session/subscription-registry';
import { SpawnProgressFeed } from '../../../../../../src/main/mobile-bridge/spawn-progress-feed';
import { UploadStore } from '../../../../../../src/main/mobile-bridge/uploads/upload-store';
import { PRResolverTransientError, PRResolverUnavailableError, PRSignInRequiredError } from '../../../../../../src/main/pr/shared/pr-errors';
import { clearSpawnProgress, createProgressCallback, getInFlightSpawnProgress } from '../../../../../../src/main/transition-engine/spawn-progress';
import { isUserConfigurationError } from '../../../../../../src/shared/error-reporting/user-configuration-error';
import { app, later, note, orGone, rowsOf, textOf, type Text, type World } from './app';

export type Step = [string, unknown?, unknown?, unknown?];

export const START_MS = 1_000_000;

/** Lets everything that waits for nothing go on. */
export async function settle(): Promise<void> {
  for (let turn = 0; turn < 50; turn += 1) await Promise.resolve();
}

function failureOf(kind: string, text: string): Error {
  if (kind === 'sign-in') return new PRSignInRequiredError(text);
  if (kind === 'unavailable') return new PRResolverUnavailableError(text);
  if (kind === 'transient') return new PRResolverTransientError(text);
  return new TypeError(text);
}

/** The recorder's files in memory have no `open`, which an upload writes a piece with. */
function addOpen(): void {
  Object.assign(files, {
    open: async (file: string) => ({
      write: async (bytes: Uint8Array, _start: number, _length: number, offset: number) => {
        const held = (await files.readFile(file)) as Buffer;
        const written = Buffer.alloc(Math.max(held.length, offset + bytes.length));
        held.copy(written);
        written.set(bytes, offset);
        await files.writeFile(file, written);
      },
      close: async () => undefined,
    }),
  });
}

/** The ids of the uploads count up. */
function countIds(): () => void {
  const { randomBytes } = crypto;
  let next = 0;
  Object.assign(crypto, {
    randomBytes: (length: number) => {
      const bytes = Buffer.alloc(length);
      next += 1;
      bytes[length - 1] = next;
      return bytes;
    },
  });
  return () => { Object.assign(crypto, { randomBytes }); };
}

type Command = (params: unknown, context: { projectId: string; via?: string; stagedAttachments?: Array<{ filePath: string; read: () => object }> }) => Promise<unknown>;

/** Every tool only says what it got. */
export function replaceTools(): () => void {
  const originals = { ...commandHandlers };
  const made = Object.keys(commandHandlers).map((tool): [string, Command] => [tool, async (params, context) => {
    const attachments = (context.stagedAttachments ?? []).map((staged) => ({ filePath: staged.filePath, ...staged.read() }));
    note({ tool, params, of: context.projectId, byPhone: context.via === 'phone', attachments });
    const answer = app.world.tools?.[tool];
    return answer === undefined ? later() : orGone(answer);
  }]);
  Object.assign(commandHandlers, Object.fromEntries(made));
  return () => { Object.assign(commandHandlers, originals); };
}

const terminalSubmit = {
  submitContent: async (id: string, text: string, options: { leadingPackets?: string[]; bracketed?: boolean; source: string; origin: string }) => {
    note({ submits: text, to: id, after: options.leadingPackets ?? [], bracketed: options.bracketed ?? true, from: options.source, as: options.origin });
    if (app.world.terminalFails) throw new TypeError('the terminal is gone');
  },
  pasteContent: async (id: string, packets: string[], options: { bracketed: boolean; source: string }) => {
    note({ pastes: packets, to: id, bracketed: options.bracketed, from: options.source });
    if (app.world.terminalFails) throw new TypeError('the terminal is gone');
  },
};

/** The terminals of the sessions. */
const terminals = {
  getUsageCache: () => app.world.usage ?? {},
  getSessionProjectId: (id: string) => app.world.sessions?.find((session) => session.id === id)?.projectId,
  getSessionTaskId: (id: string) => app.world.sessions?.find((session) => session.id === id)?.taskId,
  getActivityStatsSnapshot: (id: string) => {
    const awaited = app.world.prompts?.[id];
    return { permissionPending: awaited !== undefined, permissionAwaitedToolId: awaited ?? null, ...app.world.snapshots?.[id] };
  },
  getOpenWork: (id: string) => ({ toolCalls: app.world.calls?.[id] ?? [] }),
  getLastUserInputAt: (id: string) => app.world.typedAt?.[id] ?? null,
  isSessionTeardownInFlight: (id: string) => app.world.ending?.includes(id) ?? false,
  isWritable: (id: string) => app.world.writable?.includes(id) ?? false,
  agentStartPending: (id: string) => app.world.starting?.includes(id) ?? false,
  permissionPromptOpen: (id: string) => app.world.asking?.includes(id) ?? false,
  bracketedPasteMode: (id: string) => app.world.bracketed?.[id] ?? null,
  getSessionPathContext: () => ({ shell: 'bash', commandCwd: '/work', cliTarget: null, projectId: 'p1' }),
  getSessionAgentName: (id: string) => app.world.agentNames?.[id],
  getSessionCliTarget: (id: string) => app.world.cliTargets?.[id] ?? null,
  getAgentReportedTranscriptPath: (id: string) => app.world.transcriptPaths?.[id] ?? null,
  endCommandTerminal: (id: string) => {
    note({ endsTerminal: id });
    return app.world.ends?.[id] ?? 'not-found';
  },
  write: (id: string, data: string, origin: string) => note({ writes: data, to: id, as: origin }),
  getDimensions: (id: string) => app.world.sizes?.[id] ?? null,
  getLastDesktopDimensions: (id: string) => app.world.desktopSizes?.[id] ?? null,
  resize: (id: string, cols: number, rows: number, origin: string) => {
    note({ resizes: id, cols, rows, as: origin });
    return { colsChanged: app.world.colsChange ?? false };
  },
  parkRestingGridForMobileSubscriber: (id: string) => note({ parks: id }),
  reconsiderRestingGridAfterMobileRelease: (id: string) => note({ reconsiders: id }),
  subscribeDataTap: (id: string) => {
    note({ taps: id });
    return () => note({ tapsNoMore: id });
  },
  getSeedFrame: async (id: string, history?: number) => {
    note({ seedOf: id, history: history ?? null });
    const seed = app.world.seeds?.[history === undefined ? id : `${id}:${history}`];
    const { text, barrier } = (seed === undefined ? await later() : orGone(seed)) as { text: Text; barrier: number };
    return { frame: textOf(text), barrierOffset: barrier, settleMs: 3, serializeMs: 1.5 };
  },
  getSerializedFrame: async (id: string) => {
    note({ screenOf: id });
    const screen = app.world.screens?.[id];
    return textOf((screen === undefined ? await later() : orGone(screen)) as Text);
  },
};

/** Without what is as long as a screen, and with the time since the start. */
function told(message: BridgeMessage): unknown {
  if (message.type !== 'event' || message.event.kind !== 'activity' || message.event.at === undefined) return message;
  return { ...message, event: { ...message.event, at: message.event.at - START_MS } };
}

/** The port writes the payload of a refusal before its error. The phone reads both by name. */
function answered({ error, code, ...rest }: CapabilityResponseMessage): unknown {
  const answer = { ...rest, ...(error === undefined ? {} : { error }), ...(code === undefined ? {} : { code }) };
  const payload = answer.payload as { scrollback?: string } | undefined;
  if (typeof payload?.scrollback !== 'string' || payload.scrollback.length <= 1000) return answer;
  return { ...answer, payload: { ...payload, scrollback: `${payload.scrollback.length} characters` } };
}

/** The app as the phone link is handed it. */
export function makeContext() {
  const sessionManager = Object.assign(new EventEmitter(), {
    ...terminals,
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
      list: () => orGone(app.world.projects ?? []),
      getById: (id: string) => orGone(app.world.projects ?? []).find((project) => project.id === id),
    },
    projectGroupRepo: { list: () => app.world.groups ?? [] },
    configManager: { getEffectiveConfig: (path?: string) => ({ ...DEFAULT_CONFIG, ...app.world.settings?.[path ?? 'none'] }) },
    boardEvents,
    sessionManager,
    terminalSubmit,
    get commandTerminalHistory() {
      const { earlier } = app.world;
      return earlier && { list: async (projectId: string) => {
        note({ earlierOf: projectId });
        return rowsOf(projectId, earlier);
      } };
    },
    get currentProjectId() { return app.world.openProject ?? null; },
  } as never;
  return { sessionManager, boardEvents, context };
}

/** What a log line has to begin with to be noted. */
const LOGGED = ['[mobile-bridge] Phone ', '[mobile-bridge] read-stream/subscribe ', '[mobile-bridge] move-task ', '[mobile-bridge] Command Terminal '];

export async function runPhone(world: World, granted: string[], steps: Step[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  Object.assign(app, { world: { ...world }, log: [], startMs: START_MS, waiting: [], certain: [], syncIds: [] });
  const real = { now: performance.now, log: console.log, warn: console.warn };
  performance.now = () => Date.now();
  const logs = (line: unknown): void => { if (LOGGED.some((start) => String(line).startsWith(start))) note({ logs: line }); };
  Object.assign(console, { log: logs, warn: logs });
  // Only a case with files has a disk.
  if ((globalThis as { portRecordFiles?: unknown }).portRecordFiles) addOpen();
  const restoreIds = countIds();
  const restoreTools = replaceTools();
  PATHS.configDir = '/config';
  // The real one sends no refusal.
  mobileBridgeReporter.report = (error, options) => {
    if (isUserConfigurationError(error)) return true;
    note({ report: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  mobileVerbReporter.report = (error, options) => {
    if (isUserConfigurationError(error)) return true;
    note({ fails: (error as Error).name, tags: options?.tags ?? {} });
    return true;
  };
  const watched = new Map<string, Set<() => void>>();
  const { sessionManager, boardEvents, context } = makeContext();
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
  const listeners = (): number => sessionManager.eventNames().reduce((sum, name) => sum + sessionManager.listenerCount(name), 0);
  const ofTheFeeds = listeners();
  const registrations = new PushRegistrationStore();
  const session = {
    deviceId: 'phone-1',
    isEstablished: true,
    relayDialId: null,
    capabilities: new Set(granted),
    sendMessage: (message: BridgeMessage) => {
      const { byteLength } = encodeMessage(message);
      note({ tells: byteLength > 100_000 ? 'something large' : told(message) });
    },
  };
  const subscriptions = new SubscriptionRegistry();
  const uploads = new UploadStore();
  if (world.hostFails !== undefined) Object.assign(uploads, { agentPathFor: async () => ({ kind: 'not-on-host', reason: world.hostFails }) });
  const router = new CapabilityRouter();
  const phone = session as unknown as BridgeSession;
  const handlers: Partial<Record<CapabilityVerb, CapabilityHandler>> = {
    'read-board': (request) => handleReadBoard(request, phone, context, subscriptions, words, places, registrations),
    'read-diff': (request) => handleReadDiff(request, phone, context, subscriptions, diffWatcher),
    'read-stream': (request) => handleReadStream(request, phone, context, subscriptions),
    'interactive-terminal': async (request) => handleInteractiveTerminal(request, context, subscriptions),
    'answer-permission-prompt': async (request) => handleAnswerPermissionPrompt(request, context),
    'send-user-message': (request) => handleSendUserMessage(request, phone, context, uploads),
    'move-task': (request) => handleMoveTask(request, context),
    'start-session': (request) => handleStartSession(request, context),
    'pause-session': (request) => handlePauseSession(request, context),
    'board-tool-read': (request) => handleBoardTool(request, phone, context, uploads),
    'board-tool-write': (request) => handleBoardTool(request, phone, context, uploads),
    'register-push': async (request) => handleRegisterPush(request, phone, registrations),
    'command-terminal': (request) => handleCommandTerminal(request, context),
    'upload-attachment': (request) => handleUploadAttachment(request, phone, context, uploads),
  };
  for (const [verb, handler] of Object.entries(handlers)) router.register(verb as CapabilityVerb, handler);
  const window = { isDestroyed: () => false, webContents: { isDestroyed: () => false, send: () => undefined } } as never;

  let requests = 0;
  for (const [what, first, second, third] of steps) {
    if (what === 'asks') {
      requests += 1;
      const requestId = `r${requests}`;
      const request = { type: 'capability-request', requestId, verb: first as CapabilityVerb, payload: second } as never;
      void router.dispatch(request, phone).then((answer) => { note({ answers: answered(answer) }); });
    } else if (what === 'now') Object.assign(app.world, first);
    else if (what === 'wait') {
      for (let passed = 0; passed < (first as number); passed += 100) {
        mock.timers.tick(100);
        await settle();
      }
    } else if (what === 'gives') app.waiting.shift()?.resolve(first);
    else if (what === 'fails') app.waiting.shift()?.reject(failureOf(first as string, second as string));
    else if (what === 'certain') app.certain.shift()?.();
    else if (what === 'deletes') await files.rm(first as string);
    else if (what === 'registrations') {
      note({ registrations: registrations.list().map((entry) => ({ ...entry, registeredAt: Date.parse(entry.registeredAt) - START_MS })) });
    } else if (what === 'board') boardEvents.emitBoardChanged({ projectId: first as string, change: second as BoardChange, ids: third as string[] });
    else if (what === 'board-large') boardEvents.emitBoardChanged({ projectId: 'p1', change: 'task-updated', ids: ['x'.repeat(first as number)] });
    else if (what === 'words') createProgressCallback(window, first as string)(second as string);
    else if (what === 'queue-changed') sessionManager.emit('queue-changed');
    else if (what === 'files-change') for (const listener of [...(watched.get(first as string) ?? [])]) listener();
    else if (what === 'link') session.isEstablished = first as boolean;
    else if (what === 'keys') note({ keys: [...subscriptions.keys()].sort() });
    else if (what === 'emits') sessionManager.emit(first as string, ...(second as unknown[]));
    else if (what === 'spans') note({ spans: takeRequestSpans('phone-1', first as string) });
    else if (what === 'listeners') note({ listeners: listeners() - ofTheFeeds });
    else if (what === 'leaves') subscriptions.dispose();
    else throw new Error(`no step is called ${what}`);
    await settle();
  }
  subscriptions.dispose();
  words.dispose();
  places.dispose();
  for (const taskId of Object.keys(getInFlightSpawnProgress())) clearSpawnProgress(window, taskId);
  resetPullRequestChecksForTest();
  for (let request = 1; request <= requests; request += 1) takeRequestSpans('phone-1', `r${request}`);
  uploads.clear();
  restoreIds();
  restoreTools();
  performance.now = real.now;
  Object.assign(console, { log: real.log, warn: real.warn });
  mock.timers.reset();
  return app.log;
}
