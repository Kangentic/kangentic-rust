// The world outside the app, as a script: gh, az and git answer from a list, and so does the network.
import fs from 'node:fs';
import { GitHubImporter } from '../../../../src/main/boards/adapters/github-common/gh-client';
import { AzureDevOpsImporter } from '../../../../src/main/boards/adapters/azure-devops/client';
import { invalidateRemoteUrlsCache } from '../../../../src/main/git/git-remotes';
import { RemoteGitUnavailableError, setRemoteGitResolver, type RemoteGitRunner } from '../../../../src/main/git/remote-git';
import { prReporter } from '../../../../src/main/pr/pr-report';
import type { PRCheck, PRConnector, PRCreateInput, PRResolveOptions } from '../../../../src/main/pr/shared/pr-connector';
import { setOffMainExecutor } from '../../../../src/main/utility-process/off-main-exec';

/** An answer over HTTP with another status than 200, or the name of the failure to get one. */
type HttpAnswer = { status: number; body?: string; headers?: Record<string, string> } | { offline: string };

/** What a run prints or a server sends, or how it fails. `unreachable` is a host that does not answer. */
export type Answer = string | { stderr: string; exitCode?: number; unreachable?: true } | HttpAnswer;

export interface Outside {
  /** Where the remotes of each repository fetch from. Null when git cannot say. */
  remotes: string[] | null;
  /** The repository is on a host. */
  onHost?: boolean;
  /** Neither gh nor az is installed. */
  missing?: boolean;
  /** The saved sign-ins, for a service that has some. */
  signIns?: Array<{ site: string }>;
  /** A part of a command line or a request, then its answers. The last one stays. */
  answers: Array<[string, ...Answer[]]>;
}

export const START = 1_767_225_600_000;

/** The repository's folder is there. Git is asked nothing in one that is not. */
export const FILES = { '/repo/README.md': '' };

/** mkdtemp, which the recorder's disk lacks. */
export const folderInMemory = async (prefix: string) => {
  const memory = (globalThis as unknown as { portRecordFiles: { folders: Set<string> } }).portRecordFiles;
  memory.folders.add(`${prefix}000001`.replaceAll('\\', '/'));
  return `${prefix}000001`;
};

/** One call of the code, or `['wait', milliseconds]`. */
export type Step = [string, ...unknown[]];

