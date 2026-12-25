import { app, note, orGone } from '../../../record/app';

export function workflowOfTask(task: { workflow_id: string }, projectId: string): unknown {
  note({ workflowOf: task.workflow_id, in: projectId });
  return orGone(app.world.finished?.[task.workflow_id] ?? null);
}

export const isRunningWorkflowStepTask = (projectId: string, taskId: string): boolean => app.world.runningSteps?.includes(`${projectId}/${taskId}`) ?? false;
