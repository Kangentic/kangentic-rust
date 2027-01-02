// What stands in for the neighbors that a finished turn and its recovery call: the judge, the board's moves, the
// branch, the conversation and the terminal. `src/tests/app/turns.rs` has the same for the port.
import fs from 'node:fs';
import { checkAutomationConditions } from '../../../../../src/main/automations/condition-check/condition-check';
import { refreshStoppedMark } from '../../../../../src/main/automations/stopped-mark';
import { deliverMessageToSession } from '../../../../../src/main/automations/turn-end/deliver-message';
import { tryReadSessionFinalReply } from '../../../../../src/main/automations/turn-end/final-reply-reader';
import { holdMoveMessage } from '../../../../../src/main/automations/turn-end/hold-move-message';
import { takeMoveFollowUpMessage } from '../../../../../src/main/automations/turn-end/turn-end-passes';
import { readWorktreeWork } from '../../../../../src/main/git/worktree-head';
import { isSessionInOwnCall } from '../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { handleTaskMove } from '../../../../../src/main/ipc/handlers/task-move';
import { conditionCheckDeps, resolveInjectionVerifier } from '../../../../../src/main/ipc/helpers/agent-spawn';
import { reportPreflightFailure } from '../../../../../src/main/pty/agent-launch-report';
import { KeysReachedPermissionPromptError } from '../../../../../src/main/pty/automated-keys-guard';
import { stopWorkflowHangCheck } from '../../../../../src/main/workflows/workflow-hang-check';
import { workflowMemoryGate } from '../../../../../src/main/workflows/workflow-memory-gate';
import { noteRecoveryAttemptDropped, runRecoveryAttempt, setRecoveryAttemptRunner, workflowTaskGateKey } from '../../../../../src/main/workflows/workflow-recovery';
import { resetWorkflowRecoveryForTests, setRecoveryForgetListener } from '../../../../../src/main/workflows/workflow-recovery-state';
import type { App } from './app';
import { engineNames, engineStubs, prepareEngine, type EngineTurns } from './engine-app';
import { prepareService, serviceNames, serviceStubs, type ServiceTurns } from './service-app';

type BySession<Value> = Record<string, Value>;
export interface Shell { id: string; command: string | null; since: number; expiresAt?: number }
export interface Work {
  toolCalls: Array<{ id: string | null; tool: string; since: number; command: string | null }>;
  backgroundShells: Shell[];
  backgroundSubagents: Array<{ id: string; type: string | null; since: number }>;
}
export type JudgeAnswer =
  | { answers: Record<string, { met: boolean; reason: string | null; callId?: string }>; callId?: string }
  | { cause: 'unavailable' | 'failed' | 'stopped'; reason: string; callId?: string };

/** What a call of `set` changes, a member at a time. */
export interface Turns extends ServiceTurns, EngineTurns {
  /** The state of a session and of its agent, which other parts of the world have too. */
  activity?: BySession<string>;
  status?: BySession<string>;
  workSerials?: BySession<number>;
  openWork?: BySession<Work>;
  heldShells?: BySession<string[]>;
  /** Sessions whose turn only their background work holds. */
  held?: string[];
  drafts?: BySession<string>;
  typedAt?: BySession<number>;
  /** Sessions whose agent has the tool that marks a service. */
  marksServices?: string[];
  /** Bytes by shell. The output of any other cannot be read. */
  output?: Record<string, number | null>;
  reasons?: BySession<unknown>;
  ownCalls?: string[];
  /** Sessions at the usage limit of their account. */
  waitsAtLimit?: string[];
  /** One for each time the judge is asked. */
  judge?: JudgeAnswer[];
  replies?: BySession<{ text: string; uuid: string; ts: number } | 'unreadable'>;
  /** By worktree. One that is missing cannot be read. */
  branches?: Record<string, { commitsNotOnBase: number | null; uncommittedFiles: number }>;
  moveFails?: string | null;
  /** The move ends well, and the task is elsewhere. */
  moveStays?: boolean;
  /** How the next messages fare: `hangs`, `permission`, or why each fails. */
  deliver?: string | null;
  /** By task: the message of its move that waits. */
  moved?: Record<string, string>;
  holdFails?: string | null;
  hung?: { quietLimitMs: number; interruptKeys: string } | null;
  /** By conversation. */
  histories?: Record<string, string>;
  subagentWrites?: Record<string, number>;
  /** When each file changed. */
  writes?: Record<string, number>;
  /** An attempt that is asked for does not run. */
  attemptsDropped?: boolean;
}

export interface TurnApp {
  log: unknown[];
  turns: Turns;
  at(point: string): void;
  fails(what: string): void;
  controller: AbortController;
  /** What the made-up app had no answer for. */
  missing?: string;
}

