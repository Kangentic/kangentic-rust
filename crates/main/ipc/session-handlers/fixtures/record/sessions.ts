// The messages about sessions, and what the app does when a session tells something. The session manager is an event
// emitter whose answers are made up, and so is what other files do with a task: its pause, its resume and its move.
import { EventEmitter } from 'node:events';
import { noteLaunchNotSignedIn } from '../../../../../../src/main/accounts/account-service';
import { MessageTrailTracker } from '../../../../../../src/main/agent/message-trail-tracker';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { trackEvent } from '../../../../../../src/main/analytics/analytics';
import { trackFeatureUsed, trackMilestone } from '../../../../../../src/main/analytics/usage';
import { registerArtifactDetection } from '../../../../../../src/main/artifacts/artifact-detection';
import { supersedeMessageDeliveries } from '../../../../../../src/main/automations/turn-end/turn-end-passes';
import { projectDbs } from '../../../../../../src/main/db/database';
import { captureGitChurn, resolveDefaultBaseBranch } from '../../../../../../src/main/ipc/handlers/git-stats-capture';
import { isSessionInOwnCall } from '../../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { persistPtyGrid } from '../../../../../../src/main/ipc/handlers/session-grid-persistence';
import { captureSessionMetrics, readTranscriptToolResultTokens, refineTranscriptTokens, refineTranscriptToolCounts } from '../../../../../../src/main/ipc/handlers/session-metrics';
import { pauseTaskSession } from '../../../../../../src/main/ipc/handlers/session-pause';
import { reconcileTaskSessionRef } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { resumeTaskSession } from '../../../../../../src/main/ipc/handlers/session-resume';
import { abortInFlightResume, registerResumeController, releaseResumeController } from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import { resumeTaskOnOpen } from '../../../../../../src/main/ipc/handlers/session-resume-on-open';
import { forgetTranscriptPath, persistHookTranscriptPath, persistTranscriptPath } from '../../../../../../src/main/ipc/handlers/session-transcript-path';
import * as sessions from '../../../../../../src/main/ipc/handlers/sessions';
import { handleTaskMove } from '../../../../../../src/main/ipc/handlers/task-move';
import { notifySpawnBlocked } from '../../../../../../src/main/ipc/helpers';
import { readQueueSnapshot } from '../../../../../../src/main/ipc/helpers/queue-snapshot';
import { markResumeMiss } from '../../../../../../src/main/ipc/helpers/resume-miss';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { broadcast } from '../../../../../../src/main/pop-out/window-broadcast';
import { autoLinkPRForTask, linkPR, recordPushedBranchForSession } from '../../../../../../src/main/pr/pr-linking';
import { prReporter } from '../../../../../../src/main/pr/pr-report';
import { reportPtyPortFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { AgentCommandTooLongError } from '../../../../../../src/main/pty/spawn/agent-start-refused';
import { collectRemoteTargets } from '../../../../../../src/main/retrieval/remote-targets';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { startParkedStop } from '../../../../../../src/main/stop-script/parked-stop-service';
import { presentLinkPaths, revealLinkPath } from '../../../../../../src/main/terminal-links/link-path-service';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import { registerWorkflowSessionRefresh } from '../../../../../../src/main/workflows/workflow-session-refresh';
import { deepMergeConfig } from '../../../../../../src/shared/config/object-utils';
import { RefusalError } from '../../../../../../src/shared/error-reporting/refusal';
import { DEFAULT_CONFIG, type AppConfig, type Session, type Task } from '../../../../../../src/shared/types';
import { closeDatabase, contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { EXECUTING, PLANNING, session as record, task } from '../../../../db/repositories/fixtures/record/harness';
import { Messages, provideElectron } from '../../../task-handlers/fixtures/record/messages';

type Values = Record<string, unknown>;

/** What a resume does before it ends. */
interface ResumeAnswer { failed?: boolean; nothing?: 'live' | 'start_failed'; refuses?: string; throws?: string; session?: string }

/** The project whose rows these are. */
const projectOf = (rows: unknown) => [...projectDbs].find(([, database]) => database === (rows as { db: unknown }).db)?.[0] ?? null;

/** The names a file keeps to itself. */
const inside = (module: object) => module as unknown as Record<string, unknown>;

export function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  (inside(sessions).sessionStartTimes as Map<string, number>).clear();
  (inside(sessions).sessionSpawnAnalyticsFired as Set<string>).clear();
  const find = (id: string) => ((fake.quiet('sessions') ?? []) as Session[]).find((session) => session.id === id);
  const by = (name: string) => (id: string) => fake.quiet(name, id) ?? undefined;
  /** What the app keeps of all sessions, or of those of one project. */
  const kept = (name: string) => ({ all: () => fake.ask('read', name, null) ?? {}, of: (projectId: string) => fake.ask('read', name, projectId) ?? {} });
  const [usage, activity, reasons, events] = ['usage', 'activity', 'reasons', 'events'].map(kept);
  const manager = Object.assign(new EventEmitter(), {
    listSessions: () => (fake.quiet('sessions') ?? []) as Session[],
    getSession: find,
    getSessionProjectId: (id: string) => find(id)?.projectId ?? by('project-of')(id),
    getSessionTaskId: (id: string) => find(id)?.taskId,
    getSessionAgentName: by('agent-name'),
    getSessionPermissionMode: by('permission-mode'),
    getSessionPathContext: (id: string) => fake.quiet('path-context', id) ?? null,
    spawn: (input: object) => fake.later('spawn', input),
    kill: (id: string) => { fake.ask('kill', id); },
    suspend: (id: string, options?: { suspendedBy?: string }) => fake.later('suspend', id, options?.suspendedBy ?? null),
    removeByTaskId: (taskId: string, { keepShellPanes }: { keepShellPanes: boolean }) => { fake.ask('remove-of-task', taskId, keepShellPanes); },
    getScrollback: (id: string) => fake.later('scrollback', id),
    getScrollbackForRenderer: (id: string, pageId: number, requestId: number) => fake.later('scrollback-for-page', id, pageId, requestId),
    // The caches of the idle pause and the exit are read without a word.
    getUsageCache: () => fake.quiet('used') ?? usage.all(), getUsageCacheForProject: usage.of,
    getActivityCache: () => fake.quiet('active') ?? activity.all(), getActivityCacheForProject: activity.of,
    getActivityReasonsCache: reasons.all, getActivityReasonsCacheForProject: reasons.of,
    getEventsCache: events.all, getEventsCacheForProject: events.of,
    getFocusedSessions: () => new Set((fake.quiet('focused') ?? []) as string[]),
    setFocusedSessions: (ids: string[], pageId: number) => { fake.ask('set-focused', ids, pageId); },
    setMountedSessions: (ids: string[], pageId: number) => { fake.ask('set-mounted', ids, pageId); },
    clearFocusedSessionsFor: (pageId: number) => { fake.ask('clear-focused', pageId); },
    attachRendererPort: (pageId: number) => { fake.ask('attach-port', pageId); },
    detachRendererPort: (pageId: number) => { fake.ask('detach-port', pageId); },
    isTaskOpen: (id: string) => fake.quiet('task-open', id) ?? false,
    getPendingDraft: (id: string) => fake.quiet('draft', id) ?? undefined,
    getOpenWork: (id: string) => ({ backgroundShells: fake.quiet('shells', id) ?? [] }),
    getToolCallCount: (id: string) => fake.quiet('tool-calls', id) ?? 0,
    getRawScrollback: (id: string) => fake.later('raw-scrollback', id).then((text) => text ?? ''),
    launchOutputClass: async (id: string) => (await fake.later('output-class', id)) ?? undefined,
    noteAgentExitedAtStart: (id: string) => { fake.ask('note-exited-at-start', id); },
    markStartBlocked: (id: string, reason: string) => { fake.ask('mark-start-blocked', id, reason); },
    launchRetryReporter: (id: string) => (outcome: string) => { fake.ask('retry-outcome', id, outcome); },
    mayRetryLaunch: async (id: string) => (await fake.later('may-retry', id)) ?? true,
    retireAgentlessSession: (id: string) => { fake.ask('retire', id); },
    retireRefusedStart: (id: string) => { fake.ask('retire-refused', id); },
    parkFailedLaunch: (id: string) => fake.ask('park-launch', id) ?? true,
    shellDiedBeforeLaunch: (id: string) => fake.quiet('shell-died', id) ?? false,
  });
  const settings = (changes: unknown) => deepMergeConfig(structuredClone(DEFAULT_CONFIG), (changes ?? {}) as Partial<AppConfig>);
  const context = contextOf(fake, {}, {
    sessionManager: manager,
    configManager: { getEffectiveConfig: (path?: string) => settings(fake.quiet('effective', path ?? 'none')) },
    boardConfigManager: { getBoardProfiles: (path?: string | null) => fake.ask('profiles', path ?? null) ?? [] },
    boardEvents: { emitBoardChanged: (event: object) => { fake.ask('board-changed', event); } },
    terminalSubmitScheduler: { cancel: (taskId: string) => { fake.ask('cancel-keys', taskId); } },
  });
  Object.assign(inside(sessions).sessionHandlersReporter as object, { report: reportsTo(log, 'session_handlers') });
  Object.assign(prReporter, { report: reportsTo(log, 'pr') });

  let facts: ((sessionId: string, projectId: string) => unknown) | undefined;
  let readTrail: ((facts: object, cursor: number | null) => unknown) | undefined;
  let trails: EventEmitter | undefined;
  /** Hears the same events as the real one, whose recordings are those of `agent-core`. */
  class Tracker extends EventEmitter {
    constructor(parts: { sessionManager: EventEmitter; resolveSessionFacts: typeof facts; readTrail: typeof readTrail }) {
      super();
      facts = parts.resolveSessionFacts;
      readTrail = parts.readTrail;
      trails = this;
      const source = parts.sessionManager;
      source.on('event', (id: string, event: { type: string }) => { log(['trail', 'event', id, event.type]); });
      source.on('session-changed', (id: string) => { log(['trail', 'changed', id]); });
      source.on('session-removed', (id: string) => { log(['trail', 'removed', id]); });
      source.on('agent-session-id', (id: string, _taskId: string, _projectId: string, agentId: string) => { log(['trail', 'agent-id', id, agentId]); });
    }

    snapshot() { return fake.quiet('trails') ?? {}; }
  }
  const pages = new Set((fake.quiet('pages') ?? []) as number[]);
  const controllers = new Map<string, AbortController>();
  const { call } = retrievalClient;
  Object.assign(retrievalClient, { call: (method: string, parameters: unknown) => fake.later('worker', method, parameters) });
  const where = (place: unknown) => (place ? (place as { distro: string }).distro : null);
  const { get, getBySessionType } = agentRegistry;
  const agentIn = (known: string) => (name: string | undefined) => {
    const has = (fake.quiet(known, name) ?? null) as { names?: string | null; setup?: string | null; resume?: boolean; home?: boolean } | null;
    if (!has) return undefined;
    return {
      ...('names' in has ? { describeStartupFailure: (output: string) => { log(['names-failure', output]); return has.names; } } : {}),
      ...('setup' in has ? { identifyUserSetupFailure: (output: string) => { log(['names-setup', output]); return has.setup ? { line: has.setup } : null; } } : {}),
      locateSessionHistoryFile: async (id: string, cwd: string, place: unknown, path: string | null) => (await fake.later('locate', id, cwd, where(place), path)) ?? null,
      ...(has.resume ? { locateResumeHistoryFile: async (id: string, cwd: string, place: unknown) => (await fake.later('locate-resume', id, cwd, where(place))) ?? null } : {}),
      ...(has.home ? { runningHomeMayHoldConversation: async (id: string, place: unknown) => (await fake.later('home-may-hold', id, where(place))) ?? false } : {}),
    };
  };
  Object.assign(agentRegistry, { get: agentIn('agents'), getBySessionType: agentIn('agents-of-type') });

  const restore = replace({
    MessageTrailTracker: Tracker,
    registerArtifactDetection: () => {},
    registerWorkflowSessionRefresh: (source: EventEmitter) => {
      source.on('session-changed', (id: string) => { log(['refresh-workflow', 'changed', id]); });
      source.on('session-removed', (id: string) => { log(['refresh-workflow', 'removed', id]); });
      return () => {};
    },
    collectRemoteTargets: () => fake.quiet('targets') ?? [],
    noteLaunchNotSignedIn: (outputClass: string | undefined, accountId: string | null | undefined) => { log(['not-signed-in', outputClass ?? null, accountId ?? null]); },
    trackEvent: (name: string, values: object) => { fake.ask('track', name, values); },
    trackFeatureUsed: (feature: string) => { fake.ask('feature', feature); },
    trackMilestone: (step: string) => { fake.ask('milestone', step); },
    supersedeMessageDeliveries: (taskId: string) => { fake.ask('supersede', taskId); },
    isUnderWorkflowRecovery: (taskId: string) => fake.quiet('recovering', taskId) ?? false,
    isSessionInOwnCall: (id: string) => fake.quiet('own-call', id) ?? false,
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
    broadcast: (_window: unknown, channel: string, ...values: unknown[]) => { log(['broadcast', channel, ...values.map((value) => value ?? null)]); },
    withTaskLock: async (taskId: string, work: () => Promise<unknown>) => {
      await fake.later('lock', taskId);
      try {
        return await work();
      } finally {
        log(['unlock', taskId]);
      }
    },
    reconcileTaskSessionRef: (_context: unknown, projectId: string, taskId: string) => ({ liveSession: fake.ask('reconcile', projectId, taskId) ?? null }),
    persistPtyGrid: (_context: unknown, id: string, { cols, rows }: { cols: number; rows: number }, origin: string) => { log(['persist-grid', id, cols, rows, origin]); },
    persistTranscriptPath: (_context: unknown, id: string, used: { transcriptPath?: string }) => { log(['usage-path', id, used.transcriptPath ?? null]); },
    persistHookTranscriptPath: (_context: unknown, id: string, path: string) => { log(['hook-path', id, path]); },
    forgetTranscriptPath: (id: string) => { log(['forget-path', id]); },
    readTranscriptToolResultTokens: (_sessions: unknown, rows: unknown, id: string) => fake.later('tool-tokens', id, rows !== null),
    captureSessionMetrics: (_sessions: unknown, rows: unknown, _usage: unknown, ...values: unknown[]) => { fake.ask('capture-metrics', projectOf(rows), ...values); },
    refineTranscriptTokens: (_sessions: unknown, rows: unknown, ...values: unknown[]) => { fake.ask('refine-tokens', projectOf(rows), ...values); },
    refineTranscriptToolCounts: (_sessions: unknown, rows: unknown, ...values: unknown[]) => { fake.ask('refine-tool-counts', projectOf(rows), ...values); },
    captureGitChurn: ({ id }: Task, rows: unknown, _usage: unknown, recordId: string, path: string | null, base: string) => { fake.ask('churn', projectOf(rows), id, recordId, path, base); },
    resolveDefaultBaseBranch: (_context: unknown, path?: string | null) => fake.quiet('base-branch', path ?? 'none') ?? 'main',
    notifySpawnBlocked: (_context: unknown, { id }: Task, step: string, error: Error, projectId: string, startPath = 'board') => { fake.ask('spawn-blocked', id, step, error.message, projectId, startPath); },
    markResumeMiss: async (_context: unknown, failed: object) => (await fake.later('resume-miss', failed)) ?? 'not_a_miss',
    reportPtyPortFailure: () => { log(['port-failure']); },
    readQueueSnapshot: () => fake.quiet('queue') ?? { columns: [], global: [] },
    startParkedStop: (_context: unknown, projectId: string, taskId: string) => { fake.ask('parked-stop', projectId, taskId); },
    presentLinkPaths: (paths: string[], known: object) => fake.later('present-paths', paths, known),
    revealLinkPath: (path: string, known: object) => fake.later('reveal-path', path, known),
    autoLinkPRForTask: (_context: unknown, taskId: string, projectId: string) => { fake.ask('auto-link', taskId, projectId); },
    linkPR: (_context: unknown, options: object) => fake.later('link-pr', options),
    recordPushedBranchForSession: async (_context: unknown, id: string, branch: string) => { await fake.later('pushed-branch', id, branch); },
    pauseTaskSession: async (_context: unknown, taskId: string, options: { projectId?: string | null; suspendedBy?: string; stillEligible?: (session: Session) => boolean; onAccepted?: () => void }) => {
      const told = await fake.later('pause', taskId, options.projectId ?? null, options.suspendedBy ?? null, options.stillEligible !== undefined);
      if (told) return told;
      const live = fake.quiet('live', taskId) as Session | null | undefined;
      if (!live) return 'not-live';
      if (options.stillEligible && !options.stillEligible(live)) return 'declined';
      try {
        options.onAccepted?.();
      } catch (error) {
        log(['accept-failed', (error as Error).message]);
      }
      return 'paused';
    },
    resumeTaskSession: async (_context: unknown, taskId: string, options: { projectId?: string | null; resumePrompt?: string; startPath?: string; onFailed?: (error: unknown) => void; onNothingStarted?: (reason: string) => void }) => {
      const answer = ((await fake.later('resume', taskId, options.projectId ?? null, options.resumePrompt ?? null, options.startPath ?? null)) ?? {}) as ResumeAnswer;
      if (answer.failed) options.onFailed?.(new Error('It failed'));
      if (answer.nothing) options.onNothingStarted?.(answer.nothing);
      if (answer.refuses) throw new RefusalError(answer.refuses);
      if (answer.throws) throw new Error(answer.throws);
      return answer.session ? find(answer.session) : null;
    },
    resumeTaskOnOpen: async (_context: unknown, taskId: string, projectId?: string | null) => { await fake.later('resume-on-open', taskId, projectId ?? null); },
    handleTaskMove: async (_context: unknown, move: object, origin: string, projectId: string, path: string | null, options: object) => {
      const failure = await fake.later('move', move, origin, projectId, path, options);
      if (failure) throw Object.assign(new Error('database is locked'), { name: 'SqliteError', code: failure });
    },
  }, () => ({
    MessageTrailTracker, registerArtifactDetection, registerWorkflowSessionRefresh, collectRemoteTargets, noteLaunchNotSignedIn, trackEvent, trackFeatureUsed, trackMilestone, supersedeMessageDeliveries,
    isUnderWorkflowRecovery, isSessionInOwnCall, isShuttingDown, broadcast, withTaskLock, reconcileTaskSessionRef, persistPtyGrid, persistTranscriptPath, persistHookTranscriptPath, forgetTranscriptPath,
    readTranscriptToolResultTokens, captureSessionMetrics, refineTranscriptTokens, refineTranscriptToolCounts, captureGitChurn, resolveDefaultBaseBranch, notifySpawnBlocked, markResumeMiss, reportPtyPortFailure,
    readQueueSnapshot, startParkedStop, presentLinkPaths, revealLinkPath, autoLinkPRForTask, linkPR, recordPushedBranchForSession, pauseTaskSession, resumeTaskSession, resumeTaskOnOpen, handleTaskMove,
  }));

  const messages = new Messages(() => sessions.registerSessionHandlers(context));
  /** A page as the ports need it: it can stop to listen, and get a port. */
  const pageOf = (id: number) => {
    const page = messages.page(id) as Record<string, unknown>;
    page.removeListener ??= (event: string, then: () => void) => {
      const waits = (messages as unknown as { waits: Map<number, Map<string, Array<{ then: () => void }>>> }).waits.get(id)!;
      waits.set(event, (waits.get(event) ?? []).filter((wait) => wait.then !== then));
    };
    page.postMessage ??= (channel: string) => {
      const answer = fake.ask('post-port', id, channel) as { closes?: boolean } | null;
      if (answer?.closes) page.isDestroyed = () => true;
      if (answer) throw new Error('The page is gone');
    };
    return page;
  };
  class MessageChannelMain { port1 = { close: () => { log(['close-port']); } }; port2 = {}; }
  provideElectron({ MessageChannelMain, webContents: { fromId: (id: number) => (pages.has(id) ? pageOf(id) : undefined) } });
  const { log: say, warn, error } = console;
  Object.assign(console, { log: () => {}, warn: () => {}, error: () => {} });
  return {
    end: () => {
      restore();
      for (const [name, controller] of controllers) releaseResumeController(name, controller);
      Object.assign(retrievalClient, { call });
      Object.assign(agentRegistry, { get, getBySessionType });
      Object.assign(console, { log: say, warn, error });
      projectDbs.clear();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    'close-window': () => { world.windowGone = true; },
    send: (channel: string, ...values: unknown[]) => { pageOf(1); return messages.send({ id: 1 }, channel, ...values); },
    from: (page: { id: number; gone?: boolean }, channel: string, ...values: unknown[]) => { pageOf(page.id); return messages.send(page, channel, ...values); },
    leave: (pageId: number, event: string) => { messages.leave(pageId, event); },
    /** Something the session manager tells. */
    tell: (event: string, ...values: unknown[]) => { manager.emit(event, ...values.map((value) => value ?? undefined)); },
    refused: (id: string, session: Session) => { manager.emit('agent-start-refused', id, session, new AgentCommandTooLongError()); },
    'own-call-reason': (id: string, state: string, reason: object) => sessions.markOwnCallIdle(id, state as never, reason as never),
    'trail-facts': (id: string, projectId: string) => facts!(id, projectId),
    'read-trail': (known: object, cursor: number | null) => readTrail!(known, cursor),
    'trail-changed': (id: string, trail: object[], projectId: string) => { trails!.emit('trail', id, trail, projectId); },
    // Another resume of the task begins, ends, or is called off with every other.
    resume: (taskId: string) => { const controller = new AbortController(); controllers.set(taskId, controller); registerResumeController(taskId, controller); },
    'resume-over': (taskId: string) => { releaseResumeController(taskId, controllers.get(taskId)!); },
    'was-stopped': (taskId: string) => controllers.get(taskId)!.signal.aborted,
    'stop-resumes': (taskId: string) => { abortInFlightResume(taskId); },
    rows: (project: string, query: string) => projectDbs.get(project)!.prepare(query).all(),
    execute: (project: string, statement: string) => { projectDbs.get(project)!.exec(statement); },
    'close-database': (project: string) => { closeDatabase(project); },
  };
}

const failed = (message: string) => ({ $throws: message });
const later = (milliseconds: number, value: unknown = null) => ({ $after: milliseconds, $value: value });
const live = (id: string, changes: Partial<Session> = {}): Session => ({
  id, taskId: 't', projectId: 'p', pid: null, status: 'running', shell: 'bash', cwd: '/p', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});
const send = (channel: string, ...values: unknown[]): Call => ['send', channel, ...values];
const tell = (event: string, ...values: unknown[]): Call => ['tell', event, ...values];
const OPEN = { open: { id: 'p', path: '/p' }, projects: [{ id: 'p', path: '/p' }, { id: 'q', path: '/q' }], sql: { p: [], q: [] } as Record<string, string[]> };
const CARD = task('t', { display_id: 1, title: 'Fix it', swimlane_id: PLANNING });

// The messages that ask something of one session or of a task.
const caches = ['session:getUsage', 'session:getActivity', 'session:getActivityReasons', 'session:getEventsCache'];
const CONTEXT = { projectId: 'p', commandCwd: '/p', shell: 'bash', cliTarget: null };
const REMOTE = { agent: { executionServers: { opencode: { url: 'http://box.example.com:4096', auth: { kind: 'none' } } }, execution: { opencode: { mode: 'remote', workingDirectory: '/srv' }, codex: { mode: 'remote', workingDirectory: '/srv' } } } };
const LINKS: Call[] = ['a', 'b', 'c', 'd', 'e', 'gone'].flatMap((id): Call[] => [send('session:resolveLinkPaths', id, ['x.ts', 'y.ts']), send('session:revealLinkPath', id, 'x.ts')]);
const ROWS_LEFT: Call = ['rows', 'p', 'SELECT id, status, exit_code, exited_at, suspended_by FROM sessions ORDER BY id'];
const TASK_LEFT: Call = ['rows', 'p', 'SELECT id, session_id FROM tasks'];
const ASKED = { taskId: 't', projectId: 'x', command: 'claude', cwd: '/p', startPath: 'board' };
const SUMMARY = { sessionId: 's', totalCostUsd: 1, designAgentCostUsd: 0, totalInputTokens: 1, totalOutputTokens: 1, modelDisplayName: '', durationMs: 1, toolCallCount: 0, compactionCount: 0, linesAdded: 0, linesRemoved: 0, filesChanged: 0, taskCreatedAt: 't', startedAt: 't', exitedAt: null, exitCode: null, toolBreakdown: [] };
const MESSAGES: Array<[World, Call[]]> = [
  [{ ...OPEN, answers: { spawn: { $each: [live('s'), failed('No room')] } } }, [
    send('session:spawn', { taskId: 't', projectId: 'x', command: 'claude', cwd: '/p', startPath: 'open', openingPrompt: 'typed', sessionIdCreation: 'failed', resumeEvidence: { turns: 'yes', agentReport: 'none', transcript: 'missing', cwd: 'same' } }), send('session:spawn', ASKED, 'q'),
  ]],
  [{}, [send('session:spawn', ASKED), send('session:spawn', ASKED, ''), send('session:reconcile', 't'), send('session:getSummary', 't'), send('session:listSummaries'), send('session:reset', 't'), send('task:resolvePr', 't')]],
  [{ ...OPEN, answers: { sessions: [live('s'), live('terminal', { taskId: '', transient: true })], kill: { $each: [null, null, failed('It stays')] }, lock: later(5) } }, [send('session:kill', 's'), ['tick', 5], send('session:kill', 'terminal'), send('session:kill', 'gone')]],
  [{ ...OPEN, answers: { scrollback: 'text', 'scrollback-for-page': { sentToPort: true } } }, [send('session:getScrollback', 's'), send('session:getScrollback', 's', 7), ['from', { id: 2 }, 'session:getScrollback', 's', 0]]],
  [{ ...OPEN, answers: { read: {} } }, caches.flatMap((channel) => [send(channel), send(channel, 'q'), send(channel, '')])],
  [{ ...OPEN, answers: { reconcile: { $by: { p: null, q: live('s', { projectId: 'q' }) } } } }, [send('session:reconcile', 't'), send('session:reconcile', 't', 'q'), send('session:reconcile', 't', null), send('session:reconcile', 't', '')]],
  [{ ...OPEN, answers: {
    'path-context': { $by: { a: CONTEXT, b: { ...CONTEXT, projectId: 'gone' }, c: CONTEXT, d: { ...CONTEXT, cliTarget: { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev' } }, e: CONTEXT } }, 'agent-name': { $by: { a: 'claude', b: 'opencode', c: 'codex', e: 'opencode' } }, effective: { $by: { '/p': REMOTE } },
    'present-paths': [true, false], 'reveal-path': true,
  } }, LINKS],
  [{ ...OPEN, answers: { worker: { t: SUMMARY }, 'tool-tokens': { Bash: 12 }, 'project-of': { $by: { s: 'p' } }, trails: { s: [] } }, sql: { p: [CARD, record('s', 't', { total_cost_usd: 1.5, total_input_tokens: 10, total_output_tokens: 20 })] } }, [
    send('session:getSummary', 't'), send('session:getSummary', 'none'), send('session:listSummaries'), send('session:getToolResultTokens', 's'), send('session:getToolResultTokens', 'gone'), send('session:getMessageTrails'),
  ]],
  [{ ...OPEN, answers: { pause: 'paused', resume: { $each: [{}, { session: 's' }, { refuses: 'No' }] }, sessions: [live('s')], 'resume-on-open': failed('It is gone') } }, [
    send('session:suspend', 't'), send('session:suspend', 't', 'q'), send('session:resume', 't'), send('session:resume', 't', 'Go on', 'q'), send('session:resume', 't', '', null), send('session:resumeOnOpen', 't'), send('session:resumeOnOpen', 't', 'q'),
  ]],
  [{ ...OPEN, sql: { p: [CARD, record('old', 't', { status: 'exited', started_at: '2026-11-01T00:00:00.000Z' }), record('s', 't', { status: 'running' }), "UPDATE tasks SET session_id = 's'"] }, answers: { lock: later(5) } }, [
    ['resume', 't'], send('session:reset', 't'), ['was-stopped', 't'], ['tick', 5], ROWS_LEFT, TASK_LEFT, send('session:reset', 't', 'p'), ['tick', 5], send('session:reset', 'none'), ['tick', 5], ROWS_LEFT,
  ]],
  [{ ...OPEN, sql: { p: [CARD] } }, [send('session:reset', 't'), TASK_LEFT]],
  [{ ...OPEN, sql: { p: [CARD, record('s', 't', { status: 'running' }), "UPDATE tasks SET session_id = 's'"] }, answers: { kill: failed('It stays') } }, [send('session:reset', 't'), ROWS_LEFT, TASK_LEFT]],
  [{ ...OPEN, answers: { 'link-pr': { $each: [{ status: 'linked', task: null, message: 'Linked' }, { status: 'unchanged', task: null }, { status: 'not-found', task: null, message: 'None' }, failed('No network')] } } }, [
    send('task:resolvePr', 't'), ['from', { id: 2 }, 'task:resolvePr', 't', 'q'], send('task:resolvePr', 't', null), send('task:resolvePr', 't'), send('task:resolvePr', 't', ''),
  ]],
  // The same path, printed by two sessions that work in two folders.
  [{ ...OPEN, answers: { 'path-context': { $by: { a: CONTEXT, b: { ...CONTEXT, commandCwd: '/p/.kangentic/worktrees/1' } } }, 'present-paths': [true], 'reveal-path': true } }, ['a', 'b', 'a'].flatMap((id): Call[] => [
    send('session:resolveLinkPaths', id, ['x.ts']), send('session:revealLinkPath', id, 'x.ts'),
  ])],
];

// The pages: their terminals' ports, and what is shown to them at once or a little later.
const PORTS: Array<[World, Call[]]> = [
  [{ answers: { pages: [2, 3] } }, [
    send('pty:portRequest'), send('pty:portRequest'), ['leave', 1, 'render-process-gone'], ['leave', 1, 'destroyed'], send('pty:portRequest'), ['leave', 1, 'destroyed'], ['leave', 1, 'render-process-gone'],
    ['from', { id: 2, gone: true }, 'pty:portRequest'], ['from', { id: 2 }, 'session:setMounted', ['a', 'b']], ['leave', 2, 'destroyed'], tell('renderer-ports-lost', [3, 4, 2]), ['leave', 3, 'destroyed'],
  ]],
  [{ answers: { 'post-port': { $each: [{ closes: false }, null, { closes: true }] } } }, [send('pty:portRequest'), ['leave', 1, 'destroyed'], send('pty:portRequest'), ['from', { id: 2 }, 'pty:portRequest']]],
  [{}, [send('session:setFocused', ['a']), send('session:setFocused', []), send('session:setMounted', []), ['leave', 1, 'destroyed'], send('session:setFocused', ['b'])]],
];

const event = (type: string, detail = 'x') => ({ ts: 1, type, detail });
const used = (cost: number, transcriptPath?: string) => ({ contextWindow: { usedPercentage: 1, usedTokens: 1, cacheTokens: 0, totalInputTokens: 1, totalOutputTokens: 1, contextWindowSize: 200000 }, cost: { totalCostUsd: cost, totalDurationMs: 1 }, model: { id: 'claude-opus-4-5', displayName: 'Opus 4.5' }, ...(transcriptPath ? { transcriptPath } : {}) });
const IDLES_NOW = { kind: 'idle', since: 1 };
const WORKS = { kind: 'turn-active' };
const SHOWN = [live('a'), live('b', { taskId: 'u', projectId: 'q' }), live('terminal', { taskId: '', transient: true })];
const ACTIVITIES: Call[] = ['a', 'b', 'terminal', 'gone'].flatMap((id): Call[] => [
  tell('activity', id, 'idle', IDLES_NOW), tell('activity', id, 'thinking', WORKS), tell('activity', id, 'permission', { kind: 'permission', since: 1 }), tell('activity-reason', id, 'idle', IDLES_NOW),
]);
const EVERYTHING: Call[] = [
  tell('pty-resize', 'a', 80, 24, 'mobile'), tell('pty-resize', 'a', 81, 25), tell('first-output', 'a'), tell('first-output', 'gone'), tell('usage', 'a', used(1, '/a.jsonl')), tell('usage', 'b', used(2)), tell('usage', 'b', used(3)),
  tell('event', 'a', event('tool_start')), tell('event', 'b', event('tool_start')), tell('event', 'b', event('tool_end')), tell('event', 'terminal', event('prompt')), tell('transcript-path', 'a', '/a.jsonl'),
  ['trail-changed', 'a', [{ uuid: 'u', ts: 1, text: 'Hi' }], 'p'], ['tick', 1999], ['tick', 1], ['tick', 2000],
];
const PUSHES: Array<[World, Call[]]> = [
  [{ ...OPEN, answers: { sessions: SHOWN, focused: ['a'] } }, [...EVERYTHING, tell('usage', 'b', used(4)), tell('event', 'b', event('idle')), send('session:setFocused', ['b']), ['tick', 2000], tell('usage', 'b', used(5)), ['tick', 1000], tell('usage', 'terminal', used(6)), ['tick', 1000], ['tick', 1000]]],
  // What a removed session still had to be told is dropped.
  [{ ...OPEN, answers: { sessions: SHOWN, focused: [] } }, [
    tell('usage', 'a', used(1)), tell('event', 'a', event('idle')), tell('event', 'b', event('idle')), tell('event', 'a', event('prompt')), tell('usage', 'b', used(2)), tell('session-removed', 'a', live('a')), ['tick', 2000],
  ]],
  [{ ...OPEN, answers: { sessions: SHOWN } }, [tell('usage', 'a', used(1)), tell('event', 'a', event('idle')), ['close-window'], ['tick', 2000], ...EVERYTHING, ...ACTIVITIES, tell('session-removed', 'a', live('a')), tell('session-changed', 'a', live('a', { status: 'exited' })), tell('exit', 'a', 0, false), ['tick', 2000]]],
  [{ ...OPEN, answers: { sessions: SHOWN, 'own-call': { $by: { a: true, terminal: true } } } }, [...ACTIVITIES, ['own-call-reason', 'a', 'idle', IDLES_NOW], ['own-call-reason', 'a', 'idle', WORKS], ['own-call-reason', 'a', 'thinking', IDLES_NOW], ['own-call-reason', 'b', 'idle', IDLES_NOW]]],
  // What comes after a push waits its own two seconds.
  [{ ...OPEN, answers: { sessions: SHOWN, focused: [] } }, [tell('event', 'b', event('prompt')), ['tick', 1000], tell('event', 'b', event('idle')), ['tick', 1000], tell('event', 'b', event('prompt')), ['tick', 1000], ['tick', 1000]]],
  // A session beside the board looks for no pull request, even for a task.
  [{ ...OPEN, answers: { sessions: [live('a', { transient: true })] } }, [tell('activity', 'a', 'idle', IDLES_NOW)]],
];

const QUEUED = (count: number) => ({ columns: [], global: Array.from({ length: count }, (_, index) => ({ sessionId: `s${index}`, taskId: 't', projectId: 'p', projectName: 'Project', title: null, displayId: null })) });
const QUEUE: Array<[World, Call[]]> = [
  [{ answers: { queue: QUEUED(1) } }, [
    send('session:queueSnapshot'), tell('queue-changed'), ['tick', 50], tell('queue-changed'), tell('session-changed', 'a', live('a', { status: 'exited' })), ['tick', 50], ['tick', 100], tell('session-removed', 'a', live('a')), ['tick', 100],
    ['now', 'queue', QUEUED(2)], tell('queue-changed'), ['tick', 100], ['now', 'queue', failed('The rows are gone')], tell('queue-changed'), ['tick', 100], send('session:queueSnapshot'),
  ]],
  [{ answers: { 'shutting-down': true, queue: QUEUED(1) } }, [tell('queue-changed'), ['tick', 100]]],
  [{ answers: { queue: QUEUED(1) } }, [tell('queue-changed'), ['close-window'], ['tick', 100]]],
  // The last one that waited has started.
  [{ answers: { queue: QUEUED(1) } }, [tell('queue-changed'), ['tick', 100], ['now', 'queue', QUEUED(0)], tell('queue-changed'), ['tick', 100], tell('queue-changed'), ['tick', 100]]],
  // Nothing waits, which every page assumes.
  [{}, [tell('queue-changed'), ['tick', 100]]],
];

// How a session comes to run, what is counted of it, and its row.
const started = (id: string, changes: Partial<Session> = {}) => tell('session-changed', id, live(id, changes));
const STATUSES: Call = ['rows', 'p', 'SELECT id, status FROM sessions ORDER BY id'];
const IN_WORKTREE = task('t', { display_id: 1, swimlane_id: PLANNING, worktree_path: '/w', profile_id: 'fast' });
const STARTS: Array<[World, Call[]]> = [
  [{ ...OPEN, sql: { p: [IN_WORKTREE, record('s', 't', { status: 'queued' }), record('x', 't', { status: 'queued', agent_session_id: 'by-agent' })] }, answers: { sessions: [live('s'), live('by-agent'), live('no-row', { taskId: 'none' })], 'agent-name': 'claude', 'permission-mode': { $by: { s: 'acceptEdits' } } } }, [
    started('s', { status: 'queued' }), STATUSES, started('s'), started('s'), STATUSES, started('by-agent'), STATUSES, started('no-row', { taskId: 'none' }), started('gone', { taskId: '' }),
  ]],
  [{ ...OPEN, sql: { p: [CARD, record('s', 't', { status: 'suspended' })] }, answers: { sessions: [live('s'), live('terminal', { taskId: '', transient: true })], 'agent-name': { $by: { s: 'codex', terminal: 'claude' } } } }, [
    started('s'), STATUSES, started('terminal', { taskId: '', transient: true }), started('unnamed'), tell('exit', 'unnamed', 0, false),
  ]],
  // Its task has a newer session, of a column with a conversation of its own.
  [{ ...OPEN, sql: { p: [CARD, record('s', 't', { status: 'queued' }), record('review', 't', { status: 'queued', isolated_swimlane_id: EXECUTING, started_at: '2026-12-03T00:00:00.000Z' })] }, answers: { sessions: [live('s')], 'agent-name': 'claude' } }, [started('s'), STATUSES]],
  [{ ...OPEN, sql: { p: [IN_WORKTREE] }, answers: { sessions: [live('s')], 'agent-name': 'claude', 'shutting-down': true } }, [started('s')]],
  [{ ...OPEN, answers: { sessions: [live('s', { projectId: 'nowhere' })], 'agent-name': 'claude' } }, [started('s', { projectId: 'nowhere' })]],
  // How long it ran counts from the first time it was told to run.
  [{ ...OPEN, answers: { sessions: [live('s')], 'agent-name': 'claude' } }, [started('s'), ['tick', 5000], started('s'), ['tick', 3000], tell('exit', 's', 0, true)]],
  // Names that are there and empty.
  [{ ...OPEN, answers: { sessions: [live('s'), live('x')], 'agent-name': { $by: { s: 'claude', x: '' } }, 'permission-mode': { $by: { s: '' } } } }, [started('s'), started('x')]],
  // The conversation an agent opened by itself.
  [{ ...OPEN, sql: { p: [CARD, record('s', 't', { status: 'running', agent_session_id: 'old' })] }, answers: { sessions: [live('s')], worker: { previews: [], cursor: 12, usedFallback: false, artifactLinks: [] } } }, [
    tell('agent-session-id', 's', 't', 'p', 'new'), ['rows', 'p', 'SELECT id, agent_session_id FROM sessions'], tell('agent-session-id', 's', 't', 'nowhere', 'new'), ['trail-facts', 's', 'p'], ['trail-facts', 'none', 'p'], ['trail-facts', 's', 'nowhere'],
    ['read-trail', { sessionType: 'claude_agent', agentSessionId: 'new', cwd: '/p', cliTarget: null, transcriptPath: null }, 12],
  ]],
  [{ answers: { targets: [{ adapter: 'opencode', targets: [['/p', { url: 'http://box.example.com:4096', auth: { kind: 'none' }, workingDirectory: null }]] }], worker: { previews: [], cursor: 3, usedFallback: false, artifactLinks: [] } } }, [
    ['read-trail', { sessionType: 'opencode_agent', agentSessionId: 'new', cwd: '/p', cliTarget: null, transcriptPath: null }, null],
  ]],
  [{ ...OPEN, sql: { p: [CARD, record('s', 't', { cli_target: '{"kind":"wsl","distro":"Ubuntu","homeLinux":"/home/dev"}', transcript_path: '/t.jsonl', agent_session_id: 'a' })] } }, [['trail-facts', 's', 'p'], ['trail-facts', 'a', 'p']]],
];

// A session that idles too long.
const idle = (id: string, taskId = 't'): Call => tell('idle-timeout', id, taskId, 15);
const IDLE = { ...OPEN, answers: { sessions: [live('s')], live: { $by: { t: live('s') } }, active: { s: 'idle' } } };
export const idling = (changes: Values): [World, Call[]] => [{ ...IDLE, answers: { ...IDLE.answers, ...changes } }, [idle('s'), idle('s'), ['tick', 5], idle('s'), ['tick', 5]]];
const IDLES: Array<[World, Call[]]> = [
  idling({}), idling({ pause: later(5) }), idling({ pause: failed('The rows are kept') }), idling({ pause: 'not-live' }), idling({ 'task-open': true }), idling({ active: { s: 'thinking' } }), idling({ active: {} }), idling({ active: { s: 'permission' } }),
  idling({ draft: ' \n' }), idling({ draft: ' x' }), idling({ shells: [{ id: '1' }] }), idling({ live: live('other') }), idling({ recovering: true }), idling({ recovering: { $each: [false, true] } }),
  idling({ sessions: [live('s', { workflowId: 'w', transient: true, taskId: '' })] }), idling({ sessions: [live('s', { designAgentFor: 't', transient: true, taskId: '' })] }), idling({ sessions: [live('s', { transient: true, taskId: '' })] }),
  idling({ sessions: [live('s', { shellFor: { kind: 'task', taskId: 't' }, transient: true, taskId: '' } as never)] }), idling({ sessions: [], 'project-of': 'p' }), idling({ sessions: [] }), [{ ...IDLE, windowGone: true }, [idle('s')]],
  idling({ sessions: [live('s', { projectId: '' })], suspend: later(3) }),
];

// A start that failed.
const NEVER = (changes: Partial<Session> = {}): Call => tell('agent-never-started', 's', live('s', changes));
const BLOCKED: Call = ['rows', 'p', 'SELECT id, status, suspended_by, start_blocked_reason, launch_failed_at, agent_never_ran_at FROM sessions ORDER BY id'];
const WAITS = { ...OPEN, sql: { p: [CARD, record('s', 't', { status: 'running', agent_session_id: 'a' })] } };
const starting = (answers: Values, calls: Call[] = [NEVER(), BLOCKED], more: Partial<World> = {}): [World, Call[]] =>
  [{ ...WAITS, ...more, answers: { sessions: [live('s')], live: { $by: { t: live('s') } }, 'raw-scrollback': 'The output', 'agent-name': 'claude', ...answers } }, calls];
const declined = { 'may-retry': false };
const RETRIES: Array<[World, Call[]]> = [
  starting({ resume: { session: 's' } }), starting({ resume: { session: 's' } }, [NEVER({ resuming: true }), BLOCKED]), starting({}), starting({ resume: { nothing: 'live', session: 's' } }), starting({ resume: { nothing: 'start_failed' } }),
  starting({ resume: { failed: true } }), starting({ resume: { failed: true, throws: 'It failed' } }), starting({ resume: { refuses: 'It is locked' } }), starting({ resume: { failed: true, refuses: 'It is locked' } }), starting({ resume: { throws: 'It broke' } }), starting({ resume: { nothing: 'live', throws: 'It broke' } }),
  starting({ pause: 'declined' }), starting({ pause: failed('The rows are kept') }), starting({ live: live('other') }), starting({ live: null }), starting({ sessions: [], 'project-of': null }),
  starting(declined), starting({ ...declined, 'resume-miss': 'left_unmarked' }, [NEVER({ resuming: true })]), starting({ 'resume-miss': 'left_unmarked' }, [NEVER({ resuming: true })]), starting({ 'resume-miss': 'left_unmarked' }), starting({ 'resume-miss': 'host_retry' }, [NEVER({ resuming: true })]),
  starting({ 'resume-miss': failed('The rows are gone') }, [NEVER({ resuming: true }), BLOCKED]),
  // Another start of the task, or a pause by hand, while it is still being judged.
  starting({ 'may-retry': later(5, true) }, [NEVER(), ['resume', 't'], ['tick', 5], ['resume-over', 't']]), starting({ 'may-retry': later(5, true) }, [NEVER(), ['stop-resumes', 't'], ['tick', 5], BLOCKED]), starting({ 'may-retry': later(5, false) }, [NEVER(), ['stop-resumes', 't'], ['tick', 5]]),
  starting({ 'may-retry': failed('The host is gone') }), starting({ pause: later(5) }, [NEVER(), ['tick', 5]]),
];
const saying = (agents: Values | null, answers: Values = {}, calls?: Call[], more?: Partial<World>) => starting({ ...declined, agents, ...answers }, calls, more);
const ABSENT = (changes: Partial<Session> = {}): Call => tell('agent-absent', 's', live('s', changes));
const REASONS: Array<[World, Call[]]> = [
  // What the user reads, in the order it is looked for.
  saying({ names: 'It names it', setup: 'Log in' }, { 'output-class': 'login_required' }), saying({ names: null, setup: 'Log in' }, { 'output-class': 'login_required' }, [NEVER({ accountId: 'work' })]), saying({ setup: 'Log in' }, { 'output-class': 'command_not_found' }), saying({ setup: null }, { 'output-class': 'login_required' }),
  saying({}, { 'output-class': 'line_too_long', 'raw-scrollback': 'The command line is too long.' }), saying(null, { 'output-class': 'line_too_long' }), saying(null), saying({ names: '' }), saying({ setup: 'Log in' }), saying({}, { 'output-class': 'command_not_found', 'raw-scrollback': 'The command line is too long.' }),
  saying(null, { 'agent-name': null }), saying({ names: 'It names it' }, {}, [NEVER({ transient: true })]),
  saying(null, { 'raw-scrollback': failed('The host is gone') }), saying(null, { 'spawn-blocked': failed('The window is gone') }), saying(null, {}, [NEVER({ taskId: 'none' })]),
  // The terminal runs, and its agent does not.
  saying({ names: 'It names it' }, {}, [ABSENT(), ABSENT({ transient: true })]), saying({ names: null }, {}, [ABSENT()]), saying({ setup: 'Log in' }, {}, [ABSENT()]), saying({ names: 'It names it' }, { sessions: [] }, [ABSENT()]),
  // The row is gone with its project.
  saying({ names: 'It names it' }, { sessions: [live('s', { projectId: 'nowhere' })] }, [NEVER({ projectId: 'nowhere' })]),
];
const refusedStart = (changes: Partial<Session> = {}): Call => ['refused', 's', live('s', changes)];
const REFUSED: Array<[World, Call[]]> = [
  starting({}, [refusedStart(), BLOCKED]), starting({}, [refusedStart({ resuming: true }), BLOCKED]), starting({ pause: 'declined' }, [refusedStart(), BLOCKED]), starting({ pause: failed('The rows are kept') }, [refusedStart()]), starting({ live: live('other') }, [refusedStart()]),
  starting({ sessions: [] }, [refusedStart()]), starting({}, [refusedStart({ taskId: 'none' })]), starting({ 'spawn-blocked': failed('The window is gone') }, [refusedStart()]),
];

// An agent that ended before it could have written anything.
const UNSEEN: Call = tell('launch-ended-agent-unseen', 's', 'p', 't');
const NEVER_RAN: Call = tell('launch-ended-before-agent-ran', 's', 'p', 't');
const DISTRO = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' };
const WSL = `UPDATE sessions SET cli_target = '${JSON.stringify(DISTRO)}', transcript_path = '/t.jsonl'`;
const looked = (agents: Values | null, answers: Values = {}, more: string[] = []) => starting({ 'agents-of-type': agents, ...answers }, [UNSEEN, ['tick', 5], BLOCKED], { sql: { p: [...WAITS.sql.p, ...more] } });
const UNSEENS: Array<[World, Call[]]> = [
  starting({}, [NEVER_RAN, BLOCKED, NEVER_RAN, tell('launch-ended-before-agent-ran', 'none', 'p', 't'), tell('launch-ended-before-agent-ran', 's', 'nowhere', 't')]), starting({ 'shutting-down': true }, [NEVER_RAN, BLOCKED, UNSEEN]),
  looked({}), looked({ resume: true, home: true }), looked({ resume: true, home: true }, {}, [WSL]), looked({ resume: true, home: true }, { locate: '/t.jsonl' }), looked({ resume: true, home: true }, { 'locate-resume': '/r.jsonl' }), looked({ resume: true, home: true }, { 'home-may-hold': true }),
  looked({}, { locate: later(5) }), looked({}, { locate: failed('The disk is gone') }), looked(null), looked({}, {}, ['UPDATE sessions SET agent_session_id = NULL']), looked({}, {}, ["UPDATE sessions SET agent_session_id = 's', id = 'row'"]), looked({}, {}, ["UPDATE sessions SET agent_session_id = ''"]), looked({ resume: true }, { 'locate-resume': '' }), looked({}, { 'shutting-down': { $each: [false, true] } }),
  starting({ 'agents-of-type': {} }, [tell('launch-ended-agent-unseen', 'none', 'p', 't'), tell('launch-ended-agent-unseen', 's', 'nowhere', 't')]),
];

// The end of a session.
const exit = (id = 's', code = 1, intentional = false): Call => tell('exit', id, code, intentional);
const ended = (answers: Values, calls: Call[] = [exit(), ROWS_LEFT], more: Partial<World> = {}): [World, Call[]] =>
  starting({ sessions: [live('s', { status: 'exited' })], agents: { names: 'It names it' }, ...answers }, calls, more);
const DIED = { 'shell-died': true, lock: later(1) };
const EXITS: Array<[World, Call[]]> = [
  ended({ used: { s: used(1.234567) }, 'tool-calls': 4 }, [started('s'), ['tick', 1499], exit('s', 0, true), ROWS_LEFT, exit('s', 0, true), started('s'), ['tick', 1500], exit('s', 3, false)]),
  ended({ used: { s: { ...used(0), model: { id: 'claude-sonnet-4-5-20250929[1m]', displayName: '' } } }, 'agent-name': { $each: ['claude', 'claude', 'claude', null] } }, [started('s'), exit()]),
  ended({ used: { s: { ...used(1), model: { id: '', displayName: '' } } } }, [started('s'), exit()]),
  ended({ used: {} }), ended({ used: {} }, [exit('s', 0, true)]), ended({ sessions: [], 'project-of': 'p' }), ended({ sessions: [] }),
  // The row is found by the conversation when the session is not known any more.
  ended({ sessions: [], 'project-of': 'p' }, [exit('a'), ROWS_LEFT]), ended({ sessions: [], 'project-of': 'p', 'shutting-down': true }, [exit('a'), ROWS_LEFT]), ended({ sessions: [live('a')] }, [exit('a'), ROWS_LEFT]),
  ended({ sessions: [], 'project-of': 'p', 'shutting-down': true }, [['execute', 'p', "UPDATE sessions SET status = 'queued'"], exit('a'), ROWS_LEFT]), ended({ sessions: [], 'project-of': 'p' }, [['execute', 'p', "UPDATE sessions SET status = 'exited'"], exit('a'), ROWS_LEFT]),
  // Of two runs of a conversation, the later one, and only when the session has no row of its own.
  ended({ sessions: [], 'project-of': 'p' }, [['execute', 'p', "UPDATE sessions SET status = 'exited'"], exit('a')], { sql: { p: [...WAITS.sql.p, record('later', 't', { status: 'exited', agent_session_id: 'a', started_at: '2026-12-02T00:00:00.000Z' })] } }),
  ended({}, [exit(), ROWS_LEFT], { sql: { p: [...WAITS.sql.p, record('other', 't', { status: 'running', agent_session_id: 's' })] } }),
  ended({ 'shutting-down': true }), ended({ 'shutting-down': true }, [['execute', 'p', "UPDATE sessions SET status = 'queued'"], exit(), ROWS_LEFT]), ended({}, [['execute', 'p', "UPDATE sessions SET status = 'suspended', suspended_by = 'user'"], exit(), ROWS_LEFT]),
  ended({ 'base-branch': { $by: { '/p': 'trunk' } } }), ended({ 'base-branch': 'trunk', 'capture-metrics': failed('The cache is gone') }), ended({}, [exit(), ROWS_LEFT], { projects: [] }), ended({ sessions: [live('s', { taskId: 'none' })] }), ended({ sessions: [live('s', { projectId: 'broken' })] }, [exit()], { sql: { broken: WAITS.sql.p } }),
  ended({ sessions: [live('s', { projectId: 'nowhere' })] }), ended({ sessions: [live('s', { transient: true, taskId: '' })] }),
  // Its shell died before the agent's line was typed. The lock comes later, so that what the user reads is over by then.
  ended({ ...DIED, resume: { session: 's' } }, [exit(), ['tick', 1], BLOCKED]), ended({ ...DIED }, [exit('s', 1, true), BLOCKED]), ended({ ...DIED, sessions: [live('s', { status: 'exited', resuming: true })] }, [exit(), ['tick', 1], BLOCKED]), ended({ ...DIED, reconcile: live('other') }, [exit(), ['tick', 1], BLOCKED]),
  ended({ ...DIED, sessions: [live('s')] }, [exit(), ['tick', 1], BLOCKED]), ended({ ...DIED, 'park-launch': false }, [exit(), ['tick', 1], BLOCKED]), ended({ ...DIED, reconcile: failed('Task t not found') }, [exit(), ['tick', 1]]),
  ended({ ...DIED, sessions: [], 'project-of': 'p' }, [exit(), ['tick', 1]]), ended({ ...DIED, ...declined }, [exit(), ['tick', 1], BLOCKED]), ended({ ...DIED }, [['execute', 'p', 'DELETE FROM sessions'], exit(), ['tick', 1]]),
];

const PULL_REQUESTS: Array<[World, Call[]]> = [
  [{ ...OPEN, answers: { sessions: SHOWN, 'link-pr': { $each: [{ status: 'linked' }, failed('No network')] }, 'pushed-branch': { $each: [null, failed('No row')] } } }, [
    tell('pr-candidate', 'a', 'https://example.com/1'), tell('pr-candidate', 'gone', 'x'), tell('branch-pushed', 'a', 'fix'), tell('branch-pushed', 'a', 'fix'), tell('branch-pushed', 'terminal', 'fix'), tell('branch-pushed', 'gone', 'fix'),
  ]],
];

// An agent that leaves plan mode.
const LEFT: Call = tell('plan-exit', 's');
const PLANNED = [task('t', { display_id: 1, title: 'Fix it', swimlane_id: PLANNING }), "UPDATE tasks SET session_id = 's'", `UPDATE swimlanes SET plan_exit_target_id = '${EXECUTING}' WHERE id = '${PLANNING}'`];
const planned = (answers: Values, calls: Call[] = [LEFT], more: Partial<World> = {}): [World, Call[]] => [{ ...OPEN, sql: { p: [...PLANNED, record('s', 't', { status: 'running' })] }, ...more, answers: { sessions: [live('s')], ...answers } }, calls];
const again = (between: Call[], answers: Values = {}) => planned({ move: { $each: ['SQLITE_BUSY', null] }, ...answers }, [LEFT, ['tick', 749], ...between, ['tick', 1], ['tick', 5]]);
const PLANS: Array<[World, Call[]]> = [
  planned({}), planned({}, [LEFT], { projects: [] }), planned({ sessions: [] }), planned({ sessions: [], 'project-of': 'p' }), planned({ sessions: [live('s', { projectId: 'broken' })] }, [LEFT], { sql: { broken: PLANNED } }), planned({ sessions: [live('s', { projectId: 'nowhere' })] }),
  planned({}, [['execute', 'p', 'UPDATE tasks SET session_id = NULL'], LEFT]), planned({}, [['execute', 'p', 'UPDATE swimlanes SET plan_exit_target_id = NULL'], LEFT]), planned({ move: failed('It is locked') }), planned({ move: 'SQLITE_FULL' }),
  planned({ profiles: [{ id: 'fast', name: 'Fast', columns: { [PLANNING]: { planExitTarget: 'Code Review' } } }] }, [['execute', 'p', "UPDATE tasks SET profile_id = 'fast'"], LEFT]),
  again([]), again([], { move: { $each: ['SQLITE_BUSY', 'SQLITE_BUSY'] } }), again([], { lock: later(5) }), again([['execute', 'p', `UPDATE tasks SET swimlane_id = '${EXECUTING}'`]]), again([['execute', 'p', `UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'todo')`]]),
  again([['execute', 'p', 'DELETE FROM sessions'], ['execute', 'p', 'DELETE FROM tasks']]), again([['execute', 'p', 'UPDATE tasks SET session_id = NULL']]), again([['now', 'sessions', []]]), again([['close-database', 'p']]), again([['execute', 'p', 'ALTER TABLE tasks RENAME TO moved']]),
];

export default {
  'session-messages': scenarios(app, MESSAGES),
  'session-ports': scenarios(app, PORTS),
  'session-pushes': scenarios(app, PUSHES),
  'session-queue': scenarios(app, QUEUE),
  'session-starts': scenarios(app, STARTS),
  'session-idles': scenarios(app, IDLES),
  'session-retries': scenarios(app, RETRIES),
  'session-reasons': scenarios(app, REASONS),
  'session-refusals': scenarios(app, REFUSED),
  'session-unseen': scenarios(app, UNSEENS),
  'session-exits': scenarios(app, EXITS),
  'session-pull-requests': scenarios(app, PULL_REQUESTS),
  'session-plans': scenarios(app, PLANS),
};
