// Messages to an agent: into its terminal, held until it can take them, and the comments on changed lines.
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import * as abandoned from '../../../../../src/main/automations/turn-end/abandoned-turns';
import * as delivery from '../../../../../src/main/automations/turn-end/agent-message-delivery';
import { holdMoveMessage } from '../../../../../src/main/automations/turn-end/hold-move-message';
import * as recaps from '../../../../../src/main/automations/turn-end/recap-turns';
import * as passes from '../../../../../src/main/automations/turn-end/turn-end-passes';
import { buildChangesCommentPayload, cutDiff, type CommentPayloadOptions } from '../../../../../src/main/changes-comments/comment-payload';
import { sendChangesComment } from '../../../../../src/main/changes-comments/send-comment';
import { projectDbs } from '../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../src/main/db/repositories/task-repository';
import { setRemoteGitResolver } from '../../../../../src/main/git/remote-git';
import * as held from '../../../../../src/main/held-messages/held-messages';
import { taskSendTarget } from '../../../../../src/main/held-messages/send-target';
import { deliverTaskEditNote, taskAgentState } from '../../../../../src/main/held-messages/task-edit-note-delivery';
import type { IpcContext } from '../../../../../src/main/ipc/ipc-context';
import { PasteSubmitError } from '../../../../../src/main/pty/paste-engine';
import type { ChangesCommentInput } from '../../../../../src/shared/types';
import { database, parts, RAN, reports, type Reply } from './runs';
import { scenarios, type Call, type Log, type Methods } from './steps';

/** What the made-up session manager knows of a session. */
export interface GivenSession {
  task?: string;
  status?: string;
  transient?: boolean;
  /** It is the Design agent of its task. */
  design?: boolean;
  /** `false`: its terminal takes no keys. */
  writable?: boolean;
  /** Its CLI has not come up. */
  starting?: boolean;
  queues?: boolean;
  bracketed?: boolean;
  agent?: string;
  folder?: string;
  /** `unknown`: nothing was heard of it yet. */
  activity?: string;
  background?: boolean;
}

/** An answer to a paste. `detail` and `sender` are for the port: what the original's paste engine says of it. */
interface PasteReply extends Reply { code?: 'held' | 'aborted' | 'timeout'; stage?: 'writing' | 'enter'; before?: boolean; detail?: string; sender?: string }

interface World {
  replies?: Record<string, PasteReply[]>;
  sessions?: Record<string, GivenSession>;
  sql?: string[];
}

/** The session manager and the terminal, made up. Both are asked by many of the originals. */
export function terminal(world: World, log: Log) {
  const ask = parts(world, log);
  const sessions = structuredClone(world.sessions ?? {});
  // What each paste answers beside what every part can.
  const pastes = structuredClone(world.replies?.paste ?? []);
  const keysFor = new Set<string>();
  const outcomes: Array<(report: unknown) => void> = [];
  /** A wait that ends with yes, unless the world says something else or the signal stops it. */
  const wait = async (part: string, values: unknown[], signal?: AbortSignal) => {
    const heeds = world.replies?.[part]?.[0]?.heeds;
    try {
      const answer = await ask(part, values, signal);
      return answer === undefined ? !(heeds && signal?.aborted) : Boolean(answer);
    } catch {
      return false;
    }
  };
  const sessionOf = (id: string) => {
    const given = sessions[id];
    if (!given || given.status === 'gone') return undefined;
    return { id, taskId: given.task ?? 'task', projectId: 'project', pid: null, status: given.status ?? 'running', shell: '', cwd: '', startedAt: 't', exitCode: null, resuming: false, transient: given.transient ?? false, ...(given.design ? { designAgentFor: given.task ?? 'task' } : {}) };
  };
  const manager = Object.assign(new EventEmitter(), {
    getSession: sessionOf,
    findLiveSessionByTaskId: (taskId: string) => Object.keys(sessions).map(sessionOf).find((session) => session?.taskId === taskId && ['running', 'queued'].includes(session.status)),
    isWritable: (id: string) => sessionOf(id)?.status === 'running' && sessions[id].writable !== false,
    agentStartPending: (id: string) => sessions[id]?.starting === true,
    getSessionAgentName: (id: string) => sessions[id]?.agent,
    getSessionCommandCwd: (id: string) => sessions[id]?.folder,
    pasteQueuesMidTurn: (id: string) => sessions[id]?.queues === true,
    bracketedPasteMode: (id: string) => sessions[id]?.bracketed ?? null,
    getActivityCache: () => Object.fromEntries(Object.entries(sessions).filter(([, given]) => given.activity !== 'unknown').map(([id, given]) => [id, given.activity ?? 'idle'])),
    isTurnHeldByBackgroundWork: (id: string) => sessions[id]?.background === true,
    awaitAgentLaunched: (id: string, timeoutMs: number, signal: AbortSignal) => wait('launched', [id, timeoutMs], signal),
    awaitAgentReady: (id: string) => wait('ready', [id]),
    awaitInputReady: (id: string, timeoutMs: number, signal: AbortSignal) => wait('input', [id, timeoutMs], signal),
    readPendingDraft: async (id: string) => (await ask('draft', [id])) ?? null,
  });
  return {
    ask,
    sessions,
    context: {
      sessionManager: manager,
      terminalSubmitScheduler: {
        scheduleKeystrokes: (taskId: string, sessionId: string, commands: Array<{ text: string }>, options: { mode: string; freshlySpawned?: boolean; onOutcome: (report: unknown) => void }) => {
          log(['keys', outcomes.length, taskId, sessionId, commands[0].text, options.mode, options.freshlySpawned === true]);
          outcomes.push(options.onOutcome);
        },
        hasPending: (taskId: string) => keysFor.has(taskId),
        awaitIdle: async (taskId: string, timeoutMs: number, signal: AbortSignal) => (await ask('keys-idle', [taskId, timeoutMs], signal).catch(() => 'aborted')) ?? 'idle',
      },
      terminalSubmit: {
        submitContent: async (sessionId: string, text: string, options: { source: string; signal?: AbortSignal; automated?: boolean; origin?: string; bracketed?: boolean; clearanceTimeoutMs?: number; retryEnter?: boolean; verifier?: unknown; onEntered?: () => void }) => {
          const reply = pastes.shift() ?? ({} as PasteReply);
          try {
            await ask('paste', [sessionId, text, {
              source: options.source, automated: options.automated === true, person: options.origin === 'person', bracketed: options.bracketed === true,
              clearance: options.clearanceTimeoutMs ?? null, once: options.retryEnter === false, verified: options.verifier !== undefined,
            }], options.signal);
          } catch (error) {
            if (!reply.code) throw error;
            throw new PasteSubmitError(reply.code, String((error as Error).message), { heldReason: reply.stage ? 'the terminal was busy' : undefined, heldStage: reply.stage, ...(reply.before ? { beforeWrite: true as const } : {}) });
          }
          options.onEntered?.();
        },
      },
    },
    methods: {
      session: (id: string, changes: GivenSession) => { sessions[id] = { ...sessions[id], ...changes }; },
      changed: (id: string, status: string) => {
        sessions[id] = { ...sessions[id], status };
        manager.emit('session-changed', id, sessionOf(id));
      },
      emit: (event: string, id: string) => {
        if (event === 'exit' || event === 'session-removed') sessions[id] = { ...sessions[id], status: 'gone' };
        const isTurn = event.startsWith('turn-ended');
        manager.emit(event, isTurn ? { sessionId: id, taskId: sessions[id]?.task ?? 'task', projectId: 'project', agentSessionId: null, isolatedSwimlaneId: null, turnStartedAt: null, workSerial: 1, transcriptAnchor: null } : id);
      },
      activity: (id: string, state: string) => {
        sessions[id] = { ...sessions[id], activity: state };
        manager.emit('activity', id, state);
      },
      output: (id: string) => { manager.emit('output-seen', id); },
      'keys-pending': (taskId: string, isPending: boolean) => { if (isPending) keysFor.add(taskId); else keysFor.delete(taskId); },
      'keys-done': (index: number, outcome: string, changes: object = {}) => { outcomes[index]({ sessionId: 'session', outcome, ...changes }); },
    } satisfies Methods as Methods,
  };
}

