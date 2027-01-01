// How many lines a task changed, counted when its agent ends.
import { projectDbs } from '../../../../../../src/main/db/database';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { UsageHistoryRepository } from '../../../../../../src/main/db/repositories/usage-history-repository';
import { DiffService } from '../../../../../../src/main/git/diff-service';
import { GitDirectoryMissingError } from '../../../../../../src/main/git/git-client';
import { GitCommandError } from '../../../../../../src/main/git/git-command-error';
import { GitReadPriority, viaGitRead } from '../../../../../../src/main/git/git-read-queue';
import { remoteGitRunnerFor } from '../../../../../../src/main/git/remote-git';
import * as churn from '../../../../../../src/main/ipc/handlers/git-stats-capture';
import type { Task } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { row, session as sessionRow, task as taskRow } from '../../../../db/repositories/fixtures/record/harness';
import { task } from '../../../../transition-engine/engine/fixtures/recordings/rows';

/** The errors of git, by what an answer throws. */
export const failedGit = (error: unknown): never => {
  const message = error instanceof Error ? error.message : String(error);
  if (message === 'no folder') throw new GitDirectoryMissingError();
  if (message.startsWith('spawn')) throw Object.assign(new Error(message), { code: message.split(' ').at(-1) });
  if (message.includes('fatal: ')) throw new GitCommandError({ stdout: 'text of a file\n', stderr: message, exitCode: 128, args: ['diff'] });
  throw error;
};

/** What is on the recorder's disk in memory. A folder is there too when something below it is. */
export const setPaths = (paths: unknown) => {
  const disk = (globalThis as unknown as { portRecordFiles: { folders: Set<string> } }).portRecordFiles;
  disk.folders = new Set(((paths ?? []) as string[]).map((path) => path.replaceAll('\\', '/')));
};

/** Git and the disk, in the place of the original's. */
export function standInChurn(fake: Fake): () => void {
  const restore = replace({
    DiffService: class {
      constructor(readonly folder: string) {}

      getChurnSummary(baseBranch: string) { return fake.later('churn', this.folder, baseBranch).catch(failedGit); }
    },
    remoteGitRunnerFor: (folder: string) => (((fake.quiet('remote-folders') ?? []) as string[]).includes(folder) ? {} : null),
    // The queue belongs to git's own crate, so every read starts at once.
    viaGitRead: (read: () => Promise<unknown>, { priority }: { priority: number }) => {
      if (priority !== GitReadPriority.BACKGROUND) throw new TypeError(String(priority));
      return read();
    },
  }, () => ({ DiffService, remoteGitRunnerFor, viaGitRead }));
  setPaths(fake.quiet('paths'));
  return restore;
}

export const boardConfig = (fake: Fake) => ({ getDefaultBaseBranch: () => fake.quiet('board-branch') ?? null });
export const settings = (fake: Fake) => ({
  getEffectiveConfig: (path?: string) => { fake.ask('effective-config', path ?? null); return { git: { defaultBaseBranch: fake.quiet('config-branch') ?? 'main' } }; },
});

function app(world: World, log: Log) {
  const fake = new Fake(world, log);
  openDatabases(world);
  const context = contextOf(fake, {}, { boardConfigManager: boardConfig(fake), configManager: settings(fake) });
  const db = projectDbs.get('p')!;
  const [sessions, history] = [new SessionRepository(db), new UsageHistoryRepository(db)];
  const restore = standInChurn(fake);
  return {
    end: restore,
    now: (name: string, answer: unknown) => {
      world.answers = { ...world.answers, [name]: answer };
      if (name === 'paths') setPaths(answer);
    },
    sql: (statement: string) => { db.exec(statement); },
    // The recorder's database has other words for that than the app's.
    close: () => { db.prepare = () => { throw new TypeError('The database connection is not open'); }; },
    rows: () => db.prepare('SELECT s.id, s.lines_added, s.lines_removed, s.files_changed, h.lines_added AS added, h.lines_removed AS removed, h.files_changed AS files FROM sessions s LEFT JOIN usage_history h ON h.session_record_id = s.id ORDER BY s.id').all(),
    capture: (of: Task, recordId: string, projectPath: string | null, base?: string) => { churn.captureGitChurn(of, sessions, history, recordId, projectPath, base); },
    wait: (folder: string, timeoutMs?: number) => churn.waitForChurnRead(folder, timeoutMs),
    branch: (projectPath: string | null) => churn.resolveDefaultBaseBranch(context, projectPath),
  };
}

