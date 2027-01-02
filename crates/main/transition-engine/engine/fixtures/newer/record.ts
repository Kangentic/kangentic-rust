// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
import '../recordings/no-builtin-modules';
import type { Task } from '../../../../../../src/shared/types';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../../../src/main/git/remote-git';
import { createOrphanWorktreeFacts } from '../../../../../../src/main/transition-engine/orphan-worktree-facts';
import { EXECUTING, NOW, row, session, TO_DO } from '../../../../db/repositories/fixtures/record/harness';
import { BUGS, BUGS_DONE, BUGS_EXECUTING, BUGS_TO_DO } from '../../../../db/repositories/fixtures/record/second-board';
import { cleanToDo, done, recordings as ofOneBoard, stale, type BacklogScenario } from '../recordings/cleanup';
import { task } from '../recordings/rows';
import { HEAD, PROJECT, WORKTREES, fakeGit, markFiles } from '../recordings/worktree-folders';

interface FactsScenario {
  tasks?: Task[];
  /** The mark of each folder with a `.git`. Null is none, and false is one that cannot be read. */
  marks?: Record<string, string | null | false>;
  /** Files below the worktrees folder, for folders that have no `.git` of a worktree. */
  files?: string[];
  /** Files outside the project, by their whole path. */
  elsewhere?: string[];
  /** The folders the sweep asks about, in its order. */
  asks: string[];
  /** The ones a refused sweep counts. */
  orphans: string[];
  /** What git lists, and null when it cannot. */
  listing: string | null;
  onHost?: boolean;
}

async function askFacts({ tasks = [], asks, orphans, listing, onHost }: FactsScenario) {
  const git: string[] = [];
  const answer = (args: readonly string[]) => { git.push(args.join(' ')); return listing; };
  fakeGit(answer);
  setRemoteGitResolver(onHost ? () => ({
    run: async (args: readonly string[]) => {
      const stdout = answer(args);
      return { code: stdout === null ? 128 : 0, stdout: Buffer.from(stdout ?? ''), stderr: 'fatal' };
    },
  }) as unknown as RemoteGitRunner : null);
  const told: string[] = [];
  const { log, warn } = console;
  console.log = (line: string) => { told.push(`INFO ${line}`); };
  console.warn = (line: string) => { told.push(`WARN ${line}`); };
  try {
    const facts = createOrphanWorktreeFacts(PROJECT, tasks);
    const keeps: Array<string | null> = [];
    for (const name of asks) {
      const folder = `${WORKTREES}/${name}`;
      if (await facts.keepsForMark(folder, name)) keeps.push('mark');
      else keeps.push(await facts.keepsForeignWorktree(folder, name) ? 'foreign' : null);
    }
    const gitForTheSweep = [...git];
    return { keeps, kept: facts.keptCount(), told, gitForTheSweep, counts: await facts.refusalCounts(orphans), git };
  } finally {
    Object.assign(console, { log, warn });
    setRemoteGitResolver(null);
  }
}

const listed = (...paths: string[]) => paths.map((path) => `worktree ${path}\nHEAD ${'a'.repeat(40)}\ndetached\n\n`).join('');

