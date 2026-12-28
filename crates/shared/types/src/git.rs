//! Git state, diffs, history and the actions on them.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Bytes, Is, Number, OrUnknown, PRCreateBlock, PRState};

string_enum! {
    /// Which diff a Changes panel comment was written on.
    pub enum ChangesCommentView {
        Working = "working",
        Staged = "staged",
        Branch = "branch",
        Commit = "commit",
    }
}

/// A comment on picked diff lines, sent to the task's agent (`tasks.sendChangesComment`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangesCommentInput {
    pub file: String,
    pub lines: String,
    pub view: ChangesCommentView,
    /// The commit's short hash, for a History commit.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub commit: Option<Option<String>>,
    pub diff: String,
    pub comment: String,
}

string_enum! {
    pub enum ChangesCommentResultOutcome {
        Sent = "sent",
        Held = "held",
    }
}

/// `sent` pasted into the task's running agent; `held` waits for its next one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChangesCommentResult {
    pub outcome: ChangesCommentResultOutcome,
}

string_enum! {
    pub enum GitDiffStatus {
        A = "A",
        M = "M",
        D = "D",
        R = "R",
        C = "C",
        U = "U",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffFileEntry {
    pub path: String,
    pub status: GitDiffStatus,
    pub insertions: Number,
    pub deletions: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPendingChangesInput {
    /// Path to check - worktree path or project path.
    pub check_path: String,
    /// The task being moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Whether commits on no remote count (the project's git autoCleanup).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_cleanup: Option<bool>,
    /// Linked PR number, used to detect a squash-merge that patch-id cannot see.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_number: Option<Option<Number>>,
    /// Last-known linked PR state; a stored 'merged' avoids a fresh `gh` lookup.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_state: Option<Option<OrUnknown<PRState>>>,
    /// Linked PR URL.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_url: Option<Option<String>>,
    /// The linked PR's head commits (`pr_head_sha`, `pr_head_local_sha`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head_shas: Option<Option<Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPendingChangesResult {
    pub has_pending_changes: bool,
    pub uncommitted_file_count: Number,
    /// Commits that exist only on this local branch: not pushed, not merged by content, not in a
    /// merged PR.
    pub unpushed_commit_count: Number,
    /// The worktree's live HEAD branch, or null on a detached HEAD or probe failure.
    #[serde(deserialize_with = "required")]
    pub current_branch: Option<String>,
}

/// Lightweight, local-only branch context for the Changes panel header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchSummaryInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    /// When true, the HANDLER refreshes remote-tracking refs first (via the throttled, 5s-budget,
    /// never-rejecting fetchAllRemotesIfStale) so `behind` reflects the actual remote rather than
    /// the last time anyone fetched. getBranchSummary itself stays fetch-free; the Changes panel
    /// opts in from its mount effect only, and fs.watch refires never pass it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_remote: Option<bool>,
}

/// Tip commit of the worktree's HEAD, for the header's last-commit line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitLastCommit {
    /// Abbreviated commit hash (`git log --format=%h`).
    pub hash: String,
    /// Commit subject (first line of the message).
    pub subject: String,
    /// Committer date as a strict ISO 8601 string; the renderer formats it.
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranchSummaryResult {
    /// Live HEAD branch, or null on a detached HEAD or probe failure.
    #[serde(deserialize_with = "required")]
    pub current_branch: Option<String>,
    /// Commits reachable from HEAD but not the base branch (this branch's work).
    pub ahead: Number,
    /// Commits reachable from the base branch but not HEAD (this branch is behind).
    pub behind: Number,
    /// HEAD's content is already in the base (a squash-merged branch, or one with the base merged
    /// back in), so its `ahead` commits carry no change and the header draws no up count
    /// (`src/main/git/branch-adds-nothing.ts`).
    pub adds_nothing: bool,
    /// The HEAD tip commit, or null on an unborn branch / probe failure.
    #[serde(deserialize_with = "required")]
    pub last_commit: Option<GitLastCommit>,
}

/// Input for `git:worktreeHead`: the checkout whose live HEAD to read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitWorktreeHeadInput {
    pub path: String,
}

/// A checkout's live HEAD.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitWorktreeHeadResult {
    #[serde(deserialize_with = "required")]
    pub branch: Option<String>,
    #[serde(deserialize_with = "required")]
    pub sha: Option<String>,
}

