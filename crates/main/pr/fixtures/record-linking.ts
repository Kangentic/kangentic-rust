// How a task finds its pull request, keeps it fresh and forgets it.
import { prRepollInFlightFromGitConfig, prResolveOptionsFromGitConfig } from '../../../../src/main/pr/pr-linking';
import { nextPRDueAt, pickNextDuePR } from '../../../../src/main/pr/pr-refresh';
import { APP, playBoard, pull, type Board, type Reply } from './linking-world';
import type { Step } from './outside';

const [A, B, C] = ['a', 'b', 'c'].map((digit) => digit.repeat(40));
const FORK = 'https://git.test/fork/app.git';
const files = { '/repo/README.md': '', '/repo/wt/README.md': '' };
const setting = { files, platform: 'linux' as const };

type Answers = NonNullable<Board['answers']>;
/** The branch and the commit in the task's checkout. */
const checkout = (branch: string, sha: string): Answers => [['rev-parse --abbrev-ref HEAD', branch], ['rev-parse HEAD', sha]];
/** How many commits the task has of its own. */
const ahead = (count: number | string): Answers => [['rev-list --count', String(count)]];
/** The branches whose last commit is A, as git lists them. */
const tips = (...names: string[]): Answers => [['for-each-ref --format=%(objectname) %(refname)', names.map((name) => `${A} ${name}\n`).join('')], ['refs/tags/', '']];
const WT = '/repo/wt';
const linked = (number: number, rest: object = {}) => ({ pr_number: number, pr_url: pull(number), pr_state: 'open', ...rest });
const link = (rest: object = {}): Step => ['link', { taskId: 't', ...rest }];
const task = (columns: object = {}) => ({ id: 't', ...columns });
const other = (columns: object = {}) => ({ id: 'other', title: 'The other', ...columns });
const board = (tasks: object[], answers: Answers = [], rest: Partial<Board> = {}): Board => ({ tasks: tasks as Board['tasks'], answers, ...rest });
const on = (branch: string, reply: Reply, ...more: Reply[]): Answers[number] => [`branch ${branch} into`, reply, ...more];
const head = (sha: string | null, rest: object = {}) => ({ sha, branch: 'work', repository: null, maintainerCanPush: null, ...rest });
const broken = (text: string): Reply => ({ fails: 'broken', text });

