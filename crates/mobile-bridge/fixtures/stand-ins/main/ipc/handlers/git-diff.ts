import { app, later, note, orGone } from '../../../../record/app';

const answer = async (where: string): Promise<unknown> => {
  const pending = app.world.pending?.[where];
  return pending === undefined ? later() : orGone(pending);
};

export const probePendingChanges = (folder: string, options: unknown): Promise<unknown> => {
  note({ looksIn: folder, options });
  return answer(folder);
};

export const probeKeptBranch = (projectPath: string, branch: { name: string }, options: unknown): Promise<unknown> => {
  note({ looksAt: branch, of: projectPath, options });
  return answer(branch.name);
};
