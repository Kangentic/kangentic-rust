// Where a commit or push works, and staging. Git runs on a host here, so that no folder has to be there.
import { PATHS } from '../../../../src/main/config/paths';
import { closeProjectDb, getProjectDb } from '../../../../src/main/db/database';
import { assertTargetReady, resolveGitTarget, withDirectoryAction, type ResolvedGitTarget } from '../../../../src/main/git-actions/action-target';
import { commitChanges, pullPullRequestHead, pushCommits, pushDestination } from '../../../../src/main/git-actions/commit-and-push';
import { readBaseRange, readCommitDiff } from '../../../../src/main/git-actions/draft-text';
import { checkedPaths, discardFileInTarget, snapshotFileInTarget, stageFilesInTarget, stagingArgs } from '../../../../src/main/git-actions/stage-files';
import { setRemoteGitResolver, type RemoteGitRunner } from '../../../../src/main/git/remote-git';
import type { GitWorkDetail } from '../../../../src/main/git/work-state';
import type { IpcContext } from '../../../../src/main/ipc/ipc-context';
import { RefusalError } from '../../../../src/shared/error-reporting/refusal';
import type { GitActionTarget, GitDiscardFileInput, GitStageFilesInput } from '../../../../src/shared/git/git-work-state';
import { sessionsOf, setUp, type Running } from './linking-world';
import { FILES, outcomeOf, play, type Outside, type Step } from './outside';

const here = '/repo';
/** The task of a worktree on this branch, or none. */
const at = (branch: unknown) => ({ directory: here, task: branch ? { worktree_path: here, branch_name: branch } : null }) as unknown as ResolvedGitTarget;

/** What git says of a checkout: on `work`, with nothing staged and a remote, unless it says otherwise. */
const work = (more: unknown) => ({ branch: 'work', stagedFileCount: 0, pushTarget: null, pushRepository: null, pushRemote: 'origin', pushUrl: null, pullRequestHeadSha: null, ...(more as object) }) as unknown as GitWorkDetail;

const step = async ([method, ...given]: Step): Promise<unknown> => {
  switch (method) {
    case 'stage': return stageFilesInTarget(at(given[1]), given[0] as GitStageFilesInput);
    case 'snapshot': return snapshotFileInTarget(at(null), given[0] as string);
    case 'discard': return discardFileInTarget(at(given[1]), given[0] as GitDiscardFileInput);
    case 'during': return withDirectoryAction(given[1] as string ?? here, () => step(given[0] as Step));
    case 'together': return Promise.all((given as Step[]).map((each) => outcomeOf(() => step(each))));
    case 'commit': return commitChanges(here, work(given[0]), given[1] as string);
    case 'commit diff': return readCommitDiff(here, given[0] as boolean);
    case 'base range': return (({ commits, diff }) => [commits, diff])(await readBaseRange(here, given[0] as string));
    case 'destination': return pushDestination(work(given[0]));
    case 'push': return pushCommits(here, work(given[0]));
    // An agent that started since the fetch stops the merge.
    case 'pull': return pullPullRequestHead(here, work(given[0]), given[1] ? () => { throw new RefusalError('Occupied'); } : undefined);
    default: throw new Error(method);
  }
};
const run = (outside: Outside, steps: Step[]) => play(outside, steps, step);
const host = (...answers: Outside['answers']): Outside => ({ remotes: null, onHost: true, answers });
const failed = (exitCode: number, stderr = '') => ({ stderr, exitCode });
const BRANCH: Outside['answers'][number] = ['symbolic-ref', 'work\n'];
const HEAD: Outside['answers'][number] = ['rev-parse', 'abc\n'];
const stage = (paths: string[] | 'all', staged: boolean, ...branch: string[]): Step => ['stage', { paths, staged }, ...branch];
const discard = (path: string, expectedObjectId: string | null): Step => ['discard', { path, expectedObjectId }];
const GONE = failed(128, "fatal: could not open 'a.txt' for reading: No such file or directory");

const PATHS_GIVEN = [
  [], [''], ['a'], ['a', 'a'], ['a', './a', 'b//c', 'b/./c', 'b/x/../c'], ['dir/'], ['.'], ['./'], ['a/..'], ['..'], ['../a'], ['a/../../b'], ['..a'], ['/a'], ['C:/a'], ['c:\\a'], ['C:a'],
  ['a\\b'], ['..\\a'], ['\\a'], ['app/[id]/route.ts'], ['caf\u00e9 \u{1F600}.txt'], [' '], ['-f'], ['a', ''], ['a', '../b'],
];
const paths = { call: checkedPaths, inputs: PATHS_GIVEN.map((given) => [given]) };

