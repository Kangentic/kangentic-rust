import { app } from '../../../record/app';

export const isWorkflowTaskStopped = (_context: unknown, task: { id: string }, lane: { id: string }): boolean =>
  app.world.stopped?.includes(`${task.id} in ${lane.id}`) ?? false;

/** Only whether there is a refusal is read. */
export const checkWorkflowMove = (_context: unknown, move: { task: { id: string }; toSwimlaneId: string }): string | null =>
  app.world.locked?.includes(`${move.task.id} to ${move.toSwimlaneId}`) ? 'The workflow refuses it.' : null;
