// Commit, push, pull and create a pull request on a board, and where a failure goes.
import type { GitActionTarget } from '../../../../src/shared/git/git-work-state';
import { APP, playBoard, pull, type Board, type Reply, type Running } from './linking-world';
import type { Step } from './outside';

const files = { '/repo/README.md': '', '/repo/wt/README.md': '' };
const SHA = 'a'.repeat(40);
const NEWER = 'b'.repeat(40);
const task = (more: object = {}) => ({ id: 't', branch_name: 'work', ...more });
const session = (more: object = {}): Running => ({ id: 's', taskId: 't', projectId: 'p', status: 'running', cwd: '/elsewhere', activity: 'idle', ...more }) as Running;
const terminal = (more: object = {}): Running => session({ taskId: 'none', transient: true, commandTerminalSlot: 'one', ...more });
const of: GitActionTarget = { kind: 'task', taskId: 't' };
const TERMINAL: GitActionTarget = { kind: 'terminal', slot: 'one' };

const STAGED = '1 M. N... 100644 100644 100644 a b a.txt';
const CHANGED = '1 .M N... 100644 100644 100644 a b b.txt';
const CONFLICT = 'u UU N... 100644 100644 100644 100644 a b c c.txt';
/** `git status` of a checkout on this branch, with these lines. */
const status = (branch: string, ...lines: string[]) => [`# branch.oid ${SHA}`, `# branch.head ${branch}`, ...lines, ''].join('\0');
const upstream = (name: string) => [`# branch.upstream ${name}`, '# branch.ab +1 -0'];
type Answers = NonNullable<Board['answers']>;
const git = (listed: string, ...more: Answers): Answers => [['status --porcelain', listed], ['rev-list', '1\n'], ...more, ['git add', ''], ['git commit', ''], ['git push', ''], ['git restore', '']];
/** The branch is on the remote already. */
const PUBLISHED: Answers[number] = ['for-each-ref', 'refs/remotes/origin/work\n'];
const HOOK: Reply = { stderr: 'lint\n\n  2 problems  \n\n' };
const REJECTED: Reply = { stderr: '! [rejected] HEAD -> work (non-fast-forward)\nerror: failed to push some refs' };
const OFFLINE: Reply = { stderr: "fatal: unable to access 'https://git.test/': Could not resolve host: git.test", exitCode: 128 };

const commit = (message: string, pushAfter = false, target = of): Step => ['commit', target, { message, pushAfter }];
const create = (more: object = {}, target = of): Step => ['create', target, { title: ' Add it ', body: 'Why\n', baseBranch: 'main', draft: false, ...more }];
const PUSH: Step = ['push', of];
const PULL: Step = ['pull', of];
const DRAFT = { draft: true };
const LINKED = { pr_number: 7, pr_url: pull(7), pr_state: 'open' };
/** A task with an open pull request of a fork, whose newest commit is not here. */
const fork = (more: object = {}) => task({ ...LINKED, pr_head_sha: NEWER, pr_head_branch: 'topic', pr_head_repository: 'fork/app', pr_maintainer_can_push: 1, ...more });
const HERE: Answers[number] = ['--verify --quiet', { stderr: '' }];

const recording = (inputs: Array<[Board, Step[]]>) => ({ call: playBoard, files, platform: 'linux' as const, inputs });

const draft = (kind: 'commit-message' | 'pull-request-description', more: object = {}, target = of): Step => ['draft', target, { kind, ...more }];
const MESSAGE = draft('commit-message');
const DESCRIPTION = draft('pull-request-description');
const helped = (answers: Answers, steps: Step[], more: Partial<Board> = {}): [Board, Step[]] => [
  { tasks: [task({ title: 'Caf\u00e9 orders', description: 'Why it is' })], helper: {}, answers: [['status --porcelain', status('work', CHANGED)], ['rev-list', '1\n'], ...answers, ['ls-files', ''], ['log -10', 'feat: one\r\nfix: two\n']], ...more }, steps,
];
const DIFF: Answers[number] = ['diff HEAD', '-old\n+new\n'];
const SAYS: Answers[number] = ['helper', { says: '```\nfeat: new\n```' }];