const capture = (of: Partial<Task>, ...more: unknown[]): Call => ['capture', task({ id: 't', ...of }), ...more];
const HERE = '/p/.kangentic/worktrees/w';
const WORKTREE = { worktree_path: HERE };
const history = (id: string) => row('usage_history', { session_record_id: id, recorded_at: 't', session_started_at: 't', total_cost_usd: 1, total_input_tokens: 1, total_output_tokens: 1, tool_call_count: 1 });
const SQL = { p: [taskRow('t'), sessionRow('a', 't', { started_at: '2026-12-01T00:00:00.000Z' }), sessionRow('b', 't', { started_at: '2026-12-02T00:00:00.000Z' }), history('a'), history('b')] };
const PATHS = [HERE, `${HERE}/.git`, '/p', '/p/.git'];
const lines = (linesAdded: number, linesRemoved: number, filesChanged: number) => ({ linesAdded, linesRemoved, filesChanged });
const after = (milliseconds: number, value: unknown) => ({ $after: milliseconds, $value: value });
const world = (churnAnswer: unknown, more: object = {}): World => ({ sql: SQL, answers: { paths: PATHS, churn: churnAnswer, ...more } });
const b: Call = capture(WORKTREE, 'b', '/p');
const REFUSED = { $throws: 'fatal: cannot open: Permission denied' };

const COUNTS: Array<[World, Call[]]> = [
  // The last count stays on one record, and a count of nothing changes nothing.
  [world({ $each: [lines(10, 2, 3), lines(12, 0, 4), lines(0, 0, 0), lines(0, 5, 0)] }), [capture(WORKTREE, 'a', '/p'), ['rows'], b, ['rows'], b, ['rows'], b, ['rows'], capture(WORKTREE, 'nobody', '/p'), ['rows']]],
  // A file without lines, such as a picture, counts too.
  [world({ $each: [lines(10, 2, 3), lines(0, 0, 4)] }), [b, ['rows'], b, ['rows']]],
  // What it is counted from.
  [world(lines(1, 1, 1)), [
    capture({ ...WORKTREE, base_branch: 'dev' }, 'b', '/p', 'trunk'), capture({ ...WORKTREE, base_branch: '' }, 'b', '/p', 'trunk'), capture(WORKTREE, 'b', '/p', ''), capture({}, 'b', '/p', 'trunk'),
    capture({}, 'b', '/p/deep/below', 'trunk'), capture({}, 'b', '/elsewhere'), capture({}, 'b', null), capture({}, 'b', ''), capture({ worktree_path: '' }, 'b', '/p'),
  ]],
  // Work that has landed.
  [world(lines(1, 1, 1)), [
    capture({ ...WORKTREE, pr_state: 'merged' }, 'b', '/p'), capture({ ...WORKTREE, archived_at: 't' }, 'b', '/p'), capture({ ...WORKTREE, archived_at: 't' }, 'b', '/p'), capture({ ...WORKTREE, pr_state: 'open' }, 'b', '/p'),
    ['sql', 'UPDATE sessions SET lines_added = 0, lines_removed = 0, files_changed = 0'], capture({ ...WORKTREE, archived_at: 't' }, 'b', '/p'),
  ]],
  ...['lines_added = 0, lines_removed = 2, files_changed = 0', 'lines_added = 0, lines_removed = 0, files_changed = 2'].map((counted): [World, Call[]] => [world(lines(1, 1, 1)), [
    ['sql', `UPDATE sessions SET ${counted}`], capture({ ...WORKTREE, archived_at: 't' }, 'b', '/p'), ['rows'],
  ]]),
  // A worktree that is partly gone, wholly gone, and on another computer.
  [world(lines(1, 1, 1), { paths: [HERE, '/p', '/p/.git'] }), [b, ['now', 'paths', ['/p', '/p/.git']], b, ['rows'], ['now', 'paths', []], ['now', 'remote-folders', [HERE, '/p']], b, capture({}, 'b', '/p')]],
  // It goes while its lines are counted.
  [world(after(10, lines(1, 1, 1))), [b, ['now', 'paths', [HERE, '/p', '/p/.git']], ['tick', 10], ['rows'], ['now', 'paths', PATHS], b, ['now', 'paths', []], ['tick', 10], ['rows'], ['now', 'paths', ['/p/.git']], capture({}, 'b', '/p'), ['tick', 10], ['rows']]],
  // Two at once share one count, but not from another base.
  [world(after(10, lines(1, 2, 3))), [capture(WORKTREE, 'a', '/p'), b, capture({ ...WORKTREE, base_branch: 'dev' }, 'b', '/p'), capture({ worktree_path: HERE.toUpperCase() }, 'b', '/p'), ['tick', 10], ['rows'], b, ['tick', 10]]],
  // Git is refused a file, once and twice.
  [world({ $each: [REFUSED, lines(1, 2, 3)] }), [b, ['tick', 499], b, ['tick', 1], ['rows']]],
  [world(REFUSED), [b, ['tick', 500], b, ['now', 'paths', ['/p', '/p/.git']], ['tick', 500], ['now', 'paths', PATHS], b, ['now', 'paths', [HERE]], ['tick', 500], ['now', 'remote-folders', [HERE]], b, ['now', 'paths', []], ['tick', 500]]],
  // Other failures: some are of a folder that is gone.
  ...['fatal: not a git repository', 'fatal: bad revision', 'warning: x\nfatal: ambiguous argument', 'no folder', 'spawn git ENOENT', 'spawn git EBUSY', 'It broke'].map((message): [World, Call[]] => [world({ $throws: message }), [b, ['now', 'paths', ['/p', '/p/.git']], b]]),
  [world(after(10, lines(1, 1, 1))), [b, ['close'], ['tick', 10], b]],
  [world(after(10, lines(1, 1, 1))), [b, ['sql', 'DROP TABLE usage_history'], ['tick', 10], ['sql', 'DROP TABLE sessions'], b]],
];