const LADDER: Array<[Board, Step[]]> = [
  // No way to look.
  [board([task()]), [link(), ['checked', 't']]],
  [board([]), [link(), ['link', {}], ['link', { projectId: 'q', taskId: 't' }], ['link', { projectId: 'broken', taskId: 't' }], ['open', null], link()]],
  [board([task({ worktree_path: WT })], [['rev-parse', { stderr: 'no' }]]), [link()]],
  [board([task({ worktree_path: '', branch_name: 'work' })]), [link()]],
  [board([task({ branch_name: '', head_sha: '', pushed_branch: '' })]), [link()]],
  // The number, in the task's checkout.
  [board([task({ ...linked(7), branch_name: 'work' })], [['number 7', { number: 7, state: 'merged' }]]), [link(), link(), link({ force: true })]],
  [board([task({ ...linked(7), branch_name: 'work', worktree_path: WT })], [...checkout('work', A), ['number 7', { number: 7, ready: 'ready' }]]), [link()]],
  [board([task({ ...linked(7), branch_name: 'work' })], [on('work', { number: 8, state: 'draft' })]), [link()]],
  [board([task({ ...linked(7), branch_name: 'work' })], [['number 7', { fails: 'transient', text: 'busy' }], on('work', { number: 8 })]), [link()]],
  // The branch of the checkout, with the bases it may merge into.
  [board([task({ branch_name: 'old', worktree_path: WT, base_branch: 'release' })], [...checkout('new', A), on('new', { number: 3 })]), [link()]],
  [board([task({ branch_name: 'old', worktree_path: WT, base_branch: '', resolved_base_branch: 'next' })], [...checkout('HEAD', A), on('old', { number: 3 })]), [link()]],
  [board([task({ branch_name: 'work' })], [on('work', { number: 3, ready: 'blocked' })]), [link({ caller: 'agent' })]],
  // The commit, when it is the task's own.
  [board([task({ worktree_path: WT })], [...checkout('HEAD', A), ...ahead(2), [`commit ${A}`, { number: 4 }]]), [link()]],
  [board([task({ worktree_path: WT, branch_name: 'work' })], [...checkout('work', A), ...ahead(0), [`commit ${A}`, { number: 4 }]]), [link()]],
  [board([task({ head_sha: A, branch_name: 'work' })], [...ahead(1), [`commit ${A}`, { number: 4 }], on('work', { number: 5 })]), [link()]],
  [board([task({ head_sha: A }), other(linked(4))], [...ahead(1), [`commit ${A}`, { number: 4 }]]), [link()]],
  [board([task({ head_sha: A }), other({ ...linked(4), pr_url: pull(4, 'else/where') })], [...ahead(1), [`commit ${A}`, { number: 4 }]]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), [`commit ${A}`, { number: 4 }]], { lacks: ['verifiesCommitOwnership'] }), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), [`commit ${A}`, { number: 4 }]], { lacks: ['resolveByCommit'] }), [link()]],
  [board([task({ head_sha: A, base_branch: 'release' })], [['rev-list --count release..', '1'], [`commit ${A}`, { number: 4 }]]), [link()]],
  [board([task({ head_sha: A })], [['rev-list --count trunk..', '1'], [`commit ${A}`, { number: 4 }]], { boardBase: 'trunk' }), [link()]],
  // The branch it was pushed to.
  [board([task({ branch_name: 'work', pushed_branch: 'feature' })], [on('feature', { number: 5 })]), [link()]],
  [board([task({ branch_name: 'work', pushed_branch: 'work' })]), [link()]],
  // The branches at its commit.
  [board([task({ head_sha: A, branch_name: 'work' })], [...ahead(1), ...tips('refs/remotes/origin/feature', 'refs/heads/work'), on('feature', { number: 6 })]), [link()]],
  [board([task({ head_sha: A, branch_name: 'work' })], [...ahead(1), ...tips('refs/remotes/origin/feature')]), [link()]],
  [board([task({ head_sha: A, branch_name: 'work' })], [...ahead(0), ...tips('refs/remotes/origin/feature')]), [link()]],
  [board([task({ head_sha: A }), other({ branch_name: 'feature' })], [...ahead(1), ...tips('refs/remotes/origin/feature')]), [link()]],
  [board([task({ head_sha: A }), other({ pushed_branch: 'feature' })], [...ahead(1), ...tips('refs/remotes/origin/feature'), on('feature', { number: 6 })]), [link()]],
  [board([task({ head_sha: A }), other(linked(6))], [...ahead(1), ...tips('refs/remotes/origin/feature'), on('feature', { number: 6 })]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/one', 'refs/remotes/origin/two'), on('two', { number: 6 })]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/one', 'refs/remotes/origin/two'), on('one', { number: 6 }), on('two', { number: 6 })]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/one', 'refs/remotes/origin/two'), on('one', { number: 6 }), on('two', { number: 7 })]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/one', 'refs/remotes/origin/two')]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/one', 'refs/remotes/origin/two', 'refs/remotes/origin/three'), on('one', { number: 6 })]), [link()]],
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/feature', 'refs/remotes/origin/main'), on('feature', { number: 6 })]), [link()]],
  // A branch found at the commit stays, whatever comes of the look.
  [board([task({ head_sha: A, branch_name: 'work' })], [...ahead(1), on('work', { fails: 'transient', text: 'busy' }), ...tips('refs/remotes/origin/feature')]), [link()]],
  [board([task({ head_sha: A, branch_name: 'work', pushed_branch: 'feature' })], [...ahead(1), ...tips('refs/remotes/origin/feature')]), [link()]],
  // Nobody said which branch the work starts from.
  [board([task({ head_sha: A })], [...ahead(1), ...tips('refs/remotes/origin/feature'), on('feature', { number: 6 })]), [['link with', 't', {}], ['link with', 't', { projectPath: null, force: true }]]],
  // Without a project the checkout is all there is.
  [board([task({ worktree_path: WT, resolved_base_branch: 'main' })], [...checkout('HEAD', A), ...ahead(1), ...tips('refs/remotes/origin/feature'), on('feature', { number: 6 })]), [['link with', 't', { projectPath: null }]]],
  [board([task({ head_sha: A, resolved_base_branch: 'main' })], [...ahead(1), ...tips('refs/remotes/origin/feature'), on('feature', { number: 6 })]), [['link with', 't', {}]]],
];

