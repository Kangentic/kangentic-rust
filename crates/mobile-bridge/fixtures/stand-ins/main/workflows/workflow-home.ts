import { app, note, orGone } from '../../../record/app';

export function workflowOfTask(task: { workflow_id: string }, projectId: string): unknown {
  note({ workflowOf: task.workflow_id, in: projectId });
  return orGone(app.world.finished?.[task.workflow_id] ?? null);
}
