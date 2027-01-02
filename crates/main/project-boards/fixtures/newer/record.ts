// Records what 0.77.0 does when a board is made, copied, renamed, moved or deleted, with its real manager, databases and files, and
// what it reads of a project's boards for the sidebar.
import './no-builtin-modules';
import nodeFs from 'node:fs';
import type Database from 'better-sqlite3';
import { BoardConfigManager, boardConfigReporter } from '../../../../../src/main/config/board-config-manager';
import { PATHS } from '../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../src/main/db/database';
import { deleteProjectBoard } from '../../../../../src/main/project-boards/project-board-delete';
import { copyBoardToProject, createProjectBoard, duplicateProjectBoard, renameProjectBoard, reorderProjectBoards } from '../../../../../src/main/project-boards/project-board-service';
import { readBoards } from '../../../../../src/main/project-boards/project-boards-tracker';
import { FileWatcher } from '../../../../../src/main/pty/readers/file-watcher';

type Json = unknown;
type Row = Record<string, Json>;
type Name = 'team' | 'local';
/**
 * The first ones prepare what follows. `apply` takes a project's files in and writes them back, as an open does. `attach`
 * makes it the open one, and `restart` is the app's next run. `tasks` is what the rest of the app knows of them from now on.
 * What a call answers, tells and leaves behind is recorded.
 */
type Step =
  | ['file', string, Name, string | null] | ['sql', string, ...string[]] | ['apply', string] | ['attach', string] | ['restart']
  | ['create', string, string] | ['duplicate', string, string, string] | ['copy', string, string, string, string] | ['rename', string, string, string] | ['reorder', string, string[]]
  | ['writeBack', string] | ['tasks', BoardTasks] | ['delete', string, string, string[]?] | ['deleteBoth', string, string, string];
/** Who has an agent, the workflow of a task (id, title and state, or null when it cannot be read), the plans for a board, and what happens while a task is deleted. */
type BoardTasks = { agents?: string[]; workflows?: Record<string, [string, string, string] | null>; plans?: Record<string, string[]>; during?: Record<string, { sql?: string; agents?: string[]; fails?: string }> };

const NOW = '2026-12-23T09:08:07.654Z';
const PROJECTS = ['one', 'two'];
const fileOf = (project: string, name: Name) => `/data/test-projects/${project}/${name === 'team' ? 'kangentic.json' : 'kangentic.local.json'}`;
const read = (project: string, name: Name) => (nodeFs.existsSync(fileOf(project, name)) ? nodeFs.readFileSync(fileOf(project, name), 'utf8') : null);

/** Each row without what is null. A configuration is JSON, whose keys are in another order in the port. */
function rows(db: Database.Database, table: string): Row[] {
  const sorted = (value: Json): Json => {
    if (Array.isArray(value)) return value.map(sorted);
    if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, item]) => [key, sorted(item)]));
    return value;
  };
  return (db.prepare(`SELECT * FROM ${table} ORDER BY rowid`).all() as Row[]).map((row) => {
    const filled = Object.fromEntries(Object.entries(row).filter(([, value]) => value !== null));
    return table === 'column_automations' ? { ...filled, config_json: sorted(JSON.parse(String(row.config_json))) } : filled;
  });
}

function stateOf(project: string): Record<string, Json> {
  const db = getProjectDb(project);
  const tables = ['boards', 'swimlanes', 'column_automations', 'tasks'].map((table) => [table, rows(db, table)]);
  return { team: read(project, 'team'), local: read(project, 'local'), ...Object.fromEntries(tables) };
}

/** What is another than before, by project. A table is given by its rows that are new or changed, and the number of them all. */
function changed(before: Record<string, Record<string, Json>>): Json {
  const ofProject = (project: string) => Object.entries(stateOf(project)).flatMap(([name, now]) => {
    const was = before[project][name];
    if (JSON.stringify(was) === JSON.stringify(now)) return [];
    if (!Array.isArray(now)) return [[name, now]];
    const known = new Set((was as Row[]).map((row) => JSON.stringify(row)));
    return [[name, [now.length, now.filter((row) => !known.has(JSON.stringify(row)))]]];
  });
  return Object.fromEntries(PROJECTS.map((project) => [project, Object.fromEntries(ofProject(project))]));
}

