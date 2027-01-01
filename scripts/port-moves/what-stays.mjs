/** What an installed app of Electron left behind, for the trials on all systems. */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { PAUSED, phoneFiles, WAITS } from './old-app.mjs';

/** What the person had, as it lies on the disk. */
export function hasAll(data, made) {
  const database = new DatabaseSync(path.join(data, 'projects', `${made.project}.db`), { readOnly: true });
  const tasks = database.prepare('SELECT title FROM tasks ORDER BY title').all().map(({ title }) => title);
  const sessions = database.prepare('SELECT id, task_id, status FROM sessions').all().map((row) => ({ ...row }));
  database.close();
  assert.deepEqual(tasks, [WAITS, PAUSED].sort());
  assert.deepEqual(sessions, [{ id: made.session, task_id: made.task, status: 'suspended' }]);
  assert.equal(JSON.parse(fs.readFileSync(path.join(data, 'config.json'), 'utf8')).showTaskPriority, false, 'the setting');
  if (made.phoneFiles) assert.deepEqual(phoneFiles(data), made.phoneFiles, 'the files of the phone');
}