interface World {
  tasks: Array<Record<string, unknown>>;
  sessions?: Running[];
  open?: string | null;
  boardBase?: string;
  base?: string;
}
const context = ({ sessions = [], open = 'p', boardBase, base = 'main' }: World) => {
  return {
    currentProjectId: open,
    currentProjectPath: open && here,
    projectRepo: { getById: (id: string) => (id === 'p' || id === 'q' ? { path: here } : undefined) },
    boardConfigManager: { getDefaultBaseBranchForPath: () => boardBase },
    configManager: { getEffectiveConfig: () => ({ git: { defaultBaseBranch: base } }) },
    sessionManager: sessionsOf(sessions),
  } as unknown as IpcContext;
};
const resolve = (world: World, target: GitActionTarget, projectId: string | null) => outcomeOf(() => {
  Object.assign(PATHS, { configDir: '/data', projectDb: () => ':memory:' });
  closeProjectDb('p');
  setUp(getProjectDb('p'), world.tasks);
  const { task, ...rest } = resolveGitTarget(context(world), target, projectId ?? undefined);
  return { ...rest, task: task?.id ?? null };
});
const ready = (world: World, directory: string, branch: string | null, task: object | null) => outcomeOf(() => {
  setRemoteGitResolver(() => ({}) as RemoteGitRunner);
  try {
    return assertTargetReady(context(world), { directory, task } as ResolvedGitTarget, { branch } as GitWorkDetail);
  } finally {
    setRemoteGitResolver(null);
  }
});
const task = (more: object = {}) => ({ id: 't', branch_name: 'work', ...more });
const of = (taskId: string): GitActionTarget => ({ kind: 'task', taskId });
const session = (more: object) => ({ id: 's', taskId: 't', projectId: 'p', status: 'running' as const, cwd: here, activity: 'thinking', ...more }) as Running;
const TERMINAL: GitActionTarget = { kind: 'terminal', slot: 'one' };

const FORK = 'https://git.test/fork/app.git';
const SHA = 'a'.repeat(40);
const fork = (more: object = {}) => ({ pushUrl: FORK, pushRepository: 'fork/app', pushTarget: 'topic', pullRequestHeadSha: SHA, ...more });
const REJECTED = failed(1, '! [rejected] HEAD -> topic (non-fast-forward)\nerror: failed to push some refs');
const OFFLINE = failed(128, "fatal: unable to access 'https://git.test/': Could not resolve host: git.test");
const LOST = { stderr: 'host.example did not answer', unreachable: true as const };
const DESTINATIONS = [
  {}, { branch: null }, { pushRemote: null }, { pushTarget: 'topic' }, { pushTarget: 'work' }, { pushRemote: '' }, fork(), fork({ pushTarget: null }), fork({ pushTarget: '' }), fork({ pushRepository: null }), fork({ branch: null }), { pushUrl: '', pushTarget: 'topic' },
];