const FACTS: FactsScenario[] = [
  { asks: [], orphans: [], listing: '' },
  {
    tasks: [
      task({ id: 'known', worktree_folder: '1' }),
      task({ id: 'live', worktree_path: `${WORKTREES}/900` }),
      task({ id: 'unnamed', worktree_path: '/' }),
      task({ id: 'empty', worktree_path: '', worktree_folder: '' }),
    ],
    marks: { 1: null, 2: 'known', 3: 'elsewhere', 4: false, 5: '  ', 6: ' known ', 7: 'KNOWN' },
    asks: ['1', '2', '3', '4', '5', '6', '7'],
    orphans: ['1', '2', '5', '6', 'fix-login', '12a', '\u0663', '007'],
    listing: listed(PROJECT, `${WORKTREES}/1`, `${WORKTREES}/6`, `${WORKTREES}/gone`),
  },
  // Git lists leftovers with a name of ours too, and is not asked about them.
  { marks: { 1: null, '7-1a2b3c4d': null, 'fix-login-1a2b3c4d': null }, asks: ['1', '7-1a2b3c4d', 'fix-login-1a2b3c4d'], orphans: ['1'], listing: listed(`${WORKTREES}/1`) },
  // A mark decides before the name does.
  { marks: { spike: 'elsewhere', login: false }, asks: ['spike', 'login'], orphans: [], listing: '' },
  // A `.git` of its own, of a worktree git lists, of one it does not list, and of another repository.
  {
    marks: { spike: null, 'spike-20261230': null, pruned: null }, files: ['other-repo/.git/HEAD', 'other-repo/README.md'],
    asks: ['spike', 'spike-20261230', 'pruned', 'other-repo'], orphans: ['1'], listing: listed(`${WORKTREES}/spike`),
  },
  // Worktrees further down, and folders whose names only begin the same.
  {
    marks: { 'fix/login': null, 'a/b/c': null }, files: ['fi/x', 'fix-ups/x', 'notes/x', 'listed-without-git/x'],
    asks: ['a', 'fi', 'fix', 'fix-ups', 'listed-without-git', 'notes', 'not-there'], orphans: ['notes', 'listed-without-git', 'fix', 'not-there'],
    listing: listed(PROJECT, `${WORKTREES}/fix/login`, `${WORKTREES}/a/b/c`, `${WORKTREES}/listed-without-git`, `${WORKTREES}/not-there/login`, '/elsewhere/notes/login'),
  },
  // Git cannot say. It is asked once all the same, and a worktree further down is not seen.
  { marks: { spike: null, 'fix/login': null }, files: ['notes/x', 'plans/x'], asks: ['fix', 'notes', 'plans', 'spike'], orphans: ['fix', 'notes', 'plans'], listing: null },
  // The project moved, or a container made the worktree, so git lists a path that is gone.
  {
    marks: { 'fix/login': null }, files: ['tools/x', 'gone/x', '1/x'], asks: ['fix', 'gone', 'tools'], orphans: ['1', 'gone', 'tools'],
    listing: listed('/old/repo', '/old/repo/.kangentic/worktrees/fix/login', '/old/.kangentic/worktrees/5/.kangentic/worktrees/1', '/old/repo/.kangentic/worktrees/gone/login', '/old/tools/x'),
  },
  // Another project's worktree that is still there says nothing about the folder of the same name here.
  {
    files: ['notes/x/y'], elsewhere: ['/other/.kangentic/worktrees/notes/x/y'], asks: ['notes'], orphans: ['notes'],
    listing: listed(PROJECT, '/other/.kangentic/worktrees/notes/x'),
  },
  // Other line ends, and entries with no blank line between them.
  {
    marks: { 1: null, 2: null, 3: null, 4: null, 5: null }, asks: ['1', '2', '3', '4', '5'], orphans: ['1', '2', '3', '4', '5', '6'],
    listing: `worktree ${WORKTREES}/1\r\nHEAD a\r\n\r\nworktree ${WORKTREES}/2\u2028worktree ${WORKTREES}/3\n\n worktree ${WORKTREES}/4\nworktree \n\nworktree\n\nworktree ${WORKTREES}/6\nworktree ${WORKTREES}/5\n`,
  },
  // A host prints its own paths, and a `.git` in the stand-in says nothing.
  {
    files: ['2/x', 'spike/x', 'fix/x', 'fi/x', 'notes/x', 'own/.git'], asks: ['2', 'fi', 'fix', 'notes', 'own', 'spike'], orphans: ['1', '2', '3', '4', 'notes'], onHost: true,
    listing: listed('/home/dev/project', '/home/dev/project/.kangentic/worktrees/2', '/home/dev/other/3', '/home/dev/.kangentic/worktrees/14',
      '/home/dev/project/.kangentic/worktrees/spike', '/home/dev/project/.kangentic/worktrees/fix/login', '/home/dev/other/notes'),
  },
  { files: ['1/x', 'spike/x'], asks: ['1', 'spike'], orphans: ['1'], onHost: true, listing: null },
];

/** Where a task has been, as `from origin to`, one move a minute. */
const went = (taskId: string, ...moves: Array<[from: string | null, origin: string, to: string]>) => moves.map(([from, origin, to], index) =>
  row('task_moves', { id: `${taskId}-${index}`, task_id: taskId, from_swimlane_id: from, to_swimlane_id: to, origin, at: `2026-12-01T00:0${index}:00.000Z` }));
