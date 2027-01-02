import { app, note, rowsOf } from '../../../../record/app';

/** 0.74.0 has one board, so its type of a column names none. */
const boardOf = (column: object): unknown => (column as { board_id?: string }).board_id;

export const getProjectRepos = (_context: unknown, projectId: string) => ({
  tasks: {
    list: (columnId?: string) => rowsOf(projectId, app.world.tasks).filter((task) => task.archived_at === null && (!columnId || task.swimlane_id === columnId)),
    getById: (taskId: string) => rowsOf(projectId, app.world.tasks).find((task) => task.id === taskId),
    listArchivedPage: (limit: number, offset: number) => {
      const archived = rowsOf(projectId, app.world.tasks).filter((task) => task.archived_at !== null);
      note({ archivedPage: [limit, offset] });
      return { tasks: archived.slice(offset, offset + limit), totalCount: archived.length };
    },
  },
  taskMoves: {
    currentVisit: (taskId: string, columnId: string) => {
      const origin = app.world.visits?.[`${taskId} in ${columnId}`];
      return origin === undefined ? undefined : { origin };
    },
  },
  swimlanes: {
    list: () => rowsOf(projectId, app.world.columns),
    listAll: () => rowsOf(projectId, app.world.columns),
    listForBoardOf: (columnId: string) => {
      const columns = rowsOf(projectId, app.world.columns);
      const board = columns.find((column) => column.id === columnId);
      return board ? columns.filter((column) => boardOf(column) === boardOf(board)) : [];
    },
    getById: (columnId: string) => rowsOf(projectId, app.world.columns).find((column) => column.id === columnId),
  },
  boards: { list: () => rowsOf(projectId, app.world.boards) },
});
