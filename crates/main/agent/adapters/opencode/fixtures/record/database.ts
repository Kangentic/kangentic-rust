// The originals load better-sqlite3 with a require() the recorder does not see. This hands them the recorder's own
// SQLite, holding what `sql` made, whatever path they open.
import Module from 'node:module';
import Database from 'better-sqlite3';

interface Loader { _load: (name: string, ...rest: unknown[]) => unknown }
type Handle = Pick<InstanceType<typeof Database>, 'prepare' | 'exec' | 'transaction' | 'pragma'> & { close: () => void };

let current: Handle | null = null;
const loader = Module as unknown as Loader;
const load = loader._load.bind(Module);
loader._load = (name, ...rest) => (name === 'better-sqlite3'
  ? function OpenedDatabase() {
    if (!current) throw new Error('no database is open');
    return current;
  }
  : load(name, ...rest));

type Store = InstanceType<typeof Database>;

function open(sql: string[]): Store {
  const database = new Database(':memory:');
  for (const statement of sql) database.exec(statement);
  current = {
    prepare: ((text: string) => database.prepare(text)) as Handle['prepare'],
    exec: (text: string) => database.exec(text),
    transaction: ((work: () => unknown) => database.transaction(work)) as Handle['transaction'],
    pragma: ((text: string) => database.pragma(text)) as Handle['pragma'],
    close: () => undefined,
  };
  return database;
}

function close(database: Store): void {
  current = null;
  database.close();
}

export function withStore<Value>(sql: string[], run: () => Value): Value {
  const database = open(sql);
  try { return run(); } finally { close(database); }
}

/** For an original that waits, and for a recording that uses the database itself. */
export async function withStoreLater<Value>(sql: string[], run: (database: Store) => Promise<Value>): Promise<Value> {
  const database = open(sql);
  try { return await run(database); } finally { close(database); }
}
export type SqlValue = string | number | null;

export function insert(table: string, row: Record<string, SqlValue>): string {
  const literals = Object.values(row).map((value) => (typeof value === 'string' ? `'${value.replaceAll("'", "''")}'` : String(value)));
  return `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${literals.join(', ')})`;
}
