import { note } from './noted';

export const writeLockfile = ({ projectRoot, port, worktreePath, projectId }: Record<string, unknown>): void => note('write-lockfile', projectRoot, port, worktreePath, projectId);
export const removeLockfile = (projectRoot: string): void => note('remove-lockfile', projectRoot);
// The tools read the lockfile of a preview. A recording says what is in it, and one process lives.
interface Lockfile { pid: number; port: number }
export const readLockfile = (): Lockfile | null => (globalThis as unknown as { previewLockfile: Lockfile | null }).previewLockfile;
export const isLockfilePidAlive = ({ pid }: Lockfile): boolean => pid === 4711;
export const lockfilePath = undefined;
