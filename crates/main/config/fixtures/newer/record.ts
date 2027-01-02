// Records what 0.77.0 changed in kangentic.json: format 7 with a project's boards, in the two files and in the database.
import { applyBoardConfigToDb } from '../../../../../src/main/config/board-config/apply-config';
import { fileFormatVersionFor } from '../../../../../src/main/config/board-config/config-helpers';
import { importBoardColumns } from '../../../../../src/main/config/board-config/import-columns';
import { setBoardPriorityLevelLookup } from '../../../../../src/main/config/board-config/priority-levels';
import { pruneDeletedColumnsFromProfiles } from '../../../../../src/main/config/board-config/prune-profile-references';
import { PATHS } from '../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../src/main/db/database';
import type { BoardConfig } from '../../../../../src/shared/types';
import { type Step as DatabaseStep, TABLES, changes, laterLists as laterDatabaseLists, run as runDatabase, snapshot } from '../record/board-database';
import boardFiles, { later } from '../record/board-files';
import { type Step, laterLists as laterManagerLists, run as runManager } from '../record/board-manager';
import { LANES, type Step as PausedStep, paused, run as runPaused, task as pausedTask } from '../record/paused-tasks';

type Json = unknown;
type Row = Record<string, Json>;

TABLES.push('boards');

const NOW = '2026-12-23T09:08:07.654Z';
const text = (value: Json) => `${JSON.stringify(value, null, 2)}\n`;

// Both boards have columns of the same names, so a look by name alone finds the wrong one.
const toDo = { id: 'todo', name: 'To Do', role: 'todo' };
const done = { id: 'done', name: 'Done', role: 'done' };
const build = { id: 'build', name: 'Build', color: '#ff0000' };
const review = { id: 'review', name: 'Review', color: '#00ff00' };
const homeColumns = [toDo, build, review, done];
const bugsColumns = [{ id: 'bugs-todo', name: 'To Do', role: 'todo' }, { id: 'bugs-build', name: 'Build' }, { id: 'bugs-review', name: 'Review' }, { id: 'bugs-done', name: 'Done', role: 'done' }];
const home = { id: 'home', name: 'Default' };
const bugs = { id: 'bugs', name: 'Bugfix', columns: bugsColumns };
const own = [{ name: 'To Do', role: 'todo' }, { name: 'Mine' }, { name: 'Done', role: 'done' }];
const say = (message: string, rest: Row = {}) => ({ name: 'Say', type: 'send_message', message, ...rest });
const move = (targetColumn: string) => ({ name: 'Move', type: 'move_to_column', targetColumn });

const file = (rest: Row = {}) => ({ version: 7, board: home, columns: homeColumns, boards: [bugs], ...rest });
const older = (columns: Json[] = homeColumns, rest: Row = {}) => ({ version: 1, columns, ...rest });
const withColumn = (columns: Json[], id: string, changed: Row) => columns.map((column) => ((column as Row).id === id ? { ...(column as Row), ...changed } : column));
const without = (columns: Json[], id: string) => columns.filter((column) => (column as Row).id !== id);

const task = (id: string, column: string) =>
  `INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) VALUES ('${id}', '${id}', '${column}', 0, 't', 't')`;
const describe = (id: string, value: string) => `UPDATE swimlanes SET description = '${value}' WHERE id = '${id}'`;
const marked = (id: string) => `UPDATE boards SET needs_write = 1 WHERE id = '${id}'`;
/** The delete of the home board, which the other one takes the place of. */
const noHome = ["DELETE FROM swimlanes WHERE board_id = 'home'", "DELETE FROM boards WHERE id = 'home'", "UPDATE boards SET is_home = 1, position = 0 WHERE id = 'bugs'"];

// ---- The tables ----

const two: DatabaseStep = ['apply', file()];
const split = (team: Json, local: Json = null): DatabaseStep => ['split', team, local];

