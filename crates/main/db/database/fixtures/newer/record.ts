// Records what 0.77.0 leaves in a project's database: a new one, one it opens again, and one of 0.74.0. Each project has boards since
// then. index.db did not change, and is in ../record.ts.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import madeBy074 from '../create-project.json';
import updatedBy074 from '../upgrade-project.json';
import { NOW, created, filledRows, objects, openedAgain } from '../record';

/** The id of the nth row the original makes while the recorder holds the clock. */
const id = (count: number) => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;
const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW] = [1, 2, 3, 4].map(id);

const lane = (laneId: string, name: string, role: string | null, position: number, permissionMode: string | null = null) =>
  `INSERT INTO swimlanes (id, name, role, position, permission_mode, created_at) VALUES ('${laneId}', '${name}', ${role === null ? 'NULL' : `'${role}'`}, ${position}, ${permissionMode === null ? 'NULL' : `'${permissionMode}'`}, 't')`;
const action = (actionId: string, type: string, configJson: string) =>
  `INSERT INTO actions (id, name, type, config_json, created_at) VALUES ('${actionId}', '${actionId}', '${type}', '${configJson.replaceAll("'", "''")}', 't')`;
const transition = (transitionId: string, from: string, to: string, actionId: string, order: number) =>
  `INSERT INTO swimlane_transitions VALUES ('${transitionId}', '${from}', '${to}', '${actionId}', ${order})`;
const task = (taskId: string, displayId: number | null, agent: string | null = null) =>
  `INSERT INTO tasks (id, title, swimlane_id, position, display_id, agent, created_at, updated_at) VALUES ('${taskId}', '${taskId}', '${TO_DO}', 0, ${displayId}, ${agent === null ? 'NULL' : `'${agent}'`}, 't', 't')`;
const session = (sessionId: string, taskId: string, more: Record<string, string | number> = {}) => {
  const values: Record<string, string | number> = { id: sessionId, task_id: taskId, session_type: 'claude_agent', command: 'c', cwd: '/repo', started_at: '2026-12-01T00:00:00.000Z', ...more };
  return `INSERT INTO sessions (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map((value) => (typeof value === 'number' ? value : `'${value}'`)).join(', ')})`;
};
const designLeg = (sessionId: string, conversation: string | null, startedAt: string, cost: number, duration: number | null) =>
  `INSERT INTO design_agent_usage (session_id, task_id, conversation_id, agent, model_id, model_display_name, effort, session_started_at, recorded_at, cumulative_cost_usd, cumulative_duration_ms, context_input_tokens, context_output_tokens, tool_call_count, compaction_count)
   VALUES ('${sessionId}', 'task-1', ${conversation === null ? 'NULL' : `'${conversation}'`}, 'claude', 'model', 'Model', NULL, '${startedAt}', 'recorded', ${cost}, ${duration}, 11, 12, 13, 14)`;

const EVERY_INDEX = [
  'idx_tasks_swimlane_position', 'idx_transitions_from_to', 'idx_handoffs_task_id', 'idx_memory_chunks_session', 'idx_memory_chunks_embedded',
  'idx_turn_usage_task', 'idx_turn_usage_session', 'idx_turn_usage_ts', 'idx_turn_usage_agent_type', 'idx_turn_usage_main_session', 'idx_turn_spawn_links_turn',
  'idx_activity_intervals_task', 'idx_activity_intervals_session', 'idx_activity_intervals_started', 'idx_activity_intervals_open',
  'idx_sessions_task_started', 'idx_sessions_task_type_isolation_started', 'idx_sessions_status', 'idx_sessions_agent_session_id',
  'idx_tasks_session_id', 'idx_tasks_external', 'idx_usage_history_session_started_at', 'idx_usage_history_recorded_at', 'idx_usage_history_conversation',
  'idx_column_automations_lookup', 'idx_automation_runs_task', 'idx_automation_runs_automation', 'idx_column_automations_name',
  'idx_task_moves_task', 'idx_task_moves_to_column', 'idx_workflows_state', 'idx_tasks_workflow',
  'idx_task_links_workflow', 'idx_task_links_blocker', 'idx_task_links_blocked', 'idx_task_links_pair', 'idx_design_agent_usage_task',
  'idx_background_calls_started', 'idx_background_calls_task', 'idx_automation_runs_background_call', 'idx_session_typed_messages_session',
  'idx_session_messages_sent_session_id', 'idx_session_messages_sent_task_status',
  'idx_task_issue_links_task', 'idx_task_issue_links_backlog', 'idx_task_issue_links_issue', 'idx_tasks_archived', 'idx_tasks_archived_by_column', 'idx_boards_home',
];
const EVERY_TRIGGER = ['trg_memory_chunks_fts_ai', 'trg_memory_chunks_fts_ad', 'trg_memory_chunks_fts_au', 'trg_memory_chunks_doc_sums_ad', 'trg_memory_chunks_doc_sums_au'];