const WAITS: Array<[World, Call[]]> = [
  [world(after(10, lines(1, 1, 1))), [['wait', HERE], b, ['wait', HERE], ['wait', '/p'], ['wait', HERE.toUpperCase()], ['wait', HERE, 5], ['tick', 5], ['tick', 5], ['wait', HERE]]],
  [world({ $throws: 'It broke' }), [b, ['wait', HERE]]],
  [world({ $each: [after(20_000, lines(1, 1, 1)), after(10, lines(1, 1, 1))] }), [b, capture({ ...WORKTREE, base_branch: 'dev' }, 'b', '/p'), ['wait', HERE], ['tick', 14_999], ['tick', 1], ['wait', HERE], ['tick', 5000]]],
  [world(REFUSED), [b, ['wait', HERE], ['tick', 499], ['tick', 1]]],
];

const BRANCHES: Array<[World, Call[]]> = [[{}, [
  ['branch', '/p'], ['branch', null], ['branch', ''], ['now', 'config-branch', 'trunk'], ['branch', '/p'], ['now', 'board-branch', 'dev'], ['branch', '/p'], ['now', 'board-branch', ''], ['branch', '/p'], ['now', 'config-branch', ''], ['branch', '/p'],
]]];

export default {
  'churn-counts': { ...scenarios(app, COUNTS), platform: 'linux' },
  'churn-waits': { ...scenarios(app, WAITS), platform: 'linux' },
  'churn-of-any-case': { ...scenarios(app, [
    [{ sql: SQL, answers: { paths: ['C:\\P', 'C:\\P\\.git'], churn: after(10, lines(1, 1, 1)) } }, [capture({ worktree_path: 'C:\\P' }, 'b', null), ['wait', 'c:\\p'], capture({ worktree_path: 'c:\\p' }, 'b', null), capture({}, 'b', 'C:\\P\\deep\\below'), ['tick', 10], ['rows']]],
  ]), platform: 'win32' },
  'default-base-branches': scenarios(app, BRANCHES),
};