const FORGETS: Array<[Board, Step[]]> = [
  // No pull request any more.
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready', pr_head_sha: A, pr_head_branch: 'x', pr_head_repository: 'f/app', pr_maintainer_can_push: 1, pr_head_local_sha: A }), branch_name: 'work' })]), [link()]],
  [board([task({ ...linked(7), branch_name: 'work' })]), [link({ preserveLinkOnNotFound: true })]],
  [board([task({ pr_state: 'open', branch_name: 'work' })]), [link()]],
  // One in another repository is only read at its own address.
  [board([task({ ...linked(7), pr_url: pull(7, 'else/where'), branch_name: 'work' })], [['url ', { number: 7, repository: 'else/where', state: 'merged' }]]), [link()]],
  [board([task({ ...linked(7), pr_url: pull(7, 'else/where'), branch_name: 'work' })]), [link()]],
  [board([task({ ...linked(7), pr_url: pull(7, 'else/where'), branch_name: 'work' })], [['url ', { fails: 'unavailable', text: 'no tool' }]]), [link({ scrollback: pull(9) })]],
  [board([task({ ...linked(7), pr_url: pull(7, 'else/where'), branch_name: 'work' })], [], { lacks: ['resolveByUrl'] }), [link()]],
  [board([task({ ...linked(7), pr_url: pull(7, 'fork/app'), branch_name: 'work' })], [], { remotes: [APP, FORK] }), [link()]],
  [board([task({ ...linked(7), branch_name: 'work' })], [], { lacks: ['remoteRepository'] }), [link()]],
];