const PROJECT_CHANGES: string[][] = [
  [],
  // Explicit moves become one from any column. The lowest order of each target and action stays.
  [
    action('action-1', 'send_command', '{}'), action('action-2', 'run_script', '{}'),
    transition('t-1', TO_DO, PLANNING, 'action-1', 4), transition('t-2', EXECUTING, PLANNING, 'action-1', 2),
    transition('t-3', TO_DO, PLANNING, 'action-2', 1), transition('t-4', TO_DO, EXECUTING, 'action-1', 0),
  ],
  // An order that is no whole number stays what it is.
  [action('action-1', 'send_command', '{}'), transition('t-1', TO_DO, PLANNING, 'action-1', 1.5), transition('t-2', TO_DO, EXECUTING, 'action-1', 0), "UPDATE swimlane_transitions SET execution_order = 'first' WHERE id = 't-2'"],
  // One move from any column is there, so the explicit one stays as well.
  [action('action-1', 'send_command', '{}'), transition('t-1', '*', PLANNING, 'action-1', 0), transition('t-2', TO_DO, EXECUTING, 'action-1', 0)],
  // Both passes over the actions that start an agent, and no other type.
  [
    action('both', 'spawn_agent', '{"agent":"claude","promptTemplate":"Do {{title}}","permissionMode":"plan"}'),
    action('agent-only', 'spawn_agent', '{"nonInteractive":true,"agent":"claude"}'),
    action('other-agent', 'spawn_agent', '{"agent":"codex"}'),
    action('malformed', 'spawn_agent', '{"agent":"claude"'),
    action('null', 'spawn_agent', 'null'),
    action('spaced', 'spawn_agent', '{ "agent" : "codex" }'),
    action('number-template', 'spawn_agent', '{"agent":"claude","promptTemplate":7,"permissionMode":"plan"}'),
    action('other-type', 'send_command', '{"agent":"claude","permissionMode":"plan"}'),
  ],
  // A row that does not take its new config is skipped, and the repairs after it still run.
  [
    action('both', 'spawn_agent', '{"agent":"claude","permissionMode":"plan"}'),
    "CREATE TRIGGER actions_stay AFTER UPDATE ON actions BEGIN SELECT RAISE(ABORT, 'no'); END",
    `UPDATE swimlanes SET permission_mode = 'manual' WHERE id = '${PLANNING}'`,
  ],
  // Old permission mode names.
  [
    `UPDATE swimlanes SET permission_mode = 'project-settings' WHERE id = '${TO_DO}'`, `UPDATE swimlanes SET permission_mode = 'manual' WHERE id = '${PLANNING}'`,
    `UPDATE swimlanes SET permission_mode = 'dangerously-skip' WHERE id = '${EXECUTING}'`, `UPDATE swimlanes SET permission_mode = 'bypass-permissions' WHERE id = '${CODE_REVIEW}'`,
    task('task-1', 1),
    session('s-1', 'task-1', { permission_mode: 'bypass-permissions' }), session('s-2', 'task-1', { permission_mode: 'manual' }),
    session('s-3', 'task-1', { permission_mode: 'project-settings' }), session('s-4', 'task-1', { permission_mode: 'dangerously-skip' }),
  ],
  // Old column names and roles.
  [
    lane('lane-1', 'Backlog', 'backlog', 7), lane('lane-2', 'Not Started', 'todo', 8), lane('lane-3', 'Backlog', null, 9),
    lane('lane-4', 'Planning', 'planning', 10, 'plan'), lane('lane-5', 'Mine', 'backlog', 11), lane('lane-6', 'Odd', '', 12), lane('lane-7', 'Case', 'Done', 13),
  ],
  // No column left: the seven come back.
  ['DELETE FROM swimlanes'],
  // The highest task number is worked out again only when it is not there.
  [task('task-1', 41), task('task-2', null), "DELETE FROM project_meta WHERE key = 'display_id_high_water'"],
  [task('task-1', 41), "UPDATE project_meta SET value = '50' WHERE key = 'display_id_high_water'"],
  ["DELETE FROM project_meta"],
  // No usage recorded yet: every session with a cost is written there.
  [
    task('task-1', 1, 'claude'), task('task-2', 2),
    session('exited', 'task-1', { total_cost_usd: 1.25, total_input_tokens: 5, total_output_tokens: 6, total_duration_ms: 7, tool_call_count: 8, model_id: 'm', model_display_name: 'M', lines_added: 1, lines_removed: 2, files_changed: 3, applied_effort: 'high', suspended_at: 'suspended', exited_at: 'exited', agent_session_id: 'conversation' }),
    session('suspended', 'task-2', { total_cost_usd: 2, suspended_at: 'suspended' }),
    session('running', 'task-2', { total_cost_usd: 0 }),
    session('no-cost', 'task-1', { total_input_tokens: 5 }),
  ],
  // Some usage recorded: nothing is written.
  [
    task('task-1', 1), session('s-1', 'task-1', { total_cost_usd: 1.5 }),
    "INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at, total_cost_usd) VALUES ('u-1', 'gone', 'r', 's', 3)",
  ],
  // Design agent sessions missing from the usage. Each keeps only its own share of the running cost.
  [
    "INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at, total_cost_usd, conversation_id, cumulative_cost_usd, cumulative_duration_ms) VALUES ('u-1', 'design-1', 'r', '2026-12-01T00:00:00.000Z', 1.5, 'talk', 1.5, 1000)",
    "INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at, total_cost_usd, conversation_id, cumulative_cost_usd) VALUES ('u-2', 'main', 'r', '2026-12-01T00:00:00.000Z', 9, 'other-talk', 4)",
    designLeg('design-1', 'talk', '2026-12-01T00:00:00.000Z', 1.5, 1000), designLeg('design-2', 'talk', '2026-12-02T00:00:00.000Z', 4, 1800),
    designLeg('design-3', 'talk', '2026-12-02T00:00:00.000Z', 3.5, null), designLeg('design-4', null, '2026-12-03T00:00:00.000Z', 7, 1),
    designLeg('design-5', 'alone', '2026-12-03T00:00:00.000Z', 0.5, 20),
  ],
  // Every Design agent session is in the usage already, so nothing is worked out again.
  [
    "INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at, total_cost_usd, conversation_id, cumulative_cost_usd) VALUES ('u-1', 'design-1', 'r', '2026-12-01T00:00:00.000Z', 99, 'talk', 1.5)",
    designLeg('design-1', 'talk', '2026-12-01T00:00:00.000Z', 1.5, 1000),
  ],
  // No usage at all, with both kinds of session. The ones with a cost are written first.
  [
    task('task-1', 1), session('s-1', 'task-1', { total_cost_usd: 1.5 }),
    designLeg('design-1', 'talk', '2026-12-01T00:00:00.000Z', 2.5, 1000),
  ],
  // Two sessions that began at the same time, and one that reports less than those before it.
  [
    designLeg('design-1', 'talk', '2026-12-01T00:00:00.000Z', 1.5, 1000), designLeg('design-2', 'talk', '2026-12-01T00:00:00.000Z', 4, 1800),
    designLeg('design-3', 'talk', '2026-12-02T00:00:00.000Z', 3, 900),
  ],
  // Every index and trigger the original makes each time comes back.
  [...EVERY_INDEX.map((name) => `DROP INDEX ${name}`), ...EVERY_TRIGGER.map((name) => `DROP TRIGGER ${name}`)],
  // What older versions left is dropped.
  [
    'CREATE INDEX idx_command_terminal_history_ended ON command_terminal_history(ended_at)', 'CREATE INDEX idx_memory_chunks_doc ON memory_chunks(corpus, doc_id, seq)',
    ...['trg_sessions_delete_transcript', 'trg_sessions_delete_memory'].map((name) => `CREATE TRIGGER ${name} AFTER DELETE ON sessions BEGIN DELETE FROM session_transcripts WHERE session_id = old.id; END`),
    ...['trg_memory_chunks_ai', 'trg_memory_chunks_ad', 'trg_memory_chunks_au'].map((name) => `CREATE TRIGGER ${name} AFTER INSERT ON memory_chunks BEGIN DELETE FROM memory_meta; END`),
  ],
  // What the search worker and a newer version add stays.
  ['CREATE INDEX idx_memory_chunks_task ON memory_chunks(task_id)', 'CREATE TABLE memory_vec_conversation (id INTEGER)', 'ALTER TABLE tasks ADD COLUMN later TEXT'],
  // So do columns that refer to other rows or have rules, and a column with no default where the original says `DEFAULT NULL`.
  [
    'ALTER TABLE tasks ADD COLUMN parent_id TEXT REFERENCES tasks(id)', 'ALTER TABLE tasks ADD COLUMN note TEXT COLLATE NOCASE',
    'ALTER TABLE tasks ADD COLUMN score INTEGER CHECK (score > 0)', "ALTER TABLE tasks ADD COLUMN kind TEXT NOT NULL DEFAULT 'plain'",
    'ALTER TABLE sessions DROP COLUMN queued_at', 'ALTER TABLE sessions ADD COLUMN queued_at TEXT',
  ],
  // The changes made once stay made once, whatever the rows look like now.
  [
    task('task-1', 1),
    `INSERT INTO column_automations (id, swimlane_id, name, type, position, config_json, created_at, updated_at, final_line, filter_json) VALUES ('a-1', '${PLANNING}', 'A', 'notify', 0, '{}', 't', 't', '!Ready', '["bug"]')`,
    action('action-1', 'send_command', '{"command":"/go"}'), transition('t-1', '*', PLANNING, 'action-1', 0),
    `UPDATE tasks SET artifacts = '[{"url":"https://claude.ai/a#page-1"},{"url":"https://claude.ai/a#page-2"}]', external_url = 'https://github.com/dev/repo/issues/1'`,
  ],
];


