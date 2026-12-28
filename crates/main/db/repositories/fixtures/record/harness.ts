// Runs a list of calls on one database, and records what each answered and what it left in the tables.
import { mock } from 'node:test';
import Database from 'better-sqlite3';
import { PATHS } from '../../../../../../src/main/config/paths';
import { getGlobalDb, resetGlobalDb } from '../../../../../../src/main/db/database';
import { dbReporter } from '../../../../../../src/main/db/db-report';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { repositoryLookupChain } from '../../../../../../src/main/shared/project-roots';

/** The clock when a list of calls begins. The call `at` moves it. */
export const NOW = '2026-12-23T09:08:07.654Z';

/** The id of the nth row the original makes. A project's database starts with seven columns, so its first new row is 8. */
export const id = (count: number) => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;

/** The columns of a new board. */
export const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTS, SHIP_IT, DONE] = [1, 2, 3, 4, 5, 6, 7].map(id);

/** A method and its arguments. `sql` and `at` prepare what follows, and are not recorded. */
export type Call = [method: string, ...values: unknown[]];

type Row = Record<string, unknown>;
type Tables = Map<string, Map<number, Row>>;

function tables(db: Database.Database): Tables {
  const names = db
    .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%' ORDER BY name")
    .all() as Array<{ name: string }>;
  return new Map(names.map(({ name }) => {
    const rows = db.prepare(`SELECT rowid AS row_number, * FROM "${name}"`).all() as Array<Row & { row_number: number }>;
    return [name, new Map(rows.map(({ row_number, ...row }) => [row_number, row]))];
  }));
}

/** What a call changed: per table, each row's number with its changed columns. A new row has every column that is
 *  not null, and a deleted one is null. */
function changes(before: Tables, after: Tables): Record<string, Array<[number, Row | null]>> {
  const changed: Record<string, Array<[number, Row | null]>> = {};
  for (const [table, rows] of after) {
    const old = before.get(table) ?? new Map<number, Row>();
    const list: Array<[number, Row | null]> = [];
    for (const number of [...new Set([...old.keys(), ...rows.keys()])].sort((left, right) => left - right)) {
      const [was, is] = [old.get(number), rows.get(number)];
      if (!is) list.push([number, null]);
      else {
        const columns = Object.entries(is).filter(([column, value]) => JSON.stringify(value) !== JSON.stringify(was?.[column] ?? null));
        if (columns.length > 0) list.push([number, Object.fromEntries(columns)]);
      }
    }
    if (list.length > 0) changed[table] = list;
  }
  return changed;
}

/** Plain data with its keys in order. The port's types fix an order of their own, which `shared-types` proves. */
function sorted(value: unknown): unknown {
  if (value instanceof Set) return [...value].map(sorted);
  if (value instanceof Map) return [...value].map(sorted);
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

/** `make` gives the methods for a database. They push what they ask of the rest of the app to `asked`. */
function replay(open: () => Database.Database, make: (db: Database.Database, asked: unknown[]) => object) {
  return (calls: Call[]) => {
    const db = open();
    const asked: unknown[] = [];
    const methods = make(db, asked) as Record<string, (...values: unknown[]) => unknown>;
    let before = tables(db);
    const recorded: unknown[] = [];
    for (const [method, ...values] of calls) {
      if (method === 'sql') {
        for (const statement of values) db.exec(String(statement));
        before = tables(db);
        continue;
      }
      if (method === 'at') {
        mock.timers.setTime(Date.parse(String(values[0])));
        continue;
      }
      asked.length = 0;
      const entry: Record<string, unknown> = {};
      try {
        const answer = methods[method](...values);
        if (answer !== undefined && answer !== null) entry.answer = answer;
      } catch (error) {
        if (!(error instanceof Error) || error instanceof TypeError || error instanceof ReferenceError) throw error;
        entry.threw = [error.name, error.message];
      }
      if (asked.length > 0) entry.asked = [...asked];
      const after = tables(db);
      const changed = changes(before, after);
      if (Object.keys(changed).length > 0) entry.changed = changed;
      before = after;
      recorded.push(sorted(entry));
    }
    return recorded;
  };
}

export function onProject(make: (db: Database.Database, asked: unknown[]) => object) {
  return replay(() => {
    const db = new Database(':memory:');
    db.pragma('foreign_keys = ON');
    runProjectMigrations(db);
    return db;
  }, make);
}

/** The original opens the global database itself, so its path is changed to one in memory. */
Object.defineProperty(PATHS, 'globalDb', { value: ':memory:' });

export function onGlobal(make: (db: Database.Database, asked: unknown[]) => object) {
  return replay(() => {
    resetGlobalDb();
    return getGlobalDb();
  }, make);
}

const literal = (value: unknown) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);

/** An INSERT for a row that a call needs. */
export function row(table: string, values: Row): string {
  return `INSERT INTO ${table} (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map(literal).join(', ')})`;
}

/** An INSERT for a task. */
export const task = (taskId: string, values: Row = {}) =>
  row('tasks', { id: taskId, title: taskId, swimlane_id: TO_DO, position: 0, created_at: 't', updated_at: 't', ...values });

/** An INSERT for a session. */
export const session = (sessionId: string, taskId: string, values: Row = {}) =>
  row('sessions', { id: sessionId, task_id: taskId, session_type: 'claude_agent', command: 'claude', cwd: '/repo', started_at: '2026-12-01T00:00:00.000Z', ...values });

/** A failure the original reports. Its own reporter would send it. */
export function noteReports(asked: unknown[]) {
  Object.assign(dbReporter, {
    report: (error: Error, options: { tags: { stage: string } }) => // Each JSON reader words its errors its own way.
      asked.push(['reported', options.tags.stage, error instanceof SyntaxError ? 'not JSON' : error.message]),
  });
}

/** A repository with methods of the recording's own, for arguments that are not plain data. */
export function withMethods<Repository extends object>(repository: Repository, methods: Record<string, (repository: Repository, ...values: unknown[]) => unknown>): object {
  return new Proxy(repository, {
    get: (target, method: string) => (...values: unknown[]) =>
      (Object.hasOwn(methods, method) ? methods[method](target, ...values) : (target as unknown as Record<string, (...values: unknown[]) => unknown>)[method](...values)),
  });
}

/** A recording of lists of calls on a project's database. */
export const projectCalls = (make: (db: Database.Database, asked: unknown[]) => object, lists: Call[][]) =>
  ({ call: onProject(make), inputs: lists.map((calls) => [calls]), now: NOW });

/** A recording of lists of calls on the global database. */
export const globalCalls = (make: (db: Database.Database, asked: unknown[]) => object, lists: Call[][]) =>
  ({
    call: async (calls: Call[]) => {
      const recorded = onGlobal(make)(calls);
      // The original looks for each new project's repository after the call. No file is there to find.
      await repositoryLookupChain;
      return recorded;
    },
    inputs: lists.map((calls) => [calls]),
    now: NOW,
    files: {},
  });