/** Runs the steps one after the other, and tells what each asked and answered. */
export async function play(outside: Outside, steps: Step[], run: (step: Step) => unknown, start: () => unknown = () => undefined): Promise<unknown[]> {
  let asked: string[] = [];
  let clock = START;
  const realNow = Date.now;
  Date.now = () => clock;
  const answers = outside.answers.map(([part, ...rest]) => ({ part, left: rest }));
  const nextAnswer = (line: string): Answer | undefined => {
    asked.push(line);
    const found = answers.find(({ part }) => line.includes(part));
    return found && (found.left.length > 1 ? found.left.shift()! : found.left[0]);
  };
  const answerTo = (line: string) => {
    const answer = nextAnswer(line) ?? { stderr: `nothing answers ${line}`, exitCode: 1 };
    return typeof answer === 'string' ? { stdout: answer } : answer as { stderr: string; exitCode?: number; unreachable?: true };
  };
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: URL | string, init: RequestInit = {}) => {
    const { Authorization: signIn } = (init.headers ?? {}) as Record<string, string>;
    const answer = nextAnswer(`${init.method ?? 'GET'} ${url} as ${signIn ?? 'nobody'}${init.body ? ` ${init.body}` : ''}`) ?? { status: 404 };
    if (typeof answer === 'string') return new Response(answer);
    const { offline, status, body, headers } = answer as { offline?: string; status: number; body?: string; headers?: Record<string, string> };
    if (offline === 'timeout') throw new DOMException('The operation was aborted due to timeout', 'TimeoutError');
    if (offline) throw Object.assign(new TypeError('fetch failed'), { cause: { code: offline } });
    return new Response(body ?? '{}', { status, headers });
  }) as typeof fetch;
  // A client that waits before it asks again does not wait here.
  const realTimeout = globalThis.setTimeout;
  globalThis.setTimeout = ((work: () => void) => setImmediate(work)) as unknown as typeof setTimeout;
  const realReport = prReporter.report;
  prReporter.report = ((_error: unknown, { tags, detailTags, level }: { tags: Record<string, string>; detailTags?: Record<string, string>; level?: string }) => {
    asked.push(`report ${level} ${tags.provider} ${tags.stage} ${tags.requested_by} ${detailTags?.caller ?? 'nobody'}`);
  }) as typeof prReporter.report;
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
    // az is started in the folder of the file, and told its bare name.
    const textFile = request.args.includes('@text.txt') ? `@<${fs.readFileSync(`${request.options.cwd}/text.txt`, 'utf8')}>` : null;
    const args = request.args.map((argument) => argument.replace(/^--body-file=(.*)$/s, (_all, file) => `--body-file=<${fs.readFileSync(file, 'utf8')}>`))
      .map((argument) => (textFile !== null && argument === '@text.txt' ? textFile : argument));
    if (request.file === 'git' && args.includes('remote')) {
      if (outside.remotes) return { ok: true, stdout: remoteLines, stderr: '' };
      return { ok: false, error: { message: 'no', exitCode: 128, killed: false, signal: null, stdout: '', stderr: 'no' } } as never;
    }
    const folder = textFile !== null ? '<temp>> ' : request.options.cwd ? `${request.options.cwd}> ` : '';
    const named = request.options.env?.GH_REPO;
    const answer = answerTo(`${folder}${named ? `GH_REPO=${named} ` : ''}${request.file} ${args.join(' ')}`);
    if ('stdout' in answer) return { ok: true, stdout: answer.stdout, stderr: '' };
    return { ok: false, error: { message: `Command failed\n${answer.stderr}`, exitCode: answer.exitCode ?? 1, killed: false, signal: null, stdout: '', stderr: answer.stderr } } as never;
  });
  (GitHubImporter.prototype as unknown as { detect: () => Promise<string> }).detect = async () => (outside.missing ? null : 'gh') as string;
  AzureDevOpsImporter.prototype.detect = async () => !outside.missing;
  const told: unknown[] = [];
  Object.defineProperty(Object.prototype, 'mkdtemp', { configurable: true, writable: true, value: folderInMemory });
  try {
    invalidateRemoteUrlsCache();
    setRemoteGitResolver(outside.onHost ? () => host : null);
    await start();
    for (const step of steps) {
      if (step[0] === 'wait') {
        clock += step[1] as number;
        continue;
      }
      asked = [];
      const outcome = await outcomeOf(() => run(step));
      // Work that nobody waits for ends before the next step.
      for (let turn = 0; turn < 50; turn++) await new Promise((resolve) => setImmediate(resolve));
      told.push({ asked, ...outcome });
    }
  } finally {
    Reflect.deleteProperty(Object.prototype, 'mkdtemp');
    setOffMainExecutor(null);
    setRemoteGitResolver(null);
    Date.now = realNow;
    globalThis.fetch = realFetch;
    globalThis.setTimeout = realTimeout;
    prReporter.report = realReport;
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

/** The saved sign-ins of a service, as its credential store keeps them. */
export interface SignIns {
  /** `store` of the service's credential-store.ts, which reads and writes the encrypted file. */
  store: { load: () => Promise<unknown>; save: (credential: never) => Promise<void> };
  save: (credential: never) => Promise<void>;
  forget: () => void;
  /** What the app does when it starts. */
  warm: () => Promise<void>;
}

/** Plays steps on a connector. `reset` empties what it keeps between two cases. */
export function driver(connector: PRConnector, reset: () => void = () => undefined, signIns?: SignIns) {
  const here = '/repo';
  const step = async ([method, ...given]: Step): Promise<unknown> => {
    const options = (index: number) => (given[index] ?? undefined) as PRResolveOptions | undefined;
    const text = (index: number) => (given[index] ?? undefined) as string | undefined;
    switch (method) {
      case 'branch': return connector.resolveForBranch!(here, text(0)!, text(1), options(2));
      case 'number': return connector.resolveByNumber!(here, given[0] as number, options(1));
      case 'readiness': return (await connector.resolveByNumber!(here, given[0] as number, options(1)))?.mergeReadiness;
      case 'commit': return connector.resolveByCommit!(here, text(0)!, text(1), options(2));
      case 'url': return connector.resolveByUrl!(text(0)!, here, options(1));
      case 'checks': return connector.listChecks!(here, given[0] as number);
      case 'log': return connector.fetchCheckLog!(here, (given[2] ?? 1) as number, { id: given[0], url: given[0] } as PRCheck, given[1] as number);
      case 'create': return connector.createPullRequest!(here, given[0] as PRCreateInput);
      case 'blocked': return connector.createBlockedReason!(here);
      case 'sign-in missing': return connector.signInMissingFor!(text(0)!);
      case 'save': return signIns!.save(given[0] as never);
      // All at once.
      case 'together': return Promise.all((given as Step[]).map((one) => outcomeOf(() => step(one))));
      // What it reads from a text without asking anybody. The rest are forks to write an address for.
      case 'text': return {
        remote: connector.matchesRemote([text(0)!]), command: connector.matchesCommand(text(0)!), extract: connector.extract(text(0)!), commit: connector.commitWebUrl!([text(0)!], 'abc'),
        pullRequest: connector.pullRequestRepository!(text(0)!), repository: connector.remoteRepository!(text(0)!), heads: (given.slice(1) as string[]).map((fork) => connector.headRepositoryUrl!(text(0)!, fork)),
      };
      default: throw new Error(method);
    }
  };
  return (outside: Outside, steps: Step[]) => {
    reset();
    return play(outside, steps, step, async () => {
      if (!signIns) return;
      const saved: Record<string, { site: string }> = Object.fromEntries((outside.signIns ?? []).map((signIn) => [signIn.site, signIn]));
      signIns.store.load = async () => ({ ...saved });
      signIns.store.save = async (credential: { site: string }) => { saved[credential.site] = credential; };
      signIns.forget();
      await signIns.warm();
    });
  };
}

/** One case that reads each text, with the same forks. */
export const texts = (all: string[], forks: string[], signIns?: Outside['signIns']): [Outside, Step[]] => [{ remotes: null, answers: [], signIns }, all.map((text) => ['text', text, ...forks])];