const board = (boardId: string, name: string | null, position: number, isHome: 0 | 1, more: Record<string, string | number> = {}) => {
  const values: Record<string, string | number | null> = { id: boardId, name, position, is_home: isHome, created_at: 't', ...more };
  const text = (value: string | number | null) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${value}'`);
  return `INSERT INTO boards (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map(text).join(', ')})`;
};
const bugfix = board('bugfix', 'Bugfix', 1, 0, { needs_write: 1, unwritten_team_columns: '[{"id":"b-1","name":"To Do"}]' });

const BOARD_CHANGES: string[][] = [
  // A second board stays as it is, with what was never written to the team's file.
  [bugfix, lane('b-1', 'To Do', 'todo', 0), lane('b-2', 'Done', 'done', 1), "UPDATE swimlanes SET board_id = 'bugfix' WHERE id IN ('b-1', 'b-2')"],
  // A column an older version added is on no board. It joins the home board, which need not be the first one.
  [bugfix, 'UPDATE boards SET position = 2 WHERE is_home = 1', lane('b-1', 'Added by 0.74.0', null, 7)],
  // So does one whose board is gone.
  [lane('b-1', 'Left over', null, 7), "UPDATE swimlanes SET board_id = 'gone' WHERE id = 'b-1'"],
  // No board at all, and no home board beside another one.
  ['DELETE FROM boards'],
  ['DELETE FROM boards', bugfix, `UPDATE swimlanes SET board_id = 'bugfix' WHERE id = '${PLANNING}'`],
  // No column left: the seven come back, on the home board.
  [bugfix, 'DELETE FROM swimlanes'],
  // A file without the table, and one with the table and without the column.
  ['DROP TABLE boards'],
  ['DROP INDEX idx_boards_home', 'ALTER TABLE swimlanes DROP COLUMN board_id'],
];