let current: TurnApp;
let isAskedAgain = false;
const note = (...event: unknown[]) => { current.log.push(event); };

/** What the session manager says of turns. */
export const sessionFacts = (app: () => TurnApp) => ({
  isLatestTurn: (sessionId: string, serial: number) => app().turns.workSerials?.[sessionId] === serial,
  isTurnHeldByBackgroundWork: (sessionId: string) => app().turns.held?.includes(sessionId) ?? false,
  getOpenWork: (sessionId: string) => app().turns.openWork?.[sessionId] ?? { toolCalls: [], backgroundShells: [], backgroundSubagents: [] },
  getHeldBackgroundShellIds: (sessionId: string) => app().turns.heldShells?.[sessionId] ?? [],
  currentTurnAnchor: () => null,
  getPendingDraft: (sessionId: string) => app().turns.drafts?.[sessionId],
  getLastUserInputAt: (sessionId: string) => app().turns.typedAt?.[sessionId] ?? null,
  reportsBackgroundCommands: (sessionId: string) => app().turns.marksServices?.includes(sessionId) ?? false,
  getBackgroundShellOutputBytes: async (sessionId: string, shellId: string) => {
    note('output', sessionId, shellId);
    // The real one waits for a file. Without a wait, time that passes here is inside the timer that started the
    // attempt, and the mock clock then fires that timer a second time.
    await null;
    app().at('output');
    const bytes = app().turns.output?.[shellId];
    if (bytes === undefined) throw new Error('No output.');
    return bytes;
  },
  getActivityReason: (sessionId: string) => app().turns.reasons?.[sessionId],
  write: (sessionId: string, keys: string) => note('write', sessionId, keys),
  signalUserInterrupt: (sessionId: string) => note('interrupt', sessionId),
});

export const taskNotices = (app: () => TurnApp) => ({
  desktop: (notice: unknown) => { note('desktop', notice); app().fails('desktop'); },
  phone: (notice: unknown) => { note('phone', notice); app().fails('phone'); },
});

/** What an adapter says of a turn that hangs. */
export const hangFacts = (name: string, turns: Turns) => ({
  ...(turns.hung ? { hungTurn: turns.hung } : {}),
  locateSessionHistoryFile: async (conversation: string, cwd: string, _place: unknown, reportedPath: string | null) => {
    note('locate', name, conversation, cwd, reportedPath);
    current.at('locate');
    current.fails('locate');
    return turns.histories?.[conversation] ?? null;
  },
  statSubagentTranscripts: (conversation: string) => {
    const written = turns.subagentWrites?.[conversation];
    return written === undefined ? null : { maxMtimeMs: written };
  },
});

