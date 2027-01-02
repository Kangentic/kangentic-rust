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

/** A project with several boards comes with a change of its own. Until the port has it, the key of a question does not name the board. */
const withoutBoard = (key: string): string => {
  const lines = key.split('\n');
  if (lines.length < 4) throw new Error(`no board in ${key}`);
  return lines.filter((_, index) => index !== 2).join('\n');
};
commandHandlers.describe_project_move = async (params, context) => {
  const { world, note } = noted;
  const named = (projectName: string, folder: unknown) => ({ projectName, ...(folder ? { folderIfNameShared: String(folder) } : {}) });
  const described = await describeProjectMove(
    params as unknown as Parameters<typeof describeProjectMove>[0],
    { context, ...named('Shop', params.sourceFolder) }, { context: contextOf(world, note, [sessions], 'b'), ...named('Mobile', params.targetFolder) },
    world.caller?.callerTaskId ?? null,
  );
  const answer = 'deed' in described && described.deed ? { deed: { ...described.deed, key: withoutBoard(described.deed.key) } } : described;
  return answer as never;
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
};
