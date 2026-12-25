import { app, rowsOf } from '../../../../record/app';

export class SessionRepository {
  constructor(private readonly projectId: string) {}
  getSummaryForTask(taskId: string): unknown {
    rowsOf(this.projectId, app.world.tasks);
    return app.world.summaries?.[taskId] ?? null;
  }
}
