// The made-up app the handlers run in, and the list of what they did. The stand-ins read it.
import type {
  ActivityReason, ActivityState, AppConfig, BacklogTask, GitDiffFilesResult, GitFileContentResult, Project, ProjectGroup, QueueSnapshot, Session,
  SessionSummary, Swimlane, Task, Workflow, WorkflowSummary,
} from '../../../../src/shared/types';

/** What cannot be read. */
export type Gone = 'gone';

export interface World {
  projects?: Project[];
  groups?: ProjectGroup[];
  /** By project, here and below. */
  columns?: Record<string, Swimlane[] | Gone>;
  tasks?: Record<string, Task[] | Gone>;
  backlog?: Record<string, BacklogTask[] | Gone>;
  /** By task. */
  summaries?: Record<string, SessionSummary>;
  queue?: QueueSnapshot;
  sessions?: Session[];
  /** By session. */
  activity?: Record<string, ActivityState>;
  reasons?: Record<string, ActivityReason>;
  holders?: Array<{ projectId: string; taskId: string }>;
  claims?: Record<string, string[]>;
  /** By the path of a project, over the defaults. `none` is for a project without one. */
  settings?: Record<string, Partial<AppConfig>>;
  baseBranches?: Record<string, string>;
  /** By the project they belong to: the ones that are not complete. */
  workflows?: Record<string, WorkflowSummary[] | Gone>;
  finished?: Record<string, Workflow | Gone>;
  /** `<task> in <column>` */
  stopped?: string[];
  /** By folder. */
  diffs?: Record<string, GitDiffFilesResult | Gone>;
  contents?: Record<string, GitFileContentResult | Gone>;
  /** The file of the push registrations. */
  files?: Record<string, string>;
}

type Waiting = { resolve: (value: unknown) => void; reject: (error: unknown) => void };

export const app = {
  world: {} as World,
  log: [] as unknown[],
  startMs: 0,
  waiting: [] as Waiting[],
};

export const note = (entry: Record<string, unknown>): void => {
  // As it is now: the original can change what it handed over.
  app.log.push(JSON.parse(JSON.stringify({ at: Date.now() - app.startMs, ...entry })));
};

export function orGone<T>(value: T | Gone): T {
  if (value === 'gone') throw new TypeError('the database is gone');
  return value as T;
}

export const rowsOf = <T>(projectId: string, rows: Record<string, T[] | Gone> | undefined): T[] => orGone(rows?.[projectId] ?? []);

/** Something the script answers with a later step. */
export const later = (): Promise<unknown> => new Promise((resolve, reject) => { app.waiting.push({ resolve, reject }); });