export const contextOf = (made: object) => ({
  currentProjectId: 'project',
  currentProjectPath: '/repo',
  projectRepo: { getById: (id: string) => (id === 'project' ? { id, name: 'Project', path: '/repo' } : undefined) },
  boardConfigManager: { getDefaultBaseBranch: () => null },
  configManager: { getEffectiveConfig: () => ({ git: { defaultBaseBranch: 'main' }, artifacts: {} }) },
  ...made,
}) as unknown as IpcContext;

const reportOf = (outcome: string, changes: object = {}) => ({ sessionId: 'session', outcome, ...changes }) as never;

function app(world: World, log: Log): Methods {
  const made = terminal(world, log);
  const context = contextOf(made.context);
  const db = database(world.sql);
  projectDbs.clear();
  projectDbs.set('project', db);
  projectDbs.set('nowhere', { prepare: () => { throw new Error('No database'); } } as never);
  held.resetHeldMessagesForTests();
  for (const kept of [delivery.pasteChains, passes.groupControllers, passes.followUps, passes.messageDeliveryControllers]) kept.clear();
  recaps.resetRecapSessionsForTests();
  abandoned.resetAbandonedTurnsForTests();
  reports(log, held.heldMessagesReporter, 'held_messages');
  const stop = held.registerHeldMessageFlush(context);
  const offEntered = held.onHeldPasteEntered((sessionId, rowIds) => log(['entered', sessionId, rowIds]));
  const claims: Array<held.HeldClaim | null> = [];
  const controllers: AbortController[] = [];
  const releases: Array<() => void> = [];
  const heard = (report: { outcome: string; reason?: string; textReachedAgent?: false }) => log(['heard', report.outcome, report.reason ?? null, report.textReachedAgent !== false]);
  const signal = () => {
    const controller = new AbortController();
    controllers.push(controller);
    return controller.signal;
  };
  const taskOf = () => new TaskRepository(db).getById('task')!;
  const writeFile = fs.promises.writeFile;
  const say = (part: string) => (outcome: unknown) => { log([part, outcome]); };
  return {
    ...made.methods,
    // Held messages.
    hold: (input: object, admits: string | null = null) => held.holdTaskMessage(context, { projectId: 'project', taskId: 'task', ...input, admit: () => { log(['admit']); return admits; } } as never),
    'hand-over': (sessionId?: string) => held.handOverHeldMessages(context, { projectId: 'project', taskId: 'task', sentToSession: sessionId }),
    flush: (acceptHeld: boolean) => held.flushHeldIfLive(context, 'project', 'task', { acceptHeld }),
    claim: (projectId = 'project') => {
      const claim = held.claimHeldMessages(context, projectId, 'task');
      claims.push(claim);
      return claim && [claim.ids, claim.text];
    },
    commit: (index: number, sessionId: string) => claims[index]!.commit(sessionId),
    fail: (index: number, reason: string) => claims[index]!.fail(reason),
    release: (index: number, flush: boolean) => claims[index]!.release({ flush }),
    settled: (index: number) => claims[index]!.isSettled(),
    settle: (index: number, outcome: string, changes: object, flushOnRelease: boolean) => held.settleClaimFromReport(claims[index]!, reportOf(outcome, changes), { flushOnRelease }),
    'commit-when-runs': (index: number, sessionId: string) => held.commitWhenSessionRuns(context, claims[index]!, sessionId),
    replay: (sessionId: string, prompt: string) => held.rideHeldCarriedByReplay(context, { projectId: 'project', taskId: 'task', sessionId, prompt }),
    undelivered: (projectId: string | null, message: string, outcome: string, changes: object, taskStayed: boolean) => held.holdUndeliveredOpening(context, { projectId, taskId: 'task', message, report: reportOf(outcome, changes), taskStayed }),
    'after-turn': (index: number, sessionId: string) => held.pasteHeldAfterTurn(context, claims[index]!, sessionId),
    remainder: (unsentPrompt: string | null, index: number | null, heldInPrompt: boolean, heldAfterTurn: boolean, reported: boolean) => held.deliverOpeningRemainder(context, {
      taskId: 'task', sessionId: 'session', unsentPrompt, held: index === null ? null : claims[index], heldInPrompt, heldAfterTurn, verifier: null, ...(reported ? { onReport: heard } : {}),
    }),
    clear: (projectId = 'project') => held.clearHeldMessages(projectId, 'task'),
    defer: (sessionId: string) => held.deferHeldUntilTurnEnd(sessionId),
    pending: (sessionId: string, taskId: string | null) => held.hasHeldDeliveryPending(sessionId, taskId),
    claimed: (rowId: string) => held.isHeldRowClaimed('task', rowId),
    'hold-move': (projectId: string, message: string) => { holdMoveMessage(context, { projectId, taskId: 'task', message }, say('move-message')); },
    unhear: () => { offEntered(); },
    close: () => stop(),
    sql: (statement: string) => { db.exec(statement); },
    rows: () => db.prepare('SELECT id, session_id, caller_session_id, caller_task_id, caller_project_id, message, status, error, template FROM session_messages_sent ORDER BY rowid').all(),
    // Where a message goes, and the note about an edit.
    target: () => taskSendTarget(context, 'task'),
    state: (role?: 'todo' | 'done' | 'column') => taskAgentState(context, 'project', taskOf(), role === undefined ? undefined : role === 'column' ? null : role),
    'edit-note': (note: string) => deliverTaskEditNote(context, 'project', taskOf(), note),
    // Messages to an agent that runs.
    wait: (message: string, mode: 'immediate' | 'deferred', options: object = {}) => delivery.deliverAgentMessageAndWait(context, {
      taskId: 'task', sessionId: 'session', message, mode, verifier: null, turnWait: 'when-deferred', abortReason: 'It was called off.', ...options, signal: signal(),
    }),
    send: (message: string, mode: 'immediate' | 'deferred', freshlySpawned: boolean) => delivery.deliverAgentMessageInBackground(context, { taskId: 'task', sessionId: 'session', message, mode, verifier: null, freshlySpawned, onOutcome: heard }),
    'paste-later': (message: string, acceptHeld: boolean) => delivery.pasteAgentMessageInBackground(context, { taskId: 'task', sessionId: 'session', message, acceptHeld, onOutcome: heard }),
    'queued-start': (sessionId: string) => delivery.awaitQueuedSessionStart(context, sessionId, signal()),
    opening: (prompt: string, singleSubmit: boolean) => delivery.deliverOpeningPromptAndWait(context, { taskId: 'task', sessionId: 'session', prompt, verifier: null, signal: signal(), singleSubmit }),
    abort: (index: number) => controllers[index].abort(),
    'supersede-deliveries': () => passes.supersedeMessageDeliveries('task'),
    'has-delivery': () => passes.hasPendingMessageDelivery('task'),
    // The comments on changed lines.
    comment: (input: object, taskId = 'task', projectId?: string) => sendChangesComment(context, taskId, { file: 'src/a.ts', lines: '1-2', view: 'working', commit: null, diff: '+a < b', comment: ' Why? ', ...input } as ChangesCommentInput, projectId),
    'no-project': () => { Object.assign(context, { currentProjectId: null }); },
    'settings-break': () => { Object.assign(context.configManager, { getEffectiveConfig: () => { throw new Error('No settings'); } }); },
    remote: () => { setRemoteGitResolver(() => ({}) as never); },
    'disk-full': () => { fs.promises.writeFile = async () => { throw new Error('No room'); }; },
    files: () => Object.fromEntries([...(globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files].map(([file, bytes]) => [file, String(bytes)])),
    // Sessions that begin with a recap.
    recap: (sessionId: string, kind: recaps.RecapKind) => recaps.markRecapSession(sessionId, kind),
    'recap-idle': (sessionId: string, at: number) => recaps.noteRecapSessionIdle(sessionId, at),
    'recap-prompt': (sessionId: string) => recaps.noteRecapSessionPrompt(sessionId),
    'recap-turn': (sessionId: string, at: number | null) => recaps.isRecapTurn(sessionId, at),
    'recap-kind': (sessionId: string) => [recaps.recapKindOf(sessionId), recaps.isExpiredRecapSession(sessionId)],
    'recap-ended': (sessionId: string, timeoutMs: number) => recaps.whenRecapTurnEnds(sessionId, timeoutMs),
    'recap-pause': (sessionId: string) => recaps.pauseRecapTurnWait(sessionId),
    'recap-forget': (sessionId: string, proceed: boolean) => recaps.forgetRecapSession(sessionId, proceed),
    'recap-carry': (sessionId: string, replacement: string | null, replacementFails: boolean) => recaps.carryRecapAcross(sessionId, async () => (await made.ask('replace', [])) ?? 'replaced', () => {
      if (replacementFails) throw new Error('No session');
      return replacement;
    }),
    // What goes on after a turn.
    'track-group': () => { signal(); releases.push(passes.trackTurnEndGroup('task', controllers.at(-1)!)); },
    'track-follow-up': (message: string) => { signal(); releases.push(passes.trackTurnEndFollowUp('task', controllers.at(-1)!, { message, report: say('follow-up') })); },
    'track-delivery': () => { signal(); releases.push(passes.trackMessageDelivery('task', controllers.at(-1)!)); },
    'release-tracked': (index: number) => releases[index](),
    sending: (index: number) => passes.markMoveFollowUpSending('task', controllers[index]),
    take: () => {
      const taken = passes.takeMoveFollowUpMessage('task');
      taken?.report({ kind: 'delivered' });
      return taken?.message;
    },
    supersede: (exceptOwnGroup: boolean) => passes.supersedeTurnEndWork('task', { exceptOwnGroup }),
    passes: () => [passes.hasTurnEndGroup('task'), passes.hasMoveFollowUp('task'), passes.hasPendingMessageDelivery('task'),
      ...controllers.map((controller) => (controller.signal.aborted ? (controller.signal.reason === passes.MOVE_FOLLOW_UP_HANDED_TO_RECOVERY ? 'recovery' : 'stopped') : 'goes on'))],
    // Turns that nobody judged.
    'user-work': (sessionId: string) => abandoned.noteUserWork(sessionId),
    'turn-end': (sessionId: string) => abandoned.noteTurnEnded(sessionId),
    abandon: (sessionId: string, turnEndMark: number, taskId = 'task') => abandoned.noteAbandonedTurn({ payload: { sessionId, taskId } as never, columnId: 'column', userWorkMarkAtTurnEnd: 0, turnEndMarkAtTurnEnd: turnEndMark }),
    abandoned: (sessionId: string) => [abandoned.hasAbandonedTurn(sessionId), abandoned.userWorkMark(sessionId), abandoned.turnEndMark(sessionId)],
    'take-abandoned': (sessionId: string) => abandoned.takeAbandonedTurn(sessionId)?.columnId,
    'forget-abandoned': (sessionId: string | null) => { if (sessionId === null) abandoned.forgetAbandonedTurnsForTask('task'); else abandoned.forgetAbandonedTurnSession(sessionId); },
    end: () => { stop(); offEntered(); setRemoteGitResolver(null); fs.promises.writeFile = writeFile; },
  };
}

const live = { session: {} };
const MOVED = `UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'done')`;
const WORKING = 'UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role IS NULL ORDER BY position LIMIT 1)';
export const RECORD = (changes: Record<string, string | null>) => {
  const row: Record<string, string | null> = { id: 'record', task_id: 'task', session_type: 'claude_agent', agent_session_id: 'conversation', command: 'c', cwd: '/', status: 'suspended', started_at: 't', ...changes };
  return `INSERT INTO sessions (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map((value) => (value === null ? 'NULL' : `'${value}'`)).join(', ')})`;
};
const HOLD = (message: string, input: object = {}): Call => ['hold', { message, ...input }];
const LONG = 'x'.repeat(1_001);
const rowId = (index: number) => `00000000-0000-4000-8000-${String(index).padStart(12, '0')}`;

const heldMessages: Array<[World, Call[]]> = [
  // What is refused.
  [{}, [HOLD('Hi', { taskId: 'other' }), HOLD('y'.repeat(20_000)), HOLD(`${'y'.repeat(19_999)}\u{1f600}`), ['hold', { message: 'No' }, 'Not now.'], ['hold', { message: 'No', projectId: 'nowhere' }], ['sql', MOVED], HOLD('Hi'), ['hold-move', 'project', 'Hi'], ['hold-move', 'nowhere', 'Hi'], ['rows']]],
  [{ sql: ["UPDATE tasks SET archived_at = 't'"] }, [HOLD('Hi')]],
  // Held, claimed and settled. A claim is settled once.
  [{}, [
    HOLD('One', { callerSessionId: 's', callerTaskId: 't', callerProjectId: 'p' }), HOLD('Two {{title}}'), ['pending', 'session', 'task'], ['claim'], ['claim'], ['pending', 'session', 'task'], ['pending', 'session', null], ['claimed', rowId(8)], ['claimed', 'x'],
    HOLD('Three {{title}}'), ['claim'], ['commit', 0, 'session'], ['fail', 0, 'late'], ['release', 0, true], ['settled', 0], ['settled', 2], ['fail', 2, 'It broke'], ['rows'], ['claim'], ['pending', 'session', 'task'],
  ]],
  [{}, [HOLD('One'), ['claim'], ['release', 0, false], ['claim'], ['settle', 1, 'failed', { textReachedAgent: false }, false], ['claim'], ['settle', 2, 'aborted', {}, false], ['rows']]],
  [{}, [HOLD('One'), ['claim'], ['settle', 0, 'confirmed', {}, false], HOLD('Two'), ['claim'], ['settle', 1, 'failed', { reason: 'It hung' }, true], ['rows']]],
  // The database refuses. The rows stay taken.
  [{ sql: ["CREATE TRIGGER no BEFORE UPDATE ON session_messages_sent BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, [HOLD('One'), ['claim'], ['commit', 0, 'session'], ['claim'], ['claimed', rowId(8)], ['clear'], ['claimed', rowId(8)], ['claim', 'nowhere'], ['clear', 'nowhere']]],
  [{ sql: [] }, [HOLD('One', { template: true }), HOLD('Two'), ['rows'], ['clear'], ['rows'], ['claim'], ['clear']]],
  // A live agent gets them.
  [{ sessions: live }, [HOLD('One'), ['rows']]],
  [{ sessions: live }, [['session', 'session', { activity: 'thinking' }], HOLD('One'), HOLD('Two'), ['tick', 2_000], ['activity', 'session', 'idle'], ['tick', 1_500], ['rows']]],
  [{ sessions: live, replies: { paste: [{ fails: 'busy', code: 'held', stage: 'writing', detail: 'The message was not pasted: the terminal was busy.' }] } }, [HOLD('One'), ['tick', 1_500], ['rows'], ['flush', false], ['tick', 1_500], ['rows']]],
  [{ sessions: live, replies: { paste: [{ fails: 'busy', code: 'held', stage: 'enter', detail: 'The message was pasted, but Enter was not pressed: the terminal was busy.' }] } }, [HOLD('One'), ['tick', 1_500], ['rows']]],
  [{ sessions: { session: { transient: true } } }, [HOLD('One')]],
  [{ sessions: { session: { writable: false } } }, [HOLD('One')]],
  [{ sessions: { session: { status: 'queued' } } }, [HOLD('One'), ['changed', 'session', 'running'], ['tick', 999], ['tick', 1], ['tick', 1_500], ['changed', 'session', 'running'], ['tick', 1_000], ['rows']]],
  // One that waits for the user, or for the end of its turn.
  [{ sessions: live }, [['recap', 'session', 'expired'], HOLD('One'), ['pending', 'session', null], ['hand-over', 'session'], ['tick', 1_500], HOLD('Two'), HOLD('Three', { sentToSession: 'session' }), ['tick', 1_500], ['rows']]],
  [{ sessions: live }, [['defer', 'session'], ['pending', 'session', null], HOLD('One'), ['emit', 'turn-ended', 'session'], ['tick', 1_500], HOLD('Two'), ['tick', 1_500], ['emit', 'turn-ended', 'session'], ['rows']]],
  [{ sessions: { session: { activity: 'thinking', background: true } } }, [['defer', 'session'], HOLD('One'), ['emit', 'turn-ended-held', 'session'], ['tick', 1_500], HOLD('Two'), ['tick', 1_500], ['rows']]],
  [{ sessions: live }, [['defer', 'session'], HOLD('One'), ['changed', 'session', 'suspended'], ['pending', 'session', null], ['emit', 'session-removed', 'session']]],
  // A listener that went away.
  [{ sessions: live }, [['unhear'], HOLD('One'), ['tick', 1_500], ['rows']]],
  // Messages in the first prompt of an agent.
  [{}, [HOLD('One'), ['claim'], ['commit-when-runs', 0, 'session'], ['rows'], ['session', 'session', {}], ['claim'], ['commit-when-runs', 1, 'session'], ['rows']]],
  [{}, [HOLD('One'), ['claim'], ['session', 'session', { status: 'queued', starting: true }], ['commit-when-runs', 0, 'session'], ['pending', 'session', null], ['changed', 'session', 'queued'], ['changed', 'session', 'running'], ['pending', 'session', null], ['emit', 'agent-ran', 'session'], ['emit', 'agent-ran', 'session'], ['rows']]],
  [{}, [HOLD('One'), ['claim'], ['session', 'session', { status: 'queued' }], ['commit-when-runs', 0, 'session'], HOLD('Two'), ['claim'], ['commit-when-runs', 1, 'session'], ['settled', 0], ['emit', 'exit', 'session'], ['settled', 1], ['rows']]],
  [{}, [HOLD('One'), ['claim'], ['session', 'session', { starting: true }], ['session', 'session', { writable: false }], ['commit-when-runs', 0, 'session'], HOLD('Two'), ['claim'], ['commit-when-runs', 1, 'session'], ['settled', 0], ['emit', 'exit', 'session'], ['rows'], ['claim']]],
  [{}, [HOLD('One'), ['claim'], ['session', 'session', { starting: true }], ['commit-when-runs', 0, 'session'], ['session', 'session', { starting: false }], ['changed', 'session', 'exited'], ['rows']]],
  [{ sql: [RECORD({ launch_failed_at: 't' })] }, [HOLD('One'), ['claim'], ['session', 'session', { starting: true }], ['commit-when-runs', 0, 'session'], ['emit', 'exit', 'session'], ['rows']]],
  [{}, [HOLD('One'), HOLD('Two'), ['claim'], ['session', 'session', { starting: true }], ['session', 'other', { status: 'queued', task: 'x' }], ['commit-when-runs', 0, 'session'], ['close'], ['settled', 0], ['claim']]],
  [{ sessions: live }, [['session', 'session', { starting: true, writable: false }], HOLD('One'), ['replay', 'session', 'Go\n\nOne'], ['pending', 'session', null], ['emit', 'agent-ran', 'session'], ['replay', 'session', 'One'], HOLD('Two'), ['replay', 'session', 'Nothing'], ['claim'], ['rows']]],
  // The first prompt of an agent that never started.
  [{ sessions: { session: { starting: true, writable: false } } }, [
    ['undelivered', 'project', 'One', 'failed', {}, true], ['undelivered', 'project', 'Two', 'failed', { textReachedAgent: false }, false], ['undelivered', null, 'Three', 'failed', { textReachedAgent: false }, true],
    ['undelivered', 'project', 'y'.repeat(20_001), 'failed', { textReachedAgent: false }, true], ['session', 'session', { starting: false }], ['undelivered', 'project', 'Four', 'failed', { textReachedAgent: false }, true], ['rows'],
  ]],
  // What a start did not carry.
  [{ sessions: { session: { writable: false } } }, [HOLD('One'), ['claim'], ['remainder', 'Go\n\nOne', 0, true, false, true], ['tick', 1_500], ['rows'], ['remainder', '  ', null, false, false, false], ['remainder', 'Do it', null, false, false, false], ['keys-done', 0, 'confirmed']]],
  [{ sessions: { session: { writable: false } } }, [HOLD('One'), ['claim'], ['remainder', 'Go', 0, true, false, false], ['keys-done', 0, 'failed', { textReachedAgent: false }], ['settled', 0], ['claim'], ['remainder', '/go', 1, false, true, true], ['keys-done', 1, 'confirmed'], ['tick', 1_500], ['rows']]],
  [{ sessions: { session: { writable: false } } }, [HOLD('One'), ['claim'], ['remainder', null, 0, true, false, false], HOLD('Two'), ['claim'], ['remainder', null, 1, false, false, false], ['settled', 1], ['rows']]],
  [{ sessions: live, replies: { paste: [{ fails: 'gone', code: 'aborted', before: true }] } }, [['session', 'session', { writable: false }], HOLD('One'), ['claim'], ['session', 'session', { writable: true }], ['after-turn', 0, 'session'], ['tick', 1_500], ['tick', 1_500], ['rows']]],
  [{ sessions: live }, [['session', 'session', { writable: false }], ['hold-move', 'project', 'With the move'], ['rows']]],
  // The app closes while a session waits for its turn.
  [{}, [HOLD('One'), ['claim'], ['session', 'session', { status: 'queued' }], ['commit-when-runs', 0, 'session'], ['close'], ['settled', 0], ['claim'], ['changed', 'session', 'running'], ['settled', 1], ['rows']]],
  // A session that runs again once it was gone.
  ...['exit', 'session-removed'].map((event): [World, Call[]] => [{ sessions: { session: { status: 'queued' } } }, [
    ['changed', 'session', 'running'], ['tick', 1_000], ['emit', event, 'session'], HOLD('One'), ['changed', 'session', 'running'], ['tick', 1_000], ['tick', 1_500], ['rows'],
  ]]),
  // One that runs for no task gets nothing, whatever it turns into.
  ...[{ transient: true }, { task: '' }].map((given): [World, Call[]] => [{ sessions: { session: { status: 'queued', ...given } } }, [
    HOLD('One'), ['changed', 'session', 'running'], ['session', 'session', { transient: false, task: 'task' }], ['tick', 1_000], ['tick', 1_500], ['rows'],
  ]]),
  // One that a person woke is held back again.
  [{ sessions: live }, [['recap', 'session', 'expired'], ['hand-over', 'session'], HOLD('One'), ['tick', 1_500], HOLD('Two'), ['tick', 1_500], ['rows']]],
  // The variables of a saved prompt cannot be read.
  [{}, [HOLD('Fix {{title}}', { template: true }), HOLD('And {{title}}'), ['settings-break'], ['claim'], ['rows']]],
  // Thirty wait, more than a command takes, so the agent is told of all of them once its terminal is there.
  [{ sessions: { session: { writable: false } } }, [...Array.from({ length: 30 }, (_none, index) => HOLD(`Message ${index + 1}: ${'look '.repeat(80)}`)), ['claim'], ['remainder', 'Go', 0, true, false, false], ['keys-done', 0, 'confirmed'], ['claim'], ['rows']]],
];

const targets: Array<[World, Call[]]> = [
  [{}, [['target'], ['state'], ['edit-note', 'Edited'], ['rows']]],
  [{ sessions: live }, [['target'], ['state'], ['edit-note', 'Edited'], ['tick', 1_500], ['session', 'session', { starting: true }], ['target'], ['edit-note', 'Again'], ['session', 'session', { starting: false, writable: false }], ['target'], ['state'], ['session', 'session', { status: 'queued' }], ['target'], ['edit-note', 'More'], ['rows']]],
  [{ sessions: live, replies: { paste: [{ fails: 'gone', code: 'aborted', before: true, detail: 'x' }, {}] } }, [['edit-note', 'Edited'], ['tick', 1_500], ['tick', 1_500], ['rows']]],
  [{ sessions: live, replies: { paste: [{ fails: 'It broke' }] } }, [['edit-note', 'Edited'], ['tick', 1_500], ['rows']]],
  [{ sessions: live, replies: { launched: [{ value: false }] } }, [['edit-note', 'Edited'], ['sql', MOVED], ['rows']]],
  [{ sql: [WORKING, RECORD({})] }, [['state'], ['state', 'todo'], ['state', 'done'], ['state', 'column'], ['edit-note', 'Edited'], ['rows'], ['sql', MOVED], ['state'], ['state', 'column'], ['sql', "UPDATE tasks SET archived_at = 't'"], ['state', 'column'], ['edit-note', 'Edited']]],
  [{ sql: [WORKING, RECORD({ status: 'queued' })] }, [['state'], ['edit-note', 'Edited'], ['rows']]],
  [{ sql: [WORKING, RECORD({ agent_session_id: null })] }, [['state']]],
  [{ sessions: { session: { starting: true, writable: false } } }, [['target'], ['state'], ['edit-note', 'Edited'], ['rows']]],
];

const SESSION: World = { sessions: live };
const deliveries: Array<[World, Call[]]> = [
  // Typed: one short line, and any slash command.
  [SESSION, [['wait', 'Go', 'deferred'], ['keys-done', 0, 'confirmed'], ['wait', '/go\nnow', 'immediate'], ['keys-done', 1, 'failed', { reason: 'It hung' }], ['wait', 'x'.repeat(1_000), 'immediate'], ['abort', 2], ['keys-done', 2, 'confirmed'], ['wait', 'Go', 'immediate'], ['keys-done', 3, 'cancelled'], ['send', 'Go', 'deferred', true], ['keys-done', 4, 'unconfirmed']]],
  // Pasted.
  [SESSION, [['wait', LONG, 'immediate'], ['wait', 'a\nb', 'deferred'], ['tick', 1_499], ['tick', 1]]],
  [SESSION, [['wait', 'a\nb', 'immediate', { turnWait: 'always' }], ['keys-pending', 'task', true], ['tick', 1_500], ['keys-pending', 'task', false], ['tick', 1_500]]],
  [{ sessions: { session: { status: 'exited' } } }, [['wait', 'a\nb', 'immediate'], ['send', 'a\nb', 'immediate', false]]],
  [{ sessions: live, replies: { launched: [{ value: false }, { value: false }] } }, [['wait', 'a\nb', 'immediate'], ['send', 'a\nb', 'immediate', false]]],
  [{ sessions: live, replies: { launched: [{ heeds: true }] } }, [['wait', 'a\nb', 'immediate'], ['abort', 0]]],
  [{ sessions: live, replies: { launched: [{ after: 10, value: false }, { after: 10, value: false }] } }, [['wait', 'a\nb', 'immediate'], ['session', 'session', { status: 'gone' }], ['tick', 10], ['session', 'session', { status: 'running' }], ['send', 'a\nb', 'immediate', false], ['session', 'session', { status: 'gone' }], ['tick', 10]]],
  [{ sessions: { session: { activity: 'thinking' } } }, [['wait', 'a\nb', 'deferred'], ['wait', 'c\nd', 'deferred'], ['wait', 'e\nf', 'immediate'], ['abort', 1], ['emit', 'exit', 'session']]],
  [{ sessions: { session: { activity: 'thinking' } } }, [['wait', 'a\nb', 'deferred'], ['tick', 600_000], ['wait', 'a\nb', 'deferred'], ['abort', 1]]],
  [{ sessions: { session: { activity: 'thinking', background: true } } }, [['wait', 'a\nb', 'deferred', { acceptHeld: true, idleWithoutQuietMs: 3_000 }], ['tick', 1_000], ['output', 'session'], ['tick', 1_000], ['output', 'session'], ['tick', 1_000]]],
  [{ sessions: live, replies: { paste: [{ fails: 'It broke' }] } }, [['wait', 'a\nb', 'immediate'], ['wait', 'a\nb', 'immediate']]],
  [{ sessions: live, replies: { paste: [{ heeds: true }] } }, [['wait', 'a\nb', 'immediate'], ['wait', 'c\nd', 'immediate'], ['abort', 0]]],
  // In the background, one after the other.
  [SESSION, [['send', 'a\nb', 'immediate', false], ['has-delivery'], ['send', 'c\nd', 'deferred', false], ['tick', 1_500], ['tick', 1_500], ['has-delivery']]],
  [{ sessions: { session: { activity: 'thinking' } } }, [['send', 'a\nb', 'deferred', false], ['send', 'c\nd', 'deferred', false], ['supersede-deliveries'], ['has-delivery'], ['supersede-deliveries']]],
  [{ sessions: { session: { activity: 'thinking' } } }, [['send', 'a\nb', 'deferred', false], ['tick', 3_600_000]]],
  [{ sessions: { session: { activity: 'thinking' } } }, [['send', 'a\nb', 'deferred', false], ['emit', 'exit', 'session']]],
  [{ sessions: { session: { background: true, activity: 'thinking' } } }, [['paste-later', 'a', true], ['tick', 1_500], ['paste-later', 'a', false], ['tick', 1_500], ['activity', 'session', 'idle'], ['tick', 1_500]]],
  [{ sessions: live, replies: { input: [{ value: false }, { after: 5, value: false }, { heeds: true }] } }, [['send', 'a\nb', 'deferred', false], ['send', 'a\nb', 'deferred', false], ['session', 'session', { status: 'gone' }], ['tick', 5], ['session', 'session', { status: 'running' }], ['send', 'a\nb', 'deferred', false], ['supersede-deliveries']]],
  [{ sessions: live, replies: { launched: [{ heeds: true }] } }, [['send', 'a\nb', 'deferred', false], ['supersede-deliveries']]],
  [{ sessions: live, replies: { paste: [{ heeds: true }, { fails: 'It broke' }, { fails: 'slow', code: 'timeout', detail: 'The paste did not finish in time.' }] } }, [['send', 'a\nb', 'deferred', false], ['tick', 1_500], ['supersede-deliveries'], ['send', 'a\nb', 'deferred', false], ['tick', 1_500], ['send', 'a\nb', 'deferred', false], ['tick', 1_500]]],
  // Into a turn that goes on.
  [{ sessions: { session: { activity: 'thinking', queues: true } } }, [['send', 'a\nb', 'immediate', false], ['send', 'a\nb', 'immediate', true], ['send', 'a\nb', 'deferred', false]]],
  [{ sessions: { session: { activity: 'thinking', queues: true } }, replies: { draft: [{ value: 'typed' }, { value: '' }, { fails: 'No draft' }] } }, [['send', 'a\nb', 'immediate', false], ['activity', 'session', 'idle'], ['tick', 1_500], ['send', 'a\nb', 'immediate', false], ['send', 'a\nb', 'immediate', false]]],
  [{ sessions: { session: { activity: 'thinking', queues: true } }, replies: { 'keys-idle': [{ value: 'timeout' }, { value: 'aborted' }, { after: 5 }, { after: 5 }], draft: [{ after: 5 }] } }, [
    ['send', 'a\nb', 'immediate', false], ['send', 'a\nb', 'immediate', false], ['send', 'a\nb', 'immediate', false], ['session', 'session', { status: 'gone' }], ['tick', 5], ['session', 'session', { status: 'running' }], ['send', 'a\nb', 'immediate', false], ['tick', 5], ['supersede-deliveries'], ['tick', 5],
  ]],
  [{ sessions: { session: { activity: 'thinking', queues: true } }, replies: { draft: [{ after: 5 }, { after: 5 }] } }, [['send', 'a\nb', 'immediate', false], ['keys-pending', 'task', true], ['tick', 5], ['keys-pending', 'task', false], ['tick', 5]]],
  // A session that waits for its turn.
  [{ sessions: { session: { status: 'queued' }, other: { status: 'queued' }, late: { status: 'queued' }, run: {} } }, [['queued-start', 'run'], ['queued-start', 'none'], ['queued-start', 'session'], ['changed', 'session', 'queued'], ['changed', 'session', 'running'], ['queued-start', 'other'], ['changed', 'other', 'exited'], ['queued-start', 'late'], ['queued-start', 'late'], ['abort', 4], ['emit', 'exit', 'late']]],
  [{ sessions: { session: { status: 'queued' } } }, [['queued-start', 'session'], ['emit', 'session-removed', 'session']]],
  // The first prompt of an agent.
  [{ sessions: { session: { bracketed: true } } }, [['opening', 'Go', false], ['tick', 500], ['keys-done', 0, 'confirmed'], ['opening', LONG, false], ['tick', 500], ['opening', 'Go', true], ['tick', 500]]],
  [SESSION, [['opening', 'Go', true], ['tick', 500], ['opening', 'Go', false], ['tick', 500], ['keys-done', 0, 'failed', { reason: 'It hung' }], ['opening', 'Go', false], ['tick', 500], ['abort', 2]]],
  [{ sessions: { session: { bracketed: true, activity: 'thinking' } } }, [['opening', 'Go', true], ['tick', 15_000], ['opening', 'a\nb', false], ['tick', 15_000], ['opening', 'a\nb', false], ['abort', 2], ['opening', 'a\nb', false], ['emit', 'exit', 'session']]],
  [{ sessions: live, replies: { ready: [{ value: false }, { value: false }, { after: 5, value: false }] } }, [['opening', 'Go', true], ['opening', 'a\nb', false], ['tick', 500], ['opening', 'Go', false], ['session', 'session', { status: 'gone' }], ['tick', 5]]],
  [{ sessions: live, replies: { input: [{ value: false }, { heeds: true }, { after: 5, value: false }] } }, [['opening', 'Go', false], ['opening', 'Go', false], ['abort', 1], ['opening', 'Go', false], ['session', 'session', { status: 'gone' }], ['tick', 5]]],
  [{ sessions: { session: { bracketed: true } }, replies: { paste: [{ fails: 'It broke' }, { fails: 'It broke' }] } }, [['opening', 'Go', true], ['tick', 500], ['opening', 'a\nb', false], ['tick', 500]]],
  [{ sessions: { session: { bracketed: true } }, replies: { paste: [{ heeds: true }] } }, [['opening', 'Go', true], ['tick', 500], ['abort', 0]]],
  [{ sessions: { session: { bracketed: true } } }, [['opening', '/go\nnow', false], ['tick', 500], ['keys-done', 0, 'confirmed']]],
  // Keys that wait again when the turn has ended, and one limit for all of the rounds.
  [{ sessions: { session: { activity: 'thinking' } } }, [['send', 'a\nb', 'deferred', false], ['keys-pending', 'task', true], ['activity', 'session', 'idle'], ['tick', 1_500], ['tick', 1_500], ['keys-pending', 'task', false], ['tick', 1_500]]],
  [SESSION, [['wait', 'a\nb', 'deferred'], ['keys-pending', 'task', true], ['tick', 599_999], ['tick', 1]]],
  [SESSION, [['wait', 'a\nb', 'deferred'], ['keys-pending', 'task', true], ['tick', 599_000], ['keys-pending', 'task', false], ['session', 'session', { activity: 'thinking' }], ['tick', 1_000]]],
  // A terminal that is never quiet.
  [SESSION, [['send', 'a\nb', 'deferred', false], ...Array.from({ length: 121 }, (): Call[] => [['tick', 1_000], ['output', 'session']]).flat(), ['tick', 1_500]]],
  // The length counts UTF-16 units.
  [SESSION, [['wait', '\u{1f600}'.repeat(500), 'immediate'], ['keys-done', 0, 'confirmed'], ['wait', '\u{1f600}'.repeat(501), 'immediate']]],
  // A command with the paths of files is typed. A path at the start is no command.
  [SESSION, [['wait', '/code-review C:/a.png\n/tmp/b.png', 'immediate'], ['keys-done', 0, 'confirmed'], ['wait', '/tmp/b.png\nC:/a.png', 'immediate']]],
];

const ID = '00000000-0000-4000-8000-0000000000aa';
const DIFF = `+first & "second"\n${'+line\n'.repeat(200)}`;
const comments: Array<[World, Call[]]> = [
  [SESSION, [['comment', {}], ['comment', { comment: ' \n' }], ['comment', {}, 'other'], ['comment', { view: 'commit', commit: 'ABCDEF1' }], ['comment', { view: 'commit', commit: 'not one' }], ['comment', { view: 'commit', commit: 'abc' }], ['no-project'], ['comment', {}], ['files']]],
  [{ sessions: { [ID]: { agent: 'claude' } }, sql: ["UPDATE tasks SET branch_name = 'feat/a&b'"] }, [['comment', { diff: DIFF }], ['files']]],
  [{ sessions: { session: {} } }, [['comment', { diff: DIFF }]]],
  [{ sessions: { [ID]: { agent: 'nobody', folder: '/repo/.kangentic/worktrees/a' } } }, [['comment', { diff: DIFF }], ['files']]],
  [{ sessions: { [ID]: { agent: 'codex' } }, replies: { paste: [{ fails: 'It broke' }, { fails: 'slow', code: 'timeout', sender: 'Paste timed out - the agent may be busy. Try again.' }, { fails: 'held', code: 'held', stage: 'enter', sender: 'Paste was cancelled.' }] } }, [['comment', { diff: DIFF }], ['comment', { diff: DIFF }], ['comment', {}], ['files']]],
  [{}, [['comment', {}], ['comment', { diff: '+<b>\n'.repeat(4_000) }], ['rows']]],
  [{ sessions: { session: { starting: true, transient: true } } }, [['comment', {}], ['rows']]],
  [{ sessions: { session: { writable: false } }, sql: [MOVED] }, [['comment', {}]]],
  [{ sql: ["UPDATE tasks SET archived_at = 't'"] }, [['comment', {}]]],
  [{}, [['comment', { comment: 'y'.repeat(20_001) }]]],
  // On a host, which cannot read a file of this computer, and on a disk with no room.
  [{ sessions: { [ID]: { agent: 'claude' } } }, [['remote'], ['comment', { diff: DIFF }], ['comment', { diff: '+<b>\n'.repeat(4_000) }], ['files']]],
  [{ sessions: { [ID]: { agent: 'claude' } } }, [['disk-full'], ['comment', { diff: DIFF }], ['files']]],
];

const recapTurns: Array<[World, Call[]]> = [
  [{}, [['recap-turn', 'a', 5], ['recap-ended', 'a', 10], ['recap-kind', 'a'], ['recap', 'a', 'expired'], ['recap-kind', 'a'], ['recap-turn', 'a', null], ['recap-turn', 'a', 5], ['recap-prompt', 'a'], ['recap-turn', 'a', 5], ['recap-idle', 'a', 10], ['recap-idle', 'a', 20], ['recap-prompt', 'a'], ['recap-turn', 'a', 9], ['recap-turn', 'a', 10], ['recap', 'b', 'return'], ['recap-turn', 'b', null], ['recap-kind', 'b']]],
  [{}, [['recap', 'a', 'return'], ['recap-ended', 'a', 100], ['recap-ended', 'a', 5_000], ['tick', 99], ['tick', 1], ['recap-kind', 'a'], ['recap', 'a', 'expired'], ['recap-ended', 'a', 100], ['recap-forget', 'a', false], ['recap-forget', 'a', false], ['recap', 'a', 'expired'], ['recap-ended', 'a', 100], ['recap', 'a', 'return']]],
  [{}, [['recap', 'a', 'return'], ['recap-ended', 'a', 100], ['recap-pause', 'a'], ['recap-pause', 'x'], ['tick', 200], ['recap-ended', 'a', 50], ['tick', 200], ['recap-carry', 'a', 'a', false], ['tick', 100]]],
  [{ replies: { replace: [{ after: 10 }] } }, [['recap', 'a', 'expired'], ['recap-idle', 'a', 1], ['recap-prompt', 'a'], ['recap-ended', 'a', 100], ['recap-carry', 'a', 'b', false], ['recap-kind', 'a'], ['tick', 10], ['recap-turn', 'b', 50], ['tick', 100], ['recap-carry', 'x', null, false]]],
  [{ replies: { replace: [{}, { fails: 'No start' }, {}, {}] } }, [
    ['recap', 'a', 'return'], ['recap-ended', 'a', 100], ['recap-carry', 'a', null, false], ['recap', 'a', 'return'], ['recap-ended', 'a', 100], ['recap-carry', 'a', 'b', false], ['recap', 'a', 'return'], ['recap-ended', 'a', 100], ['recap-carry', 'a', 'b', true],
    ['recap', 'a', 'return'], ['recap', 'b', 'expired'], ['recap-ended', 'a', 100], ['recap-carry', 'a', 'b', false], ['recap-kind', 'b'], ['tick', 100],
  ]],
  [{}, [['recap', 'a', 'return'], ['recap-idle', 'a', 10], ['recap-prompt', 'a'], ['recap-carry', 'a', 'a', false], ['recap-kind', 'a'], ['recap-turn', 'a', 9], ['recap-turn', 'a', 10]]],
];

const turnPasses: Array<[World, Call[]]> = [
  [{}, [['take'], ['track-group'], ['passes'], ['track-group'], ['release-tracked', 0], ['passes'], ['release-tracked', 1], ['passes']]],
  [{}, [['track-follow-up', 'One'], ['track-follow-up', 'Two'], ['passes'], ['release-tracked', 0], ['sending', 0], ['take'], ['passes'], ['track-follow-up', 'Three'], ['sending', 2], ['take'], ['release-tracked', 2], ['passes']]],
  [{}, [['track-group'], ['track-follow-up', 'One'], ['track-delivery'], ['track-delivery'], ['turn-end', 's'], ['abandon', 's', 1], ['supersede', true], ['abandoned', 's'], ['passes'], ['supersede', false], ['passes'], ['release-tracked', 2], ['passes'], ['supersede-deliveries'], ['passes'], ['release-tracked', 3]]],
  [{}, [['user-work', 's'], ['user-work', 's'], ['abandon', 's', 1], ['abandoned', 's'], ['turn-end', 's'], ['abandon', 's', 0], ['abandoned', 's'], ['abandon', 's', 1], ['abandoned', 's'], ['take-abandoned', 's'], ['take-abandoned', 's'], ['abandon', 's', 1], ['turn-end', 's'], ['abandoned', 's'], ['abandon', 's', 2], ['forget-abandoned', null], ['abandoned', 's'], ['abandon', 's', 2], ['forget-abandoned', 's'], ['abandoned', 's']]],
  [{}, [['turn-end', 's'], ['turn-end', 'o'], ['abandon', 's', 1], ['abandon', 'o', 1, 'other'], ['forget-abandoned', null], ['abandoned', 's'], ['abandoned', 'o']]],
];

/** Each world with the record of the session, which a delivered message names. */
const withSession = (inputs: Array<[World, Call[]]>): Array<[World, Call[]]> =>
  inputs.map(([world, calls]) => [{ ...world, sql: [RECORD({ id: 'session', agent_session_id: null, status: 'exited', started_at: 'a' }), ...(world.sql ?? [])] }, calls]);

const comment: ChangesCommentInput = { file: 'a "b".ts', lines: '1-2', view: 'working', commit: null, diff: '-a\n+b & c', comment: '  Why?\n' };
const EMOJI = '\u{1f600}';

export default {
  'held-messages': { ...scenarios(app, withSession(heldMessages)), platform: 'linux' },
  'send-targets': { ...scenarios(app, withSession(targets)), platform: 'linux' },
  'agent-messages': { ...scenarios(app, deliveries), platform: 'linux' },
  'changes-comments': { ...scenarios(app, comments), platform: 'linux' },
  'recap-turns': { ...scenarios(app, recapTurns), platform: 'linux' },
  'turn-end-passes': { ...scenarios(app, turnPasses), platform: 'linux' },
  'opening-message': {
    call: (lead: string | null, text: string | null) => { const { prompt, heldAfterTurn } = held.composeOpeningMessage(lead ?? undefined, text ?? undefined); return [prompt ?? null, heldAfterTurn]; },
    inputs: [[null, null], ['  ', null], ['Go', ''], [null, 'Held'], [' \n', 'Held'], ['Go', 'Held'], [' /go now', 'Held'], ['/go', null], ['/ go', 'Held'], ['', ''], ['/code-review C:/a.png\n/tmp/b.png', 'Held'], ['/tmp/b.png', 'Held']],
  },
  'comment-payload': {
    call: buildChangesCommentPayload,
    inputs: [
      [comment, { branch: null }], [{ ...comment, view: 'staged' }, { branch: 'feat/<x>' }], [{ ...comment, view: 'branch' }, { branch: '', diffFile: '' }], [{ ...comment, view: 'commit' }, { branch: null }], [{ ...comment, view: 'commit', commit: 'abc123' }, { branch: null, diffFile: 'x/y & z.txt' }],
      [comment, { branch: null, diffBudget: 0 }], [comment, { branch: null, diffBudget: 1_000 }],
    ] as Array<[ChangesCommentInput, CommentPayloadOptions]>,
  },
  'cut-diff': {
    call: cutDiff,
    inputs: [['short', 5], ['longer', 5], ['x'.repeat(40), 16], ['x'.repeat(40), 17], ['x'.repeat(40), 18], ['x'.repeat(40), 19], ['x'.repeat(40), 30], ['ab\ncd\nefghijklmnopqrstuv', 23], [`\n${'x'.repeat(40)}`, 24], ['abc&amp;defghijklmnopqrstuvwxyz', 23], ['abc&amp;defghijklmnopqrstuvwxyz', 28], ['a&b;c&dddddddddddddddddddddddd', 24], [EMOJI.repeat(30), 22], [EMOJI.repeat(30), 21]],
  },
};
