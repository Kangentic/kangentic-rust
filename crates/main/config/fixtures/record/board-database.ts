// kangentic.json and a project's database: what an apply leaves in the tables, and what the two files get back.
import type Database from 'better-sqlite3';
import type { BoardColumnConfig, BoardConfig } from '../../../../../src/shared/types';
import { applyBoardConfigToDb } from '../../../../../src/main/config/board-config/apply-config';
import { setBoardPriorityLevelLookup } from '../../../../../src/main/config/board-config/priority-levels';
import { buildSplitBoardConfigFromDb } from '../../../../../src/main/config/board-config/split-config';
import { PATHS } from '../../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../../src/main/db/database';

type Json = unknown;
/** `sql` prepares what follows, and `levels` names the priorities. Neither is recorded. */
export type Step = [step: 'sql' | 'levels' | 'apply' | 'split', ...values: Json[]];
type Row = Record<string, Json>;
type Tables = Record<string, Map<number, Row>>;

const NOW = '2026-12-23T09:08:07.654Z';
const PROJECT = 'p';
/** The newer recorder adds the boards. */
export const TABLES = ['swimlanes', 'column_automations', 'actions', 'swimlane_transitions'];

const read = (db: Database.Database): Tables => Object.fromEntries(TABLES.map((table) => {
  const rows = db.prepare(`SELECT rowid AS row_number, * FROM ${table}`).all() as Array<Row & { row_number: number }>;
  return [table, new Map(rows.map(({ row_number, ...row }) => [row_number, row]))];
}));

/** Per table, each row that changed by its number, with its new values that are not null. A deleted row is null. */
export function changes(before: Tables, after: Tables): Json {
  return Object.fromEntries(TABLES.flatMap((table) => {
    const numbers = [...new Set([...before[table].keys(), ...after[table].keys()])].sort((left, right) => left - right);
    const rows = numbers.flatMap((number) => {
      const [was, is] = [before[table].get(number), after[table].get(number)];
      if (JSON.stringify(was) === JSON.stringify(is)) return [];
      return [[number, is ? Object.fromEntries(Object.entries(is).filter(([column, value]) => value !== null && value !== was?.[column])) : null, is ? Object.keys(is).filter((column) => is[column] === null && was && was[column] !== null) : []]];
    });
    return rows.length > 0 ? [[table, rows]] : [];
  }));
}

/** `config_json` holds its keys in the order of the file, where the port's type has an order of its own. */
function plainConfig(table: string, row: Row): Row {
  if (table !== 'column_automations') return row;
  const config = JSON.parse(String(row.config_json)) as Row;
  return { ...row, config_json: Object.fromEntries(Object.entries(config).sort(([left], [right]) => (left < right ? -1 : 1))) };
}

/** Every table as it stands. */
export function snapshot(db: Database.Database): Tables {
  const tables = read(db);
  for (const table of TABLES) for (const [number, row] of tables[table]) tables[table].set(number, plainConfig(table, row));
  return tables;
}

export function run(steps: Step[]): Json {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb(PROJECT);
  setBoardPriorityLevelLookup(null);
  const db = getProjectDb(PROJECT);
  const recorded: Json[] = [];
  for (const [step, ...values] of steps) {
    if (step === 'sql') {
      for (const statement of values) db.exec(String(statement));
      continue;
    }
    if (step === 'levels') {
      setBoardPriorityLevelLookup(() => (values as string[]).map((label) => ({ label })));
      continue;
    }
    if (step === 'split') {
      const [team, local] = structuredClone(values) as [BoardConfig | null, Partial<BoardConfig> | null];
      const split = buildSplitBoardConfigFromDb({ projectId: PROJECT, existingTeamConfig: team, existingLocalOverrides: local, fingerprint: 'me' });
      recorded.push([split.team, split.localColumns, ...(TABLES.includes('boards') ? [(split as unknown as { localBoards: Json }).localBoards] : [])]);
      continue;
    }
    const before = snapshot(db);
    const resets = Object.entries((values[1] ?? {}) as Record<string, (keyof BoardColumnConfig)[]>);
    let answer: Json;
    try {
      const { warnings, applied } = applyBoardConfigToDb(PROJECT, structuredClone(values[0]) as BoardConfig, { resetFields: new Map(resets.map(([id, keys]) => [id, new Set(keys)])), ...(values[2] ? { teamConfig: structuredClone(values[2]) } : {}) });
      answer = [applied, warnings];
    } catch (error) {
      if (!(error instanceof Error)) throw error;
      // The recorder's SQLite refuses a missing value, a boolean or an object in words of its own.
      if (error.message.includes('cannot be bound')) answer = 'failed';
      else if (error.name === 'SqliteError') answer = ['failed', error.message];
      else throw error;
    }
    recorded.push([answer, changes(before, snapshot(db))]);
  }
  closeProjectDb(PROJECT);
  return recorded;
}