const databaseLists: DatabaseStep[][] = [
  // What the apply of one board does otherwise than before: a row is found by its id, a new first message whose Condition
  // cannot be read is off, and format 7 is read.
  ...laterDatabaseLists,
  // A newer format.
  [['apply', file({ version: 8 })], split(file({ version: 8 }))],

  // Made, written and applied again, with every field that names another column.
  [
    ['apply', file({
      columns: withColumn(homeColumns, 'build', { planExitTarget: 'Review', automations: { onEnter: [say('/home')], onTurnEnd: [move('Review')] } }),
      boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { planExitTarget: 'Review', automations: { onEnter: [say('/bugs')], onTurnEnd: [move('Review')] } }) }],
    })],
    split(null), split(file()), split(older()),
    ['apply', file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { planExitTarget: 'Gone', automations: {} }) }] })],
    split(file()),
  ],
  // The places of the boards.
  ...[1, 5, 1.9, -1, '1', 'x', true, null, [1]].map((position): DatabaseStep[] => [['apply', file({ board: { ...home, position }, boards: [bugs, { ...bugs, id: 'more', name: 'More', columns: own }] })], split(file())]),
  // Ids and names that are missing, empty or in spaces.
  [['apply', file({ board: { name: '  Main ' }, boards: [{ name: ' Ideas ', columns: own }] })], ['apply', file({ board: { name: 'Main' }, boards: [{ name: 'IDEAS', columns: own }] })], split(file({ board: { name: 'Main' }, boards: [{ name: 'IDEAS', columns: [{ name: 'Mine', later: 1 }] }] }))],
  [['apply', file({ board: null, boards: null })], ['apply', file({ board: { id: null, name: null } })], ['apply', file({ board: { id: '', name: ' ' } })]],
  [['apply', file({ board: undefined })], split(file({ board: undefined }))],
  // A board of the file that another id has here.
  [two, ['apply', file({ boards: [{ ...bugs, id: 'their-bugs' }] })], ['apply', file({ boards: [{ ...bugs, id: 'their-bugs', name: 'Renamed' }] })]],
  // The boards change places.
  [two, ['apply', file({ board: { id: 'bugs', name: 'Bugfix', position: 1 }, columns: bugsColumns, boards: [{ ...home, columns: homeColumns }] })], split(file())],
  // A board that lists the home board of this project among the others.
  [['apply', older()], ['apply', file({ board: { name: 'Main' }, columns: own, boards: [{ id: 'old', name: 'Older', columns: homeColumns }] })]],

  // A file without the list.
  [two, ['apply', older()], split(older()), ['sql', describe('bugs-build', 'edited')], split(older()), ['sql', marked('bugs')], split(older()), ['apply', older()], split(older())],
  [two, ['apply', older(bugsColumns)], split(older(bugsColumns))],
  [two, ['apply', older(own)], ['apply', older([...own, { id: 'nobody', name: 'Nobody' }])]],
  [two, ['sql', ...noHome], ['apply', older()], split(older()), ['apply', older(homeColumns, { board: { name: 'bugfix' } })]],
  [two, ['sql', ...noHome], ['apply', file({ board: { name: 'Another' }, columns: [...own, { id: 'nobody', name: 'Nobody' }], boards: [] })]],

  // A board that somebody deleted: with nothing in it, with a task, and with a change that never reached a file.
  [two, ['apply', file({ boards: [] })], split(file({ boards: [] })), two],
  [two, ['sql', task('t', 'bugs-build')], ['apply', file({ boards: [] })], split(file({ boards: [] })), two],
  [two, ['sql', marked('bugs')], ['apply', file({ boards: [] })], split(file({ boards: [] })), ['apply', file()]],
  // And one without any id, which removes nothing.
  [two, ['apply', file({ boards: [{ name: 'Bugfix', columns: own }] })]],
  [two, ['apply', file({ boards: [{ ...bugs, columns: [...own, { id: 'bugs-build', name: 'Build' }] }] })]],

  // A column on another board, and a new one that takes its name there.
  [
    ['apply', file({ columns: withColumn(homeColumns, 'build', { automations: { onEnter: [say('/old')] } }) })], ['sql', task('t', 'build')],
    ['apply', file({
      columns: [toDo, { id: 'new-build', name: 'Build', automations: { onEnter: [say('/new')] } }, review, done],
      boards: [{ ...bugs, columns: [...bugsColumns.slice(0, 3), { ...build, name: 'Triage', automations: { onEnter: [say('/triage')] } }, bugsColumns[3]] }],
    })],
  ],
  // No To Do and no Done, while the other board comes first.
  [two, ['sql', "UPDATE boards SET position = 1 - position", "UPDATE swimlanes SET position = position + 10 WHERE board_id = 'home'"], ['apply', file({ columns: [build], boards: [{ ...bugs, columns: [{ id: 'bugs-build', name: 'Build' }] }] })]],
  // What an older build removed.
  [['apply', file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { planExitTarget: 'Review', automations: { onEnter: [say('/fix')] } }) }] })], ['sql', task('t', 'bugs-build'), "DELETE FROM column_automations", "DELETE FROM swimlanes WHERE board_id = 'bugs' AND id <> 'bugs-build'", "UPDATE swimlanes SET is_ghost = 1, plan_exit_target_id = NULL WHERE id = 'bugs-build'"], split(file()), ['apply', file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { planExitTarget: 'Review', automations: { onEnter: [say('/fix')] } }) }] })]],

  // Automations: only one board says something of them.
  [
    ['apply', file({ columns: withColumn(homeColumns, 'build', { automations: { onEnter: [say('/a')] } }), boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { automations: { onEnter: [say('/b')] } }) }] })],
    ['apply', file({ columns: withColumn(homeColumns, 'build', { automations: { onEnter: [say('/a')] } }) })],
    ['apply', file(), { 'bugs-build': ['automations'] }],
  ],
  // Transitions of version 1 beside a list of boards, which no app wrote.
  [['apply', { ...file(), version: 1, actions: [{ name: 'X', type: 'webhook', config: {} }], transitions: [{ from: 'To Do', to: 'Build', actions: ['X'] }] }]],

  // The local file put over the team's: a column that only this computer has stays on its board.
  ...([
    [older(), older([toDo, { ...build, name: 'My build' }, review, done])],
    [older(), older([toDo, build, review, { id: 'mine', name: 'Mine' }, done])],
    [older(), older([toDo, build, review, { id: 'bugs-review', name: 'My review' }, done])],
    [file(), file({ columns: [toDo, build, review, { id: 'bugs-own', name: 'My own' }, done] })],
    [file({ boards: [] }), file({ boards: [], columns: [toDo, build, review, { id: 'bugs-own', name: 'My own' }, done] })],
    [file({ board: { id: 'bugs', name: 'Bugfix' }, columns: bugsColumns, boards: [{ name: 'default', columns: homeColumns.slice(0, 3) }] }), file({ board: { id: 'bugs', name: 'Bugfix' }, columns: [...bugsColumns, { id: 'home-own', name: 'My own' }], boards: [{ name: 'default', columns: homeColumns.slice(0, 3) }] })],
    [older(own), older([...own, { id: 'nobody', name: 'Nobody' }])],
    [{ version: 1, columns: [] }, older()],
    [file({ board: { id: 'new', name: 'New' }, columns: [...own, { id: 'new-one', name: 'New' }], boards: [bugs] }), file({ board: { id: 'new', name: 'New' }, columns: [...own, { id: 'new-one', name: 'New' }, { id: 'bugs-own', name: 'My own' }, { id: 'home-own', name: 'My own' }], boards: [bugs] })],
  ] as [Json, Json][]).map(([team, merged]): DatabaseStep[] => [
    two, ['sql', "INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('bugs-own', 'bugs', 'My own', 2, '#111111', 't'), ('home-own', 'home', 'My own', 2, '#111111', 't')"],
    ['apply', merged, {}, team],
  ]),

  // What the local file keeps of two boards.
  ...([
    [{ columns: [{ id: 'build', description: 'mine' }] }],
    [{ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', description: 'mine' }] }] }, describe('bugs-build', 'edited')],
    [{ columns: [], boards: [{ id: 'bugs', later: 1, columns: [null, 'text', { id: 'bugs-build', description: 'mine' }, { id: 'gone', name: 'Gone' }] }, 'text', { id: 'gone', columns: [{ id: 'x' }] }] }, describe('bugs-build', 'edited')],
    // Entries that stand where the board was before.
    [{ columns: [{ id: 'bugs-build', description: 'mine' }, { id: 'build', description: 'mine' }] }, describe('bugs-build', 'edited'), describe('build', 'edited')],
    [{ boards: [{ id: 'home', columns: [{ id: 'build', description: 'mine' }] }, { id: 'bugs', columns: [] }] }, describe('build', 'edited')],
    // Columns that only this file has, on each board.
    [{ columns: [{ name: 'Mine' }], boards: [{ id: 'bugs', columns: [{ name: 'Mine' }] }] }, "INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('m1', 'home', 'Mine', 9, '#3b82f6', 't'), ('m2', 'bugs', 'Mine', 9, '#666666', 't')"],
    // An entry for a column that no board's section has one for.
    [{ columns: [{ id: 'todo' }], boards: [{ id: 'gone' }, { columns: [{ id: null }] }] }, "INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('m2', 'bugs', 'Mine', 9, '#666666', 't')", describe('bugs-review', 'edited')],
    [{ boards: [] }, describe('bugs-build', 'edited')],
    [{ columns: 'text', boards: 'text' }, describe('bugs-build', 'edited')],
  ] as [Json, ...string[]][]).map(([local, ...statements]): DatabaseStep[] => [two, ['sql', ...(statements.length > 0 ? statements : ['SELECT 1'])], split(file(), local), split(older(), local), split(null, local)]),
  // Rows that this build does not know stay with the column of their own board.
  [two, split(file({ columns: withColumn(homeColumns, 'build', { automations: { onEnter: [{ name: 'Later', type: 'home' }] } }), boards: [{ ...bugs, later: 1, columns: [{ name: 'Build', automations: { onEnter: [{ name: 'Later', type: 'bugs' }] } }] }] }))],
  [two, split({ version: 7, later: 1, boards: [], board: { id: 'x' }, columns: 'text', shortcuts: [], serve: { command: 'a', url: 'b' } })],
  // The priorities and the order of the columns of two boards.
  [['levels', 'Low', 'High'], ['apply', file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { automations: { onEnter: [say('/x', { filter: { priorities: ['High'] } })] } }) }] })], ['sql', "UPDATE swimlanes SET position = 9 WHERE id = 'bugs-todo'"], split(file())],
  // A section without an id has the name of a board that a later one names by its id.
  [two, ['apply', file({ boards: [{ name: 'Bugfix', columns: own }, { ...bugs, name: 'Other' }] })]],
  // Ids that are numbers name no column here, and still say that the board's section lists its columns.
  [two, ['apply', file({ boards: [{ ...bugs, columns: [{ id: 1, name: 'To Do', role: 'todo' }, { id: 2, name: 'Done', role: 'done' }] }] })]],
];

