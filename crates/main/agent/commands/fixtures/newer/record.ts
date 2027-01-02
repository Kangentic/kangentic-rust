// What came after 0.74.0 and what the desktop app's tools do in another way since. Recorded from a clone of its repo:
// scripts/port-record.mjs, `--original <folder>`.
import '../record/no-builtin-modules';
import Database from 'better-sqlite3';
import { commandHandlers } from '../../../../../../src/main/agent/commands';
import { describeProjectMove } from '../../../../../../src/main/agent/commands/project-move';
import { findBoardsNamed } from '../../../../../../src/main/project-boards/boards-by-name';
import type { Project } from '../../../../../../src/shared/types';
import { pictures } from '../record/artifacts';
import { designGuide } from '../record/design-guide';
import { summary } from '../record/sessions';
import { FIGMA, LOOSE, taskFile, work } from '../record/tasks';
import { planning, workflows } from '../record/workflows';
import { automation, B_EXECUTING, B_TO_DO, CODE_REVIEW, contextOf, DONE, EXECUTING, issueLink, PLANNING, row, scenarios, session, task, TO_DO, type Extend, type Step, type Values, type World } from '../record/world';

// A project has a board of its own since then. It gets an id that is not one of the counted ones, so the columns keep theirs.
const run = Database.prototype.exec;
Database.prototype.exec = function exec(sql) {
  const done = run.call(this, sql);
  if (sql.includes('idx_boards_home')) run.call(this, "INSERT OR IGNORE INTO boards (id, position, is_home, created_at) VALUES ('home-board', 0, 1, 't')");
  return done;
};

type Note = (...entry: unknown[]) => void;
let noted: { world: World; note: Note };
const sessions: Extend = (world, note) => {
  noted = { world, note };
  return { hasLiveOrStartingSession: (taskId: string) => world.live?.includes(taskId) === true };
};

commandHandlers.describe_project_move = async (params, context) => {
  const { world, note } = noted;
  const named = (projectName: string, folder: unknown) => ({ projectName, ...(folder ? { folderIfNameShared: String(folder) } : {}) });
  return await describeProjectMove(
    params as unknown as Parameters<typeof describeProjectMove>[0],
    { context, ...named('Shop', params.sourceFolder) }, { context: contextOf(world, note, [sessions], 'b'), ...named('Mobile', params.targetFolder) },
    world.caller?.callerTaskId ?? null,
  ) as never;
};

