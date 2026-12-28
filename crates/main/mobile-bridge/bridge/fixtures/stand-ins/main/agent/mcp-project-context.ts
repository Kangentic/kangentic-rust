import { app, orGone } from '../../../record/app';

export const buildCommandContextForProject = (_context: unknown, projectId: string): unknown =>
  (orGone(app.world.projects ?? []).some((project) => project.id === projectId) ? { projectId } : null);
