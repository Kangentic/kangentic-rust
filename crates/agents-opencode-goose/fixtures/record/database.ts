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

export function withStore<Value>(sql: string[], run: () => Value, left?: (database: InstanceType<typeof Database>) => unknown): Value | unknown {
  const database = new Database(':memory:');
  for (const statement of sql) database.exec(statement);
  current = {
    prepare: ((text: string) => database.prepare(text)) as Handle['prepare'],
    exec: (text: string) => database.exec(text),
    transaction: ((work: () => unknown) => database.transaction(work)) as Handle['transaction'],
    pragma: ((text: string) => database.pragma(text)) as Handle['pragma'],
    close: () => undefined,
  };
  try {
    const answer = run();
    return left ? { answer, left: left(database) } : answer;
  } finally {
    current = null;
    database.close();
  }
}

export type SqlValue = string | number | null;

export function insert(table: string, row: Record<string, SqlValue>): string {
  const literals = Object.values(row).map((value) => (typeof value === 'string' ? `'${value.replaceAll("'", "''")}'` : String(value)));
  return `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${literals.join(', ')})`;
}
