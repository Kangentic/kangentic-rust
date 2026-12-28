// What stands in for the neighbors that the service calls to pause, bring back, start and delete the agents of tasks.
// `src/tests/app/service.rs` has the same for the port.
import { validateSpawnOverrides } from '../../../../../src/main/agent/mcp-http/spawn-override-validation';
import { supersedeTurnEndWork } from '../../../../../src/main/automations/turn-end/turn-end-passes';
import { DevPortRepository } from '../../../../../src/main/db/repositories/dev-port-repository';
import { TaskRepository } from '../../../../../src/main/db/repositories/task-repository';
import { markOwnCallSession, waitForOwnAgentTurn } from '../../../../../src/main/ipc/handlers/own-call-turn-wait';
import { pauseTaskSession } from '../../../../../src/main/ipc/handlers/session-pause';
import { reconcileTaskSessionRef } from '../../../../../src/main/ipc/handlers/session-reconcile';
import { resumeTaskSession } from '../../../../../src/main/ipc/handlers/session-resume';
import { autoSpawnForTask } from '../../../../../src/main/ipc/helpers/agent-spawn';
import { deleteTaskWithCleanup } from '../../../../../src/main/ipc/helpers/task-delete';
import { withTaskLock } from '../../../../../src/main/ipc/task-lifecycle-lock';
import { RefusalError } from '../../../../../src/shared/error-reporting/refusal';
import type { Session, Task } from '../../../../../src/shared/types';
import type { App } from './app';

/** What a call of `set` changes, a member at a time. */
export interface ServiceTurns {
  /** By task: why its pause, its resume or its delete fails. */
  pauseFails?: Record<string, string>;
  resumeFails?: Record<string, string>;
  deleteFails?: Record<string, string>;
  /** Tasks whose resume another action cancels. */
  resumeCancelled?: string[];
  startFails?: string | null;
  ownTurnFails?: string | null;
  /** By agent, model or effort. */
  rejections?: Record<string, string>;
}

let current: App;
const note = (...event: unknown[]) => { current.log.push(event); };
const liveOf = (taskId: string) => current.sessions.find((entry) => entry.taskId === taskId && ['running', 'queued'].includes(entry.status));

type Overrides = Parameters<typeof validateSpawnOverrides>[0];
interface PauseOptions { projectId: string; stillEligible?: (session: Session) => boolean }

export const serviceStubs: Record<string, unknown> = {
  validateSpawnOverrides: async (input: Overrides) => {
    note('validate', input);
    const { rejections = {} } = current.turns;
    return rejections[input.agentOverride ?? ''] ?? rejections[input.modelOverride ?? ''] ?? rejections[input.effortOverride ?? ''] ?? null;
  },
  supersedeTurnEndWork: (taskId: string) => note('supersede', taskId),
  pauseTaskSession: async (_context: unknown, taskId: string, { projectId, stillEligible }: PauseOptions) => {
    const live = liveOf(taskId);
    note('pause-task', projectId, taskId, stillEligible !== undefined);
    current.at('pause-task');
    const reason = current.turns.pauseFails?.[taskId];
    if (reason) throw new Error(reason);
    if (!live) return 'not-live';
    if (stillEligible && !stillEligible(live)) return 'declined';
    live.status = 'suspended';
    return 'paused';
  },
  markOwnCallSession: (sessionId: string) => {
    note('own-call', sessionId);
    return () => note('own-call-over', sessionId);
  },
  waitForOwnAgentTurn: async (_sessions: unknown, sessionId: string, call: string) => {
    note('own-turn', sessionId, call);
    current.at('own-turn');
    if (current.turns.ownTurnFails) throw new Error(current.turns.ownTurnFails);
  },
  resumeTaskSession: async (_context: unknown, taskId: string, { projectId }: { projectId: string }) => {
    note('resume-task', projectId, taskId);
    current.at('resume-task');
    const reason = current.turns.resumeFails?.[taskId];
    if (reason) throw new Error(reason);
    return current.turns.resumeCancelled?.includes(taskId) ? null : { id: 'resumed' };
  },
  reconcileTaskSessionRef: (_context: unknown, projectId: string, taskId: string) => {
    const task = new TaskRepository(current.db(projectId)).getById(taskId);
    if (!task) throw new RefusalError(`Task ${taskId} not found`);
    return { task, liveSession: liveOf(taskId) ?? null };
  },
  withTaskLock: async (taskId: string, work: () => Promise<unknown>) => {
    note('lock', taskId);
    current.at('lock');
    await null;
    return work();
  },
  autoSpawnForTask: async (_context: unknown, projectId: string, task: { id: string; title: string }, swimlaneId: string, options: unknown) => {
    note('start-task', projectId, task, swimlaneId, options);
    if (current.turns.startFails) throw new Error(current.turns.startFails);
  },
  deleteTaskWithCleanup: async (_context: unknown, projectId: string, projectPath: string | null, taskId: string, onlyIf: (task: Task) => boolean) => {
    note('delete-task', projectId, projectPath, taskId);
    current.at('delete-task');
    const reason = current.turns.deleteFails?.[taskId];
    if (reason) throw new Error(reason);
    const db = current.db(projectId);
    const task = new TaskRepository(db).getById(taskId);
    if (task && !onlyIf(task)) return false;
    db.prepare('DELETE FROM tasks WHERE id = ?').run(taskId);
    return true;
  },
};

export const serviceNames = (): Record<string, unknown> => ({
  validateSpawnOverrides, supersedeTurnEndWork, pauseTaskSession, markOwnCallSession, waitForOwnAgentTurn, resumeTaskSession, reconcileTaskSessionRef,
  withTaskLock, autoSpawnForTask, deleteTaskWithCleanup,
});

/** A deleted row gives its ports back in the app's own database, which no recording opens. */
export const prepareService = (app: App): void => {
  current = app;
  DevPortRepository.prototype.releaseByTaskId = () => undefined as never;
};
