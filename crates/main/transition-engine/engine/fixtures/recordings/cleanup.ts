// What the cleanup of a project ends, resets and keeps. A folder it deletes or moves goes through `original-fs`,
// which cannot be recorded, so those cases are in tests/recordings/pruning.rs, from the original's own tests.
import { EventEmitter } from 'node:events';
import Database from 'better-sqlite3';
import type { LeftoverProcessEntry } from '../../../../../../src/main/pty/process-tag/tagged-reap';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import type { Task } from '../../../../../../src/shared/types';
import { projectDbs } from '../../../../../../src/main/db/database';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { AutomationRunRepository } from '../../../../../../src/main/db/repositories/automation-run-repository';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../../../../src/main/db/repositories/swimlane-repository';
import { TaskMoveRepository } from '../../../../../../src/main/db/repositories/task-move-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../../../src/main/git/remote-git';
import { tryHoldWorktreeCreation } from '../../../../../../src/main/git/worktree-creation-registry';
import { WorktreeManager } from '../../../../../../src/main/git/worktree-manager';
import { createOrphanWorktreeFacts } from '../../../../../../src/main/transition-engine/orphan-worktree-facts';
import {
  _resetTerminalTaskSweepForTests,
  cleanBacklogTaskResources,
  retryFailedDoneCleanups,
  sweepAutomationRuns,
  sweepTerminalTaskLeftovers,
} from '../../../../../../src/main/transition-engine/resource-cleanup';
import { setOffMainCliSpawner, type CliChildProcess } from '../../../../../../src/main/utility-process/off-main-cli';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';
import { DONE, EXECUTING, NOW, TO_DO, row, session, task as unnumberedTask } from '../../../../db/repositories/fixtures/record/harness';
import { task } from './rows';

const PROJECT = '/repo';
const WORKTREES = `${PROJECT}/.kangentic/worktrees`;
let nextNumber = 100;
/** A task's row, with a number as every real one has. */
const taskRow = (id: string, values: object = {}) => unnumberedTask(id, { display_id: nextNumber++, ...values });
const HEAD = { [`${PROJECT}/.git/HEAD`]: 'ref: refs/heads/main\n' };

export function openProject(statements: string[]): Database.Database {
  const db = new Database(':memory:');
  db.pragma('foreign_keys = ON');
  runProjectMigrations(db);
  for (const statement of statements) db.exec(statement);
  return db;
}

const tasksLeft = (db: Database.Database) =>
  db.prepare('SELECT id, worktree_path, branch_name, resolved_base_branch, session_id, head_sha FROM tasks ORDER BY id').all();
const idsLeft = (db: Database.Database, table: string) =>
  (db.prepare(`SELECT id FROM ${table} ORDER BY id`).all() as Array<{ id: string }>).map(({ id }) => id);

/** Git as `answer` says. Null is a run that fails. */
function fakeGit(answer: (args: readonly string[]) => string | null): void {
  setOffMainExecutor(async (request) => {
    const stdout = answer((request as { args: string[] }).args);
    return stdout === null
      ? { ok: false, error: { message: 'git failed', exitCode: 1, killed: false, signal: null, stdout: '', stderr: 'fatal' } } as never
      : { ok: true, stdout, stderr: '' } as never;
  });
  setOffMainCliSpawner((_command, args) => {
    const child = Object.assign(new EventEmitter(), {
      pid: 1, exitCode: null, signalCode: null, stdout: new EventEmitter(), stderr: new EventEmitter(),
      stdin: Object.assign(new EventEmitter(), { write: () => true, end: () => undefined }), kill: () => true,
    });
    const stdout = answer(args);
    setImmediate(() => {
      child.emit('spawn');
      child.stdout.emit('data', Buffer.from(stdout ?? ''));
      child.emit('exit', stdout === null ? 128 : 0, null);
      child.emit('close', stdout === null ? 128 : 0, null);
    });
    return child as unknown as CliChildProcess;
  });
}

