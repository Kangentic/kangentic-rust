/** What an installed 0.74.0 left behind, for the trials on Windows and macOS. In the container of Linux the app itself is asked. */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { readDatabase } from '../port-tools/stored.mjs';
import { PAUSED, phoneFiles, WAITS } from './old-app.mjs';

/** What the person had, as it lies on the disk. */
export function hasAll(data, made) {
  const file = path.join(data, 'projects', `${made.project}.db`);
  const { tasks, sessions } = readDatabase(file, (database) => ({
    tasks: database.prepare('SELECT title FROM tasks ORDER BY title').all().map(({ title }) => title),
    sessions: database.prepare('SELECT id, task_id, status FROM sessions').all().map((row) => ({ ...row })),
  }));
  assert.deepEqual(tasks, [WAITS, PAUSED].sort());
  assert.deepEqual(sessions, [{ id: made.session, task_id: made.task, status: 'suspended' }]);
  assert.equal(JSON.parse(fs.readFileSync(path.join(data, 'config.json'), 'utf8')).showTaskPriority, false, 'the setting');
  if (made.phoneFiles) assert.deepEqual(phoneFiles(data), made.phoneFiles, 'the files of the phone');
}
