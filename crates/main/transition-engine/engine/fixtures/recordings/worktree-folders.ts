// A project with worktree folders, and a git that answers as a recording says.
import { EventEmitter } from 'node:events';
import { setOffMainCliSpawner, type CliChildProcess } from '../../../../../../src/main/utility-process/off-main-cli';
import { setOffMainExecutor } from '../../../../../../src/main/utility-process/off-main-exec';

export const PROJECT = '/repo';
export const WORKTREES = `${PROJECT}/.kangentic/worktrees`;
export const HEAD = { [`${PROJECT}/.git/HEAD`]: 'ref: refs/heads/main\n' };

/** Git as `answer` says. Null is a run that fails. */
export function fakeGit(answer: (args: readonly string[]) => string | null): void {
  setOffMainExecutor(async (request) => {
    const stdout = answer((request as { args: string[] }).args);
    return stdout === null
      ? { ok: false, error: { message: 'git failed', exitCode: 1, killed: false, signal: null, stdout: '', stderr: 'fatal' } } as never
      : { ok: true, stdout, stderr: '' } as never;
  });
  setOffMainCliSpawner((_command, args) => {
    const child = Object.assign(new EventEmitter(), {
      pid: 1, exitCode: null, signalCode: null, stdout: new EventEmitter(), stderr: new EventEmitter(),
      stdin: Object.assign(new EventEmitter(), { write: () => true, end: () => undefined }), kill: () => true,
    });
    const stdout = answer(args);
    setImmediate(() => {
      child.emit('spawn');
      child.stdout.emit('data', Buffer.from(stdout ?? ''));
      child.emit('exit', stdout === null ? 128 : 0, null);
      child.emit('close', stdout === null ? 128 : 0, null);
    });
    return child as unknown as CliChildProcess;
  });
}

/** The `.git` of a worktree and its mark. Null is no mark, and false a `.git` that cannot be followed. */
export const markFiles = (folder: string, mark: string | null | false): Record<string, string> => {
  const admin = `${PROJECT}/.git/worktrees/${folder.split('/').pop()}`;
  if (mark === false) return { [`${folder}/.git`]: 'gitdir: C:/repo/.git/worktrees/x\n' };
  return { [`${folder}/.git`]: `gitdir: ${admin}\n`, ...(mark === null ? {} : { [`${admin}/kangentic-task`]: `${mark}\n` }) };
};