// ---------------------------------------------------------------- the facts of orphaned worktrees

interface FactsScenario {
  tasks: Task[];
  /** The mark of each folder that is asked about. Null is none, and false is one that cannot be read. */
  marks: Record<string, string | null | false>;
  orphans: string[];
  /** What git lists, and null when it cannot. */
  listing: string | null;
  onHost?: boolean;
}

const markFiles = (folder: string, mark: string | null | false): Record<string, string> => {
  const admin = `${PROJECT}/.git/worktrees/${folder.split('/').pop()}`;
  if (mark === false) return { [`${folder}/.git`]: 'gitdir: C:/repo/.git/worktrees/x\n' };
  return { [`${folder}/.git`]: `gitdir: ${admin}\n`, ...(mark === null ? {} : { [`${admin}/kangentic-task`]: `${mark}\n` }) };
};

async function askFacts({ tasks, marks, orphans, listing, onHost }: FactsScenario) {
  const asked: string[] = [];
  const answer = (args: readonly string[]) => { asked.push(args.join(' ')); return listing; };
  fakeGit(answer);
  setRemoteGitResolver(onHost ? () => ({
    run: async (args: readonly string[]) => {
      const stdout = answer(args);
      return { code: stdout === null ? 128 : 0, stdout: Buffer.from(stdout ?? ''), stderr: 'fatal' };
    },
  }) as unknown as RemoteGitRunner : null);
  try {
    const facts = createOrphanWorktreeFacts(PROJECT, tasks);
    const keeps: boolean[] = [];
    for (const name of Object.keys(marks)) keeps.push(await facts.keepsForMark(`${WORKTREES}/${name}`, name));
    return { keeps, kept: facts.keptForMarkCount(), counts: await facts.refusalCounts(orphans), asked };
  } finally {
    setRemoteGitResolver(null);
  }
}

const listed = (...paths: string[]) => paths.map((path) => `worktree ${path}\nHEAD ${'a'.repeat(40)}\ndetached\n\n`).join('');

const FACTS: FactsScenario[] = [
  { tasks: [], marks: {}, orphans: [], listing: '' },
  {
    tasks: [
      task({ id: 'known', worktree_folder: '1' }),
      task({ id: 'live', worktree_path: `${WORKTREES}/900` }),
      task({ id: 'unnamed', worktree_path: '/' }),
      task({ id: 'empty', worktree_path: '', worktree_folder: '' }),
    ],
    marks: { 1: null, 2: 'known', 3: 'elsewhere', 4: false, 5: '  ', 6: ' known ', 7: 'KNOWN' },
    orphans: ['1', '2', '5', '6', 'fix-login', '12a', '\u0663', '007'],
    listing: listed(PROJECT, `${WORKTREES}/1`, `${WORKTREES}/6`, `${WORKTREES}/gone`),
  },
  { tasks: [], marks: { a: null, b: null }, orphans: ['a', 'b'], listing: null },
  {
    tasks: [], marks: { a: null, b: null, c: null, d: null }, orphans: ['a', 'b', 'c', 'd', 'missing'],
    listing: `worktree ${WORKTREES}/a\r\nworktree ${WORKTREES}/b\u2028worktree ${WORKTREES}/c\n worktree ${WORKTREES}/d\nworktree \nworktree\n`,
  },
  {
    tasks: [], marks: {}, orphans: ['1', '2', '3', '4'], onHost: true,
    listing: listed('/home/dev/project', '/home/dev/project/.kangentic/worktrees/2', '/home/dev/other/3', '/home/dev/.kangentic/worktrees/14'),
  },
  { tasks: [], marks: {}, orphans: ['1'], onHost: true, listing: null },
];

// ---------------------------------------------------------------- processes that finished tasks left

