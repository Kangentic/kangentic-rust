import fs from 'node:fs';
import { createRemoteGitResolver, HostGit } from '../../../../../src/main/remote/host-git';
import { createRemoteWorktreeResolver, HostWorktrees, hostWorktreePathFor } from '../../../../../src/main/remote/remote-worktrees';
import { RemoteGitUnavailableError } from '../../../../../src/main/git/remote-git';
import { remoteHostReporter } from '../../../../../src/main/remote/remote-report';
import type { RemoteWorktreeTask, WorktreeOwner } from '../../../../../src/main/git/remote-worktree';
import type { HostCommandRequest, HostCommandResult } from '../../../../../src/main/remote/protocol/messages';
import { describeError, fakeHost, outcomeOf, summed, type Reply } from './host-access';

// ---- Git reads.

type GitCall =
  | { do: 'run'; args: string[]; timeoutMs?: number }
  | { do: 'object'; name: string; known?: string; max: number }
  | { do: 'file'; path: string; max: number }
  | { do: 'fingerprint' }
  | { do: 'count'; paths: string[] };

const withSums = (value: unknown): unknown => {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return value;
  return Object.fromEntries(Object.entries(value).map(([key, held]) => [key, held instanceof Uint8Array ? summed(held) : held]));
};
const callGit = async (git: HostGit, call: GitCall): Promise<unknown> => {
  switch (call.do) {
    case 'run': return git.run(call.args, call.timeoutMs === undefined ? undefined : { timeoutMs: call.timeoutMs });
    case 'object': return git.readObject(call.name, { maxBytes: call.max, ...(call.known === undefined ? {} : { knownObjectId: call.known }) });
    case 'file': return git.readWorkingFile(call.path, call.max);
    case 'fingerprint': return git.fingerprint();
    case 'count': return git.countUntracked(call.paths);
  }
};
async function runGit(call: GitCall, replies: Reply[]): Promise<unknown> {
  const { access, asked } = fakeHost(replies);
  const git = new HostGit({ hostDirectory: '/home/dev/lab', runCommand: (request) => access.runCommand(request) });
  return { ...(await outcomeOf(callGit(git, call).then(withSums)) as object), asked };
}

