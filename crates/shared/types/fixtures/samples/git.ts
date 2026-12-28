import type { GitActionResult, GitActionStep, GitActionTarget, GitCommitInput, GitCreatePullRequestInput, GitDiscardFileInput, GitDraftInput, GitDraftKind, GitDraftResult, GitFileSnapshot, GitStageFilesInput, GitWorkPrHead, GitWorkState, GitWorkStateInput } from '../../../../../src/shared/git/git-work-state';
import type { ChangesCommentInput, ChangesCommentResult, ChangesCommentView, ChangesFileGroup, GitBlameInput, GitBlameLine, GitBlameResult, GitBranchChoice, GitBranchSummaryInput, GitBranchSummaryResult, GitCommitGraphCommit, GitCommitGraphInput, GitCommitGraphResult, GitDiffFileEntry, GitDiffFilesInput, GitDiffFilesResult, GitDiffRange, GitDiffScope, GitDiffStatus, GitFileContentInput, GitFileContentResult, GitFileHistoryCommit, GitFileHistoryInput, GitFileHistoryResult, GitFileImageInput, GitImageContentResult, GitImageSide, GitLastCommit, GitPendingChangesInput, GitPendingChangesResult, GitResolveRefFailure, GitResolveRefResult, GitTaskChangesEmptyReason, GitTaskChangesFile, GitTaskChangesInput, GitTaskChangesResult, GitWorktreeHeadInput, GitWorktreeHeadResult } from '../../../../../src/shared/types';

