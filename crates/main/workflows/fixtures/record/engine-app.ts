// What stands in for the neighbors of the engine: the databases that are not open, the core that plans, the notice of
// a failed start, and the thread's own clock. `src/tests/app/engine.rs` has the same for the port.
import { performance } from 'node:perf_hooks';
import Database from 'better-sqlite3';
import { getExistingProjectDb, getProjectDb, peekProjectDb, projectDbs } from '../../../../../src/main/db/database';
import { removeLinksInWorkflowHome, setHomeLinkRemover } from '../../../../../src/main/db/repositories/workflow-home-links';
import { forgetRecentFetches } from '../../../../../src/main/git/fetch-throttle';
import { spawnFailureOf } from '../../../../../src/main/ipc/helpers/spawn-failure';
import { notifySpawnBlocked } from '../../../../../src/main/ipc/helpers/task-git';
import { planPass } from '../../../../../src/main/workflows/engine/workflow-engine-core';
import { getWorkflowEngine } from '../../../../../src/main/workflows/workflow-engine-host';
import type { App } from './app';

/** What a call of `set` changes, a member at a time. */
export interface EngineTurns {
  /** By project that is not open: its database is `locked`, or fails in a way that is not the database's. */
  unreadable?: Record<string, 'locked' | 'other'>;
  /** Hidden projects that are back. */
  shown?: string[];
  freeSlots?: number;
  /** By project: the tasks with an agent slot. */
  claims?: Record<string, string[]>;
  /** How long the next moves take, in milliseconds. */
  moveTakes?: number;
  /** How long each pass takes. */
  passMs?: number[];
}

let current: App;
const note = (...event: unknown[]) => { current.log.push(event); };
const realImmediate = setImmediate;
const original = { getProjectDb, getExistingProjectDb, peekProjectDb, planPass };

/** The databases that the app has not opened. */
export const unopened = new Map<string, Database.Database>();

function read(projectId: string): Database.Database {
  const problem = current.turns.unreadable?.[projectId];
  if (problem === 'locked') throw new Database.SqliteError('database is locked', 'SQLITE_BUSY');
  if (problem === 'other') throw new Error('This is no database.');
  return unopened.get(projectId)!;
}

type Plan = Parameters<typeof planPass>;
export const engineStubs: Record<string, unknown> = {
  getProjectDb: (projectId: string) => {
    if (!unopened.has(projectId)) return original.getProjectDb(projectId);
    note('open', projectId);
    projectDbs.set(projectId, read(projectId));
    unopened.delete(projectId);
    return projectDbs.get(projectId);
  },
  getExistingProjectDb: (projectId: string) => (unopened.has(projectId) ? getProjectDb(projectId) : original.getExistingProjectDb(projectId)),
  peekProjectDb: (projectId: string, look: (db: Database.Database) => unknown) => {
    if (!unopened.has(projectId)) return original.peekProjectDb(projectId, look);
    note('peek', projectId);
    return look(read(projectId));
  },
  planPass: (workflows: Plan[0], freeSlots: number, inFlight: Plan[2], columnRoom: Plan[3]) => {
    // The engine always gives it. Some recordings of the rules alone do not, and nobody watches those.
    if (columnRoom === undefined) return original.planPass(workflows, freeSlots, inFlight);
    const rooms: unknown[] = [];
    const intents = original.planPass(workflows, freeSlots, inFlight, (projectId, swimlaneId) => {
      const room = columnRoom(projectId, swimlaneId);
      rooms.push([projectId, swimlaneId, room]);
      return room;
    });
    note('plan', { workflows, freeSlots, inFlight: [...inFlight].sort(), rooms }, structuredClone(intents));
    current.at('plan');
    return intents;
  },
  spawnFailureOf: (error: unknown) => ({ step: 'agent', cause: error }),
  notifySpawnBlocked: (_context: unknown, task: { id: string }, _step: string, cause: Error, projectId: string, startPath: string) => {
    note('start-blocked', projectId, task.id, cause.message, startPath);
    current.fails('notice');
  },
  forgetRecentFetches: (projectPath: string) => note('forget-fetches', projectPath),
};

export const engineNames = (): Record<string, unknown> => ({
  getProjectDb, getExistingProjectDb, peekProjectDb, planPass, spawnFailureOf, notifySpawnBlocked, forgetRecentFetches,
});

/** What the session manager says of slots. */
export const slotFacts = (app: () => App) => ({
  getFreeAgentSlots: () => app().turns.freeSlots ?? 5,
  listColumnClaims: (projectId: string) => new Set(app().turns.claims?.[projectId] ?? []),
});

export function prepareEngine(app: App): void {
  current = app;
  globalThis.setImmediate = ((work: (...values: unknown[]) => void, ...values: unknown[]) => {
    app.at('look');
    return realImmediate(work, ...values);
  }) as never;
  let now = 0;
  let isStart = true;
  if (app.turns.passMs) {
    performance.now = () => {
      if (!isStart) now += app.turns.passMs?.shift() ?? 0;
      isStart = !isStart;
      return now;
    };
  }
}

export function endEngine(): void {
  getWorkflowEngine()?.dispose();
  setHomeLinkRemover(null);
  unopened.clear();
  globalThis.setImmediate = realImmediate;
  delete (performance as { now?: unknown }).now;
}

export { removeLinksInWorkflowHome };
