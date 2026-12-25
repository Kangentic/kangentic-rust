import { later, note } from '../../../record/app';

export const listTaskPrChecks = (_context: unknown, taskId: string, projectId: string): Promise<unknown> => {
  note({ listsChecksOf: taskId, in: projectId });
  return later();
};
export const sendFailedPrChecks = (_context: unknown, taskId: string, projectId: string): Promise<unknown> => {
  note({ sendsChecksOf: taskId, in: projectId });
  return later();
};