// ---- Which board the top level is ----

/** A project with a home board, a second one, and a file. Answers what the apply said, the boards and the board of each column. */
function resolve(hasSecond: boolean, config: Json): Json {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb('p');
  const db = getProjectDb('p');
  db.exec('DELETE FROM swimlanes');
  const lane = (id: string, board: string, name: string, position: number, role: string | null) => db.prepare('INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)').run(id, board, name, position, role, '#111111', 't');
  db.exec(`UPDATE boards SET id = 'home'${hasSecond ? ", name = 'Default'" : ''}`);
  [['todo', 'To Do', 'todo'], ['a', 'A', null], ['done', 'Done', 'done']].forEach(([id, name, role], index) => lane(id as string, 'home', name as string, index, role));
  if (hasSecond) {
    db.exec("INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't')");
    [['b-todo', 'To Do', 'todo'], ['b', 'B', null], ['b-done', 'Done', 'done']].forEach(([id, name, role], index) => lane(id as string, 'bugs', name as string, index, role));
  }
  const { applied, warnings } = applyBoardConfigToDb('p', structuredClone(config) as BoardConfig);
  const boards = db.prepare('SELECT id, name, position, is_home FROM boards ORDER BY position, id').raw().all();
  const lanes = db.prepare('SELECT id, board_id, name, is_ghost FROM swimlanes ORDER BY rowid').raw().all();
  closeProjectDb('p');
  return [applied, warnings, boards, lanes];
}

const topColumns: Json[][] = [
  [{ id: 'a', name: 'A' }], [{ id: 'b', name: 'B' }], [{ id: 'b', name: 'B' }, { id: 'a', name: 'A' }], [{ id: 'x', name: 'X' }], [{ name: 'X' }],
];
const resolutions = [undefined, 'home', 'bugs', 'new'].flatMap((id) => [undefined, 'default', ' Bugfix ', 'Other'].flatMap((name) => topColumns.flatMap((columns) => {
  const board = id === undefined && name === undefined ? {} : { board: { id, name } };
  const other = (values: Row) => ({ columns: [{ id: 'y', name: 'Y' }], ...values });
  const listed = [undefined, [], [other({ id: 'bugs', name: 'Bugfix' })], [other({ id: 'home', name: 'Older' })]];
  return listed.map((boards) => ({ version: 7, ...board, columns, ...(boards ? { boards } : {}) }));
})));

/** Columns of both boards, of which the second has more. The first one in the file is of the first board. */
const mostOfTheSecond = { version: 7, columns: [{ id: 'a', name: 'A' }, { id: 'b-todo', name: 'To Do' }, { id: 'b', name: 'B' }] };

// ---- The columns of a new board ----

/** Fills an empty board. Answers what could not go along, and the rows. */
function importColumns(levels: string[], columns: Json): Json {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb('p');
  setBoardPriorityLevelLookup(() => levels.map((label) => ({ label })));
  const db = getProjectDb('p');
  db.exec("INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('copy', 'Copy', 1, 0, 't')");
  const before = snapshot(db);
  const notes = importBoardColumns('p', 'copy', structuredClone(columns) as never);
  const rows = changes(before, snapshot(db));
  setBoardPriorityLevelLookup(null);
  closeProjectDb('p');
  return [notes, rows];
}