const CHECK = { id: '1', name: 'build', status: 'failed', group: 'CI', url: 'https://ci.test/1', hasLog: false };
const FAILED: Answers = [['checks of', { list: { checks: [CHECK], checksPageUrl: null } } as never]];
const SEND: Step = ['send checks', 't'];
const sent = (sessions: Running[], more: Partial<Board> = {}, steps = [SEND]): [Board, Step[]] => [{ tasks: [task(LINKED)], answers: FAILED, sessions, ...more }, steps];

export default {
  'draft-text': recording([
    // Kept until what it describes changes, or somebody asks again.
    helped([['diff HEAD', '-old\n+new\n', '-old\n+new\n', '-old\n+newer\n'], ['helper', { says: ' "feat: new" ' }, { says: 'feat: newer' }, { says: 'feat: newest' }]], [MESSAGE, MESSAGE, MESSAGE, draft('commit-message', { force: true }), MESSAGE]),
    helped([['diff --cached', '+staged\n'], SAYS], [MESSAGE], { answers: [['status --porcelain', status('work', STAGED, CHANGED)], ['rev-list', '1\n'], ['diff --cached', '+staged\n'], SAYS, ['log -10', { stderr: 'no commits' }]] }),
    // A failure and an empty reply are not kept.
    helped([DIFF, ['helper', { fails: 'broken', text: 'it broke' }, { says: ' \n' }, { says: 'feat: new' }]], [MESSAGE, MESSAGE, MESSAGE, MESSAGE]),
    helped([DIFF, ['helper', { says: 'feat: new' }, { fails: 'broken', text: 'it broke' }]], [MESSAGE, draft('commit-message', { force: true })], { helper: { account: true } }),
    // One for each kind.
    helped([DIFF, ['log --format', 'feat: a\n\nwhy\n'], ['...HEAD', '+all\n'], ['helper', { says: 'feat: new' }, { says: 'It is new.' }]], [MESSAGE, DESCRIPTION, MESSAGE, DESCRIPTION, draft('pull-request-description', { baseBranch: 'next' })]),
    helped([['log --format', { stderr: 'no such branch' }], SAYS], [DESCRIPTION, draft('pull-request-description', { baseBranch: '-x' }), MESSAGE]),
    // Without an agent that can, git is not even asked.
    helped([DIFF, SAYS], [MESSAGE, DESCRIPTION], { helper: undefined }),
    ...(['model', 'cli', 'answers', 'home'] as const).map((lacks) => helped([DIFF, SAYS], [MESSAGE], { helper: { lacks } })),
    helped([DIFF, SAYS], [draft('commit-message', {}, TERMINAL)], { tasks: [] }),
    helped([], [draft('commit-message', {}, TERMINAL)], { tasks: [] }),
    helped([], [MESSAGE], { answers: [['status --porcelain', { stderr: 'fatal: not a git repository', exitCode: 128 }]] }),
  ]),
  'send-failed-checks': recording([
    sent([session()]),
    sent([session({ agent: 'helper' })]),
    sent([session({ agent: 'unknown' })]),
    // It waits to be pasted, and that never ends. The pastes of one task wait for each other, so this is another one.
    sent([session({ starting: true, taskId: 'v' })], { tasks: [task({ ...LINKED, id: 'v' })] }, [['send checks', 'v']]),
    sent([session({ status: 'queued', writable: false })]),
    sent([session({ status: 'exited' })]),
    sent([], { tasks: [task({ ...LINKED, pr_merge_readiness: 'conflicting' })] }, [SEND, ['send checks', 't', 'p']]),
    sent([session()], { pasteFails: 'timeout' }),
    sent([session()], { pasteFails: 'odd' }),
    // In Done nothing is held.
    sent([], { tasks: [task({ ...LINKED, swimlane_id: 'done' })] }),
    sent([session()], { answers: [] }),
  ]),
  'action-commit': recording([
    [{ tasks: [task()], answers: git(status('work', CHANGED)) }, [commit(' feat: caf\u00e9\n\nbody '), commit('  \n')]],
    [{ tasks: [task()], answers: git(status('work', STAGED, CHANGED)) }, [commit('fix: a')]],
    [{ tasks: [task({ worktree_path: '/repo/wt' })], answers: git(status('work', CHANGED)) }, [commit('feat: a', true)]],
    // What a hook refuses waits for the next agent, with the push that was asked for.
    [{ tasks: [task()], answers: git(status('work', CHANGED), ['git commit', HOOK]) }, [commit('feat: a'), commit('feat: a', true)]],
    [{ tasks: [task()], answers: git(status('work', STAGED), ['git commit', HOOK]) }, [commit('feat: a')]],
    [{ tasks: [task()], answers: git(status('work'), ['git commit', { stderr: '', stdout: 'nothing to commit, working tree clean\n' }]) }, [commit('feat: a')]],
    [{ tasks: [task()], answers: git(status('work', CHANGED, CONFLICT)) }, [commit('feat: a')]],
    // The push after it fails, as a push.
    [{ tasks: [task()], answers: git(status('work', CHANGED), ['git push', REJECTED, OFFLINE]) }, [commit('feat: a', true), commit('feat: a', true)]],
    // One at a time in a folder, and the next one after a failure.
    [{ tasks: [task()], answers: git(status('work', CHANGED), ['git add', { stderr: 'odd' }, '']) }, [commit('feat: a'), commit('feat: a')]],
    [{ tasks: [task()], answers: git(status('work', CHANGED), PUBLISHED, ['> create', { number: 7, after: 500 }]) }, [create(), commit('feat: a'), ['wait', 1_000]]],
    // A Command Terminal works in the folder of a task without a worktree.
    [{ tasks: [task()], answers: git(status('work', CHANGED), PUBLISHED, ['> create', { number: 7, after: 500 }]), sessions: [terminal()] }, [create(), commit('feat: a', false, TERMINAL), ['wait', 1_000], commit('feat: a', false, TERMINAL)]],
  ]),
  'action-checkout': recording([
    [{ tasks: [task()], answers: [['status --porcelain', { stderr: 'fatal: not a git repository', exitCode: 128 }]] }, [commit('a'), PUSH]],
    [{ tasks: [task()], answers: git(status('(detached)', CHANGED)) }, [commit('a'), PUSH]],
    [{ tasks: [task({ worktree_path: '/repo/wt' })], answers: git(status('other', CHANGED)) }, [commit('a'), PUSH, create()]],
    [{ tasks: [task()], answers: git(status('work', CHANGED)), sessions: [session({ cwd: '/repo', activity: 'thinking' })] }, [commit('a'), PUSH, create()]],
    [{ tasks: [task()], answers: git(status('work', CHANGED)) }, [['open', null], commit('a')]],
  ]),
  'action-failure': recording([
    // To the agent of the task, and on hold when the paste never reached it.
    // The first paste never ends, and the pastes of one task wait for each other, so it has a task of its own.
    [{ tasks: [task({ id: 'u' })], answers: git(status('work'), ['git push', REJECTED]), sessions: [session({ taskId: 'u' })] }, [['push', { kind: 'task', taskId: 'u' }]]],
    [{ tasks: [task()], answers: git(status('work'), ['git push', REJECTED]), sessions: [session({ launches: false })] }, [PUSH]],
    ...[undefined, 'odd', 'timeout', 'unwritten'].map((pasteFails) => [{ tasks: [task()], answers: git(status('work'), ['git push', REJECTED]), sessions: [session({ launches: true })], pasteFails }, [PUSH, ['wait', 1_500]]] as [Board, Step[]]),
    [{ tasks: [task()], answers: git(status('work'), ['git push', REJECTED]), sessions: [session({ writable: false })] }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work'), ['git push', REJECTED]), sessions: [session({ status: 'exited' })] }, [PUSH]],
    // The user reads it when the task cannot hold it, or went away.
    [{ tasks: [task()], answers: git(status('work'), ['git push', { ...(REJECTED as object), sql: "UPDATE tasks SET swimlane_id = 'done'" } as Reply]) }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work'), ['git push', { ...(REJECTED as object), sql: 'DELETE FROM tasks' } as Reply]) }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work'), ['git push', OFFLINE]), sessions: [session()] }, [PUSH]],
    [{ tasks: [], answers: git(status('main', CHANGED), ['git commit', HOOK]), sessions: [terminal()] }, [commit('a', false, TERMINAL)]],
    [{ tasks: [], answers: git(status('main', CHANGED), ['git commit', HOOK]), sessions: [terminal({ agent: 'helper' })], pasteFails: 'odd' }, [commit('a', false, TERMINAL)]],
    [{ tasks: [], answers: git(status('main', CHANGED), ['git commit', HOOK]), sessions: [terminal({ writable: false })] }, [commit('a', false, TERMINAL)]],
    [{ tasks: [], answers: git(status('main', CHANGED), ['git commit', HOOK, { stderr: '' }]) }, [commit('a', false, TERMINAL), commit('a', false, TERMINAL)]],
  ]),
  'action-push': recording([
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED) }, [PUSH]],
    // The branch it went to is remembered when it is not the task's own.
    [{ tasks: [task()], answers: git(status('work', ...upstream('origin/feat/topic'))) }, [PUSH, PUSH]],
    [{ tasks: [task({ pushed_branch: 'topic' })], answers: git(status('work'), ['for-each-ref', 'refs/remotes/origin/topic\n']) }, [PUSH]],
    [{ tasks: [task({ base_branch: 'next' })], answers: git(status('next', ...upstream('origin/next'))) }, [PUSH]],
    [{ tasks: [task({ base_branch: 'other', resolved_base_branch: 'next' })], answers: git(status('next', ...upstream('origin/next'))) }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work', ...upstream('origin/topic')), ['git push', { prints: '', sql: "UPDATE tasks SET swimlane_id = 'todo'" }]) }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work', ...upstream('origin/topic')), ['git push', { prints: '', sql: 'DELETE FROM tasks' }]) }, [PUSH]],
    [{ tasks: [task()], answers: git(status('work')), remotes: [] }, [PUSH]],
    [{ tasks: [], answers: git(status('main', ...upstream('origin/main'))) }, [['push', TERMINAL]]],
    // To a fork, by its address or by the remote that names it.
    [{ tasks: [fork({ pr_head_sha: SHA })], answers: git(status('work'), ['--verify --quiet', `${SHA}\n`], ['rev-parse', `${NEWER}\n`], ['number 7', { number: 7 }]) }, [PUSH, PUSH]],
    [{ tasks: [fork({ pr_head_sha: SHA })], answers: git(status('work'), ['--verify --quiet', `${SHA}\n`], ['rev-parse', `${NEWER}\n`], ['number 7', { number: 7 }]), remotes: [APP, 'https://git.test/fork/app.git'] }, [PUSH]],
    [{ tasks: [fork({ pr_head_branch: null })], answers: git(status('work'), HERE) }, [PUSH]],
  ]),
  'action-pull': recording([
    [{ tasks: [fork()], answers: git(status('work'), ['--verify --quiet', { stderr: '' }], ['git fetch', ''], ['git merge', ''], ['rev-parse', `${NEWER}\n`]) }, [PULL]],
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', ''], ['git merge', '']), remotes: [APP, 'https://git.test/fork/app.git'] }, [PULL]],
    // The commit is here afterwards, so the task remembers it.
    [{ tasks: [fork()], answers: git(status('work'), ['--verify --quiet', { stderr: '' }, `${NEWER}\n`], ['git fetch', ''], ['git merge', '']), remotes: [APP, 'https://git.test/fork/app.git'] }, [PULL]],
    // It moved on both sides.
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', ''], ['git merge', { stderr: 'fatal: Not possible to fast-forward, aborting.', exitCode: 128 }]) }, [PULL]],
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', ''], ['git merge', { stderr: 'fatal: Not possible to fast-forward, aborting.', exitCode: 128 }]), remotes: [APP, 'https://git.test/fork/app.git'] }, [PULL]],
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', OFFLINE]), sessions: [session()] }, [PULL]],
    // Nothing new, changes that are not committed, and no pull request at all.
    [{ tasks: [fork()], answers: git(status('work'), ['--verify --quiet', `${NEWER}\n`]) }, [PULL]],
    [{ tasks: [task()], answers: git(status('work')) }, [PULL]],
    [{ tasks: [fork()], answers: git(status('work', CHANGED), HERE) }, [PULL]],
    [{ tasks: [], answers: git(status('main')) }, [['pull', TERMINAL]]],
    // An agent in the checkout, and one that starts while git fetches.
    ...[{}, { status: 'queued' }, { cwd: '/repo/' }, { shellFor: { kind: 'task', taskId: 't' } }, { workflowId: 'w' }, { cwd: '' }, { cwd: '/repo/wt' }].map((more): [Board, Step[]] => [
      { tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', ''], ['git merge', '']), sessions: [session({ cwd: '/repo', ...more })] }, [PULL],
    ]),
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', { prints: '', starts: 's' }], ['git merge', '']), sessions: [session({ cwd: '/repo', status: 'exited' })] }, [PULL]],
    [{ tasks: [fork()], answers: git(status('work'), HERE, ['git fetch', { prints: '', sql: 'DELETE FROM tasks' }], ['git merge', '']) }, [PULL]],
  ]),
  'action-create': recording([
    [{ tasks: [task()], answers: git(status('work'), ['> create', { number: 7 }], ['number 7', { number: 7, ready: 'ready' }]) }, [create(DRAFT)]],
    // One that is open is linked, and one that is merged is not.
    [{ tasks: [task({ ...LINKED, pr_number: 5, pr_state: 'merged', pr_head_sha: SHA })], answers: git(status('work'), PUBLISHED, ['branch work', { number: 8, state: 'draft' }]) }, [create()]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['branch work', { number: 8, state: 'merged' }], ['> create', { number: 9 }]) }, [create()]],
    // It landed although the answer never came.
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['branch work', {} as Reply, { number: 9 }], ['> create', { fails: 'transient', text: 'timed out' }]) }, [create()]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['> create', { fails: 'refused', text: `${'x'.repeat(9_000)}\nno commits between\n` }]) }, [create(DRAFT)]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['branch work', { fails: 'transient', text: 'later' }, { fails: 'unavailable', text: 'gone' }], ['> create', { fails: 'unavailable', text: 'gh is not installed\nGet it' }]) }, [create()]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['> create', { fails: 'transient', text: 'timed out\nafter 30 s' }, { fails: 'sign-in', text: 'git.test' }, { fails: 'broken', text: 'it broke' }, { number: 3 }]) }, [create(), create(), create(), create()]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['branch work', { fails: 'broken', text: 'it broke' }]) }, [create()]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['> create', { fails: 'refused', text: `${'x'.repeat(13_000)}\nno commits between\n` }]) }, [create()]],
    // The look after it fails, and the link stays.
    ...['broken', 'transient'].map((fails) => [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['> create', { number: 7 }], ['number 7', { fails, text: 'later' } as Reply]) }, [create()]] as [Board, Step[]]),
    // A push that fails takes the title and the body along.
    [{ tasks: [task()], answers: git(status('work'), ['git push', REJECTED, OFFLINE]) }, [create(DRAFT), create()]],
    // Nothing to push.
    [{ tasks: [task()], answers: [['rev-list', '0\n'], ...git(status('work'), PUBLISHED, ['> create', { number: 7 }])] }, [create()]],
    [{ tasks: [], answers: git(status('topic', ...upstream('origin/topic')), ['> create', { number: 7 }]) }, [create({}, TERMINAL)]],
    [{ tasks: [task()], answers: git(status('work'), PUBLISHED, ['> create', { number: 7 }], ['branch work', { fails: 'transient', text: 'later' }]) }, [create()]],
    // What it refuses before it pushes anything.
    [{ tasks: [task()], answers: git(status('work')) }, [create({ title: ' \n' }), create({ baseBranch: '' }), create({ baseBranch: '-x' }), create({ baseBranch: 'work' })]],
    [{ tasks: [task()], answers: git(status('work')), remotes: [] }, [create()]],
    [{ tasks: [task()], answers: git(status('work')), lacks: ['createPullRequest'] }, [create()]],
    [{ tasks: [task()], answers: git(status('work'), ['blocked', { blocked: { provider: 'Git', kind: 'sign-in-missing' } as never }, { blocked: { provider: 'Git', kind: 'sign-in-read-only' } as never }]) }, [create(), create()]],
    [{ tasks: [fork()], answers: git(status('work'), HERE) }, [create()]],
  ]),
};
