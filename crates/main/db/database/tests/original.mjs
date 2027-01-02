// The app's own database code, on its own driver, for tests/original.rs. It is JavaScript because it runs
// the original in Node.
//
//   node original.mjs <work folder> <global|project> <database file> open     open it as the app does
//   node original.mjs <work folder> <global|project> <database file> write    then write beside the port
//
// `src/main/db/database.ts` is not called: it makes a folder in the daily app's data folder, whatever
// else it is told. This runs the same settings and migrations on the file it is given.
import esbuild from 'esbuild';
import { createRequire } from 'node:module';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const [workFolder, kind, file, action] = process.argv.slice(2);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..', '..');
const bundle = path.join(workFolder, `original-${process.pid}.cjs`);

esbuild.buildSync({
  stdin: {
    contents: `
      export { runGlobalMigrations, runProjectMigrations } from './src/main/db/migrations';
      export { writeTransaction } from './src/main/db/transaction';`,
    resolveDir: root,
  },
  outfile: bundle,
  bundle: true,
  platform: 'node',
  format: 'cjs',
  tsconfig: path.join(root, 'tsconfig.json'),
  external: ['electron', 'better-sqlite3'],
});
const Database = createRequire(path.join(root, 'package.json'))('better-sqlite3');
const { runGlobalMigrations, runProjectMigrations, writeTransaction } = createRequire(import.meta.url)(bundle);

const db = new Database(file);
db.pragma('busy_timeout = 5000');
db.pragma('journal_mode = WAL');
db.pragma('foreign_keys = ON');
if (kind === 'project') {
  db.pragma('journal_size_limit = 67108864');
  db.pragma('wal_autocheckpoint = 1000');
  runProjectMigrations(db);
} else {
  runGlobalMigrations(db);
}

if (action === 'open') {
  const names = [
    'analysis_limit', 'auto_vacuum', 'automatic_index', 'busy_timeout', 'cache_size', 'cache_spill', 'cell_size_check', 'defer_foreign_keys',
    'encoding', 'foreign_keys', 'fullfsync', 'journal_mode', 'journal_size_limit', 'legacy_alter_table', 'locking_mode', 'max_page_count',
    'mmap_size', 'page_size', 'recursive_triggers', 'reverse_unordered_selects', 'secure_delete', 'synchronous', 'temp_store', 'threads',
    'trusted_schema', 'user_version', 'application_id', 'wal_autocheckpoint',
  ];
  let doubleQuotedText = true;
  try {
    db.prepare('SELECT "no such column"');
  } catch {
    doubleQuotedText = false;
  }
  console.log(JSON.stringify({ pragmas: Object.fromEntries(names.map((name) => [name, db.pragma(name, { simple: true })])), doubleQuotedText }));
}

if (action === 'write') {
  console.log('ready');
  await new Promise((resolve) => readline.createInterface({ input: process.stdin }).once('line', resolve));
  const write = writeTransaction(db, (id) => {
    const { value } = db.prepare("SELECT value FROM project_meta WHERE key = 'display_id_high_water'").get();
    db.prepare("UPDATE project_meta SET value = ? WHERE key = 'display_id_high_water'").run(String(Number(value) + 1));
    db.prepare("INSERT INTO backlog_tasks (id, title, position, created_at, updated_at) VALUES (?, 'app', ?, 't', 't')").run(id, Number(value));
  });
  const fromPort = db.prepare("SELECT COUNT(*) AS count FROM backlog_tasks WHERE title = 'port'");
  const deadline = Date.now() + 30_000;
  write('app-0');
  let written = 1;
  // Go on until the port has written beside this, so the two really overlap. What it wrote before the first row here is no part of that.
  const before = fromPort.get().count;
  while (written < 300 || fromPort.get().count < before + 50) {
    if (Date.now() > deadline) throw new Error('the port wrote nothing for 30 seconds');
    write(`app-${written}`);
    written += 1;
  }
  console.log(written);
  process.stdin.destroy();
}
db.close();