const said = (stdout: string, extra: Reply = {}): Reply => ({ stdout, ...extra });
const run = (...args: string[]): GitCall => ({ do: 'run', args });
const object = (extra: Partial<Extract<GitCall, { do: 'object' }>> = {}): GitCall => ({ do: 'object', name: 'HEAD:src/a b.ts', max: 1000, ...extra });
const file: GitCall = { do: 'file', path: 'src/a b.ts', max: 1000 };
const count = (...paths: string[]): GitCall => ({ do: 'count', paths });
const FIRST = 96 * 1024;
const PULL = 144 * 1024;
const OID = '0123456789abcdef0123456789abcdef01234567';
const noAnswer: Reply[] = [
  { throws: 'the link is down' }, { error: 'spawn sh ENOENT' }, { error: '', timedOut: true }, said('KG:error:no-home\n', { code: 3 }), said('KG:error:\n', { code: 3 }), said('KG:error:\n'), said('KG:size:0', { code: 1, stderr: ' sh: not found \n' }), said('', { code: 127 }), said('', { code: null }), said('some banner\n'), said(''),
];
const badRuns: Reply[] = [
  said('KG:code:\nKG:size:0\n'), said('KG:code:-1\nKG:size:0\n'), said('KG:code:0\n'), said('KG:code:0\nKG:size:x\n'), said('KG:code:0\nKG:size:3\nKG:out:AAA=\n'), said('KG:code:0\nKG:size:0\n'), said('banner\n  KG:code:128 \r\nKG:err:ZmF0YWw6IP/DqQ==\r\nKG:size:0\r\nKG:id:git-1-2\r\nKG:out:\r\n'),
  { prints: FIRST, atMost: 5 }, { prints: FIRST + 1, atMost: 5 }, said(`KG:code:0\nKG:size:${FIRST + 1}\nKG:id:git-1-2x\n`), said(`KG:code:0\nKG:size:${FIRST + 1}\n`),
];
const gitCalls: Array<[GitCall, Reply[]]> = [
  ...noAnswer.flatMap((reply): Array<[GitCall, Reply[]]> => [[run('status'), [reply]], [object(), [reply]], [file, [reply]], [{ do: 'fingerprint' }, [reply]], [count('a'), [reply]]]),
  ...badRuns.map((reply): [GitCall, Reply[]] => [run('status', '--porcelain=v1'), [reply]]),
  [{ ...run('show', 'HEAD:a', '"; touch /tmp/x; "', '$(id)', ''), timeoutMs: 5000 } as GitCall, [{ prints: 12 }]], [run('commit', '-m', 'it\'s "a" $(id)\n\nsecond line'), [{ prints: 0 }]], [run('log'), [{ prints: 0 }]], [run('log'), [{ prints: FIRST }]], [run('log'), [{ prints: 5, stdout: 'KG:code:1\nKG:err:b29wcw==\n' }]],
  // An answer in pieces.
  [run('log'), [{ prints: FIRST + 1 }, { holds: FIRST + 1 }]], [run('log'), [{ prints: FIRST + PULL }, { holds: FIRST + PULL }]], [run('log'), [{ prints: FIRST + PULL * 2 + 7 }, { holds: FIRST + PULL * 2 + 7 }]],
  [run('log'), [{ prints: FIRST + PULL * 2 }, { holds: FIRST + PULL * 2 }, { holds: FIRST + PULL * 2, atMost: 9 }]], [run('log'), [{ prints: FIRST + PULL * 2 }, { throws: 'the link is down' }]], [run('log'), [{ prints: FIRST + 9 }, said('KG:error:gone\n', { code: 3 })]],
  // More than it reads.
  [run('log'), [said('KG:code:0\nKG:size:67108865\nKG:id:git-12-1700000000\nKG:out:\n'), {}]], [run('log'), [said('KG:code:0\nKG:size:73400320\nKG:id:git-12-1700000000\nKG:out:\n'), { throws: 'gone' }]], [run('log'), [said('KG:code:0\nKG:size:73400320\nKG:id:../x\nKG:out:\n')]],
  [object(), [{ prints: 7, stdout: `KG:oid:${OID}\n` }]], [object({ known: OID }), [said(`KG:oid:${OID}\nKG:unchanged\n`)]], [object({ max: 5 }), [said(`KG:oid:${OID}\nKG:toobig:6\n`)]], [object(), [said(`KG:oid:${OID}\nKG:toobig:\n`)]], [object(), [said('KG:missing\n')]],
  [object({ name: 'HEAD:a\nHEAD:b' }), [{}]], [object({ name: 'HEAD:a\r' }), [{}]], [object({ name: ':a' }), [{ prints: 2, stdout: `KG:oid:${OID}${OID.slice(0, 24)}\n` }]], [object(), [{ prints: 2, stdout: `KG:oid:${OID.toUpperCase()}\n` }]], [object(), [{ prints: 2, stdout: `KG:oid:${OID}0\n` }]], [object(), [{ prints: 2, stdout: '' }]],
  [object({ max: 1_000_000 }), [{ prints: FIRST + 3, stdout: `KG:oid:${OID}\n` }, { holds: FIRST + 3 }]],
  [file, [{ prints: 7, stdout: 'KG:mtime:1700000000\n' }]], [file, [said('KG:mtime:1700000000\nKG:toobig:2000\n')]], [file, [said('KG:mtime:1700000000\nKG:toobig:x\n')]], [file, [said('KG:missing\n')]], [file, [{ prints: 7, stdout: 'KG:mtime:?\n' }]],
  [{ do: 'fingerprint' }, [said('KG:fp:123 45\n')]], [{ do: 'fingerprint' }, [said('KG:fp:\n')]],
  [count(), [{}]], [count('a b', '-c'), [said('KG:count:1:12:0\nKG:count:2:0:1\n')]], [count('a', 'b'), [said('KG:count:1:2:0\n')]], [count('a', 'b'), [said('KG:count:1:2:0\nKG:count:3:2:0\n')]], [count('a'), [said('KG:count:1\n')]], [count('a'), [said('KG:count:1:x:0\n')]], [count('a'), [said('KG:count:1:4\n')]],
  [count(...Array.from({ length: 101 }, (_, index) => `f${index}`)), [said(Array.from({ length: 100 }, (_, index) => `KG:count:${index + 1}:${index}:0\n`).join('')), said('KG:count:1:100:0\n')]],
];

