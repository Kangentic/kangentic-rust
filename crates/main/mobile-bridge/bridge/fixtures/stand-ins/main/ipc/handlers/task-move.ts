import { note, untilCertain } from '../../../../record/app';

export const handleTaskMove = async (
  _context: unknown, input: unknown, origin: string, projectId: string, projectPath: string, options: { onCommitted: () => void },
): Promise<void> => {
  note({ moves: input, as: origin, of: projectId, in: projectPath });
  await untilCertain(options.onCommitted);
};