export const samples = {
  ChangesCommentInput: [
    { file: 'text 0', lines: 'text 1', view: 'commit', commit: 'text 2', diff: 'text 3', comment: 'text 4' },
    { file: 'text 5', lines: 'text 6', view: 'working', diff: 'text 7', comment: 'text 8' },
    { file: 'text 5', lines: 'text 6', view: 'working', commit: null, diff: 'text 7', comment: 'text 8' },
  ] satisfies ChangesCommentInput[],
  ChangesCommentResult: [
    { outcome: 'held' },
    { outcome: 'sent' },
  ] satisfies ChangesCommentResult[],
  GitDiffFileEntry: [
    { path: 'text 9', status: 'U', insertions: 1.5, deletions: 1.5, oldPath: 'text 0', binary: true },
    { path: 'text 1', status: 'A', insertions: 0, deletions: 0, binary: false },
  ] satisfies GitDiffFileEntry[],
  GitPendingChangesInput: [
    { checkPath: 'text 2', taskId: 'text 3', autoCleanup: true, prNumber: 1.5, prState: 'closed', prUrl: 'text 4', prHeadShas: ['text 5'] },
    { checkPath: 'text 6' },
    { checkPath: 'text 6', prNumber: null, prState: null, prUrl: null, prHeadShas: null },
  ] satisfies GitPendingChangesInput[],
  GitPendingChangesResult: [
    { hasPendingChanges: true, uncommittedFileCount: 1.5, unpushedCommitCount: 1.5, currentBranch: 'text 7' },
    { hasPendingChanges: false, uncommittedFileCount: 0, unpushedCommitCount: 0, currentBranch: null },
  ] satisfies GitPendingChangesResult[],
  GitBranchSummaryInput: [
    { worktreePath: 'text 8', projectPath: 'text 9', baseBranch: 'text 0', refreshRemote: true },
    { projectPath: 'text 1', baseBranch: 'text 2' },
  ] satisfies GitBranchSummaryInput[],
  GitLastCommit: [
    { hash: 'text 3', subject: 'text 4', timestamp: 'text 5' },
    { hash: 'text 6', subject: 'text 7', timestamp: 'text 8' },
  ] satisfies GitLastCommit[],
  GitBranchSummaryResult: [
    { currentBranch: 'text 9', ahead: 1.5, behind: 1.5, addsNothing: true, lastCommit: { hash: 'text 0', subject: 'text 1', timestamp: 'text 2' } },
    { currentBranch: null, ahead: 0, behind: 0, addsNothing: false, lastCommit: null },
  ] satisfies GitBranchSummaryResult[],
  GitWorktreeHeadInput: [
    { path: 'text 3' },
    { path: 'text 4' },
  ] satisfies GitWorktreeHeadInput[],
  GitWorktreeHeadResult: [
    { branch: 'text 5', sha: 'text 6' },
    { branch: null, sha: null },
  ] satisfies GitWorktreeHeadResult[],
  GitCommitGraphInput: [
    { worktreePath: 'text 7', projectPath: 'text 8', baseBranch: 'text 9', maxCommits: 1.5, baseContextCount: 1.5 },
    { projectPath: 'text 0', baseBranch: 'text 1' },
  ] satisfies GitCommitGraphInput[],
  GitCommitGraphCommit: [
    { hash: 'text 2', shortHash: 'text 3', parents: ['text 4'], authorName: 'text 5', authorTimestamp: 'text 6', subject: 'text 7', webUrl: 'text 8' },
    { hash: 'text 9', shortHash: 'text 0', parents: [], authorName: 'text 1', authorTimestamp: 'text 2', subject: 'text 3' },
    { hash: 'text 9', shortHash: 'text 0', parents: [], authorName: 'text 1', authorTimestamp: 'text 2', subject: 'text 3', webUrl: null },
  ] satisfies GitCommitGraphCommit[],
  GitCommitGraphResult: [
    { commits: [{ hash: 'text 4', shortHash: 'text 5', parents: ['text 6'], authorName: 'text 7', authorTimestamp: 'text 8', subject: 'text 9', webUrl: 'text 0' }], tipHash: 'text 1', baseHash: 'text 2', mergeBaseHash: 'text 3', currentBranch: 'text 4', truncated: true, webProviderName: 'text 5' },
    { commits: [], tipHash: null, baseHash: null, mergeBaseHash: null, currentBranch: null, truncated: false },
    { commits: [], tipHash: null, baseHash: null, mergeBaseHash: null, currentBranch: null, truncated: false, webProviderName: null },
  ] satisfies GitCommitGraphResult[],
  GitDiffRange: [
    { base: 'text 6', head: 'text 7' },
    { base: 'text 8', head: 'text 9' },
  ] satisfies GitDiffRange[],
  GitTaskChangesFile: [
    { path: 'text 0', status: 'U', insertions: 1.5, deletions: 1.5, oldPath: 'text 1', binary: true, newestCommitSha: 'text 2' },
    { path: 'text 3', status: 'A', insertions: 0, deletions: 0, binary: false },
  ] satisfies GitTaskChangesFile[],
  GitTaskChangesInput: [
    { projectId: 'text 4', taskId: 'text 5' },
    { projectId: 'text 6', taskId: 'text 7' },
  ] satisfies GitTaskChangesInput[],
  GitTaskChangesResultTotals: [
    { insertions: 1.5, deletions: 1.5, filesChanged: 1.5 },
    { insertions: 0, deletions: 0, filesChanged: 0 },
  ] satisfies NonNullable<GitTaskChangesResult['totals']>[],
  GitTaskChangesResult: [
    { range: { base: 'text 8', head: 'text 9' }, commits: [{ hash: 'text 0', shortHash: 'text 1', parents: ['text 2'], authorName: 'text 3', authorTimestamp: 'text 4', subject: 'text 5', webUrl: 'text 6' }], truncated: true, files: [{ path: 'text 7', status: 'U', insertions: 1.5, deletions: 1.5, oldPath: 'text 8', binary: true, newestCommitSha: 'text 9' }], totals: { insertions: 1.5, deletions: 1.5, filesChanged: 1.5 }, emptyReason: 'not-in-clone', branchName: 'text 0', baseBranch: 'text 1', projectPath: 'text 2', webProviderName: 'text 3' },
    { range: null, commits: [], truncated: false, files: [], totals: null, emptyReason: null, branchName: null, baseBranch: 'text 4', projectPath: 'text 5', webProviderName: null },
  ] satisfies GitTaskChangesResult[],
  GitDiffFilesInput: [
    { worktreePath: 'text 6', projectPath: 'text 7', baseBranch: 'text 8', scope: 'branch', commitOid: 'text 9', range: { base: 'text 0', head: 'text 1' } },
    { projectPath: 'text 2', baseBranch: 'text 3' },
  ] satisfies GitDiffFilesInput[],
  GitDiffFilesResult: [
    { files: [{ path: 'text 4', status: 'U', insertions: 1.5, deletions: 1.5, oldPath: 'text 5', binary: true }], totalInsertions: 1.5, totalDeletions: 1.5 },
    { files: [], totalInsertions: 0, totalDeletions: 0 },
  ] satisfies GitDiffFilesResult[],
  GitFileContentInput: [
    { worktreePath: 'text 6', projectPath: 'text 7', baseBranch: 'text 8', filePath: 'text 9', status: 'U', oldPath: 'text 0', scope: 'branch', commitOid: 'text 1', range: { base: 'text 2', head: 'text 3' } },
    { projectPath: 'text 4', baseBranch: 'text 5', filePath: 'text 6', status: 'A' },
  ] satisfies GitFileContentInput[],
  GitFileContentResult: [
    { original: 'text 7', modified: 'text 8', language: 'text 9' },
    { original: 'text 0', modified: 'text 1', language: 'text 2' },
  ] satisfies GitFileContentResult[],
  GitFileImageInputKnownFingerprints: [
    { original: 'text 3', modified: 'text 4' },
    {  },
  ] satisfies NonNullable<GitFileImageInput['knownFingerprints']>[],
  GitFileImageInput: [
    { worktreePath: 'text 5', projectPath: 'text 6', baseBranch: 'text 7', filePath: 'text 8', status: 'U', oldPath: 'text 9', scope: 'branch', commitOid: 'text 0', range: { base: 'text 1', head: 'text 2' }, knownFingerprints: { original: 'text 3', modified: 'text 4' } },
    { projectPath: 'text 5', baseBranch: 'text 6', filePath: 'text 7', status: 'A' },
  ] satisfies GitFileImageInput[],
  // The 'bytes' side is missing: the original never writes a Uint8Array as JSON (see Bytes in src/json.rs).
  GitImageSide: [
    { kind: 'too-large', size: 1.5, fingerprint: 'text 1' },
    { kind: 'lfs-pointer', size: 0, fingerprint: 'text 2' },
    { kind: 'unchanged', fingerprint: 'text 3' },
    { kind: 'unreadable' },
  ] satisfies GitImageSide[],
  GitImageContentResult: [
    { original: { kind: 'unchanged', fingerprint: 'text 4' }, modified: { kind: 'too-large', size: 1.5, fingerprint: 'text 5' } },
    { original: null, modified: null },
  ] satisfies GitImageContentResult[],
  GitFileHistoryInput: [
    { worktreePath: 'text 8', projectPath: 'text 9', filePath: 'text 0', maxCommits: 1.5 },
    { projectPath: 'text 1', filePath: 'text 2' },
  ] satisfies GitFileHistoryInput[],
  GitFileHistoryCommit: [
    { hash: 'text 3', shortHash: 'text 4', authorName: 'text 5', authorTimestamp: 'text 6', subject: 'text 7' },
    { hash: 'text 8', shortHash: 'text 9', authorName: 'text 0', authorTimestamp: 'text 1', subject: 'text 2' },
  ] satisfies GitFileHistoryCommit[],
  GitFileHistoryResult: [
    { commits: [{ hash: 'text 3', shortHash: 'text 4', authorName: 'text 5', authorTimestamp: 'text 6', subject: 'text 7' }] },
    { commits: [] },
  ] satisfies GitFileHistoryResult[],
  GitBlameInput: [
    { worktreePath: 'text 8', projectPath: 'text 9', filePath: 'text 0' },
    { projectPath: 'text 1', filePath: 'text 2' },
  ] satisfies GitBlameInput[],
  GitBlameLine: [
    { line: 1.5, hash: 'text 3', shortHash: 'text 4', author: 'text 5', date: 'text 6' },
    { line: 0, hash: 'text 7', shortHash: 'text 8', author: 'text 9', date: 'text 0' },
  ] satisfies GitBlameLine[],
  GitBlameResult: [
    { lines: [{ line: 1.5, hash: 'text 1', shortHash: 'text 2', author: 'text 3', date: 'text 4' }] },
    { lines: [] },
  ] satisfies GitBlameResult[],
  GitBranchChoice: [
    { name: 'text 5', local: true },
    { name: 'text 6', local: false },
  ] satisfies GitBranchChoice[],
  GitResolveRefResult: [
    { ok: true, kind: 'commit', sha: 'text 7' },
    { ok: true, kind: 'branch', sha: 'text 8' },
    { ok: false, reason: 'git', error: 'text 9' },
    { ok: false, reason: 'empty', error: 'text 0' },
  ] satisfies GitResolveRefResult[],
  GitActionTarget: [
    { kind: 'task', taskId: 'text 1' },
    { kind: 'task', taskId: 'text 2' },
    { kind: 'terminal', slot: 'text 3' },
    { kind: 'terminal', slot: 'text 4' },
  ] satisfies GitActionTarget[],
  GitCommitInput: [
    { message: 'text 5', pushAfter: true },
    { message: 'text 6', pushAfter: false },
  ] satisfies GitCommitInput[],
  GitActionResultDonePullRequest: [
    { number: 1.5, url: 'text 7' },
    { number: 0, url: 'text 8' },
  ] satisfies NonNullable<Extract<GitActionResult, { "outcome": 'done' }>['pullRequest']>[],
  GitActionResult: [
    { outcome: 'done', pullRequest: { number: 1.5, url: 'text 9' } },
    { outcome: 'done' },
    { outcome: 'sent-to-agent' },
    { outcome: 'held' },
    { outcome: 'failed', step: 'create-pull-request', message: 'text 0' },
    { outcome: 'failed', step: 'commit', message: 'text 1' },
  ] satisfies GitActionResult[],
  GitCreatePullRequestInput: [
    { title: 'text 2', body: 'text 3', baseBranch: 'text 4', draft: true },
    { title: 'text 5', body: 'text 6', baseBranch: 'text 7', draft: false },
  ] satisfies GitCreatePullRequestInput[],
  GitDraftInput: [
    { kind: 'pull-request-description', force: true, baseBranch: 'text 8' },
    { kind: 'commit-message' },
  ] satisfies GitDraftInput[],
  GitDraftResult: [
    { text: 'text 9', drafted: true },
    { text: 'text 0', drafted: false },
  ] satisfies GitDraftResult[],
  GitStageFilesInputPaths: [
    ['text 1'],
    [],
    'all',
  ] satisfies NonNullable<GitStageFilesInput['paths']>[],
  GitStageFilesInput: [
    { paths: 'all', staged: true },
    { paths: [], staged: false },
  ] satisfies GitStageFilesInput[],
  GitFileSnapshot: [
    { path: 'text 2', objectId: 'text 3' },
    { path: 'text 4', objectId: null },
  ] satisfies GitFileSnapshot[],
  GitDiscardFileInput: [
    { path: 'text 5', expectedObjectId: 'text 6' },
    { path: 'text 7', expectedObjectId: null },
  ] satisfies GitDiscardFileInput[],
  GitWorkPrHead: [
    { sha: 'text 8', localSha: 'text 9', branch: 'text 0', repository: 'text 1', maintainerCanPush: true },
    { sha: null, localSha: null, branch: null, repository: null, maintainerCanPush: null },
  ] satisfies GitWorkPrHead[],
  GitWorkStateInput: [
    { worktreePath: 'text 2', projectPath: 'text 3', baseBranch: 'text 4', cutFromBranch: 'text 5', pushedBranch: 'text 6', prMerged: true, prHead: { sha: 'text 7', localSha: 'text 8', branch: 'text 9', repository: 'text 0', maintainerCanPush: true } },
    { projectPath: 'text 1', baseBranch: 'text 2' },
    { projectPath: 'text 1', baseBranch: 'text 2', cutFromBranch: null, pushedBranch: null, prHead: null },
  ] satisfies GitWorkStateInput[],
  GitWorkState: [
    { branch: 'text 3', onBaseBranch: true, uncommittedFileCount: 1.5, stagedFileCount: 1.5, conflictedFileCount: 1.5, unpushedCommitCount: 1.5, aheadOfBaseCount: 1.5, addsNothingToBase: true, hasRemote: true, pushTarget: 'text 4', pushRepository: 'text 5', pushBlockedBy: 'text 6', pullRequestAhead: true, canCreatePullRequest: true, createPullRequestBlocked: { kind: 'sign-in-read-only', provider: 'text 7' } },
    { branch: null, onBaseBranch: false, uncommittedFileCount: 0, stagedFileCount: 0, conflictedFileCount: 0, unpushedCommitCount: 0, aheadOfBaseCount: 0, addsNothingToBase: false, hasRemote: false, pushTarget: null, pushRepository: null, pushBlockedBy: null, pullRequestAhead: false, canCreatePullRequest: false, createPullRequestBlocked: null },
  ] satisfies GitWorkState[],
};