/// Input for the commit-graph reader that powers the task-detail Graph pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitGraphInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    /// Hard cap on commits returned (defaults to 200).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_commits: Option<Number>,
    /// Base-branch ancestors below the merge-base to include for context (defaults to 5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_context_count: Option<Number>,
}

/// One commit node in the graph, with the parent links that form the DAG edges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitGraphCommit {
    /// Full 40-char commit hash (`git log --format=%H`).
    pub hash: String,
    /// Abbreviated commit hash (`%h`).
    pub short_hash: String,
    /// Full parent hashes (`%P`); empty for a root commit, 2+ for a merge.
    pub parents: Vec<String>,
    /// Author name (`%an`).
    pub author_name: String,
    /// Author date as a strict ISO 8601 string (`%aI`); the renderer formats it.
    pub author_timestamp: String,
    /// Commit subject, first line only (`%s`).
    pub subject: String,
    /// The commit's page on the repository's web host (GitHub, Azure DevOps), or null when no
    /// connector owns the remote or the commit is not on it yet.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub web_url: Option<Option<String>>,
}

/// Commit-graph result: topologically-ordered commits (newest first) plus the resolved anchor SHAs
/// the renderer uses to mark the tip, base ref, and fork point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitGraphResult {
    pub commits: Vec<GitCommitGraphCommit>,
    /// HEAD commit (full hash), or null on probe failure / unborn branch.
    #[serde(deserialize_with = "required")]
    pub tip_hash: Option<String>,
    /// Resolved base ref commit (origin/<base> or <base>), or null if unresolved.
    #[serde(deserialize_with = "required")]
    pub base_hash: Option<String>,
    /// merge-base(base, HEAD) - the fork point, or null if unresolved.
    #[serde(deserialize_with = "required")]
    pub merge_base_hash: Option<String>,
    /// Live HEAD branch, or null on a detached HEAD.
    #[serde(deserialize_with = "required")]
    pub current_branch: Option<String>,
    /// True when history exceeded `maxCommits` and the tail was dropped.
    pub truncated: bool,
    /// The web host a commit's `webUrl` opens ("GitHub", "Azure DevOps"), named by the connector
    /// that owns the remote.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub web_provider_name: Option<Option<String>>,
}

/// A fixed span of history to diff, as full commit hashes: everything `head` has that `base` does
/// not (`git diff base head`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDiffRange {
    pub base: String,
    pub head: String,
}

string_enum! {
    /// Why a completed task's Changes tab has nothing to show.
    pub enum GitTaskChangesEmptyReason {
        NoCommits = "no-commits",
        IndexingOff = "indexing-off",
        NotInClone = "not-in-clone",
    }
}

/// One changed file of a completed task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTaskChangesFile {
    pub path: String,
    pub status: GitDiffStatus,
    pub insertions: Number,
    pub deletions: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub binary: bool,
    /// With no whole-task range, the files are the union of the commits' own diffs: this names the
    /// newest commit that touched the file, which a click on it opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest_commit_sha: Option<String>,
}

/// Input for `git:taskChanges`: a completed task, by its project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTaskChangesInput {
    pub project_id: String,
    pub task_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTaskChangesResultTotals {
    pub insertions: Number,
    pub deletions: Number,
    pub files_changed: Number,
}