const DEGRADES: Array<[Board, Step[]]> = [
  // Nobody can be asked. The link stays, and the terminal's text can give one.
  [board([task({ ...linked(7), branch_name: 'work' })], [], { remotes: null }), [link(), link({ force: true })]],
  [board([task({ ...linked(7), branch_name: 'work' })], [], { remotes: [] }), [link()]],
  [board([task({ ...linked(7), branch_name: 'work' })], [], { remotes: ['https://unknown.test/a/b.git'] }), [link()]],
  [board([task({ branch_name: 'work' })], [], { remotes: ['https://unknown.test/a/b.git'] }), [link()]],
  [board([task({ branch_name: 'work' })], [], { lacks: ['resolveForBranch'] }), [link()]],
  [board([task({ branch_name: 'work' })], [on('work', { fails: 'unavailable', text: 'gh is missing' })]), [link({ scrollback: `see ${pull(9)} and ${pull(12)}.` }), link({ force: true }), link({ force: true, scrollback: '' })]],
  [board([task({ branch_name: 'work' })], [on('work', { fails: 'transient', text: 'busy' })]), [link({ scrollback: `\u001b]8;;${pull(9)}\u001b\\PR\u001b]8;;\u001b\\` })]],
  [board([task({ ...linked(9, { pr_state: 'draft', pr_merge_readiness: 'blocked' }), branch_name: 'work' })], [['number 9', { fails: 'transient', text: 'busy' }]]), [link({ scrollback: pull(9) }), link({ force: true, scrollback: pull(10) })]],
  [board([task({ branch_name: 'work' })], [on('work', { fails: 'sign-in', text: 'git.test' })]), [link()]],
  [board([task({ ...linked(7), branch_name: 'work', head_sha: B, worktree_path: WT })], [...checkout('work', A), ['number 7', { fails: 'unavailable', text: 'none' }], on('work', { fails: 'transient', text: 'busy' })]), [link()]],
  // The address may be one of another repository, and the last one counts.
  [board([task({ branch_name: 'work' })], [on('work', { fails: 'unavailable', text: 'gh is missing' })]), [link({ scrollback: `see ${pull(9, 'else/where')}` }), link({ force: true, scrollback: `${pull(10)} ${pull(11, 'else/where')}` })]],
  [board([task({ ...linked(7), branch_name: 'work' })], [['number 7', { fails: 'sign-in', text: 'git.test' }], on('work', { fails: 'sign-in', text: 'git.test' })]), [link()]],
  // A defect is told to the developers. The link stays.
  [board([task({ ...linked(7), branch_name: 'work' })], [['number 7', broken('it broke')]]), [link({ scrollback: pull(9) })]],
  // The same reason is told once, and again after 32 others.
  [board([task({ branch_name: 'work' })], [on('work', ...Array.from({ length: 33 }, (_, index): Reply => ({ fails: 'unavailable', text: `reason ${index}` })), { fails: 'unavailable', text: 'reason 32' }, { fails: 'unavailable', text: 'reason 0' }) as Answers[number]]), Array.from({ length: 35 }, () => link({ force: true }))],
];

const HEADS: Array<[Board, Step[]]> = [
  // The commit as the checkout names it.
  [board([task({ branch_name: 'work', worktree_path: WT })], [...checkout('work', A), [`rev-parse --verify --quiet ${B}`, B], on('work', { number: 3, head: head(B, { repository: 'fork/app', maintainerCanPush: true }) })]), [link(), link({ force: true })]],
  [board([task({ branch_name: 'work' })], [on('work', { number: 3, head: head(B) }, { number: 3 }, { number: 4 })]), [link(), link({ force: true }), link({ force: true })]],
  [board([task({ branch_name: 'work', worktree_path: WT })], [...checkout('work', A), [`rev-parse --verify`, { stderr: 'no' }], on('work', { number: 3, head: head('B'.repeat(12)) })]), [link()]],
  // The platform lags behind a push, so the newer commit stays. After another push it goes.
  [board([task({ ...linked(3), pr_head_sha: B, pr_head_branch: 'work', pr_head_local_sha: B, branch_name: 'work', worktree_path: WT })], [...checkout('work', A), [`rev-parse --verify --quiet ${C}`, C], ['merge-base', C, B], ['number 3', { number: 3, head: head(C) }]]), [link(), link({ force: true })]],
  [board([task({ ...linked(3), pr_head_sha: B, pr_head_branch: 'work', pr_head_local_sha: B, branch_name: 'work', worktree_path: WT })], [...checkout('work', A), [`rev-parse --verify --quiet ${C}`, C], ['merge-base', { stderr: '' }], ['number 3', { number: 3, head: head(C) }]]), [link()]],
  [board([task({ ...linked(3), pr_head_sha: 'ABC1234', pr_head_branch: 'work', pr_head_local_sha: `abc1234${'0'.repeat(33)}`, branch_name: 'work', worktree_path: WT })], [...checkout('work', A), ['number 3', { number: 3, head: head('ABC1234') }]]), [link()]],
  [board([task({ ...linked(3), pr_head_sha: B, pr_head_branch: 'work', pr_head_local_sha: B, branch_name: 'work' })], [['number 3', { number: 3, head: head(C) }, { number: 3, head: head(null) }]]), [link(), link({ force: true })]],
];

