import { app } from '../../../record/app';

export const isWorkflowTaskStopped = (_context: unknown, task: { id: string }, lane: { id: string }): boolean =>
  app.world.stopped?.includes(`${task.id} in ${lane.id}`) ?? false;