const everything = {
  id: 'build', name: 'Build', description: 'Builds things', color: '#ff0000', icon: 'hammer', archived: true, permissionMode: 'plan', autoSpawn: false,
  agentOverride: 'codex', modelOverride: 'opus', effortOverride: 'high', handoffContext: true, sessionTarget: 'isolated', sessionSpawnStrategy: 'always_spawn_new',
  planApproval: 'automatic', maxAgents: 2, planExitTarget: 'Review',
  automations: { firstMessage: { enabled: false, message: 'Hello', filter: { priorities: ['High'] } }, onEnter: [say('/go')], onTurnEnd: [move('Review')] },
};
const unread = { filter: { priorities: ['Bogus'] } };
const imports: [string[], Json][] = [
  [['Low', 'High'], [toDo, everything, review, { ...done, description: 'The end' }]],
  // The priorities of another project: of the message, of a row, and of both. The notes on messages come first.
  [['Low'], [toDo, { ...build, automations: { firstMessage: { message: 'Hi', ...unread } } }, { ...review, automations: { firstMessage: { message: 'Hi' }, onEnter: [say('/go', unread), say('/more')] } }, { id: 'both', name: 'Both', automations: { firstMessage: unread, onEnter: [say('/go', unread)] } }, done]],
  // A row that this build does not know.
  [[], [toDo, { ...build, automations: { onEnter: [{ name: 'Later', type: 'from_later' }, say('/go')] } }, { ...review, automations: {} }, done]],
  // The first of two columns with one name, one that is not there, and none.
  [[], [toDo, { ...build, planExitTarget: 'Twice' }, { id: 'one', name: 'Twice', planExitTarget: 'Gone' }, { id: 'two', name: 'Twice', planExitTarget: '' }, { ...done, planExitTarget: 'Build' }]],
  [[], []],
  // A role that is none, and names that are empty.
  [[], [toDo, { ...build, role: null, permissionMode: 'plan', automations: { firstMessage: { message: 'Hi' } } }, { name: '' }, { ...review, planExitTarget: '' }, done]],
];

// ---- The two files ----

const columns = (prefix: string) => [{ id: `${prefix}-todo`, name: 'To Do', role: 'todo' }, { id: `${prefix}-done`, name: 'Done', role: 'done' }];
const checked = (boards: Json, board: Json = home) => ({ version: 7, board, columns: columns('home'), boards });
const second = (values: Row) => ({ id: 'b', name: 'Bugfix', columns: columns('b'), ...values });
const refusals: Json[] = [
  checked([second({})]), checked([]), checked(null), checked({}), checked('text'), checked(0), checked(['Bugfix']), checked([null]), checked([[]]),
  checked([], 'text'), checked([], []), checked([], null), checked([], 0), checked([], { id: 5 }), checked([], { name: 5 }), checked(null, { name: 5 }), checked({}, { id: 5 }),
  checked([second({ name: undefined })]), checked([second({ name: ' ' })]), checked([second({ name: null })]), checked([second({ name: 5 })]), checked([second({ id: 5 })]), checked([second({ id: null })]), checked([second({ id: undefined })]),
  checked([second({ columns: undefined })]), checked([second({ columns: [] })]), checked([second({ columns: 'text' })]), checked([second({ columns: [null] })]), checked([second({ columns: [{ name: 5 }] })]),
  checked([second({ name: ' default' })]), checked([second({ name: 'Default' })], { id: 'home' }), checked([second({ name: 'Default' })], undefined), checked([second({}), second({ id: 'c', name: 'BUGFIX\u00a0', columns: columns('c') })]),
  checked([second({ id: 'home' })]), checked([second({ id: '' }), second({ id: '', name: 'Empty', columns: columns('c') })]),
  checked([second({ columns: columns('home') })]), checked([second({ columns: [...columns('b'), { id: '', name: 'X' }] }), second({ id: 'c', name: 'C', columns: [{ id: '', name: 'X' }, { id: 5, name: 'Y' }] })]), checked([second({ columns: [{ id: 'same', name: 'A' }, { id: 'same', name: 'B' }] })]),
  checked([second({ columns: [...columns('b'), { id: 'x', name: 'Done' }] })]), checked([second({ columns: [{ name: 'done' }, { name: 'Done' }] })]),
  { ...checked([second({ name: '' })]), columns: [] }, { ...checked([second({ name: '' })]), actions: 'text' }, { ...checked([second({})]), actions: 'text' }, { ...checked([second({ columns: [{ name: 'A' }, { name: 'A' }] })]), actions: [{ name: 'X' }, { name: 'X' }] },
];

