// The paused cards of every project, over real databases and lists of sessions.
import { PATHS } from '../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../src/main/db/database';
import { createPausedTasksTracker } from '../../../../../src/main/projects/project-paused-tasks';
import type { Session } from '../../../../../src/shared/types';

type Json = unknown;
/** `sql` changes a project's database and makes it, and `sessions` replaces the list. Only `current` is recorded. */
export type Step = ['sql', string, string] | ['sessions', Json[]] | ['boardChanged'] | ['current'];

const NOW = '2026-12-23T09:08:07.654Z';

export function run(steps: Step[]): Json {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  for (const project of ['one', 'two', 'gone']) closeProjectDb(project);
  let sessions: Session[] = [];
  let failures: string[] = [];
  const tracker = createPausedTasksTracker({ listSessions: () => sessions, onReadFailure: (error) => failures.push((error as Error).name) });
  const recorded: Json[] = [];
  for (const [step, ...values] of steps) {
    if (step === 'sql') getProjectDb(values[0] as string).exec(values[1] as string);
    if (step === 'sessions') sessions = values[0] as Session[];
    if (step === 'boardChanged') tracker.markBoardChanged();
    if (step === 'current') {
      const answer = structuredClone(tracker.current());
      recorded.push([answer, failures]);
      failures = [];
    }
  }
  return recorded;
}

const ROW = { pid: null, shell: 'sh', cwd: '/w', startedAt: '2026-12-23T09:00:00.000Z', exitCode: null, resuming: false, agentSessionId: null };
/** The paused session of a task, unless `more` says something else. */
export const paused = (projectId: string, taskId: string, more: object = {}) => ({ id: `${taskId}-session`, taskId, projectId, status: 'suspended', suspendedBy: 'auto', ...ROW, ...more });

export const LANES: Step = ['sql', 'one', `DELETE FROM swimlanes;
  INSERT INTO swimlanes (id, name, position, created_at) VALUES ('last', 'Last', 2, 't'), ('first', 'First', 0, 't'), ('middle', 'Middle', 1, 't')`];
export const task = (id: string, number: number, lane: string, position: number, project = 'one'): Step =>
  ['sql', project, `INSERT INTO tasks (id, display_id, title, swimlane_id, position, created_at, updated_at) VALUES ('${id}', ${number}, 'Title ${id}', '${lane}', ${position}, 't', 't')`];
const TWO: Step[] = [['sql', 'two', `UPDATE swimlanes SET id = 'lane', name = 'Lane' WHERE role = 'todo'`], task('z', 9, 'lane', 0, 'two')];
const BOARD: Step[] = [LANES, task('a', 1, 'last', 0), task('b', 2, 'first', 1), task('c', 3, 'first', 0), task('d', 4, 'middle', 0)];
const BREAK: Step = ['sql', 'one', 'ALTER TABLE swimlanes RENAME TO away'];
const REPAIR: Step = ['sql', 'one', 'ALTER TABLE away RENAME TO swimlanes'];
const all = ['a', 'b', 'c', 'd'].map((id) => paused('one', id));

export default {
  'paused-tasks': {
    now: NOW,
    files: {},
    call: run,
    inputs: [
      [['current'], ['sessions', all], ...BOARD, ['current'], ['sessions', []], ['current']],
      // Each project's cards, one of which has no database.
      [...BOARD, ...TWO, ['sessions', [paused('two', 'z'), paused('gone', 'x'), all[0]]], ['current']],
      // Done, deleted, never there, and in a column that is gone.
      [...BOARD, ['sessions', [...all, paused('one', 'never')]], ['sql', 'one', `UPDATE tasks SET archived_at = 't' WHERE id = 'a'; DELETE FROM tasks WHERE id = 'b'`], ['current'],
        ['sql', 'one', `PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'nowhere' WHERE id = 'c'; PRAGMA foreign_keys = ON`], ['boardChanged'], ['current']],
      // Who paused it.
      ...['user', 'system', 'auto', 'low_memory', null, undefined].map((suspendedBy) => [...BOARD, ['sessions', [paused('one', 'a', { suspendedBy })]], ['current']]),
      // Sessions that count for no card.
      ...[
        { status: 'running' }, { status: 'queued' }, { status: 'exited' }, { transient: true }, { transient: false }, { taskId: '' }, { startBlockedReason: 'folder-missing' }, { startBlockedReason: null },
      ].map((more) => [...BOARD, ['sessions', [paused('one', 'a', more)]], ['current']]),
      // A task's current session decides, whichever comes first.
      ...[[0, 1], [1, 0]].flatMap((order) => [{ status: 'running' }, { status: 'exited' }, { status: 'suspended', suspendedBy: 'user' }].map((more) => {
        const rows = [paused('one', 'a'), paused('one', 'a', { id: 'other', startedAt: '2026-12-23T10:00:00.000Z', ...more })];
        return [...BOARD, ['sessions', order.map((index) => rows[index])], ['current']];
      })),
      // The databases are read again only after a board was written, or when the paused sessions changed.
      [...BOARD, ['sessions', all], ['current'], ['sql', 'one', `UPDATE tasks SET title = 'New' WHERE id = 'a'`], ['current'],
        ['sessions', [...all].reverse()], ['current'], ['boardChanged'], ['current'], ['sql', 'one', `UPDATE tasks SET title = 'Newer' WHERE id = 'a'`],
        ['sessions', [paused('one', 'a', { suspendedBy: 'user' }), ...all.slice(1)]], ['current']],
      // A database that cannot be read keeps its cards, and is not read again until something changed.
      [...BOARD, ...TWO, ['sessions', [...all, paused('two', 'z')]], ['current'], BREAK, ['current'], ['boardChanged'], ['current'], ['current'], REPAIR,
        ['sql', 'one', `UPDATE tasks SET title = 'New' WHERE id = 'a'`], ['current'], ['boardChanged'], ['current']],
      [...BOARD, BREAK, ['sessions', all], ['current'], ['current']],
    ].map((steps) => [steps]),
  },
};