export default {
  'commit-changes': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(HEAD, ['git add', ''], ['git commit', '']), [['commit', {}, 'feat: caf\u00e9\n\n"body"'], ['commit', { stagedFileCount: 2 }, 'fix: a']]],
      [host(HEAD, ['git add', failed(128, "fatal: Unable to create '/r/.git/index.lock': File exists."), failed(1, 'odd'), LOST]), [['commit', {}, 'a'], ['commit', {}, 'a'], ['commit', {}, 'a']]],
      // A hook refuses. What was staged for this commit is unstaged again, and what the user staged stays.
      [host(HEAD, ['git add', ''], ['git commit', failed(1, 'lint failed')], ['restore', failed(1), '']), [['commit', {}, 'a'], ['commit', {}, 'a'], ['commit', { stagedFileCount: 1 }, 'a']]],
      [host(['rev-parse', failed(1), failed(128), LOST], ['git add', ''], ['git commit', failed(1, 'lint failed')], ['git rm', ''], ['restore', '']), [['commit', {}, 'a'], ['commit', {}, 'a'], ['commit', {}, 'a']]],
      [host(HEAD, ['git add', ''], ['git commit', LOST], ['restore', '']), [['commit', {}, 'a']]],
    ],
  },
  'draft-reads': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(['diff', 'a change\n'], ['ls-files', 'a.txt\0caf\u00e9 b.txt\0', '', failed(1), LOST]), [['commit diff', true], ...Array.from({ length: 4 }, (): Step => ['commit diff', false])]],
      // Before the first commit there is only what is new.
      [host(['diff', failed(128, 'fatal: bad revision')], ['ls-files', 'a.txt\0', '']), [['commit diff', false], ['commit diff', false], ['commit diff', true]]],
      [host(['log', ' feat: a\n\nbody\n\n', failed(128), 'fix: b\n', failed(128), failed(128), '\n'], ['diff', 'a change\n', failed(1), '']), [...Array.from({ length: 4 }, (): Step => ['base range', 'main'])]],
      [host(), [['base range', '--output=x'], ['base range', '']]],
    ],
  },
  'push-destination': { call: run, platform: 'linux' as const, inputs: [[host(), DESTINATIONS.map((each): Step => ['destination', each])]] },
  'push-commits': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(['git push', '']), DESTINATIONS.map((each): Step => ['push', each])],
      [host(['git push', '']), ['-topic', 'a b', 'a:b', 'a\u00a0b', '..', 'caf\u00e9', 'feat/a-1', 'a;b', ''].map((pushTarget): Step => ['push', { pushTarget }])],
      [host(['git push', '']), [['push', fork({ pushUrl: '--upload-pack=x' })], ['push', { pushRemote: '-x' }], ['push', fork({ pushUrl: '-x', pushRepository: null })]]],
      [host(['git push', REJECTED, OFFLINE, LOST]), [['push', {}], ['push', {}], ['push', {}]]],
    ],
  },
  'pull-head': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(['git fetch', ''], ['git merge', '']), [['pull', fork()], ['pull', { pushTarget: 'topic', pullRequestHeadSha: 'abc1234' }], ['pull', fork(), true]]],
      [host(), [{}, { pushTarget: 'topic' }, { pushTarget: 'topic', pullRequestHeadSha: SHA, pushRemote: null }, fork({ pushTarget: null }), fork({ pullRequestHeadSha: '' }), fork({ pullRequestHeadSha: 'HEAD' }), fork({ pullRequestHeadSha: '--x' }), fork({ pushTarget: '-x' }), fork({ pushUrl: '-x' })].map((each): Step => ['pull', each])],
      [host(['git fetch', OFFLINE, failed(1, 'odd\nlast'), LOST, failed(1)]), Array.from({ length: 4 }, (): Step => ['pull', fork(), true])],
      [host(['git fetch', ''], ['git merge', failed(128, 'fatal: Not possible to fast-forward, aborting.'), OFFLINE, LOST]), Array.from({ length: 3 }, (): Step => ['pull', fork()])],
    ],
  },
  'checked-paths-linux': { ...paths, platform: 'linux' as const },
  'checked-paths-win32': { ...paths, platform: 'win32' as const },
  'staging-args': {
    call: (given: string[] | 'all', staged: boolean, withHead: boolean) => stagingArgs({ paths: given, staged }, withHead),
    inputs: ([['b/../a', '[c]'], 'all'] as const).flatMap((given) => [true, false].flatMap((staged) => [true, false].map((withHead) => [given, staged, withHead]))),
  },
  'stage-files': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(BRANCH, HEAD, [' add ', ''], ['restore', '']), [stage(['a.txt', 'app/[id].ts'], true), stage('all', true), stage(['a.txt'], false), stage('all', false)]],
      // Before the first commit, and when git cannot say whether there is one.
      [host(BRANCH, ['rev-parse', failed(1), failed(1), failed(128, 'fatal: odd')], ['rm ', ''], ['restore', '']), [stage(['a.txt'], false), stage('all', false), stage('all', false)]],
      [host(BRANCH), [stage(['a.txt'], true)]],
      [host(BRANCH, [' add ', failed(128, 'hint: x\nfatal: \u001b[31mpathspec\u001b[0m'), failed(1), { stderr: 'host.example did not answer', unreachable: true }, { stderr: '', unreachable: true }]), [stage('all', true), stage('all', true), stage('all', true), stage('all', true)]],
      [host(BRANCH), [stage([], true), stage(['../a'], false), stage([''], true)]],
      // No branch, a branch of another task, and a git that cannot say.
      [host(['symbolic-ref', failed(1), '\n', failed(128, 'fatal: not a git repository'), 'other\n', 'work\n'], [' add ', '']), [stage('all', true), stage('all', true), stage('all', true), stage('all', true, 'work'), stage('all', true, 'work')]],
      [host(BRANCH, [' add ', '']), [['during', stage('all', true)], ['during', ['during', stage('all', true)]], ['during', ['during', stage('all', true), '/repo/']], ['during', stage('all', true), '/elsewhere'], stage('all', true)]],
      [host(BRANCH, HEAD, [' add ', failed(1, 'error: no'), ''], ['restore', '']), [['together', stage(['a'], true), stage(['b'], true), stage(['c'], false)]]],
    ],
  },
  'snapshot-file': {
    call: run, platform: 'linux' as const,
    inputs: [[host(['hash-object', 'abc\n', '\n', GONE, failed(128, 'fatal: x DOES NOT EXIST'), failed(128, 'fatal: is a directory'), failed(1), { stderr: 'gone', unreachable: true }]), [...Array.from({ length: 7 }, (): Step => ['snapshot', './a.txt']), ['snapshot', '..']]]],
  },
  'discard-file': {
    call: run, platform: 'linux' as const,
    inputs: [
      [host(BRANCH, ['ls-files', 'a.txt\n'], ['hash-object', 'abc\n'], ['restore', '', failed(1, 'error: no')]), [discard('dir/../a.txt', 'abc'), discard('a.txt', 'abc'), discard('deep/caf\u00e9.txt', 'old'), discard('deep/a.txt', null)]],
      [host(BRANCH, ['ls-files', ''], ['hash-object', 'abc\n'], ['clean', '', failed(1)]), [discard('[a].txt', 'abc'), discard('a.txt', 'abc')]],
      [host(BRANCH, ['ls-files', 'a.txt\n'], ['hash-object', GONE], ['restore', '']), [discard('a.txt', null), discard('a.txt', 'abc')]],
      [host(BRANCH, ['ls-files', failed(128, 'fatal: x')]), [discard('a.txt', 'abc'), discard('/a', 'abc'), ['during', discard('a.txt', 'abc')]]],
      [host(['symbolic-ref', failed(1), 'other\n']), [discard('a.txt', 'abc'), ['discard', { path: 'a.txt', expectedObjectId: 'abc' }, 'work']]],
    ],
  },
  'resolve-git-target': {
    call: resolve, files: FILES, platform: 'linux' as const,
    inputs: [
      [{ tasks: [task()] }, of('t'), null], [{ tasks: [task()], open: 'q' }, of('t'), 'p'], [{ tasks: [task()], open: null }, of('t'), null], [{ tasks: [] }, of('t'), 'gone'], [{ tasks: [] }, of('t'), ''],
      [{ tasks: [task()] }, of('nobody'), 'p'],
      [{ tasks: [task({ worktree_path: '/repo/wt', resolved_base_branch: 'next' })], sessions: [session({ status: 'exited', id: 'old' }), session({ id: 'new', status: 'queued' })] }, of('t'), 'p'],
      [{ tasks: [task({ worktree_path: '/repo/wt', base_branch: 'release', resolved_base_branch: 'next' })], boardBase: 'trunk' }, of('t'), 'p'],
      [{ tasks: [task()], boardBase: 'trunk', base: 'dev' }, of('t'), 'p'], [{ tasks: [task()], boardBase: '', base: 'dev' }, of('t'), 'p'], [{ tasks: [task()], base: '' }, of('t'), 'p'],
      [{ tasks: [task({ swimlane_id: 'done' })] }, of('t'), 'p'], [{ tasks: [task({ swimlane_id: 'todo' })] }, of('t'), 'p'], [{ tasks: [task({ archived_at: 't' })] }, of('t'), 'p'], [{ tasks: [task({ archived_at: 't', swimlane_id: 'todo' })] }, of('t'), 'p'],
      [{ tasks: [], sessions: [session({ id: 'other', commandTerminalSlot: 'two', transient: true }), session({ id: 'mine', commandTerminalSlot: 'one', transient: true })], boardBase: 'trunk' }, TERMINAL, null],
      [{ tasks: [] }, TERMINAL, 'q'], [{ tasks: [], open: null }, TERMINAL, null],
    ],
  },
  'target-ready': {
    call: ready, platform: 'linux' as const,
    inputs: [
      [{ tasks: [] }, here, 'work', null], [{ tasks: [] }, here, null, null],
      ...[{ worktree_path: here, branch_name: 'work' }, { worktree_path: here, branch_name: null }, { worktree_path: null, branch_name: 'work' }].flatMap((of) => ['work', 'other'].map((branch) => [{ tasks: [] }, here, branch, of])),
      ...[
        {}, { activity: 'idle' }, { activity: 'permission' }, { activity: undefined }, { held: true }, { cwd: '/repo/wt/..' }, { cwd: '/repo/' }, { cwd: '/repo/wt' }, { cwd: '' }, { cwd: '/home/dev/repo', commandCwd: here }, { commandCwd: '/elsewhere' }, { commandCwd: '' },
        { status: 'queued' }, { status: 'suspended' }, { workflowId: 'w' }, { workflowId: null }, { designAgentFor: 't' },
      ].map((more) => [{ tasks: [], sessions: [session(more)] }, here, 'work', null]),
      [{ tasks: [], sessions: [session({ id: 'a', activity: 'idle' }), session({ id: 'b' })] }, here, 'work', null],
    ],
  },
};
