import { MINIMUM_GIT_VERSION, MINIMUM_GIT_VERSION_DISPLAY } from '../../../../../src/shared/git/git-minimum-version';
import * as utils from '../../../../../src/shared/git/git-utils';
import * as work from '../../../../../src/shared/git/git-work-state';
import type { GitWorkState } from '../../../../../src/shared/git/git-work-state';
import * as images from '../../../../../src/shared/git/image-preview';
import * as urls from '../../../../../src/shared/git/pr-url';
import { AUTO_FETCH_INTERVAL_MS, PR_REFRESH_INTERVAL_MS } from '../../../../../src/shared/git/refresh-intervals';
import * as choice from '../../../../../src/shared/git/worktree-choice';
import * as refusals from '../../../../../src/shared/git/worktree-refusals';
import { englishText } from '../../../../../src/shared/i18n/english';
import type { Task } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';
import { task } from './task';

const state = (changes: Partial<GitWorkState>): GitWorkState => ({
  branch: 'fix-it', onBaseBranch: false, uncommittedFileCount: 0, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 0, aheadOfBaseCount: 0, addsNothingToBase: false, hasRemote: true, pushTarget: 'origin/fix-it',
  pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: true, createPullRequestBlocked: null, ...changes,
});
const states: (GitWorkState | null)[] = [
  null, state({}), state({ branch: null, uncommittedFileCount: 3, unpushedCommitCount: 1 }), state({ branch: '', uncommittedFileCount: 1 }), state({ uncommittedFileCount: 3 }), state({ uncommittedFileCount: 3, stagedFileCount: 2 }),
  state({ unpushedCommitCount: 2 }), state({ unpushedCommitCount: 2, aheadOfBaseCount: 2 }), state({ unpushedCommitCount: 2, addsNothingToBase: true, aheadOfBaseCount: 2 }), state({ unpushedCommitCount: 2, pushTarget: null }),
  state({ unpushedCommitCount: 2, pushTarget: '' }), state({ unpushedCommitCount: 2, hasRemote: false }), state({ unpushedCommitCount: 2, pushTarget: null, pushRepository: 'dev/app', hasRemote: false }),
  state({ unpushedCommitCount: 2, pushTarget: '', pushRepository: 'dev/app' }), state({ unpushedCommitCount: 2, pushRepository: 'dev/app', hasRemote: false }), state({ unpushedCommitCount: 2, pushRepository: '', hasRemote: false }),
  state({ pullRequestAhead: true }), state({ pullRequestAhead: true, uncommittedFileCount: 1, unpushedCommitCount: 1 }), state({ pullRequestAhead: true, unpushedCommitCount: 1 }), state({ aheadOfBaseCount: 1 }),
  state({ aheadOfBaseCount: 1, onBaseBranch: true }), state({ aheadOfBaseCount: 1, canCreatePullRequest: false }), state({ aheadOfBaseCount: 1, addsNothingToBase: true }),
];

const heads: Partial<Task>[] = [
  {}, { pr_head_sha: 'a' }, { pr_head_local_sha: 'b' }, { pr_head_repository: 'dev/app' }, { pr_head_branch: 'x' }, { pr_head_sha: '', pr_head_branch: 'x', pr_maintainer_can_push: true },
  { pr_head_sha: 'a', pr_head_local_sha: 'b', pr_head_branch: 'x', pr_head_repository: 'dev/app', pr_maintainer_can_push: false },
];

