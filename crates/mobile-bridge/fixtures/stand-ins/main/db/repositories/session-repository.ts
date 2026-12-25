import { app, rowsOf } from '../../../../record/app';

export class SessionRepository {
  constructor(private readonly projectId: string) {}
  findByAnyId(sessionId: string): unknown {
    return rowsOf(this.projectId, app.world.ran).find((id) => id === sessionId);
  }
  getSummaryForTask(taskId: string): unknown {
    rowsOf(this.projectId, app.world.tasks);
    return app.world.summaries?.[taskId] ?? null;
  }
}