const REPOLLS: Array<[Board, Step[]]> = [
  // No verdict yet after a push. The old one stays for two looks, and then the platform is taken at its word.
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['wait', 4_000], ['wait', 1_000], ['wait', 19_000], ['wait', 2_000], ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }, { number: 7, ready: 'blocked' }]]), [link(), link({ force: true }), ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['cancel', 't'], ['wait', 60_000], link(), ['cancel'], ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'unknown' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, state: 'merged', ready: 'unknown' }]]), [link(), ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['sql', 'DELETE FROM tasks'], ['wait', 60_000]]],
  // Its checks run. It looks again each 30 seconds, for half an hour.
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, ready: 'running' }), ['number 7', { number: 7, ready: 'running' }, { number: 7, ready: 'queued' }, { number: 7, ready: 'ready' }]], { git: { prAutoRefresh: true } }), [link(), ['wait', 30_000], ['wait', 30_000], ['wait', 30_000], ['wait', 300_000]]],
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, ready: 'running' }), ['number 7', { number: 7, ready: 'running' }]]), [link(), ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'running' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'running' }]], { git: { prAutoRefresh: true } }), [link(), ['wait', 29 * 60_000], ['wait', 60_000], ['wait', 60_000], ['wait', 60_000], link()]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'running' }), branch_name: 'work' })], [['number 7', { number: 7, state: 'draft', ready: 'running' }]], { git: { prAutoRefresh: true } }), [link(), ['wait', 60_000]]],
  // A look that fails later does not read the terminal's text of the first one. A defect is reported once, and the reporter here does not count.
  ...(['unavailable', 'transient', 'broken'] as const).map((fails): [Board, Step[]] => [board([task({ branch_name: 'work' })], [on('work', { number: 7, ready: 'running' }), ['number 7', { fails, text: 'later' }]], { git: { prAutoRefresh: true } }), [link({ scrollback: pull(9) }), ['wait', 30_000], ...(fails === 'broken' ? [] : [['wait', 30_000] as Step])]]),
  // A trigger inside the minute still starts the wait.
  [board([task({ ...linked(7, { pr_merge_readiness: 'running' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'running' }]], { git: { prAutoRefresh: true } }), [link(), ['cancel'], link(), ['wait', 31_000]]],
  // A caller with settings of its own hears of a later look in another way.
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, ready: 'running' }), ['number 7', { number: 7, ready: 'ready' }]]), [['link with', 't', { repollInFlightVerdict: true }], ['wait', 60_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }, { number: 7, ready: 'blocked' }]]), [['link with', 't', { onRepollLinked: null }], ['wait', 60_000]]],
  // A second look while one already waits adds no other wait, so both of the waits still happen.
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), link({ force: true }), ['wait', 6_000], ['wait', 60_000]]],
  // The project goes away under a look at running checks.
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, ready: 'running' }), ['number 7', { number: 7, ready: 'running' }]], { git: { prAutoRefresh: true } }), [link(), ['delete project'], ['wait', 60_000]]],
  // A look that waits its turn, and a project that goes away under one.
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, after: 500 })]), [link(), link(), link({ force: true }), ['wait', 1_000], ['wait', 1_000]]],
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, after: 500 })]), [link(), ['delete project'], ['wait', 1_000]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['delete project'], ['wait', 60_000]]],
];