interface SweepScenario {
  sql: string[];
  /** Each call for the project, and what the look for processes answers. A text is what it fails with. */
  opens: Array<{
    stopping: boolean;
    found?: LeftoverProcessEntry[] | string;
    late?: LeftoverProcessEntry[];
    distros?: string[] | null;
    /** Asks again before the first one has its answer. */
    twice?: boolean;
  }>;
}

const left = (taskId: string, outcome: LeftoverProcessEntry['outcome'], place: LeftoverProcessEntry['place'] = 'worktree'): LeftoverProcessEntry => ({
  taskId, pid: 7, startKey: 'k', label: 'node (vite)', outcome, reason: outcome === 'kept' ? 'shared' : null, because: null, place,
});

async function sweepLeftProcesses({ sql, opens }: SweepScenario) {
  _resetTerminalTaskSweepForTests();
  const db = openProject(sql);
  const log: unknown[] = [];
  const verdicts: string[][] = [];
  for (const open of opens) {
    const sweep = () => sweepTerminalTaskLeftovers(PROJECT, new TaskRepository(db), new SwimlaneRepository(db), {
      reapTaskProcesses: async (projectPath, tasks, options) => {
        log.push(['reap', projectPath, tasks, options.wslDistros, options.caller]);
        if (typeof open.found === 'string') throw new Error(open.found);
        if (open.late) options.onLateEntries?.(open.late);
        return open.found ?? [];
      },
    } as Pick<SessionManager, 'reapTaskProcesses'>, {
      stoppingEnabled: () => open.stopping,
      onReport: (entries, titles) => log.push(['report', entries, [...titles]]),
      onKept: (entries) => log.push(['kept', entries]),
      wslDistrosOf: (taskIds) => {
        log.push(['distros', taskIds]);
        if (open.distros === null) throw new Error('no such table');
        return open.distros ?? [];
      },
    });
    const pending = [sweep(), ...(open.twice ? [sweep()] : [])];
    for (const verdict of await Promise.all(pending)) verdicts.push([...verdict.tasksLeftRunningInWorktree].sort());
  }
  return { log, verdicts };
}

const FINISHED = [
  taskRow('archived', { title: 'Old work', swimlane_id: DONE, archived_at: 't', worktree_path: `${WORKTREES}/1` }),
  taskRow('waiting', { title: 'New work' }),
  taskRow('working', { swimlane_id: EXECUTING }),
  taskRow('done', { swimlane_id: DONE }),
];

const SWEEPS: SweepScenario[] = [
  { sql: FINISHED, opens: [{ stopping: false }, { stopping: true }, { stopping: false }, { stopping: true }] },
  { sql: [], opens: [{ stopping: true }, { stopping: true }] },
  {
    sql: FINISHED,
    opens: [{
      stopping: true, twice: true, distros: ['Ubuntu'],
      found: [left('archived', 'stopped'), left('waiting', 'kept'), left('archived', 'failed'), left('waiting', 'failed', 'project')],
      late: [left('waiting', 'stopped'), left('archived', 'kept')],
    }, { stopping: true }],
  },
  { sql: FINISHED, opens: [{ stopping: true, found: [left('archived', 'kept', 'project')] }] },
  { sql: FINISHED, opens: [{ stopping: true, found: [left('waiting', 'stopped')] }] },
  {
    sql: FINISHED,
    opens: [{ stopping: true, found: 'the host went away', twice: true }, { stopping: true, found: [left('waiting', 'failed')] }, { stopping: true }],
  },
  { sql: FINISHED, opens: [{ stopping: true, distros: null }, { stopping: true }] },
  // Hundreds of finished tasks.
  {
    sql: [`WITH RECURSIVE numbers (number) AS (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < 300)
      INSERT INTO tasks (id, title, swimlane_id, position, display_id, archived_at, created_at, updated_at) SELECT 'task-' || number, 'Old work', '${DONE}', number, number, printf('%04d', number), 't', 't' FROM numbers`],
    opens: [{ stopping: true }],
  },
];

// ---------------------------------------------------------------- automation runs of an earlier run of the app

