// The world outside the app, as a script: gh, az and git answer from a list, and so does the network.
import fs from 'node:fs';
import { GitHubImporter } from '../../../src/main/boards/adapters/github-common/gh-client';
import { invalidateRemoteUrlsCache } from '../../../src/main/git/git-remotes';
import { RemoteGitUnavailableError, setRemoteGitResolver, type RemoteGitRunner } from '../../../src/main/git/remote-git';
import { setOffMainExecutor } from '../../../src/main/utility-process/off-main-exec';

/** What a run prints, or how it fails. `unreachable` is a host that does not answer. */
export type Answer = string | { stderr: string; exitCode?: number; unreachable?: true };

export interface Outside {
  /** Where the remotes of each repository fetch from. Null when git cannot say. */
  remotes: string[] | null;
  /** The repository is on a host. */
  onHost?: boolean;
  /** A part of a command line, then its answers. The last one stays. */
  answers: Array<[string, ...Answer[]]>;
}

export const START = 1_767_225_600_000;

/** The repository's folder is there. Git is asked nothing in one that is not. */
export const FILES = { '/repo/README.md': '' };

/** mkdtemp, which the recorder's disk lacks. */
const folderInMemory = async (prefix: string) => {
  const memory = (globalThis as unknown as { portRecordFiles: { folders: Set<string> } }).portRecordFiles;
  memory.folders.add(`000001`.replaceAll('\\', '/'));
  return `000001`;
};

/** One call of the code, or `['wait', milliseconds]`. */
export type Step = [string, ...unknown[]];

/** Runs the steps one after the other, and tells what each asked and answered. */
export async function play(outside: Outside, steps: Step[], run: (step: Step) => unknown): Promise<unknown[]> {
  let asked: string[] = [];
  let clock = START;
  const realNow = Date.now;
  Date.now = () => clock;
  const answers = outside.answers.map(([part, ...rest]) => ({ part, left: rest }));
  const answerTo = (line: string): Exclude<Answer, string> | { stdout: string } => {
    asked.push(line);
    const found = answers.find(({ part }) => line.includes(part));
    if (!found) return { stderr: `nothing answers ${line}`, exitCode: 1 };
    const answer = found.left.length > 1 ? found.left.shift()! : found.left[0];
    return typeof answer === 'string' ? { stdout: answer } : answer;
  };
  const remoteLines = (outside.remotes ?? []).map((url, index) => `${index === 0 ? 'origin' : `other${index}`}\t${url} (fetch)`).join('\n');
  const host = {
    run: async (args: readonly string[]) => {
      if (args.includes('remote')) return { code: outside.remotes ? 0 : 128, stdout: Buffer.from(remoteLines), stderr: '' };
      const answer = answerTo(`git ${args.join(' ')}`);
      if ('stdout' in answer) return { code: 0, stdout: Buffer.from(answer.stdout), stderr: '' };
      if (answer.unreachable) throw new RemoteGitUnavailableError(answer.stderr);
      return { code: answer.exitCode ?? 1, stdout: Buffer.from(''), stderr: answer.stderr };
    },
  } as unknown as RemoteGitRunner;
  setOffMainExecutor(async (request) => {
    if (request.kind !== 'execFile') throw new Error(request.kind);
    const args = request.args.map((argument) => argument.replace(/^--body-file=(.*)$/s, (_all, file) => `--body-file=<${fs.readFileSync(file, 'utf8')}>`));
    if (request.file === 'git' && args.includes('remote')) {
      if (outside.remotes) return { ok: true, stdout: remoteLines, stderr: '' };
      return { ok: false, error: { message: 'no', exitCode: 128, killed: false, signal: null, stdout: '', stderr: 'no' } } as never;
    }
    const folder = request.options.cwd ? `${request.options.cwd}> ` : '';
    const named = request.options.env?.GH_REPO;
    const answer = answerTo(`${folder}${named ? `GH_REPO=${named} ` : ''}${request.file} ${args.join(' ')}`);
    if ('stdout' in answer) return { ok: true, stdout: answer.stdout, stderr: '' };
    return { ok: false, error: { message: `Command failed\n${answer.stderr}`, exitCode: answer.exitCode ?? 1, killed: false, signal: null, stdout: '', stderr: answer.stderr } } as never;
  });
  (GitHubImporter.prototype as unknown as { detect: () => Promise<string> }).detect = async () => 'gh';
  const told: unknown[] = [];
  Object.defineProperty(Object.prototype, 'mkdtemp', { configurable: true, writable: true, value: folderInMemory });
  try {
    invalidateRemoteUrlsCache();
    setRemoteGitResolver(outside.onHost ? () => host : null);
    for (const step of steps) {
      if (step[0] === 'wait') {
        clock += step[1] as number;
        continue;
      }
      asked = [];
      const outcome = await outcomeOf(() => run(step));
      told.push({ asked, ...outcome });
    }
  } finally {
    Reflect.deleteProperty(Object.prototype, 'mkdtemp');
    setOffMainExecutor(null);
    setRemoteGitResolver(null);
    Date.now = realNow;
  }
  return told;
}

/** What a call answered, or the class and the text of its failure. */
export async function outcomeOf(call: () => unknown): Promise<{ answer: unknown } | { failure: unknown }> {
  try {
    return { answer: (await call()) ?? null };
  } catch (error) {
    const { name, message, output } = error as Error & { output?: string };
    return { failure: { name, message, output: output ?? null } };
  }
}