export const values = {
  ChangesCommentView: Object.keys({ working: true, staged: true, branch: true, commit: true } satisfies Record<ChangesCommentView, true>),
  ChangesCommentResultOutcome: Object.keys({ sent: true, held: true } satisfies Record<NonNullable<ChangesCommentResult['outcome']>, true>),
  GitDiffStatus: Object.keys({ A: true, M: true, D: true, R: true, C: true, U: true } satisfies Record<GitDiffStatus, true>),
  GitTaskChangesEmptyReason: Object.keys({ 'no-commits': true, 'indexing-off': true, 'not-in-clone': true } satisfies Record<GitTaskChangesEmptyReason, true>),
  GitDiffScope: Object.keys({ working: true, staged: true, branch: true } satisfies Record<GitDiffScope, true>),
  ChangesFileGroup: Object.keys({ staged: true, changes: true } satisfies Record<ChangesFileGroup, true>),
  GitResolveRefFailure: Object.keys({ empty: true, 'option-shaped': true, 'not-a-repo': true, 'not-a-base': true, git: true } satisfies Record<GitResolveRefFailure, true>),
  GitResolveRefResultOkKind: Object.keys({ branch: true, tag: true, commit: true } satisfies Record<NonNullable<Extract<GitResolveRefResult, { "ok": true }>['kind']>, true>),
  GitActionStep: Object.keys({ commit: true, push: true, pull: true, 'create-pull-request': true } satisfies Record<GitActionStep, true>),
  GitDraftKind: Object.keys({ 'commit-message': true, 'pull-request-description': true } satisfies Record<GitDraftKind, true>),
  GitStageFilesInputPathsAll: Object.keys({ all: true } satisfies Record<Extract<NonNullable<GitStageFilesInput['paths']>, string>, true>),
};