type Conditions = Parameters<typeof checkAutomationConditions>;
type Move = Parameters<typeof handleTaskMove>;
type Delivery = Parameters<typeof deliverMessageToSession>[1];
const stubs: Record<string, unknown> = {
  conditionCheckDeps: (_context: unknown, projectPath: string | null) => ({ projectPath }),
  checkAutomationConditions: async (deps: { projectPath: string | null }, input: Conditions[1], _options: unknown, call: Conditions[3]) => {
    const { projectId, taskId, swimlaneId } = call as { projectId: string; taskId: string; swimlaneId: string };
    note('judge', { projectId, projectPath: deps.projectPath, taskId, columnId: swimlaneId, reply: input.agentReply, rows: input.rows, title: input.task.title, labels: input.task.labels, column: input.column });
    // `judge` is the first question of a list of calls, and `judge-again` the next one.
    current.at(isAskedAgain ? 'judge-again' : 'judge');
    isAskedAgain = true;
    const answer = current.turns.judge?.shift();
    if (!answer) {
      // The original swallows an error here, so the end of the list tells.
      current.missing = 'The recording has no answer of the judge.';
      throw new Error(current.missing);
    }
    return 'cause' in answer ? { ok: false, ...answer } : { ok: true, callId: answer.callId, answers: new Map(Object.entries(answer.answers)) };
  },
  handleTaskMove: async (_context: unknown, { taskId, targetSwimlaneId }: Move[1], origin: Move[2], projectId: string, projectPath: string | null, options: { moveReason: string; fromTurnEndGroup?: boolean; workflowSendBack?: { workflowId: string } }) => {
    note('move', { projectId, projectPath, taskId, to: targetSwimlaneId, origin, reason: options.moveReason, fromTurnEndGroup: options.fromTurnEndGroup === true, sentBackIn: options.workflowSendBack?.workflowId });
    current.at('move');
    const { moveTakes } = current.turns;
    if (moveTakes) await new Promise((resolve) => { setTimeout(resolve, moveTakes); });
    const { moveFails, moveStays } = current.turns;
    if (moveFails) throw new Error(moveFails);
    if (!moveStays) (current as unknown as App).db(projectId).prepare('UPDATE tasks SET swimlane_id = ? WHERE id = ?').run(targetSwimlaneId, taskId);
  },
  readWorktreeWork: async (worktree: string, base: string) => {
    note('branch', worktree, base);
    current.at('branch');
    return current.turns.branches?.[worktree] ?? null;
  },
  tryReadSessionFinalReply: async ({ transcriptAnchor: _anchor, ...turn }: { sessionId: string; transcriptAnchor: unknown }) => {
    note('reply', turn);
    current.at('reply');
    const reply = current.turns.replies?.[turn.sessionId] ?? null;
    return reply === 'unreadable' ? { ok: false } : { ok: true, reply };
  },
  resolveInjectionVerifier: (agent: string | null) => agent,
  deliverMessageToSession: async (_context: unknown, { taskId, sessionId, message, verifier, signal, idleWithoutQuietMs }: Delivery) => {
    note('deliver', { taskId, sessionId, message, agent: verifier, quietMs: idleWithoutQuietMs });
    current.at('deliver');
    const { deliver } = current.turns;
    if (deliver === 'hangs') {
      await new Promise<void>((resolve) => {
        if (signal?.aborted) resolve();
        else signal?.addEventListener('abort', () => resolve(), { once: true });
      });
      throw new Error('The message was stopped.');
    }
    if (deliver === 'permission') throw new KeysReachedPermissionPromptError();
    if (deliver) throw new Error(deliver);
  },
  takeMoveFollowUpMessage: (taskId: string) => {
    const message = current.turns.moved?.[taskId];
    if (message === undefined) return null;
    delete current.turns.moved?.[taskId];
    return { message, report: ({ kind }: { kind: string }) => note('moved', kind) };
  },
  holdMoveMessage: (_context: unknown, { projectId, taskId, message }: { projectId: string; taskId: string; message: string }) => {
    note('hold', projectId, taskId, message);
    const { holdFails } = current.turns;
    return holdFails ? { kind: 'lost', reason: holdFails } : { kind: 'held' };
  },
  refreshStoppedMark: (_context: unknown, projectId: string, taskId: string) => note('mark', projectId, taskId),
  isSessionInOwnCall: (sessionId: string) => current.turns.ownCalls?.includes(sessionId) ?? false,
  reportPreflightFailure: ({ error }: { error: Error }) => note('preflight', error.message),
};

const named = (): Record<string, unknown> => ({
  conditionCheckDeps, checkAutomationConditions, handleTaskMove, readWorktreeWork, tryReadSessionFinalReply, resolveInjectionVerifier,
  deliverMessageToSession, takeMoveFollowUpMessage, holdMoveMessage, refreshStoppedMark, isSessionInOwnCall, reportPreflightFailure, ...serviceNames(), ...engineNames(),
});

/** The recorder's bundle has every function in one place, so a name that is given a new value has it for every caller. */
function replaceNeighbors(): void {
  for (const [name, stub] of Object.entries({ ...stubs, ...serviceStubs, ...engineStubs })) {
    if (named()[name] === stub) continue;
    (globalThis as Record<string, unknown>).portStub = stub;
    eval(`${name} = globalThis.portStub`);
    if (named()[name] !== stub) throw new ReferenceError(`${name} is not replaced.`);
  }
}

let realStat: typeof fs.promises.stat | undefined;

export function prepareTurns(app: TurnApp): void {
  current = app;
  isAskedAgain = false;
  prepareService(app as unknown as App);
  prepareEngine(app as unknown as App);
  replaceNeighbors();
  const stat = realStat ??= fs.promises.stat;
  fs.promises.stat = (async (path: string) => {
    const written = current.turns.writes?.[path];
    return written === undefined ? stat(path) : { mtimeMs: written };
  }) as never;
  // Node's own runs on a clock that no test moves.
  AbortSignal.timeout = (milliseconds) => {
    const controller = new AbortController();
    setTimeout(() => controller.abort(), milliseconds);
    return controller.signal;
  };
  endTurns();
  // Another recording takes the listener away that the original sets as it loads.
  setRecoveryForgetListener((taskId) => workflowMemoryGate.drop(workflowTaskGateKey(taskId)));
  setRecoveryAttemptRunner((projectId, taskId, sessionId) => {
    note('attempt', projectId, taskId, sessionId);
    if (app.turns.attemptsDropped) {
      noteRecoveryAttemptDropped(taskId);
      return;
    }
    app.controller = new AbortController();
    void runRecoveryAttempt((app as unknown as App).context, taskId, app.controller.signal);
  });
}

/** Timers that outlive the clock they were made on would break the next list. */
export function endTurns(): void {
  resetWorkflowRecoveryForTests();
  stopWorkflowHangCheck();
  setRecoveryAttemptRunner(null);
  workflowMemoryGate.resetForTests();
}