const THROTTLE: Array<[Board, Step[]]> = [
  [board([task({ branch_name: 'work' })], [on('work', { number: 7 })]), [link(), ['checked', 't'], link(), ['wait', 30_000], link({ bypassThrottle: true }), ['checked', 't'], ['wait', 60_000], link(), ['checked', 't']]],
  [board([task({ ...linked(7, { pr_state: 'closed' }), branch_name: 'work' })], [['number 7', { number: 7 }]]), [link(), link({ bypassThrottle: true }), link({ force: true })]],
  [board([task({ branch_name: 'work', session_id: 'session-1' })], [on('work', { number: 7 })], { git: { prBypassCountsAsReady: true } }), [['link', { sessionId: 'session-2' }], ['link', { sessionId: 'session-1', caller: 'agent' }]]],
  [board([task({ branch_name: 'work' })], [on('work', { number: 7 })]), [['open', 'q'], ['link', { branchName: 'work' }], ['link', { branchName: 'work', projectId: 'p' }]]],
  [board([task({ branch_name: 'work', session_id: 'session-1' })], [on('work', { number: 7 })]), [['open', 'q'], ['link', { sessionId: 'session-1' }]]],
];

const AFTER_A_MOVE: Array<[Board, Step[]]> = [
  [board([task({ branch_name: 'work' })], [on('work', { number: 7 })]), [['auto', 't', 'p']]],
  [board([task({ head_sha: A })], [...ahead(0)]), [['auto', 't', null]]],
  [board([task({ pr_number: 7 })], [['number 7', broken('it broke')]]), [['auto', 't', 'p']]],
  [board([task(), other({ branch_name: 'work', swimlane_id: 'todo' })]), [['auto', 't', 'p'], ['auto', 'other', 'p'], ['auto', 'nobody', 'p'], ['auto', 't', 'broken'], ['open', null], ['auto', 't', null]]],
  // The project closes before the look ends.
  [board([task({ branch_name: 'work' })], [on('work', { number: 7, after: 500 })]), [['auto', 't', 'p'], ['delete project'], ['wait', 1_000]]],
];

const PUSHES: Array<[Board, Step[]]> = [
  [board([task({ session_id: 'session-1', branch_name: 'work' })]), [['pushed', 'session-1', 'feature'], ['pushed', 'session-1', 'feature'], ['pushed', 'session-1', 'work'], ['pushed', 'session-1', 'main'], ['pushed', 'session-2', 'x']]],
  [board([task({ session_id: 'session-1', base_branch: 'release' })], [], { boardBase: 'trunk' }), [['pushed', 'session-1', 'release'], ['pushed', 'session-1', 'trunk']]],
  [board([task({ session_id: 'session-1', resolved_base_branch: 'next' })]), [['pushed', 'session-1', 'next'], ['pushed', 'session-1', 'main']]],
  [board([task({ session_id: 'session-1', swimlane_id: 'todo' })], [], { boardBase: 'trunk' }), [['pushed', 'session-1', 'feature'], ['sql', "UPDATE tasks SET swimlane_id = 'done'"], ['pushed', 'session-1', 'trunk'], ['pushed', 'session-1', 'feature']]],
  [board([task({ session_id: 'gone-1' })]), [['open', null], ['pushed', 'gone-1', 'feature'], ['open', 'broken'], ['pushed', 'gone-1', 'feature'], ['open', 'p'], ['pushed', 'gone-1', 'feature']]],
];

const EVERYTHING = linked(7, { pr_merge_readiness: 'ready', pr_head_sha: A, pr_head_branch: 'x', pr_head_repository: 'f/app', pr_maintainer_can_push: 0, pr_head_local_sha: A, pushed_branch: 'feature', head_sha: A });
const RESETS: Array<[Board, Step[]]> = [
  [board([task({ ...EVERYTHING, branch_name: 'work' })]), [['forget', 't'], ['forget', 't']]],
  // The end of the task writes its commit back after the link went, so the move forgets once more, with the task as it was.
  [board([task({ ...EVERYTHING, branch_name: 'work' })]), [['forget', 't'], ['sql', `UPDATE tasks SET head_sha = '${B}', branch_name = NULL`], ['forget', 't', { ...EVERYTHING, pr_maintainer_can_push: false, branch_name: 'work' }]]],
  [board([task({ pushed_branch: 'feature' })]), [['forget', 't']]],
  [board([task({ pr_state: 'open' })]), [['forget', 't'], ['forget', 't', { worktree_path: WT }]]],
  [board([task({ pr_head_sha: A })]), [['forget', 't', { branch_name: 'work' }]]],
  [board([task({ branch_name: 'work' })]), [['forget', 't'], ['forget', 't', { id: 'nobody' }]]],
  [board([task({ ...linked(7, { pr_merge_readiness: 'ready' }), branch_name: 'work' })], [['number 7', { number: 7, ready: 'unknown' }]]), [link(), ['forget', 't'], ['wait', 60_000]]],
];