const DRAWN = JSON.stringify([{ id: 'a1b2c3d4e5f6', name: 'X', kind: 'canvas', latestVersion: 1, originalKind: null, originalUrl: null, published: null, createdAt: 't', updatedAt: 't' }]);
const relocate = (params: Values, changes?: World): Step => ['move_task_to_project', params, changes];
const RELOCATED: World = {
  disk: { '/a/.kangentic/tasks/t1/a.txt': 'one', '/a/w/.git': 'x', '/a/.kangentic/tasks/t10/kept.txt': 'kept' },
  rows: { b: [task('b1', 1, { swimlane_id: B_TO_DO })], a: [LOOSE,
    task('t1', 4, { description: 'What', labels: '["ui"]', priority: 2, automations_disabled: 1, created_at: '2026-01-01T00:00:00.000Z', worktree_path: '/a/gone', artifacts: JSON.stringify([{ url: FIGMA, name: 'Flow', source: 'publish', name_from: 'publish', account_id: 'acc', added_at: 't' }, { url: 'https://a.dev/x', name: null, source: 'user', added_at: 't' }]), dismissed_artifacts: '["https://b.dev/"]' }),
    taskFile('f1', 't1', 'a.txt'), session('s1', 't1'), issueLink('t1', 0, { url: 'https://github.com/a/b/issues/2', display_id: '#2' }), task('t2', 5), task('t3', 6), taskFile('f2', 't3', 'lost.txt'), task('t4', 7, { swimlane_id: EXECUTING }), task('t5', 8, { swimlane_id: 'gone' }), task('t6', 9, { session_id: 's1' }), task('t7', 10, { worktree_path: '/a/w' }),
    task('t8', 11, { local_artifacts: JSON.stringify([{ id: 'x', name: 'X', kind: 'canvas', latestVersion: 1, originalKind: null, originalUrl: null, published: null, createdAt: 't', updatedAt: 't' }]) }), task('t9', 12), task('t10', 13), taskFile('f3', 't10', 'kept.txt'), taskFile('f4', 't10', 'one.txt'), taskFile('f5', 't10', 'two.txt'), task('t11', 14, { local_artifacts: DRAWN }), task('t12', 15, { swimlane_id: DONE }), task('t13', 16, { swimlane_id: EXECUTING }), session('s2', 't13'),
  ] },
};
const PR = 'https://github.com/a/b/pull/12';
const agreed = (params: Values, changes?: World): Step => relocate({ mayEndWork: true, ...params }, changes);
const relocateSteps: Step[] = [
  relocate({ taskId: '' }), relocate({ taskId: 'nope' }), relocate({ taskId: 't9' }, { inWorkflow: ['t9'] }), relocate({ taskId: 't2', column: 'Nowhere' }), relocate({ taskId: 't2', column: 'Done' }),
  // With a session, and with a worktree. Nothing goes without a yes.
  ...['t6', 't7', 't8', 't3', 't10'].map((taskId) => relocate({ taskId })), relocate({ taskId: 't9' }, { live: ['t9'], inWorkflow: [] }),
  // Never started, in a column that is none of To Do and in one that is gone.
  relocate({ taskId: 't4' }, { live: [] }), relocate({ taskId: 't5' }), relocate({ taskId: 't2', column: 'executing' }), relocate({ taskId: '#4', column: null }),
  agreed({ taskId: 't7' }), agreed({ taskId: 't6' }), agreed({ taskId: 't8' }), agreed({ taskId: 't10' }), agreed({ taskId: 't9' }, { live: ['t9'] }),
  agreed({ taskId: 't11' }, { live: [] }), agreed({ taskId: 't12' }), relocate({ taskId: 't13' }), agreed({ taskId: 't13' }),
];
const describe = (params: Values, changes?: World): Step => ['describe_project_move', params, changes];
const dirty = { readable: true, branch: 'task/login', baseBranch: 'main', commitsNotOnBase: 3, uncommittedFiles: 2 };
const STARTED: World = {
  disk: { '/a/w/.git': 'x' }, work: { s: work(true, dirty) },
  rows: { a: [LOOSE,
    task('n', 1), task('s', 2, { title: 'Login "fails"', swimlane_id: EXECUTING, pr_number: 12, pr_url: PR }), session('s1', 's'), task('w', 3, { worktree_path: '/a/w' }), task('g', 4, { worktree_path: '/a/gone' }), task('d', 5, { swimlane_id: DONE }), task('r', 6, { archived_at: 't' }), task('o', 7), session('s2', 'o'), task('l', 8, { swimlane_id: 'gone' }), session('s3', 'l'), task('p', 9, { pr_url: PR }),
    task('k', 10, { local_artifacts: DRAWN }),
  ] },
};
const describeSteps: Step[] = [
  ...['', 'nope', 'n', 'g', 'o', 'd', 'r', 'k', 'p'].map((taskId) => describe({ taskId })), describe({ taskId: 'n' }, { inWorkflow: ['n'] }), describe({ taskId: 's', column: 'Done' }, { inWorkflow: [] }), describe({ taskId: 's', column: 'Nowhere' }),
  describe({ taskId: 's' }), describe({ taskId: '#2', column: 'executing', targetFolder: 'C:\\Users\\dev\\second\\mobile' }), describe({ taskId: 's', sourceFolder: '/a', targetFolder: '/b' }),
  // One that is only starting, which its row does not say yet.
  describe({ taskId: 'n' }, { live: ['n'], work: { n: work(true) } }), describe({ taskId: 'w' }, { work: { w: work(false) } }), describe({ taskId: 'l' }, { work: { l: work(false, { ...dirty, commitsNotOnBase: 0, uncommittedFiles: 1 }) } }),
  // More work than before is another question.
  describe({ taskId: 's' }, { work: { s: work(true, { ...dirty, commitsNotOnBase: 4 }) } }), describe({ taskId: 's' }, { work: { s: work(false, { readable: false }) } }), describe({ taskId: 's' }, { work: {} }),
  describe({ taskId: 's' }, { caller: { callerTaskId: 's' }, work: { s: work(true) } }), describe({ taskId: 'n' }, { caller: { callerTaskId: 'n' }, live: [] }), describe({ taskId: 's' }, { caller: { callerTaskId: 'n' } }),
];

