// Deletes the row alone. What else happens in that moment comes from the step `tasks` of `record.ts`.
import { getProjectDb } from '../../../../../../../../../src/main/db/database';
import { TaskRepository } from '../../../../../../../../../src/main/db/repositories/task-repository';

export async function deleteTaskWithCleanup(_context: unknown, projectId: string, _path: string, taskId: string, onlyIf: (task: unknown) => boolean): Promise<boolean> {
  const { boardTasks } = globalThis as unknown as { boardTasks: { agents?: string[]; during?: Record<string, { sql?: string; agents?: string[]; fails?: string }> } };
  const during = boardTasks.during?.[taskId] ?? {};
  const db = getProjectDb(projectId);
  if (during.sql) db.exec(during.sql);
  if (during.agents) boardTasks.agents = during.agents;
  const task = new TaskRepository(db).getById(taskId);
  if (task && !onlyIf(task)) return false;
  if (during.fails) throw new Error(during.fails);
  db.prepare('DELETE FROM tasks WHERE id = ?').run(taskId);
  return true;
}