const REMOTES = [
  { path: '/data/shells/lab', remote: { hostId: 'host-1', path: '/home/dev/lab' } }, { path: '/data/shells/lab/inner', remote: { hostId: 'host-2', path: '/srv/inner/' } },
  { path: '/data/shells/\u00e9', remote: { hostId: 'host-3', path: '/srv/e' } }, { path: '/data/shells/lab', remote: { hostId: 'host-4', path: '/again' } },
];
async function gitOfFolders(directories: string[]): Promise<unknown> {
  const asked: unknown[] = [];
  const resolver = createRemoteGitResolver({
    remoteProjects: () => REMOTES,
    runCommand: async (hostId, request) => { asked.push([hostId, request.cwd]); throw new RemoteGitUnavailableError('no'); },
  });
  const found: unknown[] = [];
  for (const directory of directories) {
    const runner = resolver(directory);
    found.push(runner ? await outcomeOf(runner.fingerprint()) : null);
  }
  return { found, asked };
}

// ---- Worktrees.

const SHELL = '/data/shells/lab';
const REPO = '/home/dev/api';
const worktree = (folder: string): string => `${SHELL}/.kangentic/worktrees/${folder}`;
const TASK: RemoteWorktreeTask = { id: 'abcdef12-0000-4000-8000-000000000000', title: 'Fix login bug', display_id: 7, worktree_path: null };
type WorktreeCall =
  | { do: 'ensure'; task?: Partial<RemoteWorktreeTask>; enabled?: boolean; base?: string; stopAfter?: number }
  | { do: 'owner' | 'remove'; path: string; owner: WorktreeOwner; stands?: boolean }
  | { do: 'pending'; path: string; owner: WorktreeOwner | null };

async function runWorktree(call: WorktreeCall, replies: Reply[]): Promise<unknown> {
  const { access, asked, onAsked } = fakeHost(replies);
  const told: unknown[] = [];
  const { report } = remoteHostReporter;
  remoteHostReporter.report = ((error: unknown, options: unknown) => { told.push({ report: [describeError(error), options] }); return false; }) as never;
  const worktrees = new HostWorktrees({ hostRepoPath: REPO, shellFolder: SHELL, runCommand: (request) => access.runCommand(request), log: (line) => { told.push({ log: line }); } });
  if ('stands' in call && call.stands) {
    fs.mkdirSync(`${call.path}/src`, { recursive: true });
    fs.writeFileSync(`${call.path}/src/a.ts`, 'a');
  }
  const work = async (): Promise<unknown> => {
    switch (call.do) {
      case 'ensure': {
        const stop = new AbortController();
        const end = (): void => stop.abort(new Error('The task moved on.'));
        if (call.stopAfter === 0) end();
        onAsked.call = (asks) => { if (asks === call.stopAfter) end(); };
        return worktrees.ensureWorktree({ ...TASK, ...call.task }, { worktreesEnabled: call.enabled ?? true, defaultBaseBranch: call.base ?? 'main' }, { onProgress: (phase) => { told.push({ phase }); }, signal: stop.signal });
      }
      case 'owner': return worktrees.worktreeOwnership(call.path, call.owner);
      case 'pending': return worktrees.pendingChanges(call.path, call.owner);
      case 'remove': return worktrees.removeWorktree(call.path, call.owner);
    }
  };
  try {
    const outcome = await outcomeOf(work()) as object;
    return { ...outcome, asked, told, here: ['7', '7-abcdef12', 'old'].filter((folder) => fs.existsSync(worktree(folder))) };
  } finally {
    remoteHostReporter.report = report;
    fs.rmSync(SHELL, { recursive: true, force: true });
  }
}