// A second board with the columns of the first one, one more of its own, and a deleted one. Its ids are not in the order of the columns.
const board = (boardId: string, name: string | null, position: number) => row('boards', { id: boardId, name, position, is_home: 0, created_at: 't' });
const column = (columnId: string, boardId: string, name: string, position: number, values: Values = {}) => row('swimlanes', { id: columnId, board_id: boardId, name, position, color: '#123456', icon: 'circle', created_at: 't', ...values });
const BUGFIX = [board('bug', 'Bugfix', 1),
  column('bug-z', 'bug', 'To Do', 0, { role: 'todo' }), column('bug-p', 'bug', 'Planning', 1), column('bug-a', 'bug', 'Triage', 2), column('bug-o', 'bug', 'Old', 3, { is_archived: 1 }), column('bug-d', 'bug', 'Done', 4, { role: 'done', is_archived: 1 }),
];
const INVOICES = [board('inv', 'Invoices', 1), column('inv-t', 'inv', 'To Do', 0, { role: 'todo' })];
const TWO_BOARDS: World = {
  rows: { b: INVOICES, a: [LOOSE, ...BUGFIX,
    task('h1', 1, { title: 'Login page', labels: '["ui"]' }), task('h2', 2, { title: 'Login form', swimlane_id: PLANNING }), task('h3', 3, { title: 'Login shipped', swimlane_id: DONE, archived_at: '2026-01-02' }), task('h4', 4, { swimlane_id: DONE, archived_at: '2026-01-03' }),
    task('b1', 5, { title: 'Login fails', swimlane_id: 'bug-p', labels: '["bug"]' }), task('b2', 6, { title: 'Login slow', swimlane_id: 'bug-a' }), task('b3', 7, { title: 'Login fixed', swimlane_id: 'bug-d', archived_at: '2026-01-04' }), task('b4', 8, { swimlane_id: 'bug-z' }),
    task('g1', 9, { title: 'Login lost', swimlane_id: 'gone' }), task('g2', 10, { title: 'Login gone', swimlane_id: 'gone', archived_at: '2026-01-01' }),
    row('backlog_tasks', { id: 'i1', title: 'Login later', position: 0, created_at: 't', updated_at: 't' }),
    automation('r1', PLANNING), automation('r2', 'bug-p', { config_json: '{"targetColumn":"Triage"}' }), automation('r3', 'bug-p', { position: 1, type: 'send_message', config_json: '{"message":"hi"}' }),
    ...['r1', 'r2'].map((rowId, index) => row('automation_runs', { id: `run-${rowId}`, automation_id: rowId, automation_name: `Row ${rowId}`, type: 'move_to_column', trigger: 'turn_end', task_id: index === 0 ? 'h2' : 'b1', status: 'succeeded', attempts: 1, swimlane_id: index === 0 ? PLANNING : 'bug-p', started_at: `2026-01-0${index + 1}T00:00:00.000Z` })),
  ] },
  profiles: [{ id: 'p1', name: 'Heavy', columns: { [PLANNING]: { modelOverride: 'small' }, 'bug-p': { modelOverride: 'big' }, 'bug-o': { modelOverride: 'old' } } }] as unknown as World['profiles'],
  summaries: Object.fromEntries(['h1', 'h3', 'b1', 'b3', 'g2'].map((taskId, index) => [taskId, summary(`s-${taskId}`, { totalCostUsd: index + 1, totalInputTokens: 10 ** index })])),
};
const PROJECTS = [{ id: 'a', name: 'Shop' }, { id: 'b', name: 'Mobile' }] as Project[];
const otherProjects: Extend = () => ({ findBoardsNamed: (name: string) => findBoardsNamed(PROJECTS, name, 'a') });
/** Each command that reads a board, as a caller names none of them and as it names one. */
const reads = (...boards: unknown[]): Step[] => boards.flatMap((named) => {
  const on = named === undefined ? {} : { board: named };
  return [
    ['list_columns', on], ['list_tasks', on], ['list_tasks', { column: 'planning', ...on }], ['list_tasks', { column: 'Triage', ...on }], ['list_tasks', { column: 'Nowhere', ...on }],
    ['board_summary', on], ['get_column_detail', { column: 'PLANNING', ...on }], ['get_column_detail', { column: 'Triage', ...on }], ['get_column_detail', { column: 'Done', ...on }], ['get_column_detail', { column: 'Old', ...on }], ['get_column_detail', { column: 'Nowhere', ...on }],
    ['search_tasks', { query: 'login', ...on }], ['search_tasks', { query: 'login', status: 'completed', ...on }], ['search_tasks', { query: 'login', scope: 'backlog', ...on }],
    ['list_automations', on], ['list_automations', { column: 'Planning', ...on }], ['list_automations', { column: 'Triage', ...on }], ['list_automations', { column: 'Nowhere', ...on }],
    ['get_automation_runs', { column: 'Planning', ...on }], ['get_automation_runs', { column: 'Triage', ...on }], ['get_automation_runs', { column: 'Nowhere', ...on }], ['get_automation_runs', { task: 'b1', ...on }],
    // An empty name is no column since then. It was To Do.
    ['list_automations', { column: '', ...on }], ['get_automation_runs', { column: '', limit: 1, ...on }],
    ['list_board_profiles', on],
  ] as Step[];
});
/** What a board's name can be answered with. */
const naming: Step[] = ['', ' ', ' bugfix ', 'inv', 'invoices', 'Nowhere', 7, null].map((named) => ['list_tasks', { board: named }]);
const ONE_BOARD: World = { rows: { b: INVOICES, a: [LOOSE, task('h1', 1, { title: 'Login page' }), task('h2', 2, { title: 'Login form', swimlane_id: PLANNING }), task('h3', 3, { title: 'Login shipped', swimlane_id: DONE, archived_at: '2026-01-02' }), task('g2', 4, { title: 'Login gone', swimlane_id: 'gone', archived_at: '2026-01-01' })] } };