async function run(steps: Step[]): Promise<Json> {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  Object.assign(FileWatcher.prototype, { setupWatcher() {}, startPolling() {} });
  Object.assign(boardConfigReporter, { report: () => true });
  for (const project of PROJECTS) {
    closeProjectDb(project);
    nodeFs.mkdirSync(`/data/test-projects/${project}`, { recursive: true });
    getProjectDb(project);
  }
  const told: Json[] = [];
  const outside = Object.assign(globalThis as unknown as { boardTasks: BoardTasks }, { boardTasks: {} });
  const window = { isDestroyed: () => false, webContents: { send: (channel: string, project: string) => { if (channel === 'task:changedInOtherWindow') told.push(['reload', project]); } } };
  const context = {
    projectRepo: { getById: (id: string) => (PROJECTS.includes(id) ? { id, name: `Project ${id}`, path: `/data/test-projects/${id}` } : undefined) },
    boardConfigManager: null as unknown as BoardConfigManager,
    boardEvents: { emitBoardChanged: ({ projectId, change, ids }: { projectId: string; change: string; ids: string[] }) => { told.push([projectId, change, ids]); } },
    mainWindow: window,
    sessionManager: { hasLiveOrStartingSession: (id: string) => outside.boardTasks.agents?.includes(id) ?? false },
  };
  const restart = () => { context.boardConfigManager = Object.assign(new BoardConfigManager({ ephemeral: false }), { fingerprint: 'me' }); };
  restart();
  const of = (project: string) => [project, `/data/test-projects/${project}`] as const;
  const quiet: Record<string, (...values: never[]) => void> = {
    file: (project: string, name: Name, text: string | null) => { if (text === null) nodeFs.unlinkSync(fileOf(project, name)); else nodeFs.writeFileSync(fileOf(project, name), text); },
    sql: (project: string, ...statements: string[]) => { for (const statement of statements) getProjectDb(project).exec(statement); },
    apply: (project: string) => { context.boardConfigManager.applyConfig(...of(project)); context.boardConfigManager.writeBackForProject(...of(project)); },
    attach: (project: string) => context.boardConfigManager.attach(...of(project)),
    restart,
    tasks: (tasks: BoardTasks) => { outside.boardTasks = tasks; },
  };
  const given = context as never;
  const calls: Record<string, (...values: never[]) => Json> = {
    create: (project: string, name: string) => createProjectBoard(given, project, name),
    duplicate: (project: string, board: string, name: string) => duplicateProjectBoard(given, project, board, name),
    copy: (project: string, board: string, target: string, name: string) => copyBoardToProject(given, { projectId: project, boardId: board }, { projectId: target, name }),
    rename: (project: string, board: string, name: string) => renameProjectBoard(given, project, board, name),
    reorder: (project: string, boards: string[]) => reorderProjectBoards(given, project, boards),
    delete: (project: string, board: string, agreed?: string[]) => deleteProjectBoard(given, project, board, agreed && new Set(agreed)),
    deleteBoth: (project: string, one: string, other: string) => Promise.all([one, other].map((board) => deleteProjectBoard(given, project, board))),
    writeBack: (project: string) => context.boardConfigManager.writeBackForProject(...of(project)),
  };
  const recorded: Json[] = [];
  for (const [step, ...values] of structuredClone(steps) as [string, ...Json[]][]) {
    if (quiet[step]) {
      quiet[step](...values as never[]);
      continue;
    }
    const before = Object.fromEntries(PROJECTS.map((project) => [project, stateOf(project)]));
    let answer: Json;
    try {
      answer = await calls[step](...values as never[]);
    } catch (error) {
      answer = [(error as Error).name, (error as Error).message];
    }
    recorded.push([answer, told.splice(0), changed(before)]);
  }
  context.boardConfigManager.detach();
  for (const project of PROJECTS) closeProjectDb(project);
  return recorded;
}

