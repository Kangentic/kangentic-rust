import { app, rowsOf } from '../../../../record/app';

export class BacklogRepository {
  constructor(private readonly projectId: string) {}
  list(): unknown[] { return rowsOf(this.projectId, app.world.backlog); }
}