const mine = { id: 'bugs-build', name: 'My build', description: 'mine' };
const merges: [Json, Json][] = [
  [file(), { boards: [{ id: 'bugs', columns: [mine, { name: 'Only here' }] }] }],
  [file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-review', { planExitTarget: 'Build' }) }], columns: withColumn(homeColumns, 'review', { planExitTarget: 'Build' }) }), { boards: [{ id: 'bugs', columns: [mine] }] }],
  // Entries that stand where the board was before, and ones of a board that the file does not have.
  [file(), { columns: [mine, { id: 'build', color: 'x' }, { id: 'nobody', name: 'Nobody' }] }],
  [file(), { boards: [{ id: 'home', columns: [{ id: 'build', color: 'x' }] }, { id: 'gone', columns: [{ id: 'build', color: 'y' }] }] }],
  [file({ board: undefined }), { boards: [{ columns: [{ id: 'build', color: 'x' }] }, { id: null, columns: [{ id: 'build', color: 'y' }] }] }],
  [file({ board: { id: null } }), { boards: [{ columns: [{ id: 'build', color: 'x' }] }, { id: null, columns: [{ id: 'build', color: 'y' }] }] }],
  [file({ boards: [{ columns: bugsColumns, later: 1, name: 'Bugfix', id: 'bugs' }, { name: 'None', id: 'none' }, 'text', { id: 'broken', columns: [null] }] }), { boards: [{ id: 'bugs', columns: [mine] }, { id: 'none', columns: [{ name: 'X' }] }, { id: 'broken', columns: [{ name: 'X' }] }, null] }],
  [file({ boards: 'text' }), { boards: [{ id: 'bugs', columns: [mine] }] }],
  [file(), { boards: 'text' }], [file(), { boards: [{ id: 'bugs', columns: 'text' }] }], [file(), { board: { id: 'mine' }, boards: [] }],
  [older(), { columns: [{ id: 'build', color: 'x' }], boards: [{ id: 'bugs', columns: [mine] }] }],
  [file({ boards: [{ ...bugs, columns: [{ id: null, name: 'Null' }, ...bugsColumns] }] }), { columns: [{ id: null, color: 'x' }] }],
];

// ---- The manager ----

const open: Step[] = [['call', 'applyConfig'], ['call', 'writeBackForProject']];
const save: Step = ['call', 'writeBackForProject'];
const team = (value: Json): Step => ['file', 'team', text(value)];
const local = (value: Json): Step => ['file', 'local', text(value)];
const start: Step[] = [team(file()), ...open];
const both = (...steps: Step[]): Step[][] => [steps, [['attach'], ...steps]];

const copied = { id: 'copy', name: 'Copy' };
const copiedRows = [
  `INSERT INTO boards (id, name, position, is_home, created_at, needs_write, unwritten_team_columns) VALUES ('copy', 'Copy', 2, 0, 't', 1, '${JSON.stringify([{ id: 'copy-todo', name: 'To Do', role: 'todo' }, { id: 'copy-build', name: 'Build', description: 'the team says' }])}')`,
  "INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at, description) VALUES ('copy-todo', 'copy', 'To Do', 0, 'todo', '#6b7280', 't', NULL), ('copy-build', 'copy', 'Build', 1, NULL, '#3b82f6', 't', 'mine')",
];

// ---- A copy of a board ----

const homeBoard = { id: 'home', name: 'Default', position: 0, is_home: true, created_at: 't' };
const bugsBoard = { id: 'bugs', name: 'Bugfix', position: 1, is_home: false, created_at: 't' };
const copyBoard = { id: 'copy', name: 'Copy', position: 2, is_home: false, created_at: 't' };
/** The board with its columns as the app just made them, each with the value that it has here. */
const makeCopy: Step = ['sql',
  "INSERT INTO boards (id, name, position, is_home, created_at, needs_write) VALUES ('copy', 'Copy', 2, 0, 't', 1)",
  "INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at, description) VALUES ('copy-todo', 'copy', 'To Do', 0, 'todo', '#6b7280', 't', NULL), ('copy-build', 'copy', 'Build', 1, NULL, '#3b82f6', 't', 'mine'), ('copy-review', 'copy', 'Review', 2, NULL, '#3b82f6', 't', NULL), ('copy-done', 'copy', 'Done', 3, 'done', '#10b981', 't', NULL)"];
const copyOf = (columns: Json[]) => ({
  boardId: 'copy',
  columns: (columns as Row[]).map(({ id, name }) => ({ sourceId: id, sourceName: name, id: `copy-${String(name).toLowerCase().replace(' ', '')}` })),
});
const copyBugs: Step = ['call', 'copyLocalColumns', bugsBoard, copyOf(bugsColumns)];
const copyHome: Step = ['call', 'copyLocalColumns', homeBoard, copyOf(homeColumns)];
const askTeam = (...boards: Json[]): Step[] => boards.map((board): Step => ['call', 'teamColumnsOfBoard', board]);
const copyable: Step = ['call', 'assertLocalColumnsCopyable'];
const readable: Step = ['call', 'assertTeamFileReadable'];
const ofBugs = (...columns: Json[]) => local({ boards: [{ id: 'bugs', columns }] });
const teamSays = team(file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { description: 'the team says', automations: { onEnter: [say('/team')] } }) }] }));
const mineOnBugs = { id: 'bugs-build', description: 'mine', maxAgents: 3 };

const copies: Step[][] = [
  // What the team has of each board, and a copy whose settings stay on this computer.
  ...both(
    teamSays, ...open, local({ columns: [{ id: 'build', description: 'mine' }, { id: 'mine', name: 'Mine' }], boards: [{ id: 'bugs', later: 1, columns: [{ later: 1, ...mineOnBugs }, null, { name: 'Only here' }, { id: 'gone', name: 'Gone' }] }] }), ...open,
    copyable, readable, ...askTeam(homeBoard, bugsBoard), makeCopy, copyBugs, ['wait', 1100], ...askTeam(copyBoard), save, save, ...askTeam(copyBoard), ...open,
  ),
  // Of the home board, whose entries are at the top: one that no write has given an id is found by its name, and so is one whose id is nothing.
  ...both(
    team(file()), local({ columns: [{ description: 'mine', id: 'build' }, { name: 'Mine', color: '#123456' }, { id: '', name: 'Mine too', color: '#654321' }, { id: 5, color: '#654321' }], boards: 'text' }), ['call', 'applyConfig'], makeCopy,
    ['call', 'copyLocalColumns', homeBoard, { ...copyOf(homeColumns), columns: [...copyOf(homeColumns).columns, { sourceId: 'x', sourceName: 'Mine', id: 'copy-mine' }, { sourceId: 'y', sourceName: 'Mine too', id: 'copy-too' }] }], save,
  ),
  // Two entries of one column, and entries that stand where the board was before.
  [...start, local({ columns: [{ id: 'bugs-build', description: 'old place' }], boards: [{ id: 'bugs', columns: [mineOnBugs, { id: 'bugs-build', color: '#123456' }] }] }), ...open, makeCopy, copyBugs, save],
  // Nothing of this board is this computer's own, so nothing is kept for the copy.
  ...both(...start, makeCopy, copyBugs),
  ...both(team(file()), local({ columns: [{ id: 'build', description: 'mine' }], boards: [{ id: 'bugs', columns: [{ id: 'gone' }] }] }), ...open, makeCopy, copyBugs),
  // An edit that the board has not. No watcher told of it.
  ...both(...start, ofBugs(mineOnBugs), ...open, makeCopy, ofBugs({ ...mineOnBugs, maxAgents: 4 }), copyable, copyBugs, ...askTeam(bugsBoard), ...open, copyable, copyBugs),
  ...both(...start, makeCopy, ofBugs(mineOnBugs), copyBugs, local({ stopScript: 'mine' }), copyable),
  // Files that cannot be read, and a team's file of a newer build.
  ...both(...start, ofBugs(mineOnBugs), ...open, makeCopy, ['file', 'local', '{'], copyable, copyBugs, ...askTeam(bugsBoard), ofBugs(mineOnBugs), ['file', 'team', '{'], readable, copyable, copyBugs, ...askTeam(bugsBoard)),
  [...start, ofBugs(mineOnBugs), ...open, team(file({ version: 8 })), readable, ...askTeam(bugsBoard), ['file', 'team', null], readable, ...askTeam(homeBoard, bugsBoard)],
  ...both(...start, ofBugs(mineOnBugs), ...open, team(file({ columns: withColumn(homeColumns, 'build', { description: 'new' }) })), ...askTeam(homeBoard)),
  // A disk that takes no more leaves nothing of it.
  ...both(...start, ofBugs(mineOnBugs), ...open, makeCopy, ['full', true], copyBugs, ['full', false], ['wait', 1100], copyBugs, save),
  // A column of the team's that did not go along.
  ...both(...start, ofBugs(mineOnBugs), ...open, makeCopy, ['call', 'copyLocalColumns', bugsBoard, copyOf(bugsColumns.slice(0, 2))]),
  // A throwaway window has no settings of its own.
  [['ephemeral'], ...start, ofBugs(mineOnBugs), copyable, ...askTeam(bugsBoard), makeCopy, copyBugs, ['call', 'removeLocalColumns', ['bugs-build']]],

  // Several columns that are gone, in one write.
  ...both(...start, local({ columns: [{ id: 'build', maxAgents: 2 }, { id: 'review', maxAgents: 2 }], boards: [{ id: 'bugs', columns: [mineOnBugs, { id: 'bugs-review', color: '#123456' }] }, { id: 'none' }] }), ...open, ['call', 'removeLocalColumns', ['review', 'bugs-build', 'bugs-review', 'gone']], ['call', 'removeLocalColumns', []], ['call', 'removeLocalColumns', ['gone']]),
  // One that waits for the file still has them all.
  [...start, local({ columns: [{ id: 'build', maxAgents: 2 }, { id: 'review', maxAgents: 2 }] }), ['busy', 'local', 'EBUSY'], ['call', 'removeLocalColumns', ['build', 'review']], ['busy', 'local', null], ['wait', 500]],
];