interface RunsScenario {
  sql: string[];
  /** The workflow `flow` in the project `home`. Null is a project without it, and false one that cannot be read. */
  home?: { state: string; finished_at: string | null } | null | false;
}

function sweepRuns({ sql, home }: RunsScenario) {
  const db = openProject(sql);
  projectDbs.clear();
  if (home !== undefined) {
    const homeDb = openProject(home ? [row('workflows', { id: 'flow', title: 'Flow', created_at: 't', ...home })] : []);
    if (home === false) homeDb.close();
    projectDbs.set('home', homeDb);
  }
  const interrupted = sweepAutomationRuns(new AutomationRunRepository(db));
  const rows = db.prepare('SELECT id, status FROM automation_runs WHERE id NOT LIKE \'new-%\' ORDER BY id').all();
  return { interrupted, rows, count: idsLeft(db, 'automation_runs').length };
}

const run = (id: string, taskId: string, startedAt: string, status = 'succeeded', column = EXECUTING) => row('automation_runs', {
  id, automation_id: 'auto', automation_name: 'Auto', type: 'send_message', task_id: taskId, swimlane_id: column, trigger: 'enter', status, started_at: startedAt,
});
/** Enough new runs to push the old ones out. */
const NEW_RUNS = `WITH RECURSIVE numbers(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM numbers WHERE n < 200)
  INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, started_at)
  SELECT 'new-' || n, 'auto', 'Auto', 'send_message', 'plain', '${EXECUTING}', 'enter', 'succeeded', '2026-03-01T00:00:00.000Z' FROM numbers`;
const RUNS = [
  taskRow('plain', { swimlane_id: EXECUTING }),
  taskRow('member', { swimlane_id: EXECUTING, workflow_id: 'flow', workflow_project_id: 'home' }),
  run('cut-short', 'plain', '2026-02-01T00:00:00.000Z', 'running'),
  run('of-plain', 'plain', '2026-01-01T00:00:00.000Z'),
  // Not of the column the task is in, whose runs stay for another reason.
  run('of-member', 'member', '2026-01-01T00:00:00.000Z', 'succeeded', TO_DO),
  run('later', 'plain', '2999-01-01T00:00:00.000Z', 'running'),
];

const RUN_SWEEPS: RunsScenario[] = [
  { sql: [] },
  { sql: RUNS },
  { sql: [...RUNS, NEW_RUNS], home: null },
  { sql: [...RUNS, NEW_RUNS], home: false },
  { sql: [...RUNS, NEW_RUNS], home: { state: 'running', finished_at: null } },
  { sql: [...RUNS, NEW_RUNS], home: { state: 'done', finished_at: '2026-12-22T09:08:07.654Z' } },
  { sql: [...RUNS, NEW_RUNS], home: { state: 'done', finished_at: '2026-12-22T09:08:07.655Z' } },
  // The list of runs to keep cannot be read, so none goes.
  { sql: [...RUNS, NEW_RUNS, 'PRAGMA foreign_keys = OFF', 'ALTER TABLE workflows RENAME TO moved'], home: null },
  { sql: [...RUNS, NEW_RUNS, "CREATE TRIGGER no_delete BEFORE DELETE ON automation_runs BEGIN SELECT RAISE(ABORT, 'locked'); END"], home: null },
  { sql: [...RUNS, NEW_RUNS, "CREATE TRIGGER no_update BEFORE UPDATE ON automation_runs BEGIN SELECT RAISE(ABORT, 'locked'); END"], home: null },
];

// ---------------------------------------------------------------- worktrees of finished tasks

type Removal = boolean | string;

interface RetryScenario {
  sql: string[];
  leftRunning?: string[];
  /** What moving a folder aside and removing it in place answer. A text is what they fail with. */
  answers: Record<string, { aside: Removal; removed?: Removal; meanwhile?: string }>;
}