export default {
  'git-constants': constant([MINIMUM_GIT_VERSION, MINIMUM_GIT_VERSION_DISPLAY, AUTO_FETCH_INTERVAL_MS, PR_REFRESH_INTERVAL_MS, images.IMAGE_PREVIEW_MAX_BYTES]),
  'is-valid-git-branch-name': {
    call: utils.isValidGitBranchName,
    inputs: each([
      '', ' ', '\u00A0', '\uFEFF', 'main', 'feature/x', 'a b', 'a\tb', 'a\u0000', 'a\u007f', 'a\u0080', 'a~b', 'a^b', 'a:b', 'a*b', 'a?b', 'a[b', 'a]b', 'a\\b', 'a..b', 'a@{b', '@', 'a@b', '-a', '/a', 'a/', 'a.', 'a.lock', 'a.lock/b', 'a.LOCK',
      'a//b', '.a', 'a/.b', 'a/b.c', 'a.b', 'é/🚀', 'x\u00A0y',
    ]),
  },
  'project-roots': {
    call: (path: string) => [utils.isWorktreePath(path), utils.resolveProjectRoot(path)],
    inputs: each([
      '', '/', '/worktrees', '/home/dev/app', 'C:\\Users\\dev\\app', '/home/dev/app/.kangentic/worktrees/fix-1', 'C:\\Users\\dev\\app\\.kangentic\\worktrees\\fix-1', 'C:/Users/dev\\app/.kangentic\\worktrees/fix-1/', '/a/.kangentic/worktrees/x/sub/project',
      '/a/.kangentic/sessions/x', '/a/.kangentic/worktrees', '.kangentic/worktrees/x', '/.kangentic/worktrees/x', '/a//.kangentic/worktrees/x', '/a/.kangentic/worktrees//x', '/a/.kangentic//worktrees/x', '/a/.kangentic//worktrees/x/',
      '/a/.kangentic/worktrees/b/.kangentic/worktrees/c', '/é/🚀/.kangentic/worktrees/x', '/a/x.kangentic/worktrees/x', '/a/.Kangentic/worktrees/x', '/a/.kangentic/worktrees/x//',
    ]),
  },
  'task-git-base': {
    call: work.taskGitBase,
    inputs: [null, '', 'dev'].flatMap((base_branch) => [null, '', 'cut'].map((resolved_base_branch): [Task, string] => [task({ base_branch, resolved_base_branch }), 'main'])),
  },
  'task-pr-head': { call: work.taskPrHead, inputs: heads.flatMap((head) => ([null, 'open', 'draft', 'merged', 'closed'] as const).map((pr_state): [Task] => [task({ ...head, pr_state })])) },
  'clear-pr-head': { call: (before: Task) => ({ ...before, ...work.NO_PR_HEAD }), inputs: heads.map((head): [Task] => [task(head)]) },
  'create-pull-request-blocked-text': { call: work.createPullRequestBlockedText, inputs: each([{ kind: 'sign-in-missing', provider: 'GitHub' }, { kind: 'sign-in-read-only', provider: 'GitLab' }] as const) },
  'git-actions': {
    call: (current: GitWorkState | null, hasPullRequest: boolean) => [
      work.availableGitActions({ state: current, hasPullRequest }), work.gitNextStep({ state: current, hasPullRequest }), current && work.pushableCommitCount(current), current && work.commitFileCount(current),
    ],
    inputs: pairs(states, [true, false]),
  },
  'git-work-badge': {
    call: (current: GitWorkState | null, prFixCount: number, prReady: boolean) => work.gitWorkBadge({ prFixCount, prReady, state: current }),
    inputs: pairs(states, [0, 2]).flatMap(([current, count]): [GitWorkState | null, number, boolean][] => [[current, count, true], [current, count, false]]),
  },

  'image-types': {
    call: (path: string) => [images.imageKindForPath(path), images.imageMimeTypeForPath(path)],
    inputs: each(['', 'a.png', 'a.JPG', 'a.jpeg', 'a.gif', 'a.webp', 'a.bmp', 'a.ico', 'a.avif', 'a.svg', 'a.SVG', 'a.tiff', '.png', 'dir/.png', 'dir.png/a', 'dir\\a.png', 'a.b.png', 'a.', 'png', 'a.png/', 'a.constructor', 'a.toString', '..png', 'a.\u0130co']),
  },
  'is-git-lfs-pointer': {
    call: (text: string) => images.isGitLfsPointer(new TextEncoder().encode(text)),
    inputs: each(['', 'version https://git-lfs.github.com/spec/', 'version https://git-lfs.github.com/spec', 'version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n', 'Version https://git-lfs.github.com/spec/v1', ...[1024, 1025].map((length) => 'version https://git-lfs.github.com/spec/'.padEnd(length, 'x'))]),
  },
  'pr-urls': {
    call: (url: string) => [urls.prNumberFromUrl(url), urls.pullRequestUrlWithoutSuffix(url)],
    inputs: each([
      '', 'https://github.com/o/r/pull/42', 'https://github.com/o/r/pull/42/files', 'https://github.com/o/r/pull/42#issuecomment-1', 'https://github.com/o/r/pull/42x', 'https://github.com/o/r/pull/new/123-fix', 'https://github.com/o/r/pulls/3', 'o/r#123',
      'https://dev.azure.com/o/My%20Project/_git/r/pullrequest/1343?_a=files', 'https://dev.azure.com/o/p/_git/r', 'https://gitlab.com/g/s/p/-/merge_requests/31/pipelines', 'https://gitlab.com/g/p/merge_requests/3', 'https://bitbucket.org/a/w/pull-requests/12/diff?w=1',
      'https://bitbucket.org/a/w/pull-requests/new?source=x', 'https://x/pull/1/pull/2', 'https://x/pull/a/pull/2/c', '/pull/7', 'pull/7', 'https://x/pull/007', 'https://x\n/pull/7', 'https://x\u2028/pull/7', `https://x/pull/${'9'.repeat(25)}`, 'https://x/pull/٤',
    ]),
  },

  'task-uses-worktree': { call: choice.taskUsesWorktree, inputs: pairs([true, false], [true, false, null, undefined]) },
  'stored-worktree-choice': { call: choice.storedWorktreeChoice, inputs: each([null, undefined, 0, 1, 2, -1]) },
  'worktree-refusals': constant(Object.entries(refusals.WORKTREE_REFUSAL_MESSAGES).map(([reason, message]) => [reason, englishText(message)])),
  'worktree-refusal-reasons': {
    call: (text: string) => [refusals.isWorktreeRefusalReason(text), refusals.worktreeRefusalReasonOf(text)],
    inputs: each(['', 'disabled', 'worktree-missing', 'toString', ...Object.values(refusals.WORKTREE_REFUSALS), 'Worktrees are turned off for this project']),
  },
};
