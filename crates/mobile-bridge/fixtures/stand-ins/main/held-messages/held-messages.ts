import { app, note, orGone } from '../../../record/app';

export const holdTaskMessage = (_context: unknown, input: unknown): unknown => {
  note({ holds: input });
  const error = orGone(app.world.holdRefusal);
  return error === undefined ? { status: 'held', displayId: 1, rowId: 'row-1' } : { status: 'refused', error };
};