// ---- A board that the team's file lists no more ----

const mineOnHome = { id: 'build', name: 'My build', description: 'Mine' };
const bugsAtTop = (boards: Json[]) => team(file({ board: { id: 'bugs', name: 'Bugfix' }, columns: bugsColumns, boards }));
const dropped: Step[][] = [
  // Its settings stay off the board that takes its place, and come back with it.
  ...both(...start, local({ columns: [mineOnHome] }), ...open, bugsAtTop([]), ...open, ...open, team(file()), ...open),
  // A column of it that has tasks left, entries of others and values that are none, and a place that it has already.
  ...both(...start, ['sql', task('t', 'build')], local({ boards: ['text', { id: 'home', later: 1, columns: [null, { id: 'review', color: '#123456' }] }, { id: 'home' }], columns: [mineOnHome, 5, { name: 'No id' }, { id: 'done', color: '#123456' }, { id: 'nobody', name: 'Nobody' }] }), ...open, bugsAtTop([]), ['call', 'applyConfig']),
  // Two boards at once, and none with settings.
  [team(file({ boards: [bugs, { id: 'more', name: 'More', columns: own.map((column, index) => ({ id: `more-${index}`, ...column })) }] })), ...open, local({ columns: [{ id: 'more-1', color: '#123456' }, mineOnHome, { id: 'bugs-build', color: '#123456' }] }), ...open, team(file({ board: { id: 'more', name: 'More' }, columns: own.map((column, index) => ({ id: `more-${index}`, ...column })), boards: [] })), ['call', 'applyConfig']],
  [...start, local({ columns: 'text' }), ...open, bugsAtTop([]), ['call', 'applyConfig']],
  [...start, bugsAtTop([]), ['call', 'applyConfig']],
  // Of two boards that go, only one has settings here. A disk that is full stops no apply, and a throwaway window writes nothing.
  [team(file({ boards: [bugs, { id: 'more', name: 'More', columns: own.map((column, index) => ({ id: `more-${index}`, ...column })) }] })), local({ columns: [{ id: 'more-1', color: '#123456' }] }), ...open, bugsAtTop([]), ['call', 'applyConfig']],
  ...both(...start, local({ columns: [mineOnHome] }), ...open, bugsAtTop([]), ['full', true], ['call', 'applyConfig'], ['full', false], ['wait', 1100], save),
  [['ephemeral'], ...start, local({ columns: [mineOnHome] }), ['call', 'applyConfig'], bugsAtTop([]), ['call', 'applyConfig']],
  // A change of the team's file is still heard afterwards.
  [['attach'], team(file()), local({ columns: [mineOnHome] }), ['call', 'applyConfigOnOpen'], bugsAtTop([]), ['call', 'applyFileChange'], ['call', 'exportFromDb'], ['wait', 1100], team(file()), ['changed', 'team']],
  // The board is not gone when another one is only put before it.
  ...both(...start, local({ columns: [{ id: 'build', description: 'Mine' }] }), ...open, bugsAtTop([{ ...home, columns: homeColumns }]), ...open),
];