const branches = { 'b-one': 'c'.repeat(40) };
const inToDo = (...moves: Array<[from: string | null, origin: string, to: string]>): BacklogScenario => ({ sql: [...BUGS, stale('one', { session_id: null }), ...went('one', ...moves)], branches });
/** A task in the home board's To Do, which other To Dos had before. Its worktree and its branch stay when it was brought back from Done. */
const BETWEEN_TO_DOS: BacklogScenario[] = [
  inToDo([BUGS_DONE, 'unarchive', BUGS_TO_DO], [BUGS_TO_DO, 'renderer', TO_DO]),
  inToDo(['bugs-Done', 'unarchive', TO_DO], [TO_DO, 'renderer', BUGS_TO_DO], [BUGS_TO_DO, 'agent', TO_DO]),
  // The board it was brought back on is gone.
  inToDo(['gone-done', 'unarchive', 'gone-to-do'], ['gone-to-do', 'renderer', TO_DO]),
  // Its session goes all the same.
  {
    sql: [...BUGS, stale('one'), session('session-one', 'one'), ...went('one', [BUGS_DONE, 'unarchive', BUGS_TO_DO], [BUGS_TO_DO, 'renderer', TO_DO])], branches,
  },
  // One that was not brought back, and one that worked since.
  inToDo([BUGS_EXECUTING, 'renderer', BUGS_TO_DO], [BUGS_TO_DO, 'renderer', TO_DO]),
  inToDo([BUGS_DONE, 'unarchive', BUGS_TO_DO], [BUGS_TO_DO, 'renderer', EXECUTING], [EXECUTING, 'renderer', BUGS_TO_DO], [BUGS_TO_DO, 'renderer', TO_DO]),
  inToDo([BUGS_DONE, 'unarchive', EXECUTING], [EXECUTING, 'renderer', TO_DO]),
  inToDo([null, 'renderer', TO_DO]),
  // All it has been in were To Dos.
  inToDo([BUGS_TO_DO, 'renderer', TO_DO]),
  // While the one before it is reset, somebody makes a column and moves the task there and back. Nobody knew that column as the pass
  // began, so it may have been a To Do.
  {
    sql: [
      ...BUGS, stale('first', { position: 0 }), session('session-first', 'first'), stale('one', { position: 1, display_id: 6, session_id: null }), ...went('one', [BUGS_DONE, 'unarchive', TO_DO]),
      `CREATE TRIGGER meanwhile AFTER DELETE ON sessions WHEN OLD.id = 'session-first' BEGIN
        INSERT INTO swimlanes (id, name, position, created_at) VALUES ('made-late', 'Made late', 9, 't');
        INSERT INTO task_moves (id, task_id, from_swimlane_id, to_swimlane_id, origin, at) VALUES
          ('late-1', 'one', '${TO_DO}', 'made-late', 'renderer', '2026-12-01T01:00:00.000Z'), ('late-2', 'one', 'made-late', '${TO_DO}', 'renderer', '2026-12-01T01:01:00.000Z');
      END`,
    ],
    branches: { ...branches, 'b-first': 'c'.repeat(40) },
  },
];

/** Tasks in the To Dos of two boards. Those of the other board come after the home board's, whatever their places are. */
const SECOND_TO_DO: BacklogScenario[] = [
  {
    sql: [
      ...BUGS, stale('there', { swimlane_id: BUGS_TO_DO, position: 0 }), session('session-there', 'there'), stale('here', { position: 1, display_id: 6 }), session('session-here', 'here'),
      stale('works', { swimlane_id: BUGS_EXECUTING, display_id: 7 }), session('session-works', 'works'), stale('finished', { swimlane_id: BUGS_DONE, display_id: 8 }),
    ],
    branches: { 'b-there': 'c'.repeat(40), 'b-here': 'c'.repeat(40), 'b-works': 'c'.repeat(40) },
  },
  // One was brought back from Done on its own board, and one there has nothing left.
  {
    sql: [
      ...BUGS, stale('back', { swimlane_id: BUGS_TO_DO }), session('session-back', 'back'), ...went('back', [BUGS_DONE, 'unarchive', BUGS_TO_DO]),
      stale('clean', { swimlane_id: BUGS_TO_DO, display_id: 6, session_id: null, worktree_path: null, branch_name: null }),
    ],
  },
  // Only the other board has a To Do.
  {
    sql: [...BUGS, `UPDATE swimlanes SET role = NULL WHERE id = '${TO_DO}'`, stale('there', { swimlane_id: BUGS_TO_DO, session_id: null }), stale('here', { display_id: 6, session_id: null })],
    branches: { 'b-there': 'c'.repeat(40) },
  },
];

const FOUND_ON_BOARDS = {
  sql: [...BUGS, stale('there', { swimlane_id: BUGS_TO_DO }), stale('here', { display_id: 6 }), stale('works', { swimlane_id: BUGS_EXECUTING, display_id: 7 }), done('archived', { swimlane_id: BUGS_DONE })],
  opens: [{ stopping: true }],
};
/** Worktrees left in the Dones of two boards. */
const LEFT_IN_DONE = {
  sql: [...BUGS, done('there', { swimlane_id: BUGS_DONE }), done('here', { position: 1 }), done('active', { swimlane_id: BUGS_EXECUTING, archived_at: null })],
  leftRunning: ['there'],
  answers: { there: { aside: false, removed: true }, here: { aside: true } },
};

export default {
  'left-process-sweeps-on-boards': { ...ofOneBoard['left-process-sweeps'], inputs: [[FOUND_ON_BOARDS]] },
  'done-removal-retries-on-boards': { ...ofOneBoard['done-removal-retries'], inputs: [[LEFT_IN_DONE]] },
  'to-do-cleanups-on-boards': { call: cleanToDo, inputs: [...BETWEEN_TO_DOS, ...SECOND_TO_DO].map((scenario) => [scenario]), files: HEAD, platform: 'linux', now: NOW },
  'orphan-worktree-facts': {
    call: askFacts,
    inputs: FACTS.map((scenario) => [scenario]),
    files: ({ marks = {}, files = [], elsewhere = [] }: FactsScenario) => ({
      ...HEAD,
      ...Object.fromEntries([...files.map((file) => `${WORKTREES}/${file}`), ...elsewhere].map((file) => [file, 'x'])),
      ...Object.assign({}, ...Object.entries(marks).map(([name, mark]) => markFiles(`${WORKTREES}/${name}`, mark))),
    }),
    platform: 'linux',
  },
};
