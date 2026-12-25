// Reads and writes of a board of 2,000 tasks, each with a session, through the app's own SQLite.
import { closeProjectDb, getProjectDb } from '../../../src/main/db/database';
import { AttachmentRepository } from '../../../src/main/db/repositories/attachment-repository';
import { SessionRepository } from '../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../src/main/db/repositories/task-repository';
import type { Task } from '../../../src/shared/types';
import { placeBoard } from '../board';
import { caseFrom, speedCase } from '../kit';

/** A row as JSON with its keys in order. A missing value and null are one here, as they are in the database. */
const sorted = (row: object | undefined): string => JSON.stringify(Object.fromEntries(Object.entries(row ?? {}).filter(([, value]) => value !== null && value !== undefined).sort(([one], [other]) => (one < other ? -1 : 1))));
/** How many rows, and all of the first and the last one. */
const ends = (rows: object[]): string => `${rows.length} ${sorted(rows[0])} ${sorted(rows[rows.length - 1])}`;
const written = (task: Task): string => `${task.title} ${task.description} ${JSON.stringify(task.labels)}`;

placeBoard();
const database = getProjectDb('board');
const tasks = new TaskRepository(database);
const swimlanes = new SwimlaneRepository(database);
const sessions = new SessionRepository(database);
const attachments = new AttachmentRepository(database);
// The first call prepares its statement, and the kit sizes its groups by the first call it sees.
void [swimlanes.list(), attachments.list('task-7'), tasks.getById('task-1234')];

export default (async (): Promise<void> => {
  await speedCase('list the 2,000 tasks of a board', () => tasks.list(), ends);
  await speedCase('list the tasks of one column', () => tasks.list('lane-3'), ends);
  await speedCase('list the 7 columns', () => swimlanes.list(), ends);
  await speedCase('list all 2,000 sessions', () => sessions.listAll(), ends);
  await speedCase("list a task's attachments", () => attachments.list('task-7'), ends);
  await speedCase('one task by its id', () => tasks.getById('task-1234'), sorted);

  const description = 'What the task is about, in some words. '.repeat(8);
  await caseFrom('create a task', () => ({ title: 'A new task', description, swimlane_id: 'lane-0', labels: ['port'], priority: 2 }), (input) => tasks.create(input), written);
  await caseFrom('update a task', () => ({ id: 'task-1234', title: 'Another title', description, priority: 1 }), (input) => tasks.update(input), written);
  closeProjectDb('board');
})();