// The commands that write, in a project with several boards.
const agentOf = (taskId: string | null, more: Values = {}): World => ({ caller: { callerKind: 'agent', callerTaskId: taskId, ...more } });
const onBoardOf = (taskId: string): World => ({ caller: { ownBoardTaskId: taskId } });
const PHONE: World = { caller: { via: 'phone' } };
const NOBODY: World = { caller: {} };
const writes = (command: string, ...calls: Array<[Values, World?]>): Step[] => calls.map(([params, changes]) => [command, params, changes]);
const RUNS = work(true, { readable: true, branch: 'task/a', baseBranch: 'main', commitsNotOnBase: 1, uncommittedFiles: 0 });
const unknownBoards: unknown[] = ['Nowhere', 'invoices', 7, ' '];

const makeTasks: Step[] = writes('create_task',
  [{ title: 'None named' }], [{ title: 'None named', description: 'x'.repeat(100_001) }], [{ title: 'Later', column: 'Backlog' }],
  [{ title: 'To Do there', board: 'bugfix' }], [{ title: 'By id', board: 'bug', column: 'triage' }], [{ title: 'First', board: 'Default', column: 'Planning' }],
  [{ title: 'Elsewhere', board: 'Default', column: 'Triage' }], [{ title: 'Two have it', board: 'Bugfix', column: 'Executing' }], [{ title: 'Done', board: 'Bugfix', column: 'Done' }], [{ title: 'Old', board: 'Default', column: 'Old' }],
  ...unknownBoards.map((named): [Values] => [{ title: 'Unknown', board: named }]),
  [{ title: 'Own', column: 'Triage' }, onBoardOf('b1')], [{ title: 'Own, in Done' }, onBoardOf('h3')], [{ title: 'Column is gone' }, onBoardOf('g1')], [{ title: 'Task is gone' }, onBoardOf('nope')], [{ title: 'Named all the same', board: 'Default' }, onBoardOf('b1')],
  [{ title: 'Phone' }, PHONE], [{ title: 'Phone, named', board: 'Bugfix' }, PHONE],
);
const moveTasks: Step[] = writes('move_task',
  // By a name that two boards have, which means the board of the task.
  [{ taskId: 'b2', column: 'Planning' }], [{ taskId: 'h1', column: 'Planning' }], [{ taskId: 'b1', column: 'next' }], [{ taskId: 'h2', column: 'next' }], [{ taskId: 'b2', column: 'next' }], [{ taskId: 'h1', column: 'Triage' }], [{ taskId: 'g1', column: 'Planning' }], [{ taskId: 'g1', column: 'next' }],
  // To the other board, by a column and by the one that stands for the task's own.
  [{ taskId: 'h2', board: 'Bugfix' }], [{ taskId: 'h2', board: 'bug', column: 'Triage', position: 0, message: 'Look' }], [{ taskId: 'h1', board: 'Bugfix' }], [{ taskId: 'h3', board: 'Bugfix' }], [{ taskId: 'b2', board: 'Default' }], [{ taskId: 'g1', board: 'Bugfix' }],
  [{ taskId: 'h2', board: 'Bugfix', column: 'next' }], [{ taskId: 'h2', board: 'Bugfix', column: 'Executing' }], [{ taskId: 'h2', board: 'Bugfix', column: 'Done' }], [{ taskId: 'b1', board: 'Default', column: 'Code Review' }],
  // Its own board, which changes nothing.
  [{ taskId: 'b2', board: 'Bugfix' }], [{ taskId: 'b2', board: 'Bugfix', column: 'Triage' }], [{ taskId: 'b2', board: 'Bugfix', column: 'Planning' }], [{ taskId: 'b2', board: '', column: 'Planning' }], [{ taskId: 'b2', board: '' }], [{ taskId: 'b2' }],
  ...unknownBoards.map((named): [Values] => [{ taskId: 'h1', board: named, column: 'Planning' }]), [{ taskId: 'h1', board: 'Invoices' }], [{ taskId: 'h1', board: ' ', column: 'Triage' }, onBoardOf('b1')],
  // Another board's To Do resets nothing for a task that is in one. From a column of work it does.
  [{ taskId: 'h1', board: 'Bugfix' }, { ...agentOf('x'), work: { h1: RUNS, h2: RUNS, b1: RUNS } }], [{ taskId: 'h2', board: 'Bugfix', column: 'To Do' }], [{ taskId: 'h2', board: 'Bugfix', column: 'Done' }], [{ taskId: 'h2', board: 'Bugfix' }], [{ taskId: 'b1', column: 'To Do' }],
);
const INBOX: World = { ...TWO_BOARDS, rows: { ...TWO_BOARDS.rows, a: [...TWO_BOARDS.rows?.a ?? [], `UPDATE swimlanes SET name = 'Inbox' WHERE id = '${TO_DO}'`, "UPDATE swimlanes SET name = 'Shipped' WHERE id = 'bug-d'"] } };
const turn = Date.parse('2026-12-24T09:00:00.000Z');
/** The task came from the first board while its agent worked, so "next" there is another column by now. */
const CAME_OVER: World = {
  rows: { a: [LOOSE, ...BUGFIX, task('w1', 1, { swimlane_id: 'bug-p' }), row('task_moves', { id: 'm1', task_id: 'w1', to_swimlane_id: EXECUTING, origin: 'user', at: '2026-12-24T08:00:00.000Z' }), row('task_moves', { id: 'm2', task_id: 'w1', to_swimlane_id: 'bug-p', origin: 'user', at: '2026-12-24T09:05:00.000Z' })] },
  turns: { s1: turn }, ...agentOf('w1', { callerSessionId: 's1' }),
};
const TWICE: World = { rows: { a: [LOOSE, task('h1', 1)], b: [...INVOICES, board('inv2', 'INVOICES', 2)] } };