// ---- The lists ----

const text = (value: Json) => `${JSON.stringify(value, null, 2)}\n`;
const toDo = { id: 'todo', name: 'To Do', role: 'todo' };
const done = { id: 'done', name: 'Done', role: 'done' };
const review = { id: 'review', name: 'Review', color: '#00ff00' };
/** A column with something of every kind, two of which name another column. */
const build = {
  id: 'build', name: 'Build', description: 'Builds things', color: '#ff0000', icon: 'hammer', permissionMode: 'plan', autoSpawn: false, modelOverride: 'team-model', maxAgents: 2, planExitTarget: 'Review',
  automations: {
    firstMessage: { message: 'Hello', filter: { labels: ['a'] } },
    onEnter: [{ name: 'Lint', type: 'run_script', script: 'npm run lint' }, { name: 'Say', type: 'send_message', message: '/go' }],
    onTurnEnd: [{ name: 'On', type: 'move_to_column', targetColumn: 'Review' }],
  },
};
const small = { version: 1, columns: [toDo, { id: 'build', name: 'Build', color: '#ff0000' }, done] };
const bugs = { id: 'bugs', name: 'Bugfix', columns: [{ id: 'bugs-todo', name: 'To Do', role: 'todo' }, { ...build, id: 'bugs-build' }, { ...review, id: 'bugs-review' }, { id: 'bugs-done', name: 'Done', role: 'done' }] };
const two = { version: 7, board: { id: 'home', name: 'Main' }, columns: small.columns, boards: [bugs] };
const profiles = [
  { id: 'fast', name: 'Fast', columns: { build: { modelOverride: 'haiku' }, review: null, 'bugs-build': { modelOverride: 'sonnet' } }, later: 1 },
  { id: 'none', name: 'None' },
  { id: 'own', name: 'Own', columns: { 'bugs-build': { effortOverride: 'high' }, other: { modelOverride: 'x' } } },
];
const mine = (...columns: Json[]) => text({ columns });

const start = (team: Json, project = 'one'): Step[] => [['file', project, 'team', text(team)], ['apply', project]];
const local = (content: string, project = 'one'): Step[] => [['file', project, 'local', content], ['apply', project]];
const addTask = (id: string, column: string): Step => ['sql', 'one', `INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) VALUES ('${id}', '${id}', '${column}', 0, 't', 't')`];
/** What a colleague added to the file meanwhile: a column and a board. */
const pulled: Step[] = [['restart'], ['file', 'one', 'team', text({
  ...two, columns: [toDo, { id: 'pulled', name: 'Pulled', color: '#123456' }, ...small.columns.slice(1)],
  boards: [bugs, { id: 'pulled-board', name: 'Spike', columns: [{ id: 'spike-todo', name: 'To Do', role: 'todo' }, { id: 'spike-done', name: 'Done', role: 'done' }] }],
})]];

const numbered = (id: string, number: number, column: string, archivedAt = 'NULL'): Step => ['sql', 'one', `INSERT INTO tasks (id, display_id, title, swimlane_id, position, archived_at, created_at, updated_at) VALUES ('${id}', ${number}, 'Task ${id}', '${column}', ${number}, ${archivedAt}, 't', 't')`];
/** The first board has one task, and the second one four, one of them in Done. */
const withTasks = (team: Json = two): Step[] => [...start(team), numbered('kept', 1, 'build'), numbered('a', 2, 'bugs-todo'), numbered('b', 3, 'bugs-build'), numbered('c', 4, 'bugs-build'), numbered('d', 5, 'bugs-done', "'t'")];
const deleteBugs: Step = ['delete', 'one', 'bugs'];

