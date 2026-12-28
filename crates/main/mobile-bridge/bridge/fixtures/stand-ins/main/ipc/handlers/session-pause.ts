import { note, untilCertain } from '../../../../record/app';

export const pauseTaskSession = async (_context: unknown, taskId: string, options: { projectId: string; onAccepted: () => void }): Promise<unknown> => {
  note({ pauses: taskId, of: options.projectId });
  return untilCertain(options.onAccepted);
};