async function retryRemovals({ sql, leftRunning = [], answers }: RetryScenario) {
  const db = openProject(sql);
  const log: unknown[] = [];
  const answerOf = (answer: Removal | undefined): boolean => {
    if (typeof answer === 'string') throw new Error(answer);
    return answer ?? false;
  };
  Object.assign(WorktreeManager.prototype, {
    withLock: async (work: () => Promise<unknown>, options: { priority: number; label: string }) => {
      log.push(['in-turn', options.label, options.priority]);
      return work();
    },
    moveWorktreeAside: async (folder: string, { owner, timeoutMs }: { owner: { id: string; branch: string | null }; timeoutMs: number }) => {
      log.push(['aside', folder, owner.id, owner.branch, timeoutMs]);
      const answer = answers[owner.id];
      if (answer.meanwhile) db.exec(answer.meanwhile);
      return answerOf(answer.aside);
    },
    removeWorktree: async (folder: string, options: {
      owner: { id: string; branch: string | null }; timeoutMs: number; removalProfile: string; caller: string; reapLeftRunning: boolean;
    }) => {
      log.push(['remove', folder, options.owner.id, options.owner.branch, options.timeoutMs, options.reapLeftRunning, options.removalProfile, options.caller]);
      return answerOf(answers[options.owner.id].removed);
    },
  });
  const cleaned = await retryFailedDoneCleanups(PROJECT, new TaskRepository(db), new SwimlaneRepository(db), {
    tasksLeftRunningInWorktree: new Set(leftRunning),
  });
  return { cleaned, log, tasks: tasksLeft(db) };
}

const done = (id: string, values: object = {}) =>
  taskRow(id, { swimlane_id: DONE, archived_at: 't', worktree_path: `${WORKTREES}/${id}`, branch_name: `b-${id}`, ...values });

const RETRIES: RetryScenario[] = [
  { sql: ["DELETE FROM swimlanes WHERE role = 'done'"], answers: {} },
  { sql: [taskRow('elsewhere', { worktree_path: '/x' }), done('none', { worktree_path: null }), done('empty', { worktree_path: '' })], answers: {} },
  {
    sql: [
      done('a-moved'), done('b-removed', { archived_at: null, position: 1 }), done('c-stuck', { branch_name: null, position: 2 }),
      done('d-refused', { position: 3 }), done('e-fails', { position: 4 }), done('f-running-task', { position: 5 }),
    ],
    leftRunning: ['f-running-task', 'c-stuck', 'a-moved'],
    answers: {
      'a-moved': { aside: true }, 'b-removed': { aside: false, removed: true }, 'c-stuck': { aside: false, removed: false },
      'd-refused': { aside: 'not its own' }, 'e-fails': { aside: false, removed: 'EBUSY' }, 'f-running-task': { aside: false, removed: true },
    },
  },
  // The rows changed while the first one went.
  {
    sql: [done('a', { position: 0 }), done('b', { position: 1 }), done('c', { position: 2 }), done('d', { position: 3 })],
    answers: {
      a: { aside: true, meanwhile: "UPDATE tasks SET worktree_path = NULL WHERE id = 'b'; DELETE FROM tasks WHERE id = 'c'; UPDATE tasks SET worktree_path = '/moved' WHERE id = 'd'" },
      b: { aside: true }, c: { aside: true }, d: { aside: true },
    },
  },
];

// ---------------------------------------------------------------- tasks in To Do

interface BacklogScenario {
  sql: string[];
  files?: Record<string, string>;
  /** The branches git has. */
  branches?: Record<string, string>;
  /** Worktrees being set up, from the start or from the end of a session on. */
  held?: string[];
  heldOnceEnded?: string[];
  /** What ending a session fails at. */
  failsAt?: 'kill' | 'exit' | 'remove';
  /** Sessions that run. */
  running?: string[];
  pruneFails?: boolean;
}

