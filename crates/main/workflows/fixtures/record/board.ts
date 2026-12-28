// The default board, with an id that reads as each column's name.
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../../src/main/db/migrations';
import { SwimlaneRepository } from '../../../../../src/main/db/repositories/swimlane-repository';
import type { Swimlane } from '../../../../../src/shared/types';

export const slug = (name: string) => name.toLowerCase().replace(/\s+/g, '-');

/** The columns of a new board, and one that is archived. */
export function defaultBoard(): Swimlane[] {
  const db = new Database(':memory:');
  try {
    runProjectMigrations(db);
    const stored = new SwimlaneRepository(db).list();
    const text = stored.reduce((json, column) => json.replaceAll(column.id, slug(column.name)), JSON.stringify(stored));
    const columns = (JSON.parse(text) as Swimlane[]).map((column) => ({ ...column, created_at: 't' }));
    return [...columns, { ...columns[2], id: 'archived', name: 'Archived', position: 50, is_archived: true }];
  } finally {
    db.close();
  }
}

export const board = defaultBoard();

export function columnOf(columnId: string): Swimlane {
  const column = board.find((candidate) => candidate.id === columnId);
  if (!column) throw new TypeError(`The board has no column ${columnId}.`);
  return column;
}

/** The route of a task that visits these columns. */
export const route = (start: string | null = null, last: string | null = null, skipped: string[] = []) =>
  ({ route_start_swimlane_id: start, route_last_swimlane_id: last, skipped_swimlane_ids: skipped });
