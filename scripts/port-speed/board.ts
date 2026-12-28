// The project database that parts of the original read. The first half that runs makes board.db of the rows in
// board.json, with its own tables, and every later run of either half copies that file. The port's half is
// crates/main/db/database/examples/board/mod.rs.
import fs from 'node:fs';
import path from 'node:path';
import type Database from 'better-sqlite3';
import { closeProjectDb, configureProjectDbAccess, getProjectDb } from '../../src/main/db/database';
import { inputFolder, read } from './kit';

/** A new folder below the throwaway home. */
export const newFolder = (): string => fs.mkdtempSync(path.join(process.env.PORT_SPEED_HOME ?? '', 'original-'));

function makeBoard(projects: string): void {
  const database: Database.Database = getProjectDb('board');
  database.exec('DELETE FROM swimlanes');
  const rows = JSON.parse(read('board.json')) as Record<string, Array<Record<string, string | number | null>>>;
  database.transaction(() => {
    for (const [table, records] of Object.entries(rows)) for (const record of records) {
      const columns = Object.keys(record);
      database.prepare(`INSERT INTO ${table} (${columns.join(', ')}) VALUES (${columns.map(() => '?').join(', ')})`).run(...Object.values(record));
    }
  })();
  closeProjectDb('board');
  // Opening it again fills the table of past usage, which the app does once.
  getProjectDb('board');
  closeProjectDb('board');
  fs.copyFileSync(path.join(projects, 'board.db'), path.join(inputFolder, 'board.db'));
}

/** Puts a copy of the board in a new folder, where `getProjectDb('board')` finds it. */
export function placeBoard(): string {
  const projects = newFolder();
  configureProjectDbAccess({ projectsDir: projects, migrate: true });
  const made = path.join(inputFolder, 'board.db');
  if (fs.existsSync(made)) fs.copyFileSync(made, path.join(projects, 'board.db'));
  else makeBoard(projects);
  return projects;
}