const PROMOTIONS: Array<[Board, Step[]]> = [
  [board([task()]), [['promote', 't', ` ${pull(7)} `, '/repo'], ['promote', 't', pull(8), '/repo']]],
  [board([task()]), [['promote', 't', null, '/repo'], ['promote', 't', '  ', '/repo'], ['promote', 't', 'https://git.test/team/app/issues/1', '/repo'], ['promote', 't', pull(7), null], ['promote', 't', pull(7), ''], ['promote', 't', pull(7, 'else/where'), '/repo'], ['promote', 'nobody', pull(7), '/repo']]],
  [board([task({ pr_number: 3 })]), [['promote', 't', pull(7), '/repo']]],
  [board([task()], [], { remotes: ['https://git.test/Team/App.git'] }), [['promote', 't', `${pull(7)}#files`, '/repo']]],
  [board([task()], [], { lacks: ['commitWebUrl'] }), [['promote', 't', pull(7), '/repo']]],
  [board([task()], [], { remotes: null }), [['promote', 't', pull(7), '/repo']]],
];

const each = (columns: object[]) => columns.map((column, index) => ({ id: `t${index}`, ...column }));
const ELIGIBLE = each([
  { branch_name: 'work' }, { pr_number: 7 }, { pr_number: 7, pr_state: 'merged' }, { pr_number: 7, pr_state: 'closed' }, { worktree_path: WT }, { pushed_branch: 'x' },
  { pushed_branch: 'x', swimlane_id: 'done' }, { pr_number: 7, swimlane_id: 'done' }, { pr_number: 7, swimlane_id: 'todo' }, { worktree_path: WT, swimlane_id: 'done' }, { pushed_branch: 'x', pr_state: 'open', swimlane_id: 'todo' },
]);
const two = () => each([{ ...linked(1), branch_name: 'one' }, { ...linked(2), branch_name: 'two' }]);
const both: Answers = [['number 1', { number: 1 }], ['number 2', { number: 2 }]];
const auto = { git: { prAutoRefresh: true } };
const SCHEDULER: Array<[Board, Step[]]> = [
  [board(ELIGIBLE), [['eligible', 'p'], ['eligible', 'q'], ['eligible', 'broken']]],
  // The sweep, then the queue: the oldest look first, ten seconds apart, each two minutes old at least.
  [board(two(), both, auto), [['start', 'p'], ['wait', 60_000], ['wait', 60_000], ['wait', 5_000], ['wait', 10_000], ['wait', 10_000], ['wait', 120_000]]],
  [board(two(), both), [['start', 'p'], ['wait', 600_000]]],
  [board(two(), [['number 1', broken('one')], ['number 2', { number: 2 }]], auto), [['start', 'p'], ['wait', 60_000]]],
  [board([], [], auto), [['start', 'p'], ['wait', 60_000], ['sql', "INSERT INTO tasks (id, display_id, title, swimlane_id, position, pr_number, created_at, updated_at) VALUES ('new', 1, 'New', 'doing', 0, 1, 't', 't')"], ['wait', 60_000], ['wait', 120_000]]],
  // It stops with its project, also while it looks.
  [board(two(), both, auto), [['start', 'p'], ['stop', 'q'], ['wait', 125_000], ['stop', 'p'], ['wait', 600_000], ['checked', 't0']]],
  [board(two(), [['number 1', { number: 1, after: 500 }], ['number 2', { number: 2 }]], auto), [['start', 'p'], ['stop'], ['wait', 600_000]]],
  [board(two(), [['number 1', { number: 1, after: 500 }], ['number 2', { number: 2 }]], auto), [['start', 'p'], ['stop'], ['start', 'p'], ['wait', 1_000], ['wait', 130_000]]],
  [board(two(), [['number 1', { number: 1 }, { number: 1, after: 500 }], ['number 2', { number: 2 }]], auto), [['start', 'p'], ['wait', 120_100], ['stop'], ['wait', 600_000]]],
  [board(two(), both, auto), [['start', 'p'], ['open', 'q'], ['wait', 600_000], ['open', 'p'], ['wait', 600_000]]],
  [board(two(), both, auto), [['open', 'q'], ['start', 'p'], ['wait', 600_000]]],
  [board(two(), both, auto), [['start', 'p'], ['start', 'q'], ['wait', 1_000], ['open', 'q'], ['start', 'q'], ['wait', 600_000]]],
  // A project that is gone fails the check. The queue goes on.
  [board(two(), [['number 1', { number: 1 }, { number: 1, after: 500, ready: 'ready' }], ['number 2', { number: 2 }]], auto), [['start', 'p'], ['wait', 120_100], ['delete project'], ['wait', 1_000]]],
  // The repolls of a sweep know their project.
  [board(each([linked(1, { pr_merge_readiness: 'running' })]), [['number 1', { number: 1, ready: 'running' }]], auto), [['start', 'p'], ['wait', 31_000]]],
  // Another project is opened in the middle of a sweep. It goes on, and writes to the board it began with.
  [board(two(), [['number 1', { number: 1, state: 'draft', after: 500 }], ['number 2', { number: 2, state: 'merged' }]], auto), [['start', 'p'], ['open', 'q'], ['wait', 1_000], ['wait', 600_000]]],
];