const ensure = (task: Partial<RemoteWorktreeTask> = {}, extra: Partial<Extract<WorktreeCall, { do: 'ensure' }>> = {}): WorktreeCall => ({ do: 'ensure', task, ...extra });
const made = (folder = '7', rest = 'KG:branch:b\nKG:base:main\nKG:sha:0123abcd\n'): Reply => said(`KG:created\nKG:folder:${folder}\n${rest}`);
const OWNER: WorktreeOwner = { id: TASK.id, branch: 'fix-login-bug-abcdef12' };
const at = (path = worktree('7')): { path: string; owner: WorktreeOwner } => ({ path, owner: OWNER });
const states = ['ours', 'free', 'other-task', 'other-branch', 'husk', 'unreadable', ''];
const worktreeCalls: Array<[WorktreeCall, Reply[]]> = [
  [ensure(), [made()]], [ensure(), [made('7-abcdef12', '')]], [ensure({}, { base: ' develop ' }), [made()]], [ensure({}, { base: 'master' }), [made()]], [ensure({}, { base: '  ' }), [made()]],
  [ensure({}, { enabled: false }), [made()]], [ensure({ use_worktree: 0 }), [made()]], [ensure({ use_worktree: 1 }, { enabled: false }), [made()]], [ensure({ use_worktree: 1 }), [made()]],
  [ensure({ title: '!!!' }), [made()]], [ensure({ title: 'A very long title of more than twenty letters' }), [made()]], [ensure({ branch_name: 'feature/mine' }), [made('7', 'KG:branch:feature/mine\n')]], [ensure({ branch_name: 'mine-abcdef12' }), [made()]],
  [ensure({ base_branch: ' release ' }), [made()]], [ensure({ base_branch: '  ' }), [made()]], [ensure({ worktree_folder: 'old' }), [made('old')]], [ensure({ worktree_folder: 'old', branch_name: 'x' }), [made('7')]], [ensure({ worktree_folder: '../x' }), [made()]], [ensure({ worktree_folder: '' }), [made()]],
  [ensure({ branch_name: '-x' }), [made()]], [ensure({ branch_name: '' }), [made()]], [ensure({ base_branch: '--upload-pack=evil' }), [made()]], [ensure({}, { base: 'a..b' }), [made()]],
  ...states.map((state): [WorktreeCall, Reply[]] => [ensure({ worktree_path: worktree('7') }), [said(`KG:owner:${state}\n`), made()]]), [ensure({ worktree_path: worktree('7'), branch_name: 'own' }), [said('KG:owner:other-branch\n')]], [ensure({ worktree_path: 'C:\\x\\old\\' }), [said('KG:owner:free\n'), made('old')]], [ensure({ worktree_path: worktree('7') }), [{ throws: 'Lab box is not connected.' }]],
  ...['8', '../7', ''].map((folder): [WorktreeCall, Reply[]] => [ensure(), [made(folder)]]), ...['not-a-repo', 'nested-worktree', 'no-commits', 'disabled'].map((reason): [WorktreeCall, Reply[]] => [ensure(), [said(`KG:skip:${reason}\n`)]]),
  ...states.map((state): [WorktreeCall, Reply[]] => [ensure({ worktree_folder: '7' }), [said(`KG:refused:${state}\nKG:folder:7\n`)]]), ...noAnswer.map((reply): [WorktreeCall, Reply[]] => [ensure(), [reply]]),
  [ensure(), [made('7', 'KG:branch:\nKG:base: \nKG:sha:\nKG:add-exit:3\nKG:add-said: hook says no \n')]], [ensure(), [made('7', 'KG:add-exit:1\n')]],
  [ensure({}, { stopAfter: 0 }), [made()]], [ensure({}, { stopAfter: 1 }), [made('7-abcdef12'), said('KG:removed\n')]], [ensure({}, { stopAfter: 1 }), [said('KG:skip:not-a-repo\n')]], [ensure({}, { stopAfter: 1 }), [made('8')]], [ensure({}, { stopAfter: 1 }), [{ throws: 'gone' }]], [ensure({}, { stopAfter: 1 }), [said('KG:created\nKG:folder:7\n', { code: 1 }), { throws: 'gone' }]],
  ...states.map((state): [WorktreeCall, Reply[]] => [{ do: 'owner', ...at() }, [said(`KG:owner:${state}\n`)]]), ...noAnswer.map((reply): [WorktreeCall, Reply[]] => [{ do: 'owner', path: worktree('7'), owner: { id: 'a', branch: null } }, [reply]]), [{ do: 'owner', ...at(`${SHELL}/src`) }, [{}]],
  [{ do: 'pending', ...at() }, [said('KG:uncommitted:3\nKG:branch:fix-login\n')]], [{ do: 'pending', path: worktree('7'), owner: null }, [said('KG:uncommitted:0\nKG:branch:\n')]], [{ do: 'pending', ...at() }, [said('KG:uncommitted:\n')]], ...noAnswer.map((reply): [WorktreeCall, Reply[]] => [{ do: 'pending', ...at() }, [reply]]), [{ do: 'pending', ...at(SHELL) }, [{}]],
  [{ do: 'remove', ...at() }, [said('KG:removed\n')]], [{ do: 'remove', ...at(), stands: true }, [said('KG:removed\n')]], [{ do: 'remove', ...at(), stands: true }, [said('KG:not-ours:other-task\n')]], [{ do: 'remove', ...at(), stands: true }, [{ throws: 'the link is down' }]], ...['other-task', 'other-branch', 'husk', 'x'].map((state): [WorktreeCall, Reply[]] => [{ do: 'remove', ...at() }, [said(`KG:not-ours:${state}\n`)]]), ...noAnswer.map((reply): [WorktreeCall, Reply[]] => [{ do: 'remove', path: worktree('7'), owner: { id: 'a', branch: null } }, [reply]]),
  [{ do: 'remove', ...at() }, [said('KG:not-ours:husk\n', { code: 1 })]], [{ do: 'remove', ...at(`${SHELL}/src`) }, [{}]], [{ do: 'remove', ...at(SHELL) }, [{}]],
];