const orderTasks: Step[] = writes('reorder_tasks',
  [{ column: 'Planning', taskIds: ['b1'] }], [{ column: 'Planning', taskIds: ['h2'] }], [{ column: 'Triage', taskIds: ['h1'] }], [{ column: 'Triage', taskIds: ['nope'] }], [{ column: 'Planning', taskIds: ['b1', 'h2'] }],
  [{ column: 'Planning', taskIds: ['b1'], board: 'Default' }], [{ column: 'Planning', taskIds: ['b1'], board: 'Bugfix' }], [{ column: 'Planning', taskIds: ['g1'] }], ...unknownBoards.map((named): [Values] => [{ column: 'Planning', taskIds: ['b1'], board: named }]),
);
const changeColumns: Step[] = [
  ...writes('update_column',
    [{ column: 'Triage', color: '#ffffff' }], [{ column: 'Triage', color: '#ffffff', board: 'Bugfix' }], [{ column: 'Planning', color: '#ffffff' }, onBoardOf('b1')], [{ column: 'Planning', color: '#eeeeee', board: 'Default' }], [{ column: 'Triage', color: '#ffffff', board: 'Default' }],
    [{ column: 'Planning', board: 'Bugfix', planExitTargetColumn: 'Executing' }], [{ column: 'Planning', board: 'Bugfix', planExitTargetColumn: 'Triage' }], [{ column: 'Planning', color: '#dddddd' }, PHONE], ...unknownBoards.map((named): [Values, World] => [{ column: 'Planning', color: '#cccccc', board: named }, NOBODY]),
  ),
  ...writes('create_column',
    [{ name: 'Executing' }], [{ name: 'Executing', board: 'Bugfix' }], [{ name: 'TRIAGE', board: 'Bugfix' }], [{ name: 'Triage', board: 'Default', position: 1 }], [{ name: 'First', board: 'Bugfix', position: 1, planExitTargetColumn: 'Merge' }], [{ name: 'First', board: 'Bugfix', position: 1, planExitTargetColumn: 'Triage', autoCommand: 'Go' }], [{ name: 'Nowhere', board: 'Nowhere' }], [{ name: 'Own' }, onBoardOf('b1')], [{ board: 'Nowhere' }, NOBODY],
  ),
  ...writes('delete_column',
    [{ column: 'Executing' }], [{ column: 'Executing', board: 'Bugfix' }], [{ column: 'Planning', board: 'Bugfix' }], [{ column: 'Done', board: 'Bugfix' }], [{ column: 'Testing', board: 'Bugfix' }], [{ column: 'Testing', board: 'Default' }], [{ column: 'Nowhere', board: 'Nowhere' }],
  ),
];
const ROW = { id: 'r9', name: 'Say', type: 'send_message', trigger: 'enter', config: { message: 'Hi' } };
const setRows: Step[] = [
  ...writes('set_automations', [{ column: 'Planning', automations: [ROW] }], [{ column: 'Planning', automations: [ROW], board: 'Bugfix' }], [{ column: 'Planning', automations: [] }, onBoardOf('h1')], [{ column: 'Executing', automations: [], board: 'Bugfix' }], [{ column: 'Planning', automations: [], board: 'Nowhere' }], [{ column: 'Planning' }, NOBODY]),
];
const RAN = { ok: true, runId: 'run-9', automationName: 'Row r2', columnName: 'Planning', status: 'succeeded', detail: null };
const runRows: Step[] = writes('run_automation',
  [{ column: 'Planning', automation: 'Row r2', task: '#5' }, { run: RAN } as unknown as World], [{ column: 'Planning', automation: 'Row r2', task: 'h2' }], [{ column: 'Planning', automation: 'Row r2', task: 'h2', board: 'Bugfix' }], [{ column: 'Planning', automation: 'Row r2', task: 'nope' }], [{ column: 'Planning', automation: 'Row r2' }], [{ column: 'Planning', automation: 'Row r2' }, onBoardOf('b1')], [{ column: 'Triage', automation: 'Row r2', task: 'h2' }], [{ column: 'Planning', automation: 'Row r2', task: 'b1', board: 'Nowhere' }],
  // The row of the second board ends in its own Done, which an agent may not do to a task with work.
  [{ column: 'Planning', automation: 'Row r4', task: 'b1' }, { ...agentOf('x'), work: { b1: RUNS } }], [{ column: 'Planning', automation: 'Row r2', task: 'b1' }],
);
const BIG = { modelOverride: 'big' };
const setProfiles: Step[] = [
  ...writes('create_board_profile',
    [{ name: 'One', columns: { Planning: BIG } }], [{ name: 'One', columns: { Triage: BIG, 'bugfix > planning': BIG, 'Default > Planning': { effortOverride: 'high' } } }], [{ name: 'Two', columns: { Planning: BIG }, board: 'Bugfix' }], [{ name: 'Three', columns: { Executing: BIG }, board: 'Bugfix' }], [{ name: 'Three', columns: { 'Bugfix > Planning': BIG }, board: 'Bugfix' }], [{ name: 'Three', board: 'Nowhere' }], [{ name: 'Three', columns: { Nowhere: BIG } }],
    [{ name: 'Four', columns: { planning: BIG } }, onBoardOf('b1')], [{ name: 'Five', columns: { planning: BIG } }, PHONE],
  ),
  ...writes('update_board_profile',
    [{ profile: 'Heavy', columns: { Planning: { modelOverride: 'large' } } }, NOBODY], [{ profile: 'Heavy', columns: { Planning: { modelOverride: 'large' } }, board: 'Default' }], [{ profile: 'Heavy', columns: { Triage: BIG }, board: 'Bugfix', replaceColumns: true }], [{ profile: 'Heavy', columns: {}, board: 'Nowhere' }], [{ profile: 'Heavy', name: 'Heavier', board: 'Nowhere' }], [{ profile: 'Heavier', columns: { Executing: BIG }, replaceColumns: true }],
  ),
];
/** Two boards have a column that the caller's own has not. */
const THREE_BOARDS: World = { rows: { a: [...BUGFIX, board('ideas', 'Ideas', 2), column('ideas-t', 'ideas', 'To Do', 0, { role: 'todo' }), column('ideas-a', 'ideas', 'Triage', 1), task('h1', 1)] }, ...onBoardOf('h1') };
const promote = (...calls: Array<[Values, World?]>): Step[] => writes('promote_backlog', ...calls.map(([params, changes]): [Values, World?] => [{ itemIds: ['i1'], ...params }, changes]));
const ONE_NAMED: Step[] = [
  ['create_task', { title: 'One', board: 'Default' }], ['create_task', { title: 'None', board: 'Second' }], ['move_task', { taskId: 'h2', column: 'Executing', board: 'default' }], ['move_task', { taskId: 'h2', board: 'default' }], ['move_task', { taskId: 'h2', board: 'Second' }], ['promote_backlog', { itemIds: ['i1'], board: 'Second' }],
];
const STAYS = task('t1', 1, { title: 'Go there', swimlane_id: EXECUTING });
const SEVERAL_THERE: World = { rows: { b: [...INVOICES, column('inv-w', 'inv', 'Work', 1)], a: [LOOSE, STAYS, session('s1', 't1'), task('t2', 2), task('t3', 3)] }, live: ['t1'], work: { t1: RUNS } };
const intoBoards: Step[] = [
  ...[{}, { board: 'Invoices' }, { board: 'inv', column: 'Work' }, { board: 'Default', column: 'Work' }, { board: 'Nowhere' }, { board: 'Bugfix' }].map((params): Step => describe({ taskId: 't1', ...params })), describe({ taskId: 't1', board: 'Invoices', targetFolder: '/b' }), describe({ taskId: 't2' }), describe({ taskId: 't2', board: 'Invoices' }),
  relocate({ taskId: 't2' }), relocate({ taskId: 't2', board: 'Invoices' }), relocate({ taskId: 't3', board: 'default', column: 'Work' }), relocate({ taskId: 't3', board: 'default' }), agreed({ taskId: 't1', board: 'inv', column: 'work' }),
];

