// Making and opening the app's databases, migrations included. Every case closes what it opened, and the last to
// close a file writes its log back, so that is in the time of both.
import fs from 'node:fs';
import path from 'node:path';
import type Database from 'better-sqlite3';
import { closeProjectDb, getGlobalDb, getProjectDb, resetGlobalDb } from '../../../src/main/db/database';
import { PATHS } from '../../../src/main/config/paths';
import { placeBoard } from '../board';
import { caseFrom, inputFolder, once, speedCase } from '../kit';

/** Puts a copy of the global database into the data folder. The first half that runs makes it. */
function placeGlobal(): void {
  const made = path.join(inputFolder, 'index.db');
  const here = path.join(PATHS.configDir, 'index.db');
  fs.mkdirSync(PATHS.configDir, { recursive: true });
  if (fs.existsSync(made)) { fs.copyFileSync(made, here); return; }
  getGlobalDb();
  resetGlobalDb();
  fs.copyFileSync(here, made);
}

/** How many tables, indexes and triggers a database has, and how many rows one of its tables. */
const held = (database: Database.Database, table: string): string => (database.prepare(`SELECT (SELECT count(*) FROM sqlite_master) || ' ' || (SELECT count(*) FROM ${table}) AS held`).get() as { held: string }).held;
const inGlobal = (): string => { const text = held(getGlobalDb(), 'projects'); resetGlobalDb(); return text; };
const inProject = (id: string, table: string): string => { const text = held(getProjectDb(id), table); closeProjectDb(id); return text; };
const openGlobal = (): void => { getGlobalDb(); resetGlobalDb(); };
const openProject = (id: string): string => { getProjectDb(id); closeProjectDb(id); return id; };

placeBoard();
placeGlobal();

export default (async (): Promise<void> => {
  await once('open and close the global database, the first in the process', openGlobal, inGlobal);
  await once('open and close a board of 2,000 tasks, the first in the process', () => openProject('board'), (id) => inProject(id, 'tasks'));
  await once('make and close a project database, the first in the process', () => openProject('first'), (id) => inProject(id, 'swimlanes'));
  await speedCase('open and close the global database', openGlobal, inGlobal);
  await speedCase('open and close a board of 2,000 tasks', () => openProject('board'), (id) => inProject(id, 'tasks'));
  let made = 0;
  await caseFrom('make and close a project database', () => { made += 1; return `new-${made}`; }, openProject, (id) => inProject(id, 'swimlanes'));
})();