async function cleanToDo({ sql, branches = {}, held = [], heldOnceEnded = [], failsAt, running = [], pruneFails }: BacklogScenario) {
  const db = openProject(sql);
  const log: unknown[] = [];
  const releases = held.map((folder) => tryHoldWorktreeCreation(folder));
  fakeGit((args) => {
    log.push(['git', ...args]);
    if (args[0] === 'worktree') return pruneFails ? null : '';
    const sha = branches[args[args.length - 1].replace('refs/heads/', '')];
    return sha === undefined ? null : `${sha}\n`;
  });
  const failAt = (step: string) => { if (failsAt === step) throw new Error(`${step} failed`); };
  const sessions = {
    kill: (id: string) => { log.push(['kill', id]); failAt('kill'); },
    awaitExit: (id: string) => {
      log.push(['await-exit', id]);
      releases.push(...heldOnceEnded.map((folder) => tryHoldWorktreeCreation(folder)));
      return failsAt === 'exit' ? Promise.reject(new Error('exit failed')) : Promise.resolve();
    },
    remove: (id: string) => { log.push(['remove', id]); failAt('remove'); },
    listSessions: () => { log.push(['remove-folders']); return running.map((id) => ({ id, status: 'running' })); },
  };
  let outcome: number | string;
  try {
    outcome = await cleanBacklogTaskResources(
      PROJECT, new TaskRepository(db), new TaskMoveRepository(db), new SwimlaneRepository(db), new SessionRepository(db), sessions as unknown as SessionManager,
    );
  } catch (error) {
    if ((error as Error).name !== 'SqliteError') throw error;
    outcome = (error as Error).message;
  } finally {
    for (const release of releases) release?.();
  }
  return { outcome, log, tasks: tasksLeft(db), sessions: idsLeft(db, 'sessions') };
}

const SHA = 'c'.repeat(40);
const folderOf = (id: string) => ({ [`${PROJECT}/.kangentic/sessions/${id}/events.jsonl`]: '{}' });
const visit = (taskId: string, origin: string) => row('task_moves', { id: `move-${taskId}`, task_id: taskId, from_swimlane_id: DONE, to_swimlane_id: TO_DO, origin, at: 't' });
/** Its session, worktree, branch and everything else. The worktree's folder is not on the disk. */
const stale = (id: string, values: object = {}) => taskRow(id, {
  title: `Fix ${id}`, display_id: 5, session_id: `session-${id}`, worktree_path: `${WORKTREES}/${id}`, branch_name: `b-${id}`, resolved_base_branch: 'main', ...values,
});