/// What a completed task changed, read from git alone (no checkout needed), for its Changes tab,
/// its Summary's Files card and its header strip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTaskChangesResult {
    #[serde(deserialize_with = "required")]
    pub range: Option<GitDiffRange>,
    /// The task's commits, newest first, at most 300; each may carry `webUrl`.
    pub commits: Vec<GitCommitGraphCommit>,
    /// True when the task had more commits than the cap, so `commits` was cut.
    pub truncated: bool,
    /// Biggest change (insertions plus deletions) first.
    pub files: Vec<GitTaskChangesFile>,
    /// The range's totals; null with no range (the union double counts nothing, but is no single
    /// diff).
    #[serde(deserialize_with = "required")]
    pub totals: Option<GitTaskChangesResultTotals>,
    /// Set exactly when there are no commits to show.
    #[serde(deserialize_with = "required")]
    pub empty_reason: Option<GitTaskChangesEmptyReason>,
    /// The task's branch, for the panel's top bar; null once it is forgotten.
    #[serde(deserialize_with = "required")]
    pub branch_name: Option<String>,
    /// The base the task was compared against.
    pub base_branch: String,
    /// The repository every read of this result runs in.
    pub project_path: String,
    /// Who a commit's `webUrl` opens ("GitHub"), or null when nobody does.
    #[serde(deserialize_with = "required")]
    pub web_provider_name: Option<String>,
}

string_enum! {
    /// Which set of changes the Changes panel diffs.
    pub enum GitDiffScope {
        Working = "working",
        Staged = "staged",
        Branch = "branch",
    }
}

string_enum! {
    /// The two lists the Changes panel's Working view shows: Staged Changes (the `staged` scope,
    /// index vs HEAD) above Changes (the `working` scope, worktree vs index).
    pub enum ChangesFileGroup {
        Staged = "staged",
        Changes = "changes",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffFilesInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    /// Defaults to 'branch' (the full branch-vs-base diff) when omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<OrUnknown<GitDiffScope>>,
    /// When set, diff this single commit (`<commitOid>^..<commitOid>`) instead of `scope` - the
    /// history browser's commit-detail selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_oid: Option<String>,
    /// When set (and no `commitOid`), diff this fixed span of history instead of `scope`: a
    /// completed task's whole change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<GitDiffRange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffFilesResult {
    pub files: Vec<GitDiffFileEntry>,
    pub total_insertions: Number,
    pub total_deletions: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileContentInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub file_path: String,
    pub status: GitDiffStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// Must match the scope the file list was fetched with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<OrUnknown<GitDiffScope>>,
    /// Must match the `commitOid` the file list was fetched with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_oid: Option<String>,
    /// Must match the `range` the file list was fetched with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<GitDiffRange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitFileContentResult {
    pub original: String,
    pub modified: String,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GitFileImageInputKnownFingerprints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

/// Input for `git:fileImage`: the file and scope of `GitFileContentInput`, plus the fingerprints of
/// the sides the caller already holds for that same file and scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileImageInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub file_path: String,
    pub status: GitDiffStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// Must match the scope the file list was fetched with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<OrUnknown<GitDiffScope>>,
    /// Must match the `commitOid` the file list was fetched with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit_oid: Option<String>,
    /// Must match the `range` the file list was fetched with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<GitDiffRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_fingerprints: Option<GitFileImageInputKnownFingerprints>,
}

/// One side of an image file as main read it for the Changes panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GitImageSide {
    Bytes {
        size: Number,
        bytes: Bytes,
        fingerprint: String,
    },
    TooLarge {
        size: Number,
        fingerprint: String,
    },
    LfsPointer {
        size: Number,
        fingerprint: String,
    },
    Unchanged {
        fingerprint: String,
    },
    Unreadable,
}

/// Both sides of a changed image, read with the same per-scope revision logic as
/// `GitFileContentResult`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitImageContentResult {
    #[serde(deserialize_with = "required")]
    pub original: Option<GitImageSide>,
    #[serde(deserialize_with = "required")]
    pub modified: Option<GitImageSide>,
}

