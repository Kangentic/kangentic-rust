import { app, note, rowsOf } from '../../../record/app';

export function listWorkflowSummaries(_context: unknown, homeProjectId: string): unknown[] {
  note({ summariesOf: homeProjectId });
  return rowsOf(homeProjectId, app.world.workflows);
}