const toDo = { id: 'todo', name: 'To Do', role: 'todo' };
const done = { id: 'done', name: 'Done', role: 'done' };
const file = (columns: Json, rest: Row = {}) => ({ version: 1, columns, ...rest });
const board = (...columns: Json[]) => file([toDo, ...columns, done]);
const local = (...columns: Json[]) => ({ columns });

const task = (id: string, column: string) =>
  `INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) VALUES ('${id}', '${id}', '${column}', 0, 't', 't')`;

const say = (rest: Row = {}) => ({ name: 'Say', type: 'send_message', message: '/go', ...rest });
const move = (rest: Row = {}) => ({ name: 'Move', type: 'move_to_column', targetColumn: 'Review', ...rest });

const full = {
  id: 'build',
  name: 'Build',
  description: 'Builds things',
  color: '#ff0000',
  icon: 'hammer',
  archived: true,
  permissionMode: 'plan',
  autoSpawn: false,
  agentOverride: 'codex',
  modelOverride: 'opus',
  effortOverride: 'high',
  handoffContext: true,
  sessionTarget: 'isolated',
  sessionSpawnStrategy: 'always_spawn_new',
  planApproval: 'automatic',
  maxAgents: 2.9,
  planExitTarget: 'Review',
  automations: {
    firstMessage: { enabled: false, message: 'Hello', filter: { priorities: ['High'], labels: { without: ['bug'] } }, condition: 'Is it?' },
    onEnter: [
      say({ mode: 'deferred', filter: { labels: ['a'] } }),
      { name: 'Later', type: 'from_later', anything: [1] },
      { name: 'Run', type: 'run_script', script: 'npm ci', timeoutMinutes: 5, workingDir: 'worktree', enabled: false },
    ],
    onTurnEnd: [move({ condition: { text: ['Ready', '!Not'], agent: 'Is it?' }, maxRuns: 2, later: { a: 1 } }), move({ name: 'Back', targetColumn: 'To Do', condition: { text: { from: 'user', patterns: 'Go' } } })],
    onExit: [{ name: 'Tell', type: 'webhook', url: 'https://example.test', method: 'POST', headers: { one: 'two' }, body: '{}' }],
    onLater: [1],
  },
};
const review = { id: 'review', name: 'Review' };
const bare = { id: 'build', name: 'Build' };

const all = { ...board(full, review), shortcuts: [{ id: 's', label: 'S', command: 'x', display: 'header' }, null], prompts: [], profiles: [{ id: 'p', later: 1 }], defaultBaseBranch: 'main', stopScript: 'stop', later: 1 };

const small = board({ ...bare, description: 'Builds things', automations: { onEnter: [say()] } }, review);

const hard = 'Line "one"\nLine \'two\'\r\n\tTab \\ back, \u00dcber \u65e5\u672c \u{1F680}';
const written = board({ ...bare, name: 'Pr\u00fcfung "eins"', description: hard, automations: { firstMessage: { message: hard }, onEnter: [say({ name: '\u00c9tape "un"', message: hard })] } }, review);
const wide = board(...Array.from({ length: 40 }, (_, index) => ({ id: `column-${index}`, name: `Column ${index}`, automations: { onEnter: [say({ message: `${index} ${'Read the task again. '.repeat(20)}` })] } })));
/** One column with a guard on what it does and on its first message. */
const guarded = (row: Row, firstMessage: Row) => board({ ...bare, automations: { firstMessage: { message: 'Hi', ...firstMessage }, onTurnEnd: [move(row)] } }, review);