const boards = (inputs: Array<[Board, Step[]]>) => ({ call: playBoard, inputs, ...setting });
const stamps = (values: Record<string, number>) => (id: string) => values[id];
type Queue = [string[], Record<string, number>, number, number];
const QUEUES: Queue[] = [
  [[], {}, 1_000, 100], [['a', 'b'], {}, 1_000, 100], [['a', 'b'], { a: 950, b: 940 }, 1_000, 100], [['a', 'b'], { a: 900, b: 800 }, 1_000, 100], [['a', 'b'], { a: 800, b: 800 }, 1_000, 100],
  [['a', 'b', 'c'], { a: 100, c: 50 }, 1_000, 100], [['a'], { a: 1_100 }, 1_000, 100], [['a', 'b'], { a: 999, x: 1 }, 1_000, 100],
];

export default {
  'link-ladder': boards(LADDER),
  'link-lost': boards(FORGETS),
  'link-degraded': boards(DEGRADES),
  'link-head': boards(HEADS),
  'link-repolls': boards(REPOLLS),
  'link-throttle': boards(THROTTLE),
  'link-after-move': boards(AFTER_A_MOVE),
  'link-pushed-branch': boards(PUSHES),
  'link-reset': boards(RESETS),
  'link-promoted': boards(PROMOTIONS),
  'refresh-scheduler': boards(SCHEDULER),
  'next-due-pr': { call: (ids: string[], values: Record<string, number>, now: number, interval: number) => [pickNextDuePR(ids, stamps(values), now, interval), nextPRDueAt(ids, stamps(values), now, interval)], inputs: QUEUES },
  'link-git-config': {
    call: (git: never) => [prResolveOptionsFromGitConfig(git ?? undefined), prRepollInFlightFromGitConfig(git ?? undefined)],
    inputs: [[null], ...[true, false].flatMap((prAutoRefresh) => [true, false].map((prBypassCountsAsReady) => [{ prAutoRefresh, prBypassCountsAsReady }]))],
  },
};
