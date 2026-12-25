import { app, note, rowsOf } from '../../../../record/app';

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
  swimlanes: {
    list: () => rowsOf(projectId, app.world.columns),
    getById: (columnId: string) => rowsOf(projectId, app.world.columns).find((column) => column.id === columnId),
  },
});
