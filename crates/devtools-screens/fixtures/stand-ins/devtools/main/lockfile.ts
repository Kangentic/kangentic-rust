import { note } from './noted';

export const writeLockfile = ({ projectRoot, port, worktreePath, projectId }: Record<string, unknown>): void => note('write-lockfile', projectRoot, port, worktreePath, projectId);
export const removeLockfile = (projectRoot: string): void => note('remove-lockfile', projectRoot);
// The tools read the lockfiles of other previews. No recording gets that far.
export const [readLockfile, isLockfilePidAlive, lockfilePath] = [] as undefined[];