const hostPaths = (paths: string[], shell: string, repo: string): Promise<unknown[]> => Promise.all(paths.map((path) => outcomeOf((async () => hostWorktreePathFor(path, shell, repo))())));

/** The scripts themselves, which the other recordings only sum up. */
async function gitScripts(): Promise<string[]> {
  const scripts: string[] = [];
  const runCommand = async (request: HostCommandRequest): Promise<HostCommandResult> => { scripts.push(request.args[1]); return { code: 0, stdout: `KG:code:0\nKG:size:${FIRST * 1000}\nKG:id:git-1-2\nKG:owner:free\n`, stderr: '', timedOut: false }; };
  const git = new HostGit({ hostDirectory: '/x', runCommand });
  const worktrees = new HostWorktrees({ hostRepoPath: REPO, shellFolder: SHELL, runCommand });
  for (const work of [
    () => git.run([]), () => git.readObject('a', { maxBytes: 1 }), () => git.readWorkingFile('a', 1), () => git.countUntracked(['a']), () => git.fingerprint(),
    () => worktrees.ensureWorktree(TASK, { worktreesEnabled: true, defaultBaseBranch: 'main' }), () => worktrees.removeWorktree(worktree('7'), OWNER), () => worktrees.worktreeOwnership(worktree('7'), OWNER), () => worktrees.pendingChanges(worktree('7'), OWNER),
  ]) await work().catch(() => undefined);
  return scripts;
}

async function worktreesOfProjects(projects: string[]): Promise<unknown> {
  const asked: unknown[] = [];
  const resolver = createRemoteWorktreeResolver({
    remoteOfProjectPath: (path) => (path === SHELL ? { hostId: 'host-1', path: REPO } : null),
    runCommand: async (hostId, request) => { asked.push([hostId, request.cwd, request.args[3]]); return { code: 0, stdout: 'KG:owner:ours\n', stderr: '', timedOut: false }; },
  });
  const found: unknown[] = [];
  for (const project of projects) found.push(await resolver(project)?.worktreeOwnership(worktree('7'), OWNER) ?? null);
  return { found, asked };
}

const PLATFORM = 'linux' as const;
export const hostGit = {
  'host-git': { call: runGit, inputs: gitCalls, platform: PLATFORM },
  'host-git-folders': { call: gitOfFolders, inputs: [[['/data/shells/lab', '/data/shells/lab/.app/worktrees/7', '/data/shells/lab/inner', '/data/shells/lab/inner/a', '/data/shells/lab-2', '/data/shells/\u00e9/x', '/data', '']]], platform: PLATFORM },
  'host-worktrees': { call: runWorktree, inputs: worktreeCalls, files: {}, platform: PLATFORM },
  'host-worktrees-blocked': { call: runWorktree, inputs: [[ensure(), [made('7'), said('KG:removed\n')]], [ensure(), [made('7'), { throws: 'gone' }]]], files: { [worktree('7')]: 'a file where the folder goes' }, platform: PLATFORM },
  'host-worktree-paths': {
    call: hostPaths, platform: PLATFORM,
    inputs: [[[worktree('7'), worktree('a b'), worktree('7/src'), worktree(''), worktree('.'), worktree('..'), SHELL, `${SHELL}/src/worktrees/7`, `${SHELL}/../elsewhere`, '/other/.kangentic/worktrees/7', worktree('7/')], SHELL, REPO], [[worktree('7')], SHELL, `${REPO}//`]],
  },
  'host-worktree-projects': { call: worktreesOfProjects, inputs: [[[SHELL, '/data/shells/other']]], platform: PLATFORM },
  'host-git-scripts': { call: gitScripts, inputs: [[]], files: {}, platform: PLATFORM },
};