const ofVersion = (version: number): Step[] => [
  ['apply', board({ ...bare, permissionMode: 'plan', automations: { onEnter: [say()] } })],
  ['apply', { ...board({ ...bare, permissionMode: 'manual', permissionStrategy: 'manual', autoCommand: '/old' }), version, actions: [{ name: 'X' }], transitions: [{ from: '*', to: 'Build', actions: ['X'] }], shortcuts: [{ display: 'menu' }] }],
  ['apply', { ...board({ ...bare, automations: { onEnter: [say({ later: 1 })] } }), version, actions: null, shortcuts: [{ label: 'x' }] }],
];

/** What a later version answers otherwise. `fixtures/newer/record.ts` plays these. */
export const laterLists: Step[][] = [
  // To Do and Done take none of it.
  [['levels', 'Low', 'High'], ['apply', file([{ ...full, ...toDo }, { ...full, ...done, planExitTarget: 'To Do' }])], ['split', null, null]],
  ofVersion(7),
  // The first message's Condition.
  [
    ['levels', 'Low', 'High'],
    ['apply', board({ ...bare, automations: { firstMessage: { filter: { priorities: ['High'] }, condition: 'Is it?' } } })],
    ...[{ filter: 'x', message: 'New' }, { filter: { priorities: ['Low', 'Gone', 'Too'] }, enabled: false }, { condition: 5 }].map((firstMessage): Step => ['apply', board({ ...bare, automations: { firstMessage } }, { ...review, automations: { firstMessage } })]),
    ['apply', board(bare)],
  ],
];

