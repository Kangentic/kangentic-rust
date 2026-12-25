import { app } from '../../../../record/app';

export const resolveProjectDefaultBaseBranch = (_context: unknown, projectPath: string): string => app.world.baseBranches?.[projectPath] ?? 'main';