const lists: Step[][] = [
  // A new board. The first one gets a name once there is a second.
  [...start(small), ['create', 'one', '  Bugfix '], ['create', 'one', 'Spike \u{1F680} "x"']],
  // A project without a file.
  [['create', 'one', 'Bugfix']],
  // Names that are none, and those another board has.
  [...start(small), ['create', 'one', ''], ['create', 'one', ' \u00a0\ufeff'], ['create', 'one', ' DEFAULT'], ['create', 'one', 'Bugfix'], ['create', 'one', 'BUGFIX '], ['create', 'one', 'bug fix']],
  [...start({ ...two, boards: [{ ...bugs, name: 'Pr\u00fcfung' }] }), ['create', 'one', 'PR\u00dcFUNG'], ['create', 'one', 'main']],
  // No such project.
  [['create', 'gone', ''], ['duplicate', 'gone', 'x', 'X'], ['rename', 'gone', 'x', 'X'], ['reorder', 'gone', []], ['copy', 'gone', 'x', 'one', 'X'], ...start(two), ['copy', 'one', 'bugs', 'gone', 'X']],

  // A copy takes everything but the tasks, and what names a column names the copy's own.
  [...start({ ...small, columns: [toDo, build, review, done], profiles }), addTask('t', 'build'), ['sql', 'one', "UPDATE boards SET id = 'first'; UPDATE swimlanes SET board_id = 'first'"], ['duplicate', 'one', 'first', ' Copy '], ['duplicate', 'one', 'first', 'Copy']],
  [...start({ ...two, profiles }), ['duplicate', 'one', 'bugs', 'Copy']],
  // Without an entry of its own in a Board Profile the list is not written.
  [...start({ ...two, profiles: [profiles[1], { id: 'x', name: 'X', columns: { 'bugs-build': null, 'bugs-review': 0, 'bugs-todo': '', 'bugs-done': false } }] }), ['duplicate', 'one', 'bugs', 'Copy']],
  // The board that is gone is told before the name.
  [...start(two), ['duplicate', 'one', 'gone', ''], ['duplicate', 'one', 'bugs', ''], ['duplicate', 'one', 'bugs', 'main']],
  // A board that has no To Do or no Done, and a column that left the file while it had a task.
  [...start(two), ['sql', 'one', "UPDATE swimlanes SET role = NULL WHERE id IN ('bugs-todo', 'bugs-done')"], ['duplicate', 'one', 'bugs', 'Neither']],
  [...start(two), ['sql', 'one', "DELETE FROM swimlanes WHERE id = 'bugs-todo'"], addTask('t', 'bugs-build'), ['file', 'one', 'team', text({ ...two, boards: [{ ...bugs, columns: bugs.columns.filter(({ id }) => id !== 'bugs-build') }] })], ['apply', 'one'], ['duplicate', 'one', 'bugs', 'Copy']],
  // This computer's own settings go to the copy's own entries, and never into the team's file.
  [...start({ ...two, profiles }), ...local(text({ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', name: 'Build', modelOverride: 'my-own-model', agentOverride: null }, { id: 'mine', name: 'Mine', color: '#111111' }] }] })), ['duplicate', 'one', 'bugs', 'Copy'], ['restart'], ['apply', 'one'], ['writeBack', 'one']],
  // The local file has an edit that the board has not. The open project is refused, and any other takes it in first.
  ...[[], [['attach', 'one'] as Step]].map((open): Step[] => [...start(small), ...open, ...local(mine({ id: 'build', name: 'Build', modelOverride: 'one' })), ['file', 'one', 'local', mine({ id: 'build', name: 'Build', modelOverride: 'two' })], ['sql', 'one', "UPDATE boards SET id = 'first'; UPDATE swimlanes SET board_id = 'first'"], ['duplicate', 'one', 'first', 'Copy']]),
  // A newer app saved the file, so it is read and not written. The copy is whole once it can be written again.
  ...[two, { ...small, board: { id: 'bugs' }, columns: bugs.columns }].map((team): Step[] => [
    ...start(team), ...local(text({ [team === two ? 'boards' : 'columns']: team === two ? [{ id: 'bugs', columns: [{ id: 'bugs-build', name: 'Build', modelOverride: 'my-own-model' }] }] : [{ id: 'bugs-build', name: 'Build', modelOverride: 'my-own-model' }] })),
    ['sql', 'one', "UPDATE boards SET id = 'bugs' WHERE (SELECT COUNT(*) FROM boards) = 1; UPDATE swimlanes SET board_id = 'bugs' WHERE (SELECT COUNT(*) FROM boards) = 1"],
    ['file', 'one', 'team', text({ ...team, version: 999 })], ['duplicate', 'one', 'bugs', 'Copy'], ['copy', 'one', '00000000-0000-4000-8000-000000000024', 'two', 'Sent'],
    ['restart'], ['apply', 'one'], ['file', 'one', 'team', text(team)], ['writeBack', 'one'],
  ]),
  [...start(two), ['file', 'one', 'team', text({ ...two, version: 999 })], ['create', 'one', 'New'], ['rename', 'one', 'bugs', 'Renamed'], ['reorder', 'one', ['bugs', '00000000-0000-4000-8000-000000000020', 'home']]],

  // Into another project: what the team has, and what stayed behind.
  [
    ...start({ ...two, profiles }), ...start(small, 'two'), ...local(text({ boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', name: 'Build', modelOverride: 'my-own-model' }, { id: 'bugs-review', name: 'Review', color: '#222222' }, { id: 'mine', name: 'Mine "x"' }, { id: 'also', name: 'Also' }] }] })),
    ['copy', 'one', 'bugs', 'two', ' From one '], ['copy', 'one', 'bugs', 'two', 'from ONE'], ['copy', 'one', 'gone', 'two', ''], ['copy', 'one', 'bugs', 'two', ''],
  ],
  // Nothing stayed behind, and a board without To Do and Done.
  [...start({ ...two, boards: [{ ...bugs, columns: [bugs.columns[0], { id: 'x', name: 'X', planExitTarget: 'To Do' }, bugs.columns[3]] }], profiles: [{ id: 'p', name: 'P', columns: { build: {} } }] }), ['copy', 'one', 'bugs', 'two', 'Sent'], ['copy', 'one', 'bugs', 'one', 'Sent']],
  // The automations of a column that has none, a profile without a name, and one whose name is a number.
  [...start({ ...two, boards: [{ ...bugs, columns: [bugs.columns[0], { id: 'x', name: 'X', automations: {} }, bugs.columns[3]] }], profiles: [{ id: 'p', columns: { x: {} } }, { id: 'n', name: 7, columns: { x: {} } }, { id: 'q', name: 'Q "q"', columns: { x: null } }] }), ['copy', 'one', 'bugs', 'two', 'Sent']],

  // A new name. Its own in another case is no clash, and the board that is gone is told before the name.
  [...start(two), ['rename', 'one', 'bugs', ' Bugs '], ['rename', 'one', 'bugs', 'BUGS'], ['rename', 'one', 'bugs', 'main'], ['rename', 'one', 'home', 'bugs'], ['rename', 'one', 'bugs', ' '], ['rename', 'one', 'gone', ''], ['rename', 'one', 'home', 'Work']],
  [...start(small), ['sql', 'one', "UPDATE boards SET id = 'first'; UPDATE swimlanes SET board_id = 'first'"], ['rename', 'one', 'first', 'Work']],
  // A new order. The home board stays the home board.
  [...start(two), ['create', 'one', 'Third'], ['reorder', 'one', ['bugs', 'home']], ['reorder', 'one', ['bugs', 'bugs', 'home']], ['reorder', 'one', ['bugs', 'home', 'gone']], ['reorder', 'one', []], ['rename', 'one', 'bugs', 'Bugs']],
  [...start(two), ['reorder', 'one', ['bugs', 'home']], ['reorder', 'one', ['bugs', 'home']]],

  // A board goes with its tasks and all that names its columns. Opening the project again does not bring it back.
  [...withTasks({ ...two, profiles }), deleteBugs, ['restart'], ['apply', 'one'], ['writeBack', 'one'], deleteBugs, ['delete', 'gone', 'bugs'], ['delete', 'one', 'home']],
  // The next board is the home board then.
  [...withTasks(), ['create', 'one', 'Third'], ['delete', 'one', 'home'], ['restart'], ['apply', 'one'], ['writeBack', 'one']],
  // The user's own settings of its columns, and a column that only this computer has.
  [...withTasks(), ...local(text({ columns: [{ id: 'build', name: 'Build', modelOverride: 'mine' }], boards: [{ id: 'bugs', columns: [{ id: 'bugs-build', name: 'Build', modelOverride: 'my-own-model' }, { id: 'mine', name: 'Mine' }] }] })), deleteBugs],
  // Two at once: the second one is the last board by then.
  [...withTasks(), ['deleteBoth', 'one', 'bugs', 'home']],
  // What an agent's user agreed to.
  [...withTasks(), ['delete', 'one', 'bugs', ['a', 'b', 'c']], ['delete', 'one', 'bugs', ['a', 'b', 'c', 'd', 'x']]],
  // Agents, and then workflows that are not done, each once and before the plans.
  [...withTasks(), ['tasks', { agents: ['kept', 'c', 'd'], workflows: { a: ['w', 'W', 'running'] } }], deleteBugs],
  [
    ...withTasks(),
    ['tasks', { workflows: { kept: ['k', 'K', 'running'], a: ['w2', 'Second "x"', 'running'], b: ['w1', 'First', 'draft'], c: ['w2', 'Second "x"', 'running'], d: ['w3', 'Third', 'paused'] }, plans: { 'one/bugs': ['Plan'], 'one/home': ['Other'] } }], deleteBugs,
    ['tasks', { workflows: { a: ['w1', 'First', 'later'] } }], deleteBugs, ['tasks', { plans: { 'one/bugs': ['Plan', 'Plan'] } }], deleteBugs,
    ['tasks', { workflows: { a: ['w1', 'First', 'done'], b: null } }], deleteBugs, ['tasks', { workflows: { a: ['w1', 'First', 'done'] }, plans: { 'two/bugs': ['Plan'] } }], deleteBugs,
  ],
  // One that fails stops the rest. The one beside it still goes. The next try takes what is left.
  [...withTasks(), ['tasks', { during: { a: { fails: 'The folder is in use.' } } }], deleteBugs, ['tasks', {}], deleteBugs],
  [...withTasks(), ['tasks', { during: { a: { fails: 'First' }, b: { fails: 'Second' } } }], deleteBugs],
  [...withTasks(), ['tasks', { during: { d: { fails: 'Late' } } }], deleteBugs],
  // A task that moved to another board is left alone, and one that is gone already counts as deleted.
  [...withTasks(), ['tasks', { during: { a: { sql: "UPDATE tasks SET swimlane_id = 'build' WHERE id = 'b'; DELETE FROM tasks WHERE id = 'c'" } } }], deleteBugs],
  // An agent that started meanwhile, on the task itself or on one further on.
  [...withTasks(), ['tasks', { during: { a: { agents: ['a'] } } }], deleteBugs],
  [...withTasks(), ['tasks', { during: { b: { agents: ['d'] } } }], deleteBugs],
  // A failure, and an agent on the one beside it: the last one is told. An agent of a task that went to another board stops nothing.
  [...withTasks(), ['tasks', { during: { a: { fails: 'The folder is in use.' }, b: { agents: ['b'] } } }], deleteBugs],
  [...withTasks(), ['tasks', { during: { a: { sql: "UPDATE tasks SET swimlane_id = 'build' WHERE id = 'd'", agents: ['d'] } } }], deleteBugs],
  // A task that arrives, and a board that goes, while the tasks are deleted.
  [...withTasks(), ['tasks', { during: { b: { sql: "INSERT INTO tasks (id, display_id, title, swimlane_id, position, created_at, updated_at) VALUES ('new', 9, 'New', 'bugs-review', 0, 't', 't')" } } }], deleteBugs],
  [...withTasks(), ['tasks', { during: { b: { sql: "DELETE FROM tasks WHERE id = 'kept'; DELETE FROM swimlanes WHERE board_id = 'home'; DELETE FROM boards WHERE id = 'home'" } } }], deleteBugs],
  // An empty board, and a file that a newer app saved.
  [...start(two), deleteBugs],
  [...withTasks({ ...two, profiles }), ['file', 'one', 'team', text({ ...two, profiles, version: 999 })], deleteBugs, ['restart'], ['file', 'one', 'team', text({ ...two, profiles })], ['apply', 'one'], ['writeBack', 'one']],

  // A project that is not open first takes in what a pull brought.
  ...([deleteBugs, ['create', 'one', 'Another'], ['duplicate', 'one', 'bugs', 'Another'], ['rename', 'one', 'bugs', 'Bugs'], ['reorder', 'one', ['pulled-board', 'bugs', 'home']], ['copy', 'one', 'pulled-board', 'two', 'Sent'], ['copy', 'two', 'two-home', 'one', 'Spike']] as Step[])
    .map((call): Step[] => [...start(two), ['sql', 'two', "UPDATE boards SET id = 'two-home'; UPDATE swimlanes SET board_id = 'two-home'"], ...pulled, call]),
  // Board Profiles whose names somebody wrote as other values.
  [...start({ ...two, profiles: [['A', null, 1], {}, null, true].map((name, index) => ({ id: `p${index}`, name, columns: { 'bugs-build': {} } })) }), ['copy', 'one', 'bugs', 'two', 'Sent']],
];

/** What the sidebar is told of one database. */
function boards(statements: string[], tasks: string[]): Json {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb('one');
  const db = getProjectDb('one');
  for (const statement of statements) db.exec(statement);
  const answer = readBoards(db, tasks);
  closeProjectDb('one');
  return answer;
}

const HOME = "UPDATE boards SET id = 'home'; UPDATE swimlanes SET board_id = 'home'";
const SECOND = `${HOME}; INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't');
  INSERT INTO swimlanes (id, board_id, name, position, color, created_at) VALUES ('h', 'home', 'H', 9, '#111111', 't'), ('b', 'bugs', 'B', 0, '#111111', 't'), ('b-done', 'bugs', 'Done', 1, '#111111', 't')`;
const taskRow = (id: string, column: string, archivedAt: string | null = null) =>
  `INSERT INTO tasks (id, title, swimlane_id, position, archived_at, created_at, updated_at) VALUES ('${id}', '${id}', '${column}', 0, ${archivedAt ? `'${archivedAt}'` : 'NULL'}, 't', 't')`;
const SOME = [taskRow('t1', 'h'), taskRow('t2', 'b'), taskRow('t3', 'b-done', 't')];
const ASKED = ['t3', 'gone', 't1', 't2'];

export default {
  'project-board-service': { call: run, inputs: lists.map((steps) => [steps]), now: NOW, files: {} },
  'read-boards': {
    call: boards,
    inputs: [
      [[SECOND, ...SOME], [...ASKED].sort()], [[SECOND, ...SOME], []], [[HOME], ['t1']],
      // The home board is not the first one, and two are at one place.
      [[SECOND, ...SOME, "UPDATE boards SET position = 5 WHERE id = 'home'"], ['t1']], [[SECOND, "UPDATE boards SET position = 0"], []],
      // A column of no board counts for the home board, and one of a board that is gone for none. A task without a column does not count.
      [[SECOND, ...SOME, "UPDATE swimlanes SET board_id = NULL WHERE id = 'b'", "UPDATE swimlanes SET board_id = 'gone' WHERE id = 'h'"], ['t1', 't2']],
      [[SECOND, ...SOME, "PRAGMA foreign_keys = OFF; UPDATE tasks SET swimlane_id = 'nowhere' WHERE id = 't2'"], ['t1', 't2']],
      // No home board, no board, and a file from before there were any.
      [[SECOND, 'UPDATE boards SET is_home = 0'], []], [['DELETE FROM boards'], []], [['PRAGMA foreign_keys = OFF; DROP TABLE boards'], ['t1']],
    ],
    now: NOW,
    files: {},
  },
};