const BACKLOGS: BacklogScenario[] = [
  { sql: ["DELETE FROM swimlanes WHERE role = 'todo'"] },
  { sql: [taskRow('clean', { display_id: 5 }), taskRow('working', { swimlane_id: EXECUTING, session_id: 's', branch_name: 'b' })] },
  {
    sql: [stale('abcdefghijkl'), session('session-abcdefghijkl', 'abcdefghijkl'), session('older', 'abcdefghijkl'), taskRow('other', { swimlane_id: EXECUTING }), session('other', 'other')],
    files: { ...folderOf('session-abcdefghijkl'), ...folderOf('older'), ...folderOf('other') },
    branches: { 'b-abcdefghijkl': SHA },
  },
  // Its commits are found again through the pull request, when the branch can be read.
  { sql: [stale('one', { pr_number: 4 })], branches: { 'b-one': SHA } },
  { sql: [stale('one', { pr_number: 4 })] },
  { sql: [stale('one', { head_sha: 'before' })], branches: { 'b-one': 'not a sha' } },
  { sql: [stale('one', { pushed_branch: 'x', branch_name: null })], branches: { 'b-one': SHA } },
  // One thing left at a time.
  { sql: [taskRow('abcdefghijkl', { title: 'Fix the login' })], branches: { 'fix-the-login-abcdefgh': SHA } },
  { sql: [taskRow('only-session', { session_id: 's' })] },
  { sql: [taskRow('only-worktree', { worktree_path: '/elsewhere/9' })] },
  { sql: [taskRow('only-branch', { branch_name: 'b' })], pruneFails: true },
  { sql: [taskRow('empty-fields', { session_id: '', worktree_path: '', branch_name: '' })] },
  // Back from Done with its work.
  {
    sql: [stale('back'), visit('back', 'unarchive'), session('session-back', 'back'), stale('idle', { session_id: null, display_id: 6 }), visit('idle', 'unarchive'), stale('moved', { display_id: 7 }), visit('moved', 'user')],
    files: folderOf('session-back'), branches: { 'b-moved': SHA },
  },
  ...(['kill', 'exit', 'remove'] as const).map((failsAt) => ({
    sql: [stale('one'), session('session-one', 'one')], files: folderOf('session-one'), failsAt,
  })),
  { sql: [stale('one'), session('session-one', 'one'), session('live', 'one')], files: { ...folderOf('session-one'), ...folderOf('live') }, running: ['live'] },
  // A worktree that is being set up.
  { sql: [stale('one'), session('session-one', 'one')], held: [`${WORKTREES}/one`] },
  { sql: [stale('one'), session('session-one', 'one')], held: [`${WORKTREES}/other`] },
  { sql: [stale('one'), session('session-one', 'one')], heldOnceEnded: [`${WORKTREES}/one`] },
  // The folder of another board's task with the same number.
  { sql: [taskRow('mine', { display_id: 5 })], files: markFiles(`${WORKTREES}/5`, 'theirs') },
  { sql: [stale('mine', { worktree_path: `${WORKTREES}/5` })], files: markFiles(`${WORKTREES}/5`, false) },
  // The rows cannot be written, after the sessions went.
  {
    sql: [stale('one'), session('session-one', 'one'), stale('two', { position: 1, display_id: 6 }), "CREATE TRIGGER no_update BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'locked'); END"],
    files: folderOf('session-one'),
  },
  // Its sessions cannot be deleted, so their folders stay.
  {
    sql: [stale('one'), session('session-one', 'one'), "CREATE TRIGGER no_delete BEFORE DELETE ON sessions BEGIN SELECT RAISE(ABORT, 'locked'); END"],
    files: folderOf('session-one'),
  },
  // The branch of a task that works has the name that a title in To Do gives.
  {
    sql: [taskRow('abcdefghijkl', { title: 'Fix the login' }), taskRow('working', { swimlane_id: EXECUTING, session_id: 's', worktree_path: `${WORKTREES}/6`, branch_name: 'fix-the-login-abcdefgh' })],
    branches: { 'fix-the-login-abcdefgh': SHA },
  },
  // Git refuses to delete the branch of the first task.
  { sql: [stale('one'), stale('two', { position: 1, display_id: 6 })], branches: { 'b-two': SHA } },
];

export const recordings = {
  'orphan-worktree-facts': {
    call: askFacts,
    inputs: FACTS.map((scenario) => [scenario]),
    files: ({ marks }: FactsScenario) => ({ ...HEAD, ...Object.assign({}, ...Object.entries(marks).map(([name, mark]) => markFiles(`${WORKTREES}/${name}`, mark))) }),
    platform: 'linux',
  },
  'left-process-sweeps': { call: sweepLeftProcesses, inputs: SWEEPS.map((scenario) => [scenario]), now: NOW },
  'automation-run-sweeps': { call: sweepRuns, inputs: RUN_SWEEPS.map((scenario) => [scenario]), files: HEAD, now: NOW },
  'done-removal-retries': { call: retryRemovals, inputs: RETRIES.map((scenario) => [scenario]), files: HEAD, platform: 'linux', now: NOW },
  'to-do-cleanups': {
    call: cleanToDo,
    inputs: BACKLOGS.map(({ files: _files, ...scenario }) => [scenario]),
    files: (scenario: BacklogScenario) => ({ ...HEAD, ...BACKLOGS.find((each) => each.sql === scenario.sql)?.files }),
    platform: 'linux',
    now: NOW,
  },
};
