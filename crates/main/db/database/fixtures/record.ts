// Records what 0.74.0 leaves in an empty database, and what it does again each time it opens one. What later versions do to a
// project is in newer/record.ts.
import Database from 'better-sqlite3';
import { runGlobalMigrations, runProjectMigrations } from '../../../../../src/main/db/migrations';
import { migrateSpawnAgentConfig } from '../../../../../src/main/db/migrations/spawn-agent-config-migration';
import { OLD_BOARD_TABLES } from './old-board';

export const NOW = '2026-12-23T09:08:07.654Z';

interface StoredObject {
  type: string;
  name: string;
  tbl_name: string;
  sql: string | null;
}

export function objects(db: Database.Database): StoredObject[] {
  return db.prepare('SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY rowid').all() as StoredObject[];
}

/** Every row of every table, the full-text index's own tables included. */
function rows(db: Database.Database): Record<string, unknown[]> {
  const tables = objects(db).filter((stored) => stored.type === 'table').map((stored) => stored.name);
  return Object.fromEntries(tables.map((table) => [table, db.prepare(`SELECT * FROM "${table}"`).all()]));
}

export function filledRows(db: Database.Database): Record<string, unknown[]> {
  return Object.fromEntries(Object.entries(rows(db)).filter(([, stored]) => stored.length > 0));
}

export function created(migrate: (db: Database.Database) => void) {
  return () => {
    const db = new Database(':memory:');
    migrate(db);
    return { objects: objects(db), rows: rows(db) };
  };
}

/** Make a database, change it, and open it again. The names are sorted, because an index made again is listed
 *  last, and where it is listed changes nothing. */
export function openedAgain(migrate: (db: Database.Database) => void) {
  return (changes: string[]) => {
    const db = new Database(':memory:');
    migrate(db);
    for (const change of changes) db.exec(change);
    migrate(db);
    return { objects: objects(db).map((stored) => `${stored.type} ${stored.name}`).sort(), rows: filledRows(db) };
  };
}

/** A board of an old version, updated by 0.74.0. */
function upgraded(tables: string, changes: string[]) {
  const db = new Database(':memory:');
  db.exec(tables);
  for (const change of changes) db.exec(change);
  runProjectMigrations(db);
  return { objects: objects(db), rows: filledRows(db) };
}

/** One row of `actions`, as the pass over that table changes it. Null leaves the row alone. */
function rewrittenConfig(configJson: string): string | null {
  try {
    const { config, changed } = migrateSpawnAgentConfig(JSON.parse(configJson));
    return changed ? JSON.stringify(config) : null;
  } catch {
    return null;
  }
}

const OLD_BOARD_ROWS = [
  "INSERT INTO swimlanes (id, name, role, position, permission_mode, auto_spawn, created_at) VALUES ('old-1', 'Backlog', 'backlog', 0, NULL, 0, 't'), ('old-2', 'Planning', NULL, 1, 'plan', 1, 't'), ('old-3', 'Done', 'done', 2, NULL, 0, 't')",
  "INSERT INTO actions VALUES ('start', 'Start Planning Agent', 'spawn_agent', '{\"agent\":\"claude\",\"promptTemplate\":\"{{title}}{{description}}{{attachments}}\"}', 't'), ('kill', 'Kill Session', 'kill_session', '{}', 't')",
  "INSERT INTO swimlane_transitions VALUES ('t-1', '*', 'old-2', 'kill', 0), ('t-2', '*', 'old-2', 'start', 1)",
  "INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at) VALUES ('task-1', 'Café 🚀', 'old-2', 0, 7, 't', 't')",
  "INSERT INTO sessions (id, task_id, session_type, claude_session_id, command, cwd, started_at, total_cost_usd) VALUES ('s-1', 'task-1', 'claude_agent', 'talk', 'c', '/repo', 's', 1.5)",
];

const CONFIGS = [
  '{}', '{"promptTemplate":""}', '{"promptTemplate":"Do it"}', '{"promptTemplate":"Do it{{attachments}}"}',
  '{"permissionMode":"plan"}', '{"permissionMode":null,"agent":"codex"}', '{"promptTemplate":"Task: {{title}} now"}',
  '{"promptTemplate":"{{title}}{{description}}{{attachments}}"}', '{"promptTemplate":"{{title}}{{description}}"}',
  '{"promptTemplate":"{{task_xml}}{{attachments}}"}', '{"promptTemplate":null,"permissionMode":"x"}', '{"promptTemplate":0,"permissionMode":"x"}',
  '{"promptTemplate":7,"permissionMode":"x"}', '{"promptTemplate":{},"permissionMode":"x"}', '{"promptTemplate":true,"permissionMode":"x"}', '{"promptTemplate":false,"permissionMode":"x"}',
  '{"z":1.0,"a":{"b":[2.50,-0,1e3,9007199254740993]},"permissionMode":"x","m":"caf\\u00e9 \\ud83d\\ude80 \\u0007\\n"}',
  '{"n":[9007199254740995,-9007199254740995,12345678901234567890,-1234567890123456789,1e16,0.00001,0.1],"permissionMode":"x"}',
  '{"n":[123456789012345678901,1e20,1e21,-1.5e21,1.7976931348623157e308,0.000001,0.0000015,0.0000001,-1.5e-7,5e-324,-0.0],"permissionMode":"x"}',
  '{"b":1,"b":2,"permissionMode":"x"}', '', 'null', '[]', '"text"', '7', '{"promptTemplate":"cut',
];

export default {
  'create-global': { call: created(runGlobalMigrations), inputs: [[]], now: NOW },
  'create-project': { call: created(runProjectMigrations), inputs: [[]], now: NOW },
  'open-global-again': {
    call: openedAgain(runGlobalMigrations),
    inputs: [
      [[]],
      [['DROP INDEX idx_dev_ports_project', 'DROP INDEX idx_dev_ports_task', 'DROP INDEX idx_agent_accounts_agent', "INSERT INTO projects (id, name, path, last_opened, created_at) VALUES ('p-1', 'Sample', '/repo', 't', 't')"]],
    ],
    now: NOW,
  },
  'upgrade-project': { call: upgraded, inputs: [[OLD_BOARD_TABLES, OLD_BOARD_ROWS]], now: NOW },
  'spawn-agent-config': { call: rewrittenConfig, inputs: CONFIGS.map((config) => [config]) },
};
