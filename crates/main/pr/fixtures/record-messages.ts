import { buildGitFailureMessage, type AskedGitAction } from '../../../../src/main/git-actions/failure-delivery';
import { buildFailedChecksMessage, perCheckLogBudget } from '../../../../src/main/pr/failed-checks-delivery';
import { playBoard, pull, type Board, type Reply } from './linking-world';
import type { Step } from './outside';
import type { GitActionFailure } from '../../../../src/main/git-actions/failure';
import type { PRCheck } from '../../../../src/shared/types';

const commit = (more: object = {}): AskedGitAction => ({ step: 'commit', message: 'feat: caf\u00e9\n\nbody', stagedOnly: false, pushAfter: false, pushTo: null, ...more }) as AskedGitAction;
const pullRequest = (more: object = {}, head = 'work'): AskedGitAction => ({ step: 'create-pull-request', head, pullRequest: { title: 'Add it', body: 'Why.\n', baseBranch: 'main', draft: false, ...more } });
const failure = (step: string, output = 'line one\nerror: no') => ({ for: 'agent', step, output }) as Extract<GitActionFailure, { for: 'agent' }>;
const LONG = 'a\u{1F600}'.repeat(9_000);

const check = (more: object = {}): PRCheck => ({ id: '1', name: 'build', group: null, url: '', status: 'failed', hasLog: true, ...more });
const checks = (more: object = {}) => ({ prNumber: 7, baseBranch: 'main', conflicting: false, failed: [], ...more });
const report = (more: object = {}, log: string | null = 'error: no', noLogReason: string | null = null) => ({ check: check(more), log, noLogReason });

const failedChecks = (count: number, more: object = {}) => ({ list: { checks: Array.from({ length: count }, (_, index) => check({ id: String(index + 1), name: `check ${index + 1}`, ...more })), checksPageUrl: null } });
const sending = (tasks: object[], answers: Board['answers'], times = 1): [Board, Step[]] => [{ tasks: tasks as Board['tasks'], answers }, Array.from({ length: times }, (): Step => ['checks message', 't'])];
const pullOf = (more: object = {}) => ({ id: 't', pr_number: 7, ...more });
const LIST = { checks: [check(), check({ id: '2', status: 'passed' })], checksPageUrl: 'https://ci.test/7' };
const asks = (...replies: Reply[]): Board['answers'] => [['checks of', ...replies]];

