import { app } from '../../../record/app';

export const buildCommandContextForProject = (_context: unknown, projectId: string): unknown =>
  (app.world.projects?.some((project) => project.id === projectId) ? { projectId } : null);