/// Input for the per-file history reader (commits touching a single file, via `git log --follow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileHistoryInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub file_path: String,
    /// Hard cap on commits returned (defaults to 100).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_commits: Option<Number>,
}

/// One commit touching a file, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileHistoryCommit {
    pub hash: String,
    pub short_hash: String,
    pub author_name: String,
    pub author_timestamp: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitFileHistoryResult {
    pub commits: Vec<GitFileHistoryCommit>,
}

/// Input for the per-line blame reader (`git blame --line-porcelain`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBlameInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub file_path: String,
}

/// Blame info for one line (1-indexed) of a file's current content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBlameLine {
    pub line: Number,
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    /// Author date as a strict ISO 8601 string; empty for an uncommitted line.
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitBlameResult {
    pub lines: Vec<GitBlameLine>,
}

/// One row of the base picker's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitBranchChoice {
    pub name: String,
    pub local: bool,
}

string_enum! {
    /// Why a typed base resolved to nothing.
    pub enum GitResolveRefFailure {
        Empty = "empty",
        OptionShaped = "option-shaped",
        NotARepo = "not-a-repo",
        NotABase = "not-a-base",
        Git = "git",
    }
}

string_enum! {
    pub enum GitResolveRefResultOkKind {
        Branch = "branch",
        Tag = "tag",
        Commit = "commit",
    }
}

/// The answer to `git.resolveRef`: a typed base is a branch, a tag or a commit
/// (`src/main/git/base-ref.ts`), or it resolves to nothing and `reason` says why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GitResolveRefResult {
    Ok {
        ok: Is<true>,
        kind: GitResolveRefResultOkKind,
        sha: String,
    },
    Failed {
        ok: Is<false>,
        reason: GitResolveRefFailure,
        error: String,
    },
}