const managerLists: Step[][] = [
  ...copies,
  ...dropped,
  // A file of format 7 is this build's own now, and the words about a newer one name that number.
  ...laterManagerLists,

  // The list of boards comes into a file when a board has a change for it, or when there is no file.
  ...both([...start[0]] as Step, ...open, ['sql', describe('bugs-build', 'edited')], save, save),
  [...start, team(older()), ...open, ['sql', describe('build', 'edited')], save, ['sql', describe('bugs-build', 'edited'), marked('bugs')], save, save],
  [...start, ['file', 'team', null], save, ...open],
  [...start, ['file', 'team', ''], save],
  [...start, team({ version: 1, stopScript: 'stop' }), save],
  // A teammate opens it.
  [team(older([{ name: 'To Do', role: 'todo' }, { name: 'Done', role: 'done' }])), ...open, team(file({ board: { ...home, position: 1 } })), ...open],
  // Its columns are a board that was deleted here.
  ...both(...start, ['sql', ...noHome], team(older()), ...open, local({ columns: [{ id: 'bugs-build', name: 'My build' }] }), ...open, team(file({ board: { id: 'bugs', name: 'Bugfix' }, columns: bugsColumns, boards: [] })), ...open),
  // A board that is not in the file any more, and comes back.
  [...start, ['sql', task('t', 'bugs-build')], team(file({ boards: [] })), ...open, team(file()), ...open],
  [...start, ['sql', "INSERT INTO boards (id, name, position, is_home, created_at, needs_write) VALUES ('new', 'New', 2, 0, 't', 1)", "INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES ('new-todo', 'new', 'To Do', 0, 'todo', '#6b7280', 't'), ('new-done', 'new', 'Done', 1, 'done', '#10b981', 't')"], ...open, ...open],

  // The user's own settings of each board.
  ...both(...start, local({ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', description: 'mine', maxAgents: 3 }] }] }), ...open, ['sql', describe('bugs-build', 'still mine')], save, local({ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build' }] }] }), save, ...open),
  [...start, local({ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', description: 'mine' }] }] }), ...open, local({}), ...open],
  ...both(...start, local({ columns: [{ id: 'build', maxAgents: 2 }], boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', maxAgents: 3 }, null, { name: 'No id' }] }, 'text'] }), ...open, ['sql', "DELETE FROM swimlanes WHERE id = 'bugs-build'"], ['call', 'removeLocalColumn', 'bugs-build'], ['wait', 1100], save),
  // Another board at the top of the file.
  [...start, local({ columns: [{ id: 'build', description: 'mine' }] }), ...open, team(file({ board: { id: 'bugs', name: 'Bugfix', position: 1 }, columns: bugsColumns, boards: [{ ...home, columns: homeColumns }] })), ...open, ['sql', describe('build', 'still mine')], save],

  // Automations of the other board that this build cannot read keep the file as it is.
  [team(file({ boards: [{ ...bugs, columns: withColumn(bugsColumns, 'bugs-build', { automations: { onEnter: [say('/go', { condition: 5 })] } }) }] })), ...open, ['sql', describe('build', 'edited')], save],
  // And so does a board that is refused.
  [...start, team(file({ boards: [{ ...bugs, name: 'default' }] })), ...open, ['sql', describe('build', 'edited')], save],
  // A disk that takes no more: the change is still to be written.
  ...both(...start, team(older()), ...open, ['sql', describe('bugs-build', 'edited'), marked('bugs')], ['full', true], save, ['full', false], save, save),
  // A copied board with a setting of this computer alone, which no file lists yet. A file that lists it says it itself.
  ...[[bugs], [bugs, { ...copied, columns: [{ id: 'copy-todo', name: 'To Do', role: 'todo' }, { id: 'copy-build', name: 'Build', description: 'theirs' }] }], 'text'].map((boards): Step[] => [
    ...start, ['sql', ...copiedRows], local({ boards: [{ id: 'copy', columns: [{ id: 'copy-build', description: 'mine' }] }] }), team(file({ boards })), save, save,
  ]),
  // A mark whose change the file has already.
  ...both(...start, ['sql', marked('bugs')], save),
  // An edit of the open project's file, told by the watcher.
  [['attach'], team(file()), ['call', 'applyConfigOnOpen'], ['call', 'exportFromDb'], ['wait', 1100], team(file({ boards: [] })), ['changed', 'team'], ['call', 'applyFileChange'], ['call', 'exportFromDb'], ['wait', 1100], local({ boards: [{ id: 'home', columns: [{ id: 'build', maxAgents: 3 }] }] }), ['changed', 'local'], ['wait', 1100]],
  // The text of a file that is not in a folder yet.
  [['call', 'applyConfigFromContent', text(file())]],

  // What the local file set of a column of the other board, and does not any more. The team's file says nothing of either.
  ...both(...start, ofBugs({ id: 'bugs-build', planExitTarget: 'Done', automations: { onEnter: [say('/mine')] } }), ...open, local({}), ...open),
  // A null there clears what the team says.
  ...both(teamSays, ...open, ofBugs({ id: 'bugs-build', description: null }), ...open),
  // A column that moves to one that only this computer has. No entry of its own says so.
  ...both(...start, ofBugs({ id: 'mine', name: 'Only here' }), ...open, ['sql', "UPDATE swimlanes SET plan_exit_target_id = 'mine' WHERE id = 'bugs-build'"], ...askTeam(bugsBoard)),
  // A copied board without another change is not marked by a write that failed.
  ...both(...start, ['sql', ...copiedRows, "UPDATE boards SET needs_write = 0 WHERE id = 'copy'"], ['full', true], save, ['full', false], save),
];

const exportAll: Step = ['call', 'exportFromDb'];
const hostStart: Step[] = [['remote'], ['host', text(older())], ['attach'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], exportAll,
  ['sql', "INSERT INTO boards (id, name, position, is_home, created_at, needs_write) VALUES ('bugs', 'Bugfix', 1, 0, 't', 1)", "INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES ('bugs-todo', 'bugs', 'To Do', 0, 'todo', '#6b7280', 't'), ('bugs-done', 'bugs', 'Done', 1, 'done', '#10b981', 't')"]];
const poll: Step = ['wait', 2000];
const hostLists: Step[][] = [
  // The marks go once the host has the text: at once, after a wait, after a write that failed, and not after somebody else's text won.
  [...hostStart, exportAll, poll],
  [...hostStart, ['hold', 'write'], exportAll, ['sql', marked('home')], ['release'], poll, exportAll],
  [...hostStart, ['hold', 'write'], exportAll, ['sql', describe('build', 'second')], exportAll, ['release'], poll],
  [...hostStart, ['answers', 'no writes'], exportAll, exportAll, ['answers', 'yes'], poll, poll],
  [...hostStart, ['hold', 'write'], exportAll, ['host', text(older(homeColumns, { stopScript: 'theirs' }))], ['release'], poll, exportAll, poll],
  [...hostStart, ['hold', 'write'], exportAll, ['call', 'detach'], ['release'], poll],
  [...hostStart, ['call', 'setStopScript', 'stop'], poll, exportAll, poll],
  [...hostStart, exportAll, poll, ['sql', marked('bugs')], exportAll, poll],
  // A board is copied before the host's file was read, while the host is away, and once it is known.
  ...[[], [['answers', 'nothing'] as Step]].map((away): Step[] => [
    ['remote'], ['host', text(file())], ...away, ['attach'], readable, copyable, ...askTeam(homeBoard), ['call', 'readyForReconcile'], readable, ...askTeam(homeBoard),
    ['answers', 'yes'], poll, ['call', 'applyConfigOnOpen'], ofBugs(mineOnBugs), ['call', 'applyConfig'], readable, copyable, ...askTeam(homeBoard, bugsBoard), makeCopy, copyBugs, exportAll, poll, ...askTeam(copyBoard),
  ]),
  // Somebody deletes the home board in the file there.
  [['remote'], ['host', text(file())], ['attach'], ['call', 'readyForReconcile'], ['call', 'applyConfigOnOpen'], local({ columns: [mineOnHome] }), ['call', 'applyConfig'], ['host', text(file({ board: { id: 'bugs', name: 'Bugfix' }, columns: bugsColumns, boards: [] }))], poll, ['call', 'applyFileChange'], exportAll, poll],
];

/** Cards on two boards, whose columns both begin at 0, and one whose column is gone. */
const pausedOnBoards: PausedStep[] = [
  LANES, ['sql', 'one', `UPDATE boards SET id = 'home'; INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't');
    INSERT INTO swimlanes (id, board_id, name, position, created_at) VALUES ('bugs-first', 'bugs', 'First', 0, 't'), ('bugs-middle', 'bugs', 'Middle', 1, 't')`],
  pausedTask('a', 1, 'last', 0), pausedTask('b', 2, 'bugs-middle', 0), pausedTask('c', 3, 'first', 1), pausedTask('d', 4, 'bugs-first', 0), pausedTask('e', 5, 'middle', 3),
  ['sessions', ['a', 'b', 'c', 'd', 'e'].map((id) => paused('one', id))], ['current'],
  ['sql', 'one', `PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'nowhere' WHERE id = 'b'; PRAGMA foreign_keys = ON`], ['boardChanged'], ['current'],
];

export default {
  'paused-tasks-on-boards': { call: runPaused, inputs: [[pausedOnBoards]], now: NOW, files: {} },
  'board-file-version': { ...later['board-file-version'], inputs: [...later['board-file-version'].inputs, [{ version: 8 }]] },
  'board-file-format-version': {
    call: (boards: Json) => fileFormatVersionFor([], [], undefined, boards as never),
    inputs: [[null], [[]], [[bugs]], ['text'], [{}], [0]],
  },
  'board-validate': { ...boardFiles['board-validate'], inputs: refusals.map((config) => [config]) },
  'board-merge': { ...boardFiles['board-merge'], inputs: merges },
  'board-migrate-columns': {
    ...boardFiles['board-migrate-columns'],
    inputs: [[{ version: 1, columns: [{ name: 'A', permissionStrategy: 'manual' }], boards: [null, { columns: 'text' }, { name: 'No columns' }, { name: 'B', columns: [null, { name: 'B', permissionStrategy: 'plan' }, { name: 'C', permissionMode: 'manual' }] }] }]],
  },
  // A file of format 7 is no longer newer, and one of format 8 is.
  'board-column-automations': { ...boardFiles['board-column-automations'], inputs: [7, 8].map((version) => [{ name: 'Build', automations: { onEnter: [{ name: 'Run', type: 'run_script', script: 'npm ci', later: true }] } }, version]) },
  'board-database': { call: runDatabase, inputs: databaseLists.map((steps) => [steps]), now: NOW, files: {} },
  'board-resolution': { call: resolve, inputs: [...resolutions.map((config) => [true, config]), ...resolutions.filter(({ boards }) => boards === undefined || boards.length === 0).map((config) => [false, config]), [true, mostOfTheSecond], [true, { ...mostOfTheSecond, board: { id: 'new', name: 'New' } }]], now: NOW, files: {} },
  'board-import': { call: importColumns, inputs: imports, now: NOW, files: {} },
  'board-prune-columns': {
    call: (profiles: Json, columns: [string, string, string[]][]) => {
      const writes: Json[] = [];
      const pruned = pruneDeletedColumnsFromProfiles({ getBoardProfiles: () => profiles as never, setBoardProfiles: (next) => { writes.push(next); } }, columns.map(([columnId, columnName, ids]) => ({ columnId, columnName, boardColumnIds: new Set(ids) })));
      return [pruned, writes];
    },
    inputs: [
      // Both boards have a Build that hands its plan to Review.
      [[{ id: 'p', columns: { build: { planExitTarget: 'Review' }, 'bugs-build': { planExitTarget: 'Review' }, 'bugs-review': {} } }], [['bugs-review', 'Review', ['bugs-build', 'bugs-review']]]],
      // A whole board goes in one write, and a second look finds nothing.
      [[{ id: 'p', columns: { build: { planExitTarget: 'Review' }, 'bugs-build': { planExitTarget: 'Review' }, 'bugs-review': {} } }, { id: 'q' }], [['bugs-build', 'Build', ['bugs-build', 'bugs-review']], ['bugs-review', 'Review', ['bugs-build', 'bugs-review']]]],
      [[{ id: 'p', columns: { build: { planExitTarget: 'Review' } } }], [['bugs-review', 'Review', ['bugs-build', 'bugs-review']]]],
      [[{ id: 'p', columns: { build: {} } }], []],
    ],
  },
  'board-manager': { call: runManager, platform: 'linux' as const, inputs: managerLists.map((steps) => [steps]), now: NOW, files: {} },
  'board-manager-host': { call: runManager, platform: 'linux' as const, inputs: hostLists.map((steps) => [steps]), now: NOW, files: {} },
};
