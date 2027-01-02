// The made-up app the handlers run in, and the list of what they did. The stand-ins read it.
import type {
  ActivityReason, ActivityState, AppConfig, BacklogTask, CommandTerminalHistoryEntry, GitDiffFilesResult, GitFileContentResult, Project, ProjectGroup, QueueSnapshot, Session,
  GitPendingChangesResult, SessionSummary, SessionUsage, Swimlane, Task, Workflow, WorkflowSummary,
} from '../../../../../../src/shared/types';

/** What cannot be read. */
export type Gone = 'gone';

export interface Board { id: string; name: string | null; position: number; is_home: boolean; created_at: string }

export interface World {
  projects?: Project[] | Gone;
  groups?: ProjectGroup[];
  /** By project, here and below. */
  columns?: Record<string, Swimlane[] | Gone>;
  /** 0.74.0 never asks for them. */
  boards?: Record<string, Board[] | Gone>;
  tasks?: Record<string, Task[] | Gone>;
  backlog?: Record<string, BacklogTask[] | Gone>;
  /** By task. */
  summaries?: Record<string, SessionSummary>;
  queue?: QueueSnapshot;
  sessions?: Session[];
  /** By session, here and below. 0.74.0 never asks for these three. */
  agentNames?: Record<string, string>;
  cliTargets?: Record<string, object>;
  transcriptPaths?: Record<string, string>;
  /** By session. */
  activity?: Record<string, ActivityState>;
  reasons?: Record<string, ActivityReason>;
  usage?: Record<string, SessionUsage>;
  /** What the agent asks for: the call, or null when it does not say. */
  prompts?: Record<string, string | null>;
  calls?: Record<string, Array<{ id: string; tool: string; since: number; command: null }>>;
  typedAt?: Record<string, number>;
  writable?: string[];
  ending?: string[];
  sizes?: Record<string, Size>;
  desktopSizes?: Record<string, Size>;
  /** What a resize answers. */
  colsChange?: boolean;
  /** What a terminal shows, by session and by `<session>:<lines above it>`. A later step gives what is not here. */
  seeds?: Record<string, { text: Text; barrier: number } | Gone>;
  screens?: Record<string, Text | Gone>;
  /** What the search worker answers, by method. A later step gives what is not here. */
  replies?: Record<string, unknown>;
  /** The sessions a project ran, by project. */
  ran?: Record<string, string[] | Gone>;
  remoteTargets?: unknown[];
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
  contents?: Record<string, (Omit<GitFileContentResult, 'original' | 'modified'> & { original: Text; modified: Text }) | Gone>;
  /** `<task> to <column>`: the moves a workflow refuses. */
  locked?: string[];
  /** By worktree and by branch. A later step gives what is not here. */
  pending?: Record<string, GitPendingChangesResult | Gone>;
  /** A move or a pause that is certain and over before anybody can tell the two apart. */
  atOnce?: 'ends' | 'fails';
  /** Why no message can be held. */
  holdRefusal?: string;
  /** The sessions whose agent has not begun. */
  starting?: string[];
  /** The sessions with a permission prompt open. */
  asking?: string[];
  bracketed?: Record<string, boolean>;
  terminalFails?: boolean;
  /** The project that is open on the desktop. */
  openProject?: string;
  /** What a tool answers. A later step gives what is not here. */
  tools?: Record<string, { success: boolean; data?: unknown; error?: string; message?: string } | Gone>;
  /** By session, what the notifications go by. */
  snapshots?: Record<string, { activity: ActivityState; permissionPending: boolean; permissionWaitKind?: string }>;
  /** `<task> in <column>`: how the task last came there. */
  visits?: Record<string, string>;
  /** `<project>/<task>`: the tasks a workflow runs. */
  runningSteps?: string[];
  /** Whether the computer has a real key store. It has one when this is not given. */
  secure?: boolean | Gone;
  /** The key store takes a text only after a later step, or not at all. */
  sealing?: 'waits' | Gone | null;
  /** Why no upload gets to the host of its session. */
  hostFails?: string;
  /** By project: the ended conversations of the Command Terminals. Without any the app has no record of them yet. */
  earlier?: Record<string, CommandTerminalHistoryEntry[] | Gone>;
  /** By session: what the end of a Command Terminal answers. One that is not here is not found. */
  ends?: Record<string, string>;
  /** The file of the push registrations. */
  files?: Record<string, string>;
}

export interface Size { cols: number; rows: number }

/** A long text is written down as how to make it: one part again and again, or characters in no order. */
export type Text = string | { repeat: string; times: number } | { noise: number };

export function textOf(text: Text): string {
  if (typeof text === 'string') return text;
  if ('repeat' in text) return text.repeat.repeat(text.times);
  let state = 1;
  return Array.from({ length: text.noise }, () => {
    state = Math.imul(state, 1_103_515_245) + 12_345 >>> 0;
    return String.fromCharCode(48 + ((state >>> 16) % 64));
  }).join('');
}

type Waiting = { resolve: (value: unknown) => void; reject: (error: unknown) => void };

export const app = {
  world: {} as World,
  log: [] as unknown[],
  startMs: 0,
  waiting: [] as Waiting[],
  /** Each says that a move or a pause is certain now. */
  certain: [] as Array<() => void>,
  /** The numbers of the subscriptions, which go on from one script to the next. */
  syncIds: [] as string[],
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

/** A move or a pause: a step says when it is certain, and another one how it ends. */
export async function untilCertain(becomesCertain: () => void): Promise<unknown> {
  if (app.world.atOnce === undefined) {
    app.certain.push(becomesCertain);
    return later();
  }
  becomesCertain();
  if (app.world.atOnce === 'fails') throw new TypeError('it broke');
  return undefined;
}
