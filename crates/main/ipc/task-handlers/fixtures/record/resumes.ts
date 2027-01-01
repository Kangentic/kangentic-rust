// How a paused task's agent goes on: by its Resume button, by opening the task, from a phone, and for an agent.
import { isOwnersCall } from '../../../../../../src/main/automations/turn-end/owners-call';
import { isExpiredRecapSession, markRecapSession, resetRecapSessionsForTests } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { getProjectDb, projectDbs } from '../../../../../../src/main/db/database';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { handOverHeldMessages, holdTaskMessage, resetHeldMessagesForTests } from '../../../../../../src/main/held-messages/held-messages';
import * as resumes from '../../../../../../src/main/ipc/handlers/session-resume';
import { resumeTaskForAgent } from '../../../../../../src/main/ipc/handlers/session-resume-for-agent';
import { resetDeclinedOpensForTests, resumeTaskOnOpen } from '../../../../../../src/main/ipc/handlers/session-resume-on-open';
import { abortInFlightResume, isResumeInFlight } from '../../../../../../src/main/ipc/handlers/session-resume-controllers';
import { reconcileTaskSessionRef } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { openTaskSession, startTaskSession } from '../../../../../../src/main/ipc/handlers/session-start';
import { autoSpawnForTask, createTransitionEngine, resolveInjectionVerifier, resolveSpawnOverrides, spawnAgent } from '../../../../../../src/main/ipc/helpers/agent-spawn';
import { idlePauseLiftReporter } from '../../../../../../src/main/ipc/helpers/idle-pause-lift';
import { deliverOwedMessages, oweMessagesWhileQueued } from '../../../../../../src/main/ipc/helpers/owed-message-delivery';
import { ensureTaskWorktree, notifySpawnBlocked } from '../../../../../../src/main/ipc/helpers/task-git';
import { loadTaskProfile } from '../../../../../../src/main/ipc/helpers/task-profile';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { reportPreflightFailure } from '../../../../../../src/main/pty/agent-launch-report';
import { isShuttingDown } from '../../../../../../src/main/shutdown-state';
import { __resetSpawnProgressForTest } from '../../../../../../src/main/transition-engine/spawn-progress';
import { workflowOfTask } from '../../../../../../src/main/workflows/workflow-home';
import { isUnderWorkflowRecovery } from '../../../../../../src/main/workflows/workflow-recovery-state';
import type { ColumnAutomation, LaunchStartPath, Project, Session, Swimlane, Task } from '../../../../../../src/shared/types';
import { closeDatabase, contextOf, Fake, openDatabases, replace, reportsTo, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, textOf, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { DONE, EXECUTING, PLANNING, row, session as record, task, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { live, rowsOf, Signals, taskSessions } from './sessions';

/** What a start does before it answers. */
interface Started { starts?: string; owed?: string | null; outcome?: object }
interface Asked { project?: string; prompt?: string; path?: LaunchStartPath; hooks?: boolean; plain?: boolean }
type Report = { sessionId: string; outcome: string; textReachedAgent?: false };

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  resetHeldMessagesForTests();
  resetRecapSessionsForTests();
  resetDeclinedOpensForTests();
  __resetSpawnProgressForTest();
  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const isLive = (session: Session) => session.status === 'running' || session.status === 'queued';
  const pastes: string[] = [];
  const outcomes: Array<(report: Report) => void> = [];
  const context = contextOf(fake, {
    getSession: (id: string) => sessions().find((session) => session.id === id) ?? fake.quiet('started', id) ?? undefined,
    findLiveSessionByTaskId: (taskId: string) => sessions().find((session) => session.taskId === taskId && isLive(session)),
    isWritable: (id: string) => fake.quiet('writable', id) ?? false,
    agentStartPending: (id: string) => fake.quiet('starting', id) ?? false,
    // When a paste first looks at its session depends on the order of promises, so only the session is kept.
    awaitAgentLaunched: async (id: string) => { pastes.push(id); return false; },
  }, {
    terminalSubmitScheduler: {
      scheduleKeystrokes: (taskId: string, sessionId: string, commands: Array<{ text: string }>, options: { mode: string; verifier: unknown; freshlySpawned?: boolean; onOutcome: (report: Report) => void }) => {
        log(['keys', outcomes.length, taskId, sessionId, commands[0].text, options.mode, options.verifier !== null, options.freshlySpawned ?? false]);
        outcomes.push(options.onOutcome);
      },
    },
  });
  Object.assign(idlePauseLiftReporter, { report: reportsTo(log, 'idle_pause_lift') });
  const begin = (taskId: string, started: Started) => {
    if (!started.starts) return;
    const db = getProjectDb('p');
    // Older than every other, so that the paused one stays the latest.
    db.exec(record(started.starts, taskId, { started_at: '2026-01-01T00:00:00.000Z', status: 'running' }).replace('INSERT', 'INSERT OR IGNORE'));
    db.prepare('UPDATE tasks SET session_id = ?, agent = ? WHERE id = ?').run(started.starts, 'claude', taskId);
  };
  const engine = {
    checkRowConditions: async (asked: Task, lane: Swimlane, _trigger: string, rows: ColumnAutomation[], _columns: object, limits: { signal: AbortSignal; timeoutMs: number }) => {
      const met = await fake.later('check', asked.id, lane.id, rows.map((one) => [one.id, one.condition]), limits.timeoutMs);
      log(['checked', limits.signal.aborted]);
      return met === undefined || met === null ? { ok: false, reason: 'No answer' } : { ok: true, answers: new Map([[rows[0].id, { met, reason: null }]]) };
    },
    resumeSuspendedSession: async (asked: Task, mode: string | null | undefined, skips: boolean | undefined, prompt: string | undefined, signal: AbortSignal, _agent: undefined, _handoff: undefined, overrides: Record<string, unknown>) => {
      const { owedPromptOpening, startPath, resumeOnly, firstMessage, ...kept } = overrides;
      const started = ((await fake.later('go-on', asked.id, mode ?? null, skips ?? false, prompt ?? null, {
        ...kept, startPath: startPath ?? null, resumeOnly: resumeOnly ?? false, firstMessage: firstMessage ?? null, opens: owedPromptOpening !== undefined,
      })) ?? {}) as Started;
      signal.throwIfAborted();
      if (started.owed !== undefined) log(['opening', (owedPromptOpening as (owed: string | null) => string | undefined)(started.owed) ?? null]);
      begin(asked.id, started);
      return { unsentPrompt: null, ...started.outcome };
    },
  };
  const signals = new Signals();
  const restore = replace({
    withTaskLock: taskSessions(fake, signals).withTaskLock,
    reconcileTaskSessionRef: (_context: unknown, projectId: string, taskId: string) => {
      const liveSession = fake.ask('reconcile', projectId, taskId) ?? undefined;
      const known = new TaskRepository(getProjectDb(projectId)).getById(taskId);
      if (!known) throw new Error(`Task ${taskId} not found`);
      return { task: known, liveSession };
    },
    ensureTaskWorktree: async (_context: unknown, asked: Task, _tasks: unknown, path: string | null, options: { signal: AbortSignal; onProgress: (phase: string) => void; projectId: string }) => {
      options.onProgress('creating-worktree');
      const answer = await fake.later('worktree', asked.id, options.projectId, path);
      options.onProgress('starting-agent');
      options.signal.throwIfAborted();
      return answer;
    },
    loadTaskProfile: (_context: unknown, asked: Task, path: string | null) => fake.ask('profile', asked.id, path) ?? null,
    resolveSpawnOverrides: (asked: Task, lane: Swimlane | undefined, project: Project | undefined) => fake.ask('overrides', asked.id, lane?.id ?? null, lane?.model_override ?? null, project?.id ?? null) ?? {},
    createTransitionEngine: () => engine,
    spawnAgent: async (input: { task: Task; fromSwimlaneId: string; toLane: Swimlane; projectId: string; projectPath: string | null; signal: AbortSignal; skipPromptTemplate: boolean; suppressAutoCommand: boolean; continuationPrompt?: string; resumesEntry: boolean; startPath?: string }) => {
      if (!input.skipPromptTemplate || !input.resumesEntry) throw new TypeError('The entry is not resumed');
      const started = await fake.later('enter', input.task.id, input.fromSwimlaneId, input.toLane.id, input.toLane.model_override, input.projectId, input.projectPath, input.suppressAutoCommand, input.continuationPrompt ?? null, input.startPath ?? null);
      begin(input.task.id, (started ?? {}) as Started);
    },
    autoSpawnForTask: async (_context: unknown, projectId: string, asked: Task, laneId: string, options: { explicitStart: boolean; startPath: string }) => {
      if (!options.explicitStart) throw new TypeError('The start is not explicit');
      await fake.later('start', projectId, asked.id, laneId, options.startPath);
    },
    resolveInjectionVerifier: (agent: string | null, _sessions: unknown, taskId: string) => (fake.ask('verifier', agent, taskId) ? async () => true : null),
    deliverOwedMessages: (_context: unknown, _sessions: unknown, owed: { projectId: string; taskId: string; sessionId: string; messages: object[]; verifier: unknown }) => {
      fake.ask('deliver-owed', owed.projectId, owed.taskId, owed.sessionId, owed.messages, owed.verifier !== null);
    },
    oweMessagesWhileQueued: (_context: unknown, _sessions: unknown, owed: { sessionId: string; swimlaneId: string; messages: object[] }) => { fake.ask('owe', 'p', owed.sessionId, owed.swimlaneId, owed.messages); },
    reportPreflightFailure: (failure: { cause: string; error: unknown; agent: string | null; startPath: string }) => { fake.ask('preflight', failure.cause, textOf(failure.error), failure.agent, failure.startPath); },
    notifySpawnBlocked: (_context: unknown, asked: Task, step: string, error: unknown, projectId: string, startPath: string) => { fake.ask('blocked', asked.id, step, textOf(error), projectId, startPath); },
    workflowOfTask: (asked: Task, projectId: string) => { const state = fake.ask('workflow-state', asked.id, projectId); return state ? { state } : null; },
    isUnderWorkflowRecovery: (taskId: string) => fake.ask('under-recovery', taskId) ?? false,
    isOwnersCall: async (_sessions: unknown, caller?: string) => (await fake.later('owner', caller ?? null)) ?? false,
    isShuttingDown: () => fake.quiet('shutting-down') ?? false,
  }, () => ({
    withTaskLock, reconcileTaskSessionRef, ensureTaskWorktree, loadTaskProfile, resolveSpawnOverrides, createTransitionEngine, spawnAgent, autoSpawnForTask, resolveInjectionVerifier,
    deliverOwedMessages, oweMessagesWhileQueued, reportPreflightFailure, notifySpawnBlocked, workflowOfTask, isUnderWorkflowRecovery, isOwnersCall, isShuttingDown,
  }));
  /** Writes down how a start that goes on by itself ended. */
  const settles = (settled: Promise<void>) => { settled.then(() => log(['settled']), (error) => log(['settled', textOf(error)])); };
  const answerOf = (result: { outcome: string; settled?: Promise<void> }) => {
    if (result.settled) settles(result.settled);
    return result.outcome;
  };
  return {
    end: () => {
      abortInFlightResume('t');
      restore();
      resetHeldMessagesForTests();
      resetRecapSessionsForTests();
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    execute: (project: string, statement: string) => { projectDbs.get(project)!.exec(statement); },
    close: (project: string) => { closeDatabase(project); },
    rows: rowsOf,
    refusal: (projectId: string, taskId: string) => resumes.resumeRefusalBeforeLock(context, projectId, taskId),
    entered: () => {
      const db = getProjectDb('p');
      return resumes.columnEnteredWhilePaused(db, new SessionRepository(db), new TaskRepository(db).getById('t')!);
    },
    resume: async (taskId: string, { project, prompt, path, hooks, plain }: Asked = {}) => {
      const session = await resumes.resumeTaskSession(context, taskId, {
        projectId: project, resumePrompt: prompt, startPath: path,
        ...(hooks ? {
          onAccepted: (acceptance) => { fake.ask('accepted', acceptance); },
          onFailed: (step, error, failed) => { fake.ask('failed', step, textOf(error), failed.id); },
          onNothingStarted: (reason) => { fake.ask('nothing-started', reason); },
        } : {}),
        ...(plain ? { plainResume: { stillEligible: (asked) => (fake.ask('eligible', asked.id) ?? true) as boolean, onDeclined: () => { fake.ask('declined'); } } } : {}),
      });
      return session?.id;
    },
    'call-off': (taskId: string) => { abortInFlightResume(taskId); },
    resuming: (taskId: string) => isResumeInFlight(taskId),
    hold: (taskId: string, message: string) => { holdTaskMessage(context, { projectId: 'p', taskId, message }); },
    'hand-over': (taskId: string, sentTo?: string) => { handOverHeldMessages(context, { projectId: 'p', taskId, sentToSession: sentTo }); },
    'keys-done': (index: number, outcome: string) => { outcomes[index]({ sessionId: 'new', outcome, ...(outcome === 'cancelled' ? { textReachedAgent: false } : {}) }); },
    pastes: () => pastes.splice(0),
    recap: (sessionId: string) => { markRecapSession(sessionId, 'expired'); },
    'is-recap': (sessionId: string) => isExpiredRecapSession(sessionId),
    open: (taskId: string, { project, path, hooks }: Asked = {}) => resumeTaskOnOpen(context, taskId, project, {
      startPath: path, onDecided: hooks ? (outcome) => { fake.ask('decided', outcome); } : undefined,
    }),
    start: async (taskId: string) => answerOf(await startTaskSession(context, 'p', taskId)),
    'phone-open': async (taskId: string) => answerOf(await openTaskSession(context, 'p', taskId)),
    agent: (taskId: string, caller?: string, message?: string) => resumeTaskForAgent(context, {
      projectId: 'p', taskId, callerSessionId: caller, holdMessage: message === undefined ? undefined : () => holdTaskMessage(context, { projectId: 'p', taskId, message }),
    }),
  };
}

const PAUSED_AT = '2026-12-02T00:00:00.000Z';
export const paused = (changes: object = {}) => record('r', 't', { status: 'suspended', suspended_at: PAUSED_AT, suspended_by: 'user', agent_session_id: 'c', ...changes });
const idle = (changes: object = {}) => paused({ suspended_by: 'auto', ...changes });
const card = (changes: object = {}) => task('t', { display_id: 7, title: 'One', swimlane_id: EXECUTING, ...changes });
export const moved = (from: string | null, at = '2026-12-03T00:00:00.000Z', to = EXECUTING) => row('task_moves', { id: 'm', task_id: 't', from_swimlane_id: from, to_swimlane_id: to, origin: 'user', at });
const lane = (changes: string, id = EXECUTING) => `UPDATE swimlanes SET ${changes} WHERE id = '${id}'`;
const owedBy = (messages: object[], swimlaneId = EXECUTING) => JSON.stringify({ swimlaneId, messages });
const REVIEW = { message: '/review', mode: 'immediate' };

const NEW = { id: 'new', ...live('new') };
const GOES_ON = { started: { $by: { new: NEW } }, 'go-on': { starts: 'new' } };
export const world = (sql: string[], answers: Record<string, unknown> = {}): World => ({ open: { id: 'p', path: '/p' }, projects: [{ id: 'p', path: '/p' }], sql: { p: sql }, answers: { ...GOES_ON, ...answers } });
const HELD: Call = ['rows', 'p', 'SELECT message, status, session_id FROM session_messages_sent ORDER BY rowid'];
const PASTES: Call = ['pastes'];
export const RESUME: Call = ['resume', 't', { hooks: true }];

const REFUSALS: Array<[World, Call[]]> = [
  [world([card()]), [['refusal', 'p', 't'], ['refusal', 'p', 'nobody'], ['refusal', 'nowhere', 't'], ['entered']]],
  [world([card({ swimlane_id: DONE })]), [['refusal', 'p', 't'], RESUME, ['resuming', 't'], ['now', 'sessions', [live('a')]], ['refusal', 'p', 't']]],
  [world([card({ swimlane_id: TO_DO })]), [['refusal', 'p', 't'], ['start', 't'], ['agent', 't', 'c']]],
  [world([card({ archived_at: 't' })]), [['refusal', 'p', 't']]],
  [world([card(), paused(), moved(PLANNING)]), [['entered'], ['execute', 'p', "UPDATE task_moves SET from_swimlane_id = NULL"], ['entered'], ['execute', 'p', `UPDATE task_moves SET at = '${PAUSED_AT}'`], ['entered']]],
  [world([card(), paused({ status: 'exited' }), moved(PLANNING)]), [['entered'], ['execute', 'p', "UPDATE sessions SET status = 'suspended', suspended_at = NULL"], ['entered']]],
];

const PLANS: Array<[World, Call[]]> = [
  // Its agent runs already.
  [world([card(), paused()], { reconcile: live('a') }), [RESUME, ['resume', 't']]],
  [world([card(), paused()], { reconcile: { $each: [null, live('a')] } }), [RESUME]],
  // No project, and one that is not there.
  [{ sql: { p: [card()] } }, [RESUME, ['resume', 't', { project: 'nowhere', hooks: true }], ['resuming', 't']]],
  [world([card(), paused()]), [['resume', 'nobody', { hooks: true }]]],
  // It goes to Done, or away, while it waits.
  [world([card(), paused()], { lock: { $after: 50 } }), [RESUME, ['resuming', 't'], ['execute', 'p', `UPDATE tasks SET swimlane_id = '${DONE}'`], ['tick', 50]]],
  [world([card(), paused()], { worktree: { $after: 50 } }), [RESUME, ['execute', 'p', `UPDATE tasks SET swimlane_id = '${DONE}'`], ['tick', 50], ['resuming', 't']]],
  [world([card(), paused()], { worktree: { $after: 50 } }), [RESUME, ['execute', 'p', 'DELETE FROM sessions; DELETE FROM tasks'], ['tick', 50]]],
  // Called off, by another resume too.
  [world([card(), paused()], { lock: { $after: 50 } }), [RESUME, ['call-off', 't'], ['tick', 50]]],
  [world([card(), paused()], { worktree: { $each: [{ $after: 50 }, { $after: 80 }] } }), [RESUME, ['tick', 10], RESUME, ['tick', 40], ['resuming', 't'], ['tick', 40], ['resuming', 't']]],
  [world([card(), paused()], { 'go-on': { $after: 50, $value: { starts: 'new' } } }), [['hold', 't', 'Later'], RESUME, ['call-off', 't'], ['tick', 50], HELD]],
  [world([card(), paused()], { lock: { $each: [null, { $after: 50 }] } }), [RESUME, ['call-off', 't'], ['tick', 50], ['resuming', 't']]],
  // Its project is not the open one.
  [{ ...world([card(), paused()]), open: { id: 'q', path: '/q' } }, [['resume', 't', { project: 'p', hooks: true }]]],
  // The worktree, and the agent, that do not come.
  [world([card({ agent: 'codex' }), paused()], { worktree: { $throws: 'fatal: not a git repository' }, failed: { $throws: 'The window is gone' } }), [RESUME, ['resume', 't', { path: 'retry' }]]],
  [world([card({ agent: 'codex', agent_override: 'claude' }), paused()], { 'go-on': { $throws: 'No CLI' } }), [['hold', 't', 'Later'], RESUME, HELD, ['resume', 't']]],
  [world([card(), paused()], { 'go-on': {} }), [RESUME]],
  [world([card(), paused()], { started: null }), [RESUME, ['rows', 'p', 'SELECT session_id FROM tasks']]],
  // A caller's hook that fails.
  [world([card(), paused()], { accepted: { $throws: 'The rows are kept' } }), [RESUME, ['now', 'reconcile', live('a')], RESUME]],
  [world([card(), paused()], { reconcile: { $each: [null, live('a')] }, 'nothing-started': { $throws: 'Nobody listens' } }), [RESUME]],
  [{ ...world([card(), paused()]), windowGone: true }, [RESUME]],
];

const OPENINGS: Array<[World, Call[]]> = [
  // With nothing to say, and with what the user said.
  [world([card(), paused(), lane("permission_mode = 'plan', model_override = 'big'")], { overrides: { agent: 'claude', model: 'big', effort: 'high' } }), [['resume', 't', { path: 'resume' }], ['resume', 't', { prompt: 'Go on' }], ['resume', 't', { prompt: '' }]]],
  [world([card(), paused(), lane("model_override = 'big'")], { profile: { id: 'f', name: 'Fast', columns: { [EXECUTING]: { modelOverride: 'small', effortOverride: 'low', permissionMode: 'plan' } } } }), [['resume', 't', { prompt: 'Go on' }]]],
  // Held messages after it, instead of it, and after a slash command's turn.
  [world([card(), paused()]), [['hold', 't', 'Later'], ['hold', 't', 'And this'], ['resume', 't', { prompt: 'Go on' }], HELD]],
  [world([card(), paused()], { starting: true }), [['hold', 't', 'Later'], ['resume', 't'], HELD]],
  [world([card(), paused()]), [['hold', 't', 'Later'], ['resume', 't', { prompt: '/review' }], PASTES, HELD]],
  [world([card(), paused()]), [['hold', 't', 'Later'], ['resume', 't', { prompt: 'Read this: Later' }], HELD]],
  // What the start left to be typed.
  [world([card(), paused()], { verifier: true, 'go-on': { starts: 'new', outcome: { unsentPrompt: 'Go on' } } }), [['hold', 't', 'Later'], ['resume', 't', { prompt: 'Go on' }], HELD, ['keys-done', 0, 'confirmed'], HELD]],
  [world([card(), paused()], { 'go-on': { starts: 'new', outcome: { unsentPrompt: 'Go on', typedOpening: 'First' } } }), [['resume', 't'], PASTES]],
  // The conversation is gone, and the new one opens on what the old one was owed.
  [world([card(), paused()], { 'go-on': { starts: 'new', owed: 'Owed' } }), [['hold', 't', 'Later'], ['resume', 't'], HELD]],
  [world([card(), paused()], { 'go-on': { starts: 'new', owed: '/owed' } }), [['hold', 't', 'Later'], ['resume', 't'], PASTES, HELD]],
  [world([card(), paused()], { 'go-on': { starts: 'new', owed: null } }), [['resume', 't'], ['resume', 't', { prompt: 'Go on' }]]],
  // It opens on a recap.
  [world([card(), paused()], { 'go-on': { starts: 'new', outcome: { recapOnly: true } } }), [['hold', 't', 'Later'], ['resume', 't'], HELD]],
  ...['confirmed', 'unconfirmed', 'failed', 'cancelled'].map((outcome): [World, Call[]] => [
    world([card(), paused()], { 'go-on': { starts: 'new', outcome: { recapOnly: true, typedOpening: 'Sum it up' } } }), [['recap', 'new'], ['resume', 't'], ['keys-done', 0, outcome], ['is-recap', 'new']],
  ]),
  // A launch that failed starts with its own prompt, a queued one with its column's.
  [world([card(), paused({ launch_failed_at: 't', prompt: 'Do it' })]), [['resume', 't'], ['resume', 't', { prompt: 'Go on' }]]],
  [world([card(), paused({ launch_failed_at: 't', agent_session_id: null, prompt: 'Do it' }), record('before', 't', { started_at: '2026-11-01T00:00:00.000Z', prompt: 'Earlier' })]), [['resume', 't']]],
  [world([card(), paused({ prompt: 'Queued', prompt_owed_swimlane_id: EXECUTING })]), [['hold', 't', 'Later'], ['resume', 't'], HELD]],
  [world([card(), paused({ prompt: 'Queued', prompt_owed_swimlane_id: PLANNING })]), [['resume', 't']]],
  // The column's messages that the session is owed.
  [world([card(), paused({ owed_messages: owedBy([REVIEW]) })]), [['resume', 't'], ['resume', 't', { prompt: 'Go on' }]]],
  [world([card(), paused({ owed_messages: owedBy([REVIEW], PLANNING) })]), [['resume', 't']]],
  ...['unconfirmed', 'failed', 'cancelled'].map((outcome): [World, Call[]] => [
    world([card(), paused({ owed_messages: owedBy([REVIEW]) })], { verifier: true, 'go-on': { starts: 'new', outcome: { unsentPrompt: 'Go on' } } }), [['resume', 't'], ['keys-done', 0, outcome]],
  ]),
  [world([card(), paused({ owed_messages: owedBy([REVIEW]) })], { 'go-on': { starts: 'new', outcome: { unsentPrompt: ' ' } } }), [['resume', 't']]],
  [world([card(), paused()], { owe: { $throws: 'The rows are kept' } }), [['hold', 't', 'Later'], RESUME, HELD]],
  // The column's first message.
  [world([card(), paused(), lane("first_message = 'Look at {{title}}'")]), [['resume', 't']]],
  [world([card(), paused(), lane('first_message_enabled = 0')]), [['resume', 't']]],
  // Only for some tasks.
  [world([card(), paused(), lane(`first_message_filter = '{"priorities":[2,3],"labels":[]}'`)]), [['resume', 't'], ['execute', 'p', 'UPDATE tasks SET priority = 3'], ['resume', 't']]],
  [world([card(), paused(), lane(`first_message_filter = '{"priorities":[],"labels":["bug"]}'`)]), [['resume', 't'], ['execute', 'p', `UPDATE tasks SET labels = '["docs","bug"]'`], ['resume', 't']]],
  [world([card(), paused(), lane("first_message_condition = 'Is it big?'")], { check: { $each: [true, false, null] } }), [['resume', 't'], ['resume', 't'], ['resume', 't']]],
  [world([card(), paused(), lane("first_message_condition = 'Is it big?'")], { check: { $after: 50, $value: true } }), [['hold', 't', 'Later'], RESUME, ['call-off', 't'], ['tick', 50], HELD]],
  [world([card(), paused(), lane("first_message_condition = 'Is it big?'")], { check: { $throws: 'No CLI' } }), [RESUME]],
];

export const ENTERS = { started: { $by: { new: NEW } }, enter: { starts: 'new' } };
const ENTRIES: Array<[World, Call[]]> = [
  [world([card(), paused(), moved(PLANNING), lane("model_override = 'big'")], ENTERS), [['hold', 't', 'Later'], RESUME, HELD, ['execute', 'p', 'UPDATE task_moves SET from_swimlane_id = NULL'], ['resume', 't', { prompt: 'Go on', path: 'resume' }]]],
  [world([card(), paused(), moved(DONE)], ENTERS), [RESUME]],
  // It was there before its pause, or the column starts no agents.
  [world([card(), paused(), moved(PLANNING, '2026-12-01T12:00:00.000Z')]), [RESUME]],
  [world([card(), paused(), moved(PLANNING), lane('auto_spawn = 0')]), [RESUME]],
  // The profile of the task changes the column.
  [world([card(), paused(), moved(PLANNING), lane('auto_spawn = 0')], { ...ENTERS, profile: { id: 'f', name: 'Fast', columns: { [EXECUTING]: { autoSpawn: true, modelOverride: 'big' } } } }), [RESUME]],
  [world([card(), paused(), moved(PLANNING)], { ...ENTERS, profile: { id: 'f', name: 'Fast', columns: { [EXECUTING]: { autoSpawn: false } } } }), [RESUME]],
  // No agent came of it.
  [world([card(), paused(), moved(PLANNING)], { enter: null }), [RESUME, ['resume', 't']]],
  // The project is removed meanwhile.
  [world([card(), paused(), moved(PLANNING)], { enter: { $after: 50 } }), [RESUME, ['close', 'p'], ['tick', 50]]],
  [world([card(), paused(), moved(PLANNING)], { enter: { $after: 50 } }), [RESUME, ['call-off', 't'], ['tick', 50], RESUME, ['execute', 'p', 'DELETE FROM sessions; DELETE FROM tasks'], ['tick', 50]]],
  [world([card(), paused(), moved(PLANNING)], { enter: { $throws: 'No CLI' } }), [RESUME]],
];

const PLAIN: Call = ['resume', 't', { plain: true, hooks: true }];
const PLAINS: Array<[World, Call[]]> = [
  [world([card(), idle()]), [
    ['hold', 't', 'Later'], PLAIN, HELD, ['now', 'sessions', [live('new')]], ['now', 'writable', true], ['hand-over', 't'], PASTES, ['hand-over', 't', 'new'], PASTES, HELD,
  ]],
  [world([card(), idle()], { eligible: { $each: [false, true, false] } }), [PLAIN, PLAIN]],
  [world([card(), idle({ prompt: 'Queued', prompt_owed_swimlane_id: EXECUTING })]), [PLAIN]],
  [world([card(), idle({ owed_messages: owedBy([REVIEW]) })], { declined: { $throws: 'The rows are kept' } }), [PLAIN]],
  [world([card(), idle()], { 'go-on': { outcome: { declined: true } } }), [PLAIN]],
];

const OPENED: Call = ['open', 't', { hooks: true }];
const OPENS: Array<[World, Call[]]> = [
  [world([card(), idle()]), [OPENED, ['open', 'nobody', { hooks: true }], ['open', 't', { project: 'nowhere', hooks: true }]]],
  [{ sql: { p: [card(), idle()] } }, [OPENED, ['open', 't', { project: 'p' }]]],
  // Nothing to lift.
  [world([card()]), [OPENED]],
  [world([card(), paused()]), [OPENED]],
  [world([card({ swimlane_id: DONE }), idle()]), [OPENED]],
  [world([card(), idle({ launch_failed_at: 't' })]), [OPENED]],
  [world([card(), idle(), moved(PLANNING)]), [OPENED]],
  [world([card(), idle()], { 'under-recovery': true }), [OPENED]],
  [world([card(), idle()], { 'workflow-state': { $each: ['paused', { $throws: 'It cannot be read' }, 'running'] } }), [OPENED, OPENED, OPENED]],
  // It is starting, or it runs.
  [world([card(), idle()], { worktree: { $after: 50 }, decided: { $throws: 'The phone is gone' } }), [OPENED, OPENED, ['tick', 50]]],
  [world([card(), idle()], { reconcile: live('a') }), [OPENED]],
  // The conversation cannot go on, so a later open leaves it alone.
  [world([card(), idle()], { 'go-on': { outcome: { declined: true } } }), [OPENED, OPENED, ['resume', 't']]],
  // Another session came after the one that could not.
  [world([card(), idle()], { 'go-on': { outcome: { declined: true } } }), [OPENED, ['execute', 'p', record('later', 't', { status: 'suspended', suspended_at: '2026-12-04T00:00:00.000Z', suspended_by: 'auto', agent_session_id: 'd', started_at: '2026-12-04T00:00:00.000Z' })], OPENED]],
  // It failed.
  [world([card(), idle()], { 'go-on': { $throws: 'No CLI' } }), [['open', 't', { path: 'phone_open', hooks: true }]]],
  [world([card(), idle()], { worktree: { $throws: 'fatal: no space left on device' }, blocked: { $throws: 'The window is gone' } }), [OPENED]],
  [world([card(), idle()], { reconcile: { $throws: 'The rows cannot be read' } }), [OPENED]],
  // A phone shows it.
  [world([card(), idle()], { worktree: { $after: 50 } }), [['phone-open', 't'], ['tick', 50], ['now', 'sessions', [live('new')]], ['phone-open', 't']]],
  [world([card(), paused()]), [['phone-open', 't']]],
  [world([card(), idle()], { reconcile: live('a') }), [['phone-open', 't']]],
  [world([card(), idle()], { 'go-on': { $after: 50, $value: { $throws: 'No CLI' } } }), [['phone-open', 't'], ['tick', 50]]],
];

const waiting = (changes: Partial<Session> = {}) => live('old', { status: 'suspended', ...changes });
const STARTS: Array<[World, Call[]]> = [
  [world([card()], { reconcile: live('a') }), [['start', 't']]],
  [world([card()], { start: { $after: 50 } }), [['start', 't'], ['tick', 50]]],
  [world([card()], { start: { $after: 50, $value: { $throws: 'No CLI' } } }), [['start', 't'], ['tick', 50]]],
  [world([card()], { reconcile: { $throws: 'The rows cannot be read' } }), [['start', 't'], ['start', 'nobody']]],
  [world([card()], { lock: { $after: 50 } }), [['start', 't'], ['execute', 'p', `UPDATE tasks SET swimlane_id = '${DONE}'`], ['tick', 50]]],
  // Its column is gone.
  [world([card()]), [['execute', 'p', `PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'gone'`], ['start', 't']]],
  // It is paused, so it goes on.
  [world([card(), paused()], { sessions: [waiting()], worktree: { $after: 50 } }), [['start', 't'], ['tick', 50]]],
  [world([card(), paused()], { sessions: [waiting()], reconcile: { $each: [null, live('a')] } }), [['start', 't']]],
  [world([card(), paused()], { sessions: [waiting()], reconcile: { $each: [null, { $throws: 'The rows cannot be read' }] } }), [['start', 't']]],
  [world([card(), paused()], { sessions: [waiting()], worktree: { $after: 50, $value: { $throws: 'fatal: not a git repository' } } }), [['start', 't'], ['tick', 50]]],
  [world([card(), paused()], { sessions: [waiting()], lock: { $each: [null, { $after: 50 }] } }), [['start', 't'], ['call-off', 't'], ['tick', 50]]],
  // A second start comes while the first is slow, and waits for the task's lock.
  [world([card()], { start: { $after: 50 }, lock: { $each: [null, { $after: 60 }] }, reconcile: { $each: [null, live('new')] } }), [['start', 't'], ['start', 't'], ['tick', 50], ['tick', 10]]],
  // The computer's resume still makes the worktree.
  [world([card(), paused()], { sessions: [waiting()], worktree: { $after: 50 } }), [RESUME, ['start', 't'], ['resuming', 't'], ['tick', 50], ['resuming', 't']]],
];

const ASKED = { owner: true, sessions: [waiting()] };
const AGENTS: Array<[World, Call[]]> = [
  [world([card(), paused()], ASKED), [['agent', 't', 'caller', 'Look again'], HELD, ['agent', 'nobody', 'caller']]],
  // The project is removed meanwhile.
  [world([card(), paused()], { owner: { $after: 50, $value: true } }), [['agent', 't'], ['close', 'p'], ['tick', 50]]],
  [world([card(), paused()], { owner: { $each: [false, { $after: 50, $value: true }] }, sessions: [waiting()] }), [['agent', 't', 'caller', 'Look again'], HELD, ['agent', 't'], ['execute', 'p', 'DELETE FROM sessions; DELETE FROM tasks'], ['tick', 50]]],
  [world([card({ swimlane_id: DONE }), paused()], ASKED), [['agent', 't', 'caller']]],
  [world([card(), paused()], { ...ASKED, sessions: [live('a')], writable: true }), [['agent', 't', 'caller', 'Look again'], HELD]],
  [world([card(), paused()], { ...ASKED, 'workflow-state': { $each: ['paused', { $throws: 'It cannot be read' }] } }), [['agent', 't', 'caller'], ['agent', 't', 'caller']]],
  [world([card(), paused()], { ...ASKED, 'under-recovery': true }), [['agent', 't', 'caller']]],
  [world([card()], { owner: true }), [['agent', 't', 'caller', 'Look again'], HELD]],
  [world([card(), paused()], ASKED), [['agent', 't', 'caller', 'x'.repeat(20_001)], HELD]],
  // It waits in line, before and after.
  [world([card(), paused()], { ...ASKED, sessions: [live('a', { status: 'queued' })] }), [['agent', 't', 'caller', 'Look again'], ['agent', 't', 'caller']]],
  [world([card(), paused()], { ...ASKED, started: { $by: { new: live('new', { status: 'queued' }) } } }), [['agent', 't', 'caller']]],
  // Its start is under way. The message goes to it once that is over.
  [world([card(), paused()], { ...ASKED, sessions: [live('a')] }), [
    ['agent', 't', 'caller'], ['tick', 500], ['agent', 't', 'caller', 'Look again'], ['agent', 't', 'caller', 'And here'], ['tick', 1000], ['now', 'writable', true], ['tick', 499], PASTES, ['tick', 1], PASTES, HELD, ['tick', 1000], PASTES,
    ['now', 'writable', false], ['agent', 't', 'caller', 'Once more'], ['tick', 599_500], ['now', 'sessions', [waiting()]], ['tick', 500], ['now', 'writable', true], ['now', 'sessions', [live('a')]], ['tick', 1000], PASTES,
  ]],
  [world([card(), paused()], { ...ASKED, sessions: [live('a')] }), [['agent', 't', 'caller', 'Look again'], ['tick', 600_000], ['now', 'writable', true], ['tick', 1000], PASTES]],
  [world([card(), paused()], { ...ASKED, sessions: [live('a')] }), [['agent', 't', 'caller', 'Look again'], ['now', 'writable', true], ['now', 'shutting-down', true], ['tick', 500], ['now', 'shutting-down', false], ['tick', 1000], PASTES]],
  [world([card(), paused()], { ...ASKED, worktree: { $after: 700 } }), [['resume', 't'], ['agent', 't', 'caller', 'Look again'], ['tick', 500], ['tick', 200], ['tick', 300], HELD]],
  // Something else came first, and a start that failed.
  [world([card(), paused()], { ...ASKED, worktree: { $after: 50 } }), [['agent', 't', 'caller'], ['call-off', 't'], ['tick', 50]]],
  [world([card(), paused()], { ...ASKED, 'go-on': { $throws: 'No CLI' } }), [['agent', 't', 'caller', 'Look again'], HELD]],
];

export const resumeScenarios = (inputs: Array<[World, Call[]]>) => scenarios(app, inputs);

export default {
  'resume-refusals': scenarios(app, REFUSALS),
  'resume-plans': scenarios(app, PLANS),
  'resume-openings': scenarios(app, OPENINGS),
  'resume-entries': scenarios(app, ENTRIES),
  'plain-resumes': scenarios(app, PLAINS),
  'resumes-on-open': scenarios(app, OPENS),
  'session-starts': scenarios(app, STARTS),
  'resumes-for-agents': scenarios(app, AGENTS),
};
