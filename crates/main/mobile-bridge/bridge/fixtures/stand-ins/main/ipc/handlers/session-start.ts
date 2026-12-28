import { later, note } from '../../../../record/app';

const begin = (what: string) => async (_context: unknown, projectId: string, taskId: string): Promise<unknown> => {
  note({ [what]: taskId, of: projectId });
  const outcome = await later();
  return outcome === 'starting' ? { outcome, settled: later() } : { outcome };
};

export const startTaskSession = begin('starts');
export const openTaskSession = begin('opens');