export default {
  'failed-checks-sent': {
    call: playBoard, files: { '/repo/README.md': '', '/repo/wt/README.md': '' }, platform: 'linux' as const,
    inputs: [
      sending([pullOf({ worktree_path: '/repo/wt', base_branch: 'next', pr_url: pull(7) })], [['checks of', { list: { checks: [check({ url: 'https://ci.test/1' }), check({ id: '2', status: 'passed' }), check({ id: '3', hasLog: false }), check({ id: '4', status: 'odd' })], checksPageUrl: null } }], ['log of 1', { log: 'error: no' }]]),
      // A log that cannot be had, for every reason there is.
      sending([pullOf()], [['checks of', failedChecks(6)], ['log of 1', { log: '' }], ['log of 3', { fails: 'transient', text: 'later' }], ['log of 4', { fails: 'sign-in', text: 'git.test' }], ['log of 5', { fails: 'broken', text: 'x\u{1F600}'.repeat(9_000) }], ['log of 6', { fails: 'unavailable', text: '' }]]),
      sending([pullOf()], [['checks of', failedChecks(60)], ['log of', { fails: 'broken', text: 'x\u{1F600}'.repeat(9_000) }]]),
      sending([pullOf({ pr_merge_readiness: 'conflicting' })], [['checks of', failedChecks(1), {}, failedChecks(1, { status: 'passed' })], ['log of', { log: 'error: no' }]], 3),
      sending([pullOf({ pr_merge_readiness: 'failing' })], [['checks of', {}, failedChecks(1, { status: 'passed' }), { fails: 'sign-in', text: 'git.test' }, { fails: 'broken', text: 'it broke' }]], 4),
      sending([{ id: 't' }], []), sending([], []),
      [{ tasks: [pullOf()] }, [['open', null], ['checks message', 't'], ['checks message', 't', 'gone'], ['checks message', 't', 'p']]],
    ] as Array<[Board, Step[]]>,
  },
  'task-pr-checks': {
    call: playBoard, files: { '/repo/README.md': '', '/repo/wt/README.md': '' }, platform: 'linux' as const,
    inputs: [
      [{ tasks: [pullOf(), pullOf({ id: 'wt', worktree_path: '/repo/wt', pr_url: pull(7) }), { id: 'none' }, pullOf({ id: 'else', pr_url: 'https://else.test/pull/7' })], answers: asks({ list: LIST }) },
        [['checks', 't'], ['checks', 'wt', 'p'], ['checks', 'none'], ['checks', 'nobody'], ['checks', 'else'], ['checks', 't', 'gone'], ['open', null], ['checks', 't'], ['checks', 't', 'p']]],
      [{ tasks: [pullOf()], answers: asks({ fails: 'sign-in', text: 'git.test' }, { fails: 'unavailable', text: 'no gh' }, { fails: 'transient', text: 'later' }, { fails: 'broken', text: 'it broke' }, { after: 1 }) }, Array.from({ length: 4 }, (): Step => ['checks', 't'])],
      [{ tasks: [pullOf()], answers: [] }, [['checks', 't']]],
      [{ tasks: [pullOf()], lacks: ['listChecks'] }, [['checks', 't']]],
    ] as Array<[Board, Step[]]>,
  },
  'git-failure-message': {
    call: buildGitFailureMessage,
    inputs: [
      [commit(), failure('commit')],
      [commit({ stagedOnly: true, pushAfter: true, pushTo: 'origin/work' }), failure('commit')],
      [commit({ pushAfter: true }), failure('commit')],
      [commit({ pushAfter: true, pushTo: '' }), failure('commit')],
      [commit({ pushAfter: true, pushTo: 'origin/work' }), failure('push')],
      [commit({ message: LONG }), failure('commit', LONG)],
      [commit({ message: 'b'.repeat(12_000) }), failure('commit', '')],
      [{ step: 'push', pushTo: 'origin/work' }, failure('push')],
      [{ step: 'push', pushTo: null }, failure('push', LONG)],
      [{ step: 'pull', pullFrom: 'fork/app/topic', headSha: 'abc1234' }, failure('pull')],
      [{ step: 'pull', pullFrom: null, headSha: 'abc1234' }, failure('pull')],
      [pullRequest(), failure('create-pull-request')],
      [pullRequest({ draft: true }), failure('create-pull-request')],
      [pullRequest(), failure('push')],
      [pullRequest({ draft: true }, ''), failure('push')],
      [pullRequest({ title: LONG, body: LONG }), failure('create-pull-request', LONG)],
    ] as [AskedGitAction, Extract<GitActionFailure, { for: 'agent' }>][],
  },
  'failed-checks-message': {
    call: buildFailedChecksMessage,
    inputs: [
      [checks({ failed: [report()] })],
      [checks({ failed: [report({ name: 'a "b" <c> & \'d\'', group: 'CI & more', url: 'https://ci.test/1?a=1&b="2"' }), report({ group: '' }, null, 'timed out'), report({}, null), report({}, '')] })],
      [checks({ conflicting: true })],
      [checks({ conflicting: true, baseBranch: null })],
      [checks({ conflicting: true, failed: [report(), report()] })],
      [checks({ baseBranch: '', conflicting: true, failed: [report()] })],
      [checks()],
    ],
  },
  'per-check-log-budget': {
    call: perCheckLogBudget,
    inputs: [[0, 0], [1, 0], [1, 100], [3, 1_000], [7, 1_001], [40, 9_999], [2, 1_000_000]],
  },
};