const lists: Step[][] = [
  // A board of its own, and one written by hand with no ids.
  [['split', null, null], ['split', { version: 9, columns: 'text', shortcuts: 'text', serve: { command: 'a', url: 'b' } }, { columns: [] }]],
  ...[{ length: 1, later: 1 }, { length: '2' }, { length: 0 }, { later: 1 }, 'text', ''].map((profiles): Step[] => [['split', { version: 1, columns: [], profiles }, null]]),
  [['apply', file([{ name: 'To Do', role: 'todo' }, { name: 'Mine', autoCommand: '/go', color: '' }, { name: 'Done', role: 'done' }])], ['split', null, null]],
  [['apply', { version: 1 }], ['apply', file([{ name: 'A' }, { name: 'A' }])]],

  // Every field there and back, and then none.
  [['levels', 'Low', 'High'], ['apply', all], ['split', all, null], ['apply', all], ['split', all, { version: 1 }], ['apply', board(bare, review)], ['split', all, null]],
  [['levels', 'Low', 'High'], ['apply', all], ['apply', board({ ...bare, description: null, color: null, archived: null, autoSpawn: null, planExitTarget: null, automations: {}, agentOverride: '', icon: '' }, review)]],
  [['levels', 'Low', 'High'], ['apply', all], ['apply', board(bare, review), { build: Object.keys(full) }], ['split', null, null]],
  [['apply', board({ ...bare, archived: 'yes', autoSpawn: 0, handoffContext: 1, maxAgents: 0.5, planApproval: 'later', permissionMode: 'later' })], ['split', null, null]],

  // The places of To Do and Done.
  [['apply', file([{ id: 'a', name: 'A' }])], ['apply', file([done, { id: 'a', name: 'A' }, toDo])]],
  [['apply', file([{ id: 'x', name: 'Backlog', role: 'backlog' }, { id: 'a', name: 'A', role: 'later' }, { id: 'b', name: 'B', role: null }, { id: 'c', name: 'C', role: 5 }, done])]],
  [['apply', board({ id: 'second', name: 'Second', role: 'done' }, { id: 'third', name: 'Third', role: 'todo' })]],
  [['sql', "DELETE FROM swimlanes WHERE role IS NOT NULL"], ['apply', file([{ id: 'a', name: 'A' }])]],

  // A newer format, and what each version no longer reads.
  ...[2, 5].map(ofVersion),

  // Columns that are gone, with and without tasks.
  [
    ['apply', board(bare, review)],
    ['sql', task('t1', 'build')],
    ['apply', board()],
    ['split', board(bare, review), null],
    ['apply', board({ name: 'No id' })],
    ['apply', file([{ name: 'To Do', role: 'todo' }, { name: 'No ids', planExitTarget: 'Build' }, { name: 'Done', role: 'done' }])],
    ['sql', 'DELETE FROM tasks'],
    ['apply', board(review)],
  ],
  [['apply', board(bare)], ['sql', task('t1', 'build')], ['apply', board()], ['apply', board(bare)]],

  // Which columns' automations are written.
  [
    ['apply', board({ ...bare, automations: { onEnter: [say()] } }, { ...review, automations: { onEnter: [say()] } })],
    ['apply', board(bare, review)],
    ['apply', board({ ...bare, autoCommand: '/new' }, review)],
    ['apply', board({ ...bare, automations: 'text' }, review)],
    ['apply', board({ ...bare, automations: null }, { ...review, automations: { onEnter: [say(), { name: 'x', type: 'notify', maxRuns: 'x' }] } })],
    ['apply', board({ ...bare, automations: {} }, review)],
    ['apply', board({ ...bare, automations: { onEnter: [say()] } }, review)],
    ['apply', board(bare, review), { build: ['automations'], gone: ['automations'] }],
  ],
  // The names a row has twice.
  [['apply', board({ ...bare, automations: { onEnter: [say(), say({ name: 'say' })], onExit: [say()] } })], ['split', null, null]],

  // Actions and transitions of version 1.
  [
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: 'X', type: 'spawn_agent', config: { b: 1, a: null } }, { name: 'Y', type: 'later', config: null }, { id: 'z', name: 'Z', type: 'webhook', config: 'text' }], transitions: [{ from: '*', to: 'Build', actions: ['X', 'Gone', 'Y', 5] }, { from: 'Gone', to: 'Build', actions: [] }, { from: 'To Do', to: 'Gone', actions: [] }, { from: 'To Do', to: 'Done', actions: ['Z'] }, {  actions: ['Z'] }] })],
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: 'X two' }, { id: 'n', name: 'N', type: 'webhook', config: {} }], transitions: [{ from: '*', to: 'Build', actions: ['N'] }] })],
    ['apply', file([toDo, bare, done], { actions: [{ name: 'Q', type: 'webhook', config: {} }] })],
  ],
  ...[{ type: 'webhook', config: {} }, { name: 'X', config: {} }, { name: 'X', type: 'webhook' }].map((action): Step[] => [['apply', file([toDo, { ...bare, name: 'Not kept' }, done], { actions: [action] })]]),

  // A null, an id that is nothing, and numbers.
  [
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: 'X', type: 'webhook', config: {} }, { id: '', name: 'Nothing', type: 'webhook', config: {} }, { id: null, name: 'Null', type: 'webhook', config: {} }] })],
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: 5, type: 1.5 }, { id: 7, name: 'Seven', type: 'webhook', config: 1 }] })],
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: null }] })],
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', type: null }] })],
    ['apply', file([toDo, bare, done], { actions: [{ id: 'x', name: true }] })],
    ['apply', file([toDo, bare, done], { actions: [{ name: null, type: 'webhook', config: {} }] })],
    ['apply', file([toDo, bare, done], { actions: [{ name: 'N', type: null, config: {} }] })],
  ],
  [['apply', file([toDo, bare, done], { actions: [{ id: '', name: 'A', type: 'webhook', config: {} }, { id: '', name: 'B', type: 'webhook', config: {} }] })]],
  // The same file twice: an empty id is taken the second time, and a null one makes another action.
  ...['', null].map((id): Step[] => [1, 2].map(() => ['apply', file([toDo, bare, done], { actions: [{ id, name: 'A', type: 'webhook', config: {} }] })])),

  // A column's texts that are none.
  [
    ['apply', board({ ...bare, description: 5, color: 1.5, icon: 1e21, permissionMode: 7, agentOverride: 0.1, modelOverride: -3, effortOverride: 12, sessionTarget: 1, sessionSpawnStrategy: 2 }, { id: 5, name: 'Five' })],
    ['apply', board({ ...bare, description: 0, color: 0, icon: 0 }, review)],
    ['apply', board({ ...bare, color: false }, review)],
    ['apply', board({ ...bare, modelOverride: { a: 1 } }, review)],
    ['apply', board({ id: 5, name: 'Five' })],
    ['apply', board({ id: 5, name: 'Five' })],
  ],
  [['apply', board({ ...bare, color: 0, icon: false, description: 0 }, { ...review, color: false, icon: 0, description: '' })]],
  [['apply', board({ ...bare, description: true })], ['apply', board({ ...bare, id: true })], ['apply', board({ ...bare, icon: { a: 1 } })]],
  [['apply', file([{ ...toDo, permissionMode: 5, agentOverride: true, sessionTarget: { a: 1 } }, { ...done, modelOverride: false }])]],

  // Where a plan's exit goes.
  [
    ['apply', board({ ...bare, planExitTarget: 'Review' }, review)],
    ['apply', board(bare, review)],
    ['apply', board({ ...bare, planExitTarget: 'Gone' }, review)],
    ['apply', board({ ...bare, planExitTarget: 'Build' }, review)],
    ['apply', board({ ...bare, planExitTarget: '' }, review), { build: ['planExitTarget'] }],
  ],

  // What the local file keeps.
  ...([
    [local({ id: 'build', description: 'mine', agentOverride: null }), "UPDATE swimlanes SET description = 'edited', color = '#111111' WHERE id = 'build'"],
    [local({ id: 'build', description: null, icon: '', color: '#3b82f6', later: 1, role: 'x', permissionMode: 'plan', maxAgents: 1, planApproval: 'manual' }), "UPDATE swimlanes SET max_agents = 3, auto_spawn = 0 WHERE id = 'build'"],
    [local({ id: 'build', description: '', autoSpawn: true, archived: false, handoffContext: false, sessionTarget: 'main', sessionSpawnStrategy: 'create_or_resume', modelOverride: 'x', effortOverride: 'x' }), "UPDATE swimlanes SET description = NULL, icon = NULL WHERE id = 'build'"],
    [local(null, 'text', { id: 'build', color: '#222222' }, { id: 'gone', name: 'Gone' }, { name: 'Gone too' }, { id: 'build', color: 'second' }), "UPDATE swimlanes SET color = '#333333' WHERE id = 'build'"],
    [local({ id: 'todo', color: '#444444', permissionMode: 'plan', autoSpawn: true, archived: true }, { id: 'done', name: 'Finished' }), "UPDATE swimlanes SET color = '#555555' WHERE role IS NOT NULL"],
    // A column that only this file has.
    [local({ id: 'review', description: 'mine' }, { id: 'mine', name: 'Mine', later: 1 }), "INSERT INTO swimlanes (id, name, position, color, created_at, auto_spawn, icon) VALUES ('mine', 'Mine', 9, '#666666', 't', 1, 'x')"],
    [local({ name: 'Mine', color: '#3b82f6' }, { name: 'Mine' }, { name: 'Review' }), "INSERT INTO swimlanes (id, name, position, color, created_at, auto_spawn) VALUES ('mine', 'Mine', 9, '#3b82f6', 't', 0)"],
    [local({ id: 'mine', name: 'Mine', planExitTarget: 'Build', automations: { onEnter: [say()] } }), "INSERT INTO swimlanes (id, name, position, color, created_at, plan_exit_target_id) VALUES ('mine', 'Mine', 9, '#3b82f6', 't', 'review')"],
    [local({ id: 'mine', name: 'Mine', autoCommand: '/old', autoCommandMode: 'deferred' }), "INSERT INTO swimlanes (id, name, position, color, created_at) VALUES ('mine', 'Mine', 9, '#3b82f6', 't')", "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, created_at, updated_at) VALUES ('r', 'mine', 'Message', 'send_message', 'enter', 0, 1, '{\"message\":\"/old\",\"mode\":\"deferred\"}', 't', 't')"],
    // What points at one.
    [local({ id: 'mine', name: 'Mine' }), "INSERT INTO swimlanes (id, name, position, color, created_at) VALUES ('mine', 'Mine', 9, '#3b82f6', 't')", "UPDATE swimlanes SET plan_exit_target_id = 'mine' WHERE id = 'build'", "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, created_at, updated_at) VALUES ('r', 'review', 'To mine', 'move_to_column', 'turn_end', 0, 1, '{\"targetColumn\":\"Mine\"}', 't', 't')"],
    // A new name, and what points at it.
    [local({ id: 'review', name: 'My review' }), "UPDATE swimlanes SET name = 'My review' WHERE id = 'review'", "UPDATE swimlanes SET plan_exit_target_id = 'review' WHERE id = 'build'", "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, created_at, updated_at) VALUES ('r', 'build', 'To review', 'move_to_column', 'turn_end', 0, 1, '{\"targetColumn\":\"My review\"}', 't', 't')"],
    // Automations of its own.
    [local({ id: 'build', automations: { onEnter: [say(), { name: 'Later', type: 'from_later' }], onLater: 1 } })],
    [local({ id: 'build', automations: { onEnter: [say()] } }), "UPDATE column_automations SET name = 'Edited'"],
    [local({ id: 'build', automations: { onEnter: [say()] }, autoCommand: '/old' }), 'DELETE FROM column_automations'],
    [local({ id: 'build', autoCommand: '/old', autoCommandMode: 'deferred' }), 'DELETE FROM column_automations'],
    [local({ id: 'build', autoCommandMode: 'deferred' }), 'DELETE FROM column_automations'],
  ] as [Json, ...string[]][]).map(([localFile, ...statements]): Step[] => [['apply', small], ['sql', ...statements], ['split', small, localFile], ['split', null, localFile]]),

  // A team file whose columns have no id, or one id twice.
  [['apply', small], ['split', file([{ name: 'Build', description: 'by name', icon: 'x' }, { id: 'review', name: 'First' }, { id: 'review', name: 'Second', color: 'x' }]), local({ id: 'build', icon: 'mine' }, { id: 'review', name: 'Review', color: 'y' })]],
  // Fields of the wrong type stay in the file, and a field that was cleared in the app does not.
  [
    ['apply', board(bare)],
    ['sql', "INSERT INTO column_automations (id, swimlane_id, name, type, trigger, position, enabled, config_json, created_at, updated_at) VALUES ('r', 'build', 'Say', 'send_message', 'enter', 0, 1, '{\"message\":5,\"mode\":\"deferred\"}', 't', 't'), ('w', 'build', 'Tell', 'webhook', 'enter', 1, 1, '{\"url\":7,\"method\":\"POST\",\"headers\":\"text\",\"body\":5}', 't', 't')"],
    ['split', board({ ...bare, automations: { onEnter: [say({ message: 5, mode: 'deferred' }), { name: 'Tell', type: 'webhook', url: 7, method: 'POST', headers: 'text', body: 5 }] } }), null],
    ['sql', "UPDATE column_automations SET config_json = '{}'"],
    ['split', board({ ...bare, automations: { onEnter: [say(), { name: 'Tell', type: 'webhook', url: 'x', body: 'gone' }] } }), null],
  ],
  // Rows of the file that this build does not know, and the rows around them.
  [
    ['apply', board({ ...bare, automations: { onEnter: [say({ name: 'One' }), say({ name: 'Two' }), say({ name: 'Three' })] } })],
    ['split', board({ ...bare, automations: {
      onEnter: [{ name: 'First', type: 'x' }, { name: 'Two', type: 'send_command' }, { name: 'After two', type: 'x' }, { name: 'And then', type: 5 }, { name: 'Gone', type: 'notify' }, { name: 'Still then', type: 'x' }, { type: 'x' }, null, { name: 'Three', type: 'send_message', later: 1, message: 'old', name2: 2 }, { name: 'Last', type: 'x' }],
      onExit: [{ name: 'Alone', type: 'x' }],
      onTurnEnd: 'text',
    } }), null],
  ],

  // Quotes, line breaks and text outside ASCII, there and back.
  [['apply', written], ['split', null, null], ['split', written, null], ['apply', written]],
  // Forty columns with long messages.
  [['apply', wide], ['split', wide, null], ['apply', wide]],
  // An empty guard cannot be read and keeps the one there is. A file without the key takes it away.
  [
    ['apply', guarded({ condition: { agent: 'Is it?' }, filter: { labels: ['a'] } }, { condition: 'Is it?', filter: { labels: ['a'] } })],
    ['apply', guarded({ condition: {} }, { condition: {} })],
    ['apply', guarded({ condition: { agent: 'Is it?' }, filter: { labels: ['a'] } }, { condition: 'Is it?', filter: { labels: ['a'] } })],
    ['apply', guarded({ filter: {} }, { filter: {} })],
    ['apply', guarded({ condition: { agent: 'Is it?' }, filter: { labels: ['a'] } }, { condition: 'Is it?', filter: { labels: ['a'] } })],
    ['apply', guarded({}, {})],
  ],
];

export default {
  'board-database': { call: run, inputs: lists.map((steps) => [steps]), now: NOW, files: {} },
};