export default {
  ...designGuide,
  ...pictures,
  ...workflows,
  'workflows-on-boards': scenarios(planning, otherProjects),
  'tasks-to-project': scenarios([[RELOCATED, relocateSteps], [{ rows: { a: [task('t1', 1, { pr_url: PR })], b: [`UPDATE swimlanes SET name = 'Later' WHERE id = '${B_EXECUTING}'`] } }, [relocate({ taskId: 't1', column: 'later' })]],
    // The other project takes no task.
    [{ rows: { a: [task('t1', 1, { swimlane_id: EXECUTING }), session('s1', 't1')], b: ["CREATE TRIGGER takes_none BEFORE INSERT ON tasks BEGIN SELECT RAISE(ABORT, 'The disk is full.'); END"] } }, [agreed({ taskId: 't1' })]],
  ], sessions),
  'describe-project-move': scenarios([[STARTED, describeSteps]], sessions),
  'boards-read': scenarios([
    [TWO_BOARDS, [...reads(undefined, 'Bugfix', 'default'), ...naming, ['find_task', { title: 'login' }], ['find_task', { displayId: 5 }], ['get_current_task', { taskId: 'b1' }]]],
    // The boards are in the order the user gave them.
    [{ rows: { a: [...BUGFIX, "UPDATE boards SET position = 5 WHERE is_home = 1", "UPDATE boards SET name = 'Main' WHERE is_home = 1", task('h1', 1), task('b1', 2, { swimlane_id: 'bug-p' })] } }, [['list_columns'], ['list_tasks', {}], ['board_summary'], ['list_tasks', { board: 'Default' }]]],
    // A profile is written back with the names it was listed with.
    [TWO_BOARDS, [['update_board_profile', { profile: 'Heavy', columns: { 'Default > Planning': { modelOverride: 'large' } } }], ['update_board_profile', { profile: 'Heavy', columns: { ' default > executing ': { effortOverride: 'high' } } }], ['list_board_profiles']]],
    [ONE_BOARD, [...reads(undefined), ...naming, ['list_tasks', { board: 'default' }], ['find_task', { title: 'login' }], ['get_current_task', { taskId: 'h2' }]]],
  ], otherProjects),
  'boards-tasks': scenarios([
    [TWO_BOARDS, makeTasks], [TWO_BOARDS, moveTasks], [INBOX, writes('move_task', [{ taskId: 'h1', board: 'Bugfix' }], [{ taskId: 'b4', board: 'Default' }], [{ taskId: 'h3', board: 'Bugfix' }])],
    [CAME_OVER, writes('move_task', [{ taskId: 'w1', column: 'next' }], [{ taskId: 'w1', column: 'next' }, agentOf('w1', { callerSessionId: 's2' })])],
    [TWICE, writes('move_task', [{ taskId: 'h1', board: 'Invoices' }])], [TWO_BOARDS, orderTasks], [ONE_BOARD, ONE_NAMED],
    [TWO_BOARDS, promote([{}], [{ board: 'Bugfix', column: 'Executing' }], [{ board: 'Bugfix', column: 'Done' }], [{ board: 'Nowhere' }], [{ board: 'Bugfix', column: 'Triage' }])], [TWO_BOARDS, promote([{}, onBoardOf('b1')])], [TWO_BOARDS, promote([{ column: 'Planning' }, PHONE])],
  ], otherProjects),
  'boards-columns': scenarios([
    [TWO_BOARDS, changeColumns], [TWO_BOARDS, setRows],
    [{ ...TWO_BOARDS, rows: { ...TWO_BOARDS.rows, a: [...TWO_BOARDS.rows?.a ?? [], automation('r4', 'bug-p', { position: 2, config_json: '{"targetColumn":"Done"}' })] } }, runRows],
    [TWO_BOARDS, setProfiles], [THREE_BOARDS, writes('create_board_profile', [{ name: 'One', columns: { Triage: BIG } }], [{ name: 'One', columns: { Triage: BIG } }, onBoardOf('nope')])],
  ], otherProjects),
  'boards-to-project': scenarios([[SEVERAL_THERE, intoBoards]], sessions),
};