/// The checkout a git action runs in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum GitActionTarget {
    Task { task_id: String },
    Terminal { slot: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitInput {
    pub message: String,
    pub push_after: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitActionResultDonePullRequest {
    pub number: Number,
    pub url: String,
}

string_enum! {
    /// `pull` is Pull from pull request.
    pub enum GitActionStep {
        Commit = "commit",
        Push = "push",
        Pull = "pull",
        CreatePullRequest = "create-pull-request",
    }
}

/// How a git action ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum GitActionResult {
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        pull_request: Option<GitActionResultDonePullRequest>,
    },
    SentToAgent,
    Held,
    Failed {
        step: GitActionStep,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCreatePullRequestInput {
    pub title: String,
    pub body: String,
    pub base_branch: String,
    pub draft: bool,
}

string_enum! {
    pub enum GitDraftKind {
        CommitMessage = "commit-message",
        PullRequestDescription = "pull-request-description",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDraftInput {
    pub kind: GitDraftKind,
    /// Ignore a draft already written for the same changes and write a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
    /// The branch a pull request goes into, for its description's diff.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
}

/// `text` is the draft, or what stands in for one when no agent could write it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDraftResult {
    pub text: String,
    pub drafted: bool,
}

string_enum! {
    pub enum GitStageFilesInputPathsAll {
        All = "all",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GitStageFilesInputPaths {
    List(Vec<String>),
    All(GitStageFilesInputPathsAll),
}

/// Stage (`staged: true`) or unstage whole files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitStageFilesInput {
    pub paths: GitStageFilesInputPaths,
    pub staged: bool,
}

/// A file as it was when the Discard confirm opened: git's object id for it, or null when absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileSnapshot {
    pub path: String,
    #[serde(deserialize_with = "required")]
    pub object_id: Option<String>,
}

/// Discard one file's unstaged changes, refused when it changed since `expectedObjectId` was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiscardFileInput {
    pub path: String,
    #[serde(deserialize_with = "required")]
    pub expected_object_id: Option<String>,
}

/// The linked PR's head as the work state reads it: commits it reaches are pushed, and a fork PR's
/// head repository and branch are where a push goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkPrHead {
    /// The PR's head commit as the host reports it (`tasks.pr_head_sha`).
    #[serde(deserialize_with = "required")]
    pub sha: Option<String>,
    /// The last PR head that was in the checkout (`tasks.pr_head_local_sha`).
    #[serde(deserialize_with = "required")]
    pub local_sha: Option<String>,
    #[serde(deserialize_with = "required")]
    pub branch: Option<String>,
    /// The fork's path on the host, or null when the PR's head is in the base repository.
    #[serde(deserialize_with = "required")]
    pub repository: Option<String>,
    /// False when the fork's author turned off edits by maintainers and the viewer cannot push;
    /// null when the host does not say.
    #[serde(deserialize_with = "required")]
    pub maintainer_can_push: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkStateInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    /// The branch the worktree was cut from, which it tracks even after its task's base changed.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub cut_from_branch: Option<Option<String>>,
    /// The branch the work was pushed to when that differs from the local name
    /// (`tasks.pushed_branch`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pushed_branch: Option<Option<String>>,
    /// The linked PR is merged: its commits can sit on no remote branch once the branch is deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_merged: Option<bool>,
    /// The linked PR's head (`taskPrHead`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head: Option<Option<GitWorkPrHead>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkState {
    /// Live HEAD branch, or null on a detached HEAD.
    #[serde(deserialize_with = "required")]
    pub branch: Option<String>,
    /// The checkout is on its base branch, where there is no pull request to create.
    pub on_base_branch: bool,
    /// Every changed file: staged, unstaged, untracked and conflicted.
    pub uncommitted_file_count: Number,
    /// Files with something staged.
    pub staged_file_count: Number,
    /// Files with unresolved conflicts.
    pub conflicted_file_count: Number,
    /// Commits on no remote-tracking branch, under any name, and not reached by the linked PR's
    /// head.
    pub unpushed_commit_count: Number,
    /// Commits on HEAD and not on the base branch.
    pub ahead_of_base_count: Number,
    /// HEAD's content is already in the base: a squash-merged branch, or one with the base merged
    /// back in.
    pub adds_nothing_to_base: bool,
    /// The repository has a remote to push to.
    pub has_remote: bool,
    /// The remote branch a push updates, or null when the branch was never published.
    #[serde(deserialize_with = "required")]
    pub push_target: Option<String>,
    /// The fork a push goes to (`owner/repo`), when the linked PR's head is in a fork this checkout
    /// has no remote for.
    #[serde(deserialize_with = "required")]
    pub push_repository: Option<String>,
    /// The fork's owner, when its author turned off edits by maintainers and the viewer cannot push
    /// there.
    #[serde(deserialize_with = "required")]
    pub push_blocked_by: Option<String>,
    /// The fork PR's head commit is not in the checkout: its author pushed since, and Pull brings
    /// it here.
    pub pull_request_ahead: bool,
    /// The repository's host can have a pull request created for it.
    pub can_create_pull_request: bool,
    /// Why Create pull request is off although the host creates them: no sign-in for the server, or
    /// a read-only one.
    #[serde(deserialize_with = "required")]
    pub create_pull_request_blocked: Option<PRCreateBlock>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not recorded: the original sends a `Uint8Array` and never writes one as JSON.
    #[test]
    fn carries_the_bytes_of_an_image() {
        let text = r#"{"original":null,"modified":{"kind":"bytes","size":3,"bytes":"+/8A","fingerprint":"a"}}"#;
        let read: GitImageContentResult = serde_json::from_str(text).unwrap();
        assert_eq!(
            read.modified,
            Some(GitImageSide::Bytes {
                size: Number::from(3),
                bytes: Bytes(vec![251, 255, 0]),
                fingerprint: "a".to_owned(),
            })
        );
        assert_eq!(serde_json::to_string(&read).unwrap(), text);
    }
}