interface Recorded {
  cases: Array<{ output: { objects: Array<{ name: string; sql: string | null }>; rows: Record<string, Array<Record<string, string | number | null>>> } }>;
}

/** A file as 0.74.0 left it, opened by this version. */
function fileOf074(name: 'create-project' | 'upgrade-project') {
  const left = (name === 'create-project' ? madeBy074 : updatedBy074) as unknown as Recorded;
  const { objects: stored, rows } = left.cases[0].output;
  const madeBySqlite = (object: string) => object.startsWith('sqlite_') || object.startsWith('memory_chunks_fts');
  const db = new Database(':memory:');
  db.exec('PRAGMA foreign_keys = OFF');
  for (const { name: object, sql } of stored) if (sql !== null && (!madeBySqlite(object) || object === 'memory_chunks_fts')) db.exec(sql);
  for (const [table, list] of Object.entries(rows).filter(([table]) => !madeBySqlite(table))) {
    for (const row of list) {
      const columns = Object.keys(row);
      db.prepare(`INSERT INTO "${table}" (${columns.map((column) => `"${column}"`).join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`).run(...Object.values(row));
    }
  }
  runProjectMigrations(db);
  return { objects: objects(db), rows: filledRows(db) };
}

export default {
  'create-project': { call: created(runProjectMigrations), inputs: [[]], now: NOW },
  'open-project-again': { call: openedAgain(runProjectMigrations), inputs: [...PROJECT_CHANGES, ...BOARD_CHANGES].map((changes) => [changes]), now: NOW },
  'open-file-of-older-version': { call: fileOf074, inputs: [['create-project'], ['upgrade-project']], now: NOW },
};
