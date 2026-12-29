//! `task-changes.ts`: what a finished task changed, from the project's repository alone, since its worktree is
//! gone.
//!
//! The commits the index links to the task are one range when they follow each other on the base. When they do
//! not, the files are those of each commit. Without any of them, the task's branch is the range, unless the
//! base has it already.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::LazyLock;

use futures_util::stream::{self, StreamExt};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_git_core::GitError;
use kangentic_git_core::base_ref::{
    BaseRef, BranchForm, choose_branch_form, classify_base_ref_with,
};
use kangentic_git_core::commit_graph::parse_commit_graph_log;
use kangentic_git_core::diff_service::{DiffService, EMPTY_TREE_HASH};
use kangentic_git_core::git_client::GitClient;
use kangentic_i18n::compare_text;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitCommitGraphCommit, GitDiffFileEntry, GitDiffFilesInput, GitDiffRange,
    GitTaskChangesEmptyReason, GitTaskChangesFile, GitTaskChangesResultTotals,
};

use crate::worktree_porcelain::lines;
use crate::worktrees::Worktrees;

/// `TASK_CHANGES_MAX_COMMITS`: the most commits a task lists.
pub const TASK_CHANGES_MAX_COMMITS: usize = 300;
const UNION_MAX_COMMITS: usize = 50;
const UNION_CONCURRENCY: usize = 4;

const COMMIT_FORMAT: &str = "--format=%H%x1f%h%x1f%P%x1f%an%x1f%aI%x1f%s";

static FULL_SHA: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^(?:[0-9a-f]{40}|[0-9a-f]{64})$", "i"));
static CREATED_FROM: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^([0-9a-f]{40,64}) branch: Created from ", ""));

/// `TaskChangesResolveInput`
#[derive(Debug, Clone)]
pub struct TaskChangesResolveInput {
    /// The project's repository.
    pub repo_path: String,
    /// The task's base.
    pub base_branch: String,
    /// Its branch.
    pub branch_name: Option<String>,
    /// The commit it was last seen on.
    pub head_sha: Option<String>,
    /// The commit it was cut from.
    pub fork_point_sha: Option<String>,
    /// The commits the index links to it. `None` when there is no index.
    pub linked_commit_shas: Option<Vec<String>>,
}

/// `TaskChangesResolution`
#[derive(Debug, Clone, PartialEq)]
pub struct TaskChangesResolution {
    /// All of it as one span, when there is one.
    pub range: Option<GitDiffRange>,
    /// Its commits, the newest first.
    pub commits: Vec<GitCommitGraphCommit>,
    /// It had more commits than are listed.
    pub truncated: bool,
    /// Its files, the biggest change first.
    pub files: Vec<GitTaskChangesFile>,
    /// The sums of the range.
    pub totals: Option<GitTaskChangesResultTotals>,
    /// Why there is nothing.
    pub empty_reason: Option<GitTaskChangesEmptyReason>,
}

/// `BaseRefs`: the one a branch is measured against, and every one that has the base's commits.
#[derive(Default)]
struct BaseRefs {
    primary: Option<String>,
    all: Vec<String>,
}

impl BaseRefs {
    fn only(reference: String) -> Self {
        Self {
            primary: Some(reference.clone()),
            all: vec![reference],
        }
    }
}

struct Run {
    range: GitDiffRange,
    commits: Vec<GitCommitGraphCommit>,
    truncated: bool,
}

fn is_full_sha(sha: &str) -> bool {
    FULL_SHA.is_match(sha)
}

async fn resolve_commit(git: &GitClient, reference: &str) -> Option<String> {
    let commit = format!("{reference}^{{commit}}");
    let output = git
        .raw(&["rev-parse", "--verify", "--quiet", &commit])
        .await
        .ok()?;
    Some(js::trim(&output).to_owned()).filter(|sha| !sha.is_empty())
}

fn trimmed_lines(output: &str) -> Vec<String> {
    let trimmed = lines(output).map(js::trim).filter(|line| !line.is_empty());
    trimmed.map(str::to_owned).collect()
}

/// None when git refuses, which every caller reads as not related.
async fn merge_base_of(git: &GitClient, args: &[&str]) -> Vec<String> {
    let args = [&["merge-base"], args].concat();
    let output = git.raw(&args).await;
    output.map_or_else(|_| Vec::new(), |output| trimmed_lines(&output))
}

async fn is_ancestor(git: &GitClient, ancestor: &str, descendant: &str) -> bool {
    let bases = merge_base_of(git, &[ancestor, descendant]).await;
    bases.first().is_some_and(|base| base == ancestor)
}

async fn is_on_base(git: &GitClient, sha: &str, base_refs: &BaseRefs) -> bool {
    for reference in &base_refs.all {
        if is_ancestor(git, sha, reference).await {
            return true;
        }
    }
    false
}

/// `resolveBaseRefs(git, baseBranch)`
async fn resolve_base_refs(git: &GitClient, base_branch: &str) -> BaseRefs {
    let peel = |reference: String| async move {
        Ok::<_, Infallible>(resolve_commit(git, &reference).await)
    };
    let Ok(base) = classify_base_ref_with(peel, base_branch).await;
    let (local_sha, remote_sha) = match base {
        BaseRef::Tag { reference, .. } => return BaseRefs::only(reference),
        BaseRef::Commit { sha } => return BaseRefs::only(sha),
        BaseRef::Unresolved => return BaseRefs::default(),
        BaseRef::Branch {
            local_sha,
            remote_sha,
        } => (local_sha, remote_sha),
    };
    let name = js::trim(base_branch);
    let remote = remote_sha
        .as_ref()
        .map(|_| format!("refs/remotes/origin/{name}"));
    let local = local_sha.as_ref().map(|_| format!("refs/heads/{name}"));
    let all = [&remote, &local].into_iter().flatten().cloned().collect();
    let asked = |ancestor: String, descendant: String| async move {
        Ok::<_, Infallible>(is_ancestor(git, &ancestor, &descendant).await)
    };
    let Ok(form) = choose_branch_form(local_sha.as_deref(), remote_sha.as_deref(), asked).await;
    let primary = match form {
        Some(BranchForm::Local) => local,
        _ => remote,
    };
    BaseRefs { primary, all }
}

/// Their order by ancestry, since a rebase gives them all the same time. Also the commit they all come from.
async fn order_newest_first(
    git: &GitClient,
    commits: Vec<GitCommitGraphCommit>,
) -> (Vec<GitCommitGraphCommit>, Option<String>) {
    if commits.len() < 2 {
        return (commits, None);
    }
    let shas: Vec<&str> = commits.iter().map(|commit| commit.hash.as_str()).collect();
    let common = merge_base_of(git, &[&["--octopus"], &shas[..]].concat()).await;
    let Some(common) = common.into_iter().next() else {
        return (commits, None);
    };
    let before = format!("^{common}");
    let args = [&["rev-list", "--topo-order"], &shas[..], &[before.as_str()]].concat();
    let Ok(walked) = git.raw(&args).await else {
        return (commits, Some(common));
    };
    let mut walked = trimmed_lines(&walked);
    walked.push(common.clone());
    let by_hash: HashMap<&str, &GitCommitGraphCommit> = commits
        .iter()
        .map(|commit| (commit.hash.as_str(), commit))
        .collect();
    let ordered: Vec<GitCommitGraphCommit> = walked
        .iter()
        .filter_map(|sha| by_hash.get(sha.as_str()).copied().cloned())
        .collect();
    let is_whole = ordered.len() == commits.len();
    (if is_whole { ordered } else { commits }, Some(common))
}

async fn first_parent_log(
    git: &GitClient,
    newest: &str,
    before: Option<&str>,
) -> Result<Vec<GitCommitGraphCommit>, GitError> {
    let max_count = format!("--max-count={}", TASK_CHANGES_MAX_COMMITS + 1);
    let before = before.map(|before| format!("^{before}"));
    let mut args = vec!["log", "--first-parent", &max_count, COMMIT_FORMAT, newest];
    args.extend(before.as_deref());
    let output = git.raw(&args).await?;
    Ok(parse_commit_graph_log(&output))
}

/// `landedRun(git, present, oldestCommon, baseRefs)`: the linked commits as one run on the base.
async fn landed_run(
    git: &GitClient,
    present: &[GitCommitGraphCommit],
    oldest_common: Option<&str>,
    base_refs: &BaseRefs,
) -> Option<Run> {
    if base_refs.all.is_empty() {
        return None;
    }
    let shas: Vec<&str> = present.iter().map(|commit| commit.hash.as_str()).collect();
    let (newest, oldest) = if let [only] = shas[..] {
        (only.to_owned(), only)
    } else {
        let mut tips = merge_base_of(git, &[&["--independent"], &shas[..]].concat()).await;
        let newest = tips.pop().filter(|_| tips.is_empty())?;
        (newest, oldest_common?)
    };
    let oldest = present.iter().find(|commit| commit.hash == oldest)?;
    if !is_on_base(git, &newest, base_refs).await || oldest.parents.len() > 1 {
        return None;
    }
    let before = oldest.parents.first().map(String::as_str);
    // When git refuses, the caller lists each commit by itself.
    let commits = first_parent_log(git, &newest, before).await.ok()?;
    let wanted: HashSet<&str> = shas.into_iter().collect();
    let is_run = commits.len() == wanted.len()
        && commits
            .iter()
            .all(|commit| wanted.contains(commit.hash.as_str()));
    is_run.then(|| Run {
        range: GitDiffRange {
            base: before.unwrap_or(EMPTY_TREE_HASH).to_owned(),
            head: newest,
        },
        commits,
        truncated: false,
    })
}

/// `reflogCreationPoint(git, branchName)`: the commit the branch was made at.
async fn reflog_creation_point(git: &GitClient, branch_name: &str) -> Option<String> {
    let reference = format!("refs/heads/{branch_name}");
    let args = ["reflog", "show", "--format=%H %gs", &reference];
    let output = git.raw(&args).await.ok()?;
    let oldest = lines(js::trim(&output)).last()?;
    CREATED_FROM
        .captures(oldest)
        .map(|found| found[1].to_owned())
}

fn by_churn(left: &GitTaskChangesFile, right: &GitTaskChangesFile) -> Ordering {
    let churn = |file: &GitTaskChangesFile| file.insertions.get() + file.deletions.get();
    churn(right)
        .total_cmp(&churn(left))
        .then_with(|| compare_text(&left.path, &right.path))
}

fn changed_file(file: GitDiffFileEntry, newest_commit_sha: Option<&str>) -> GitTaskChangesFile {
    GitTaskChangesFile {
        path: file.path,
        status: file.status,
        insertions: file.insertions,
        deletions: file.deletions,
        old_path: file.old_path,
        binary: file.binary,
        newest_commit_sha: newest_commit_sha.map(str::to_owned),
    }
}

fn files_of_range(input: &TaskChangesResolveInput, range: GitDiffRange) -> GitDiffFilesInput {
    GitDiffFilesInput {
        worktree_path: None,
        project_path: input.repo_path.clone(),
        base_branch: input.base_branch.clone(),
        scope: None,
        commit_oid: None,
        range: Some(range),
    }
}

impl Worktrees {
    /// `resolveTaskChanges(input)`
    ///
    /// # Errors
    /// When the repository's folder is gone, or git cannot compare the ends of the range.
    pub async fn resolve_task_changes(
        &self,
        input: &TaskChangesResolveInput,
    ) -> Result<TaskChangesResolution, GitError> {
        let git = self.git().git_at(&input.repo_path).await?;
        let diff_service = DiffService::new(self.git().clone(), &input.repo_path);
        let base_refs = resolve_base_refs(&git, &input.base_branch).await;
        let linked: Option<IndexSet<&str>> = input.linked_commit_shas.as_ref().map(|shas| {
            let full = shas.iter().filter(|sha| is_full_sha(sha));
            full.map(String::as_str).collect()
        });
        if let Some(linked) = linked.as_ref().filter(|linked| !linked.is_empty()) {
            // Only this cuts the list. A commit this clone lacks is not an older one that was left out.
            let is_cut = linked.len() > TASK_CHANGES_MAX_COMMITS;
            let shas: Vec<&str> = linked
                .iter()
                .copied()
                .take(TASK_CHANGES_MAX_COMMITS)
                .collect();
            let (present, oldest_common) = self.commits_in_clone(&git, &shas).await;
            if !present.is_empty() {
                let run = landed_run(&git, &present, oldest_common.as_deref(), &base_refs).await;
                let Some(mut run) = run else {
                    return Ok(self
                        .with_union_files(&diff_service, input, present, is_cut)
                        .await);
                };
                run.truncated |= is_cut;
                return with_range_files(&diff_service, input, run).await;
            }
        }
        if let Some(run) = self.unmerged_branch_range(&git, input, &base_refs).await {
            return with_range_files(&diff_service, input, run).await;
        }
        Ok(TaskChangesResolution {
            range: None,
            commits: Vec::new(),
            truncated: false,
            files: Vec::new(),
            totals: None,
            empty_reason: Some(match linked {
                None => GitTaskChangesEmptyReason::IndexingOff,
                Some(linked) if !linked.is_empty() => GitTaskChangesEmptyReason::NotInClone,
                Some(_) => GitTaskChangesEmptyReason::NoCommits,
            }),
        })
    }

    fn report_changes(&self, error: GitError, stage: &'static str) {
        self.report(&error.into(), stage, ReportLevel::Error);
    }

    /// `commitsInClone(git, shas)`: those that are here, the newest first, and the commit they all come from.
    async fn commits_in_clone(
        &self,
        git: &GitClient,
        shas: &[&str],
    ) -> (Vec<GitCommitGraphCommit>, Option<String>) {
        let options = ["log", "--no-walk=sorted", "--ignore-missing", COMMIT_FORMAT];
        match git.raw(&[&options[..], shas].concat()).await {
            Ok(output) => order_newest_first(git, parse_commit_graph_log(&output)).await,
            Err(error) => {
                self.report_changes(error, "changes_commits_in_clone");
                (Vec::new(), None)
            }
        }
    }

    /// `unmergedBranchRange(git, input, baseRefs)`: the task's branch, while the base does not have it.
    async fn unmerged_branch_range(
        &self,
        git: &GitClient,
        input: &TaskChangesResolveInput,
        base_refs: &BaseRefs,
    ) -> Option<Run> {
        let branch_name = input.branch_name.as_deref().filter(|name| !name.is_empty());
        let mut head = None;
        if let Some(branch_name) = branch_name {
            head = resolve_commit(git, &format!("refs/heads/{branch_name}")).await;
        }
        if head.is_none()
            && let Some(sha) = input.head_sha.as_deref().filter(|sha| is_full_sha(sha))
        {
            head = resolve_commit(git, sha).await;
        }
        let (head, primary) = (head?, base_refs.primary.as_deref()?);
        if is_on_base(git, &head, base_refs).await {
            return None;
        }
        let bases = merge_base_of(git, &[&head, primary]).await;
        let mut start = bases.into_iter().next()?;
        let created_at = match branch_name {
            Some(branch_name) => reflog_creation_point(git, branch_name).await,
            None => None,
        };
        // A base that was rewritten since moves the first one back, far behind where the task began.
        let fork_point = input.fork_point_sha.clone().filter(|sha| is_full_sha(sha));
        for candidate in [fork_point, created_at].into_iter().flatten() {
            if candidate != start
                && is_ancestor(git, &candidate, &head).await
                && is_ancestor(git, &start, &candidate).await
            {
                start = candidate;
            }
        }
        if start == head {
            return None;
        }
        let mut commits = match first_parent_log(git, &head, Some(&start)).await {
            Ok(commits) => commits,
            Err(error) => {
                self.report_changes(error, "changes_branch_log");
                return None;
            }
        };
        if commits.is_empty() {
            return None;
        }
        let truncated = commits.len() > TASK_CHANGES_MAX_COMMITS;
        commits.truncate(TASK_CHANGES_MAX_COMMITS);
        Some(Run {
            range: GitDiffRange { base: start, head },
            commits,
            truncated,
        })
    }

    /// `withUnionFiles(diffService, input, commits, truncated)`: each file with the lines of every commit that
    /// touched it. The newest of them names its state.
    async fn with_union_files(
        &self,
        diff_service: &DiffService,
        input: &TaskChangesResolveInput,
        commits: Vec<GitCommitGraphCommit>,
        truncated: bool,
    ) -> TaskChangesResolution {
        let newest = commits.iter().take(UNION_MAX_COMMITS).enumerate();
        let diffed = newest.map(|(index, commit)| async move {
            let parent = commit
                .parents
                .first()
                .map_or(EMPTY_TREE_HASH, String::as_str);
            let range = GitDiffRange {
                base: parent.to_owned(),
                head: commit.hash.clone(),
            };
            let diff = diff_service
                .get_diff_files(&files_of_range(input, range))
                .await;
            let files = diff.map_or_else(
                |error| {
                    self.report_changes(error, "changes_commit_files");
                    Vec::new()
                },
                |diff| diff.files,
            );
            (index, commit.hash.as_str(), files)
        });
        // A slow one holds none of the others up.
        let diffs = stream::iter(diffed).buffer_unordered(UNION_CONCURRENCY);
        let mut diffs: Vec<(usize, &str, Vec<GitDiffFileEntry>)> = diffs.collect().await;
        diffs.sort_by_key(|(index, ..)| *index);
        let mut by_path: IndexMap<String, GitTaskChangesFile> = IndexMap::new();
        for (_, sha, files) in diffs {
            for file in files {
                if let Some(known) = by_path.get_mut(&file.path) {
                    known.insertions += file.insertions;
                    known.deletions += file.deletions;
                } else {
                    by_path.insert(file.path.clone(), changed_file(file, Some(sha)));
                }
            }
        }
        let mut files: Vec<GitTaskChangesFile> = by_path.into_values().collect();
        files.sort_by(by_churn);
        TaskChangesResolution {
            range: None,
            commits,
            truncated,
            files,
            totals: None,
            empty_reason: None,
        }
    }
}

/// `withRangeFiles(diffService, input, range, commits, truncated)`
async fn with_range_files(
    diff_service: &DiffService,
    input: &TaskChangesResolveInput,
    run: Run,
) -> Result<TaskChangesResolution, GitError> {
    let diff = diff_service
        .get_diff_files(&files_of_range(input, run.range.clone()))
        .await?;
    let mut files: Vec<GitTaskChangesFile> = diff
        .files
        .into_iter()
        .map(|file| changed_file(file, None))
        .collect();
    files.sort_by(by_churn);
    Ok(TaskChangesResolution {
        range: Some(run.range),
        commits: run.commits,
        truncated: run.truncated,
        totals: Some(GitTaskChangesResultTotals {
            insertions: diff.total_insertions,
            deletions: diff.total_deletions,
            files_changed: files.len().into(),
        }),
        files,
        empty_reason: None,
    })
}

/// The cases of `tests/unit/task-changes-real-git.test.ts`, and the reports of
/// `error-reporting-git-behavior.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        Repository, Said, ScriptedRemote, fake_worktrees_at_host, real_worktrees,
    };
    use kangentic_shared_types::GitDiffStatus;

    struct Fixture {
        repository: Repository,
        root: String,
    }

    impl Fixture {
        fn new() -> Self {
            let repository = Repository::new();
            repository.write("src/app.ts", "one\n");
            repository.commit("root");
            let root = repository.git(&["rev-parse", "HEAD"]).trim().to_owned();
            Self { repository, root }
        }

        fn run(&self, args: &[&str]) -> String {
            self.repository.git(args).trim().to_owned()
        }

        fn commit(&self, path: &str, contents: &str) -> String {
            self.repository.write(path, contents);
            self.repository.commit(path);
            self.run(&["rev-parse", "HEAD"])
        }

        fn input(&self) -> TaskChangesResolveInput {
            TaskChangesResolveInput {
                repo_path: self.repository.path(),
                base_branch: "main".to_owned(),
                branch_name: None,
                head_sha: None,
                fork_point_sha: None,
                linked_commit_shas: Some(Vec::new()),
            }
        }

        async fn resolve(
            &self,
            change: impl FnOnce(&mut TaskChangesResolveInput),
        ) -> TaskChangesResolution {
            let mut input = self.input();
            change(&mut input);
            real_worktrees().resolve_task_changes(&input).await.unwrap()
        }

        async fn linked(&self, shas: &[&str]) -> TaskChangesResolution {
            let shas = shas.iter().map(|sha| (*sha).to_owned()).collect();
            self.resolve(|input| input.linked_commit_shas = Some(shas))
                .await
        }

        async fn branch(&self) -> TaskChangesResolution {
            self.resolve(|input| input.branch_name = Some("task-branch".to_owned()))
                .await
        }
    }

    fn range(base: &str, head: &str) -> Option<GitDiffRange> {
        Some(GitDiffRange {
            base: base.to_owned(),
            head: head.to_owned(),
        })
    }

    fn hashes(changes: &TaskChangesResolution) -> Vec<&str> {
        changes
            .commits
            .iter()
            .map(|commit| commit.hash.as_str())
            .collect()
    }

    fn paths(changes: &TaskChangesResolution) -> Vec<&str> {
        let mut paths: Vec<&str> = changes
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        paths.sort_unstable();
        paths
    }

    fn missing(count: usize) -> Vec<String> {
        let start = "d".repeat(32);
        (0..count)
            .map(|number| format!("{start}{number:08x}"))
            .collect()
    }

    fn file<'a>(changes: &'a TaskChangesResolution, path: &str) -> &'a GitTaskChangesFile {
        changes.files.iter().find(|file| file.path == path).unwrap()
    }

    #[tokio::test]
    async fn commits_that_follow_each_other_on_the_base_are_one_range() {
        let fixture = Fixture::new();
        let before = fixture.commit("src/other.ts", "x\n");
        let first = fixture.commit("src/app.ts", "one\ntwo\n");
        let second = fixture.commit("src/badge.tsx", "pill\n");
        let third = fixture.commit("docs/marks.md", "list\n");
        fixture.commit("src/later.ts", "y\n");
        let changes = fixture
            .linked(&[&third, &first, &second, &"b".repeat(40)])
            .await;
        assert_eq!(changes.range, range(&before, &third));
        assert_eq!(hashes(&changes), [&third, &second, &first]);
        assert_eq!(
            paths(&changes),
            ["docs/marks.md", "src/app.ts", "src/badge.tsx"]
        );
        let totals = GitTaskChangesResultTotals {
            insertions: 3.into(),
            deletions: 0.into(),
            files_changed: 3.into(),
        };
        assert_eq!((changes.totals, changes.empty_reason), (Some(totals), None));
        assert!(!changes.truncated);
    }

    #[tokio::test]
    async fn commits_with_another_between_them_are_the_sum_of_their_files() {
        let fixture = Fixture::new();
        let shared = fixture.commit("src/shared.ts", "a\nb\n");
        fixture.commit("src/other.ts", "x\n");
        let again = fixture.commit("src/shared.ts", "a\nB\nc\nd\n");
        let changes = fixture.linked(&[&fixture.root, &shared, &again]).await;
        assert_eq!(
            (&changes.range, changes.totals, changes.truncated),
            (&None, None, false)
        );
        assert_eq!(hashes(&changes), [&again, &shared, &fixture.root]);
        assert_eq!(paths(&changes), ["src/app.ts", "src/shared.ts"]);
        assert_eq!(changes.files[0].path, "src/shared.ts");
        let of_file = |path: &str| {
            let file = file(&changes, path).clone();
            (
                file.status,
                file.insertions.get(),
                file.deletions.get(),
                file.newest_commit_sha,
            )
        };
        assert_eq!(
            of_file("src/shared.ts"),
            (GitDiffStatus::M, 5.0, 1.0, Some(again))
        );
        assert_eq!(
            of_file("src/app.ts"),
            (GitDiffStatus::A, 1.0, 0.0, Some(fixture.root.clone()))
        );
    }

    #[tokio::test]
    async fn a_run_can_begin_with_the_first_commit_and_not_with_a_merge() {
        let fixture = Fixture::new();
        fixture.run(&["checkout", "-q", "-b", "side"]);
        fixture.commit("src/side.ts", "s1\ns2\n");
        fixture.run(&["checkout", "-q", "main"]);
        let task = fixture.commit("src/task.ts", "t\n");
        for shas in [&[&*task, &*fixture.root][..], &[&*fixture.root]] {
            let run = fixture.linked(shas).await;
            assert_eq!(run.range, range(EMPTY_TREE_HASH, shas[0]));
            assert_eq!(hashes(&run), shas);
        }
        fixture.run(&["merge", "-q", "--no-ff", "-m", "merge", "side"]);
        let merge = fixture.run(&["rev-parse", "HEAD"]);
        let after = fixture.commit("src/after.ts", "a\n");
        let changes = fixture.linked(&[&merge, &after]).await;
        assert_eq!(changes.range, None);
        assert_eq!(hashes(&changes), [&after, &merge]);
        // The merge against its first parent, which has the other file already.
        assert_eq!(paths(&changes), ["src/after.ts", "src/side.ts"]);
    }

    #[tokio::test]
    async fn only_the_most_a_task_lists_cuts_the_list() {
        let fixture = Fixture::new();
        let first = fixture.commit("src/first.ts", "1\n");
        let second = fixture.commit("src/second.ts", "2\n");
        fixture.commit("src/other.ts", "x\n");
        let apart = fixture.commit("src/third.ts", "3\n");
        for (commits, is_run) in [([&second, &first], true), ([&apart, &first], false)] {
            for (padding, is_cut) in [
                (TASK_CHANGES_MAX_COMMITS - 2, false),
                (TASK_CHANGES_MAX_COMMITS - 1, true),
            ] {
                let padding = missing(padding);
                let shas: Vec<&str> = commits
                    .iter()
                    .map(|sha| sha.as_str())
                    .chain(padding.iter().map(String::as_str))
                    .collect();
                let changes = fixture.linked(&shas).await;
                assert_eq!(
                    (changes.range.is_some(), changes.truncated),
                    (is_run, is_cut)
                );
                assert_eq!(hashes(&changes), commits);
            }
        }
    }

    #[tokio::test]
    async fn an_unmerged_branch_is_the_range_from_where_it_was_cut() {
        let fixture = Fixture::new();
        fixture.commit("src/main-only.ts", "m\n");
        fixture.run(&["checkout", "-q", "-b", "task-branch", &fixture.root]);
        fixture.commit("src/app.ts", "one\nedited\n");
        let tip = fixture.commit("src/feature.ts", "f\n");
        fixture.run(&["checkout", "-q", "main"]);
        fixture.run(&["tag", "-a", "v1.2.0", "-m", "release", &fixture.root]);
        for base in [
            "main",
            " main ",
            "v1.2.0",
            &fixture.root,
            &fixture.root[..7],
        ] {
            let changes = fixture.resolve(|input| {
                input.base_branch = base.to_owned();
                input.branch_name = Some("task-branch".to_owned());
                input.linked_commit_shas = None;
            });
            let changes = changes.await;
            assert_eq!(changes.range, range(&fixture.root, &tip), "{base}");
            assert_eq!(changes.commits.len(), 2);
            assert_eq!(paths(&changes), ["src/app.ts", "src/feature.ts"]);
            assert_eq!(changes.empty_reason, None);
        }
        // The branch is gone, and its last commit is known.
        fixture.run(&["branch", "-D", "task-branch"]);
        let by_head = fixture
            .resolve(|input| input.head_sha = Some(tip.clone()))
            .await;
        assert_eq!(by_head.range, range(&fixture.root, &tip));
        // Linked, and on no base.
        let linked = fixture.linked(&[&tip]).await;
        assert_eq!(
            (&linked.range, hashes(&linked)),
            (&None, vec![tip.as_str()])
        );
        let no_base = fixture.resolve(|input| {
            input.base_branch = "trunk".to_owned();
            input.head_sha = Some(tip.clone());
        });
        assert_eq!(
            no_base.await.empty_reason,
            Some(GitTaskChangesEmptyReason::NoCommits)
        );
    }

    #[tokio::test]
    async fn a_base_that_was_rewritten_does_not_move_the_start_back() {
        let fixture = Fixture::new();
        let created_at = fixture.commit("src/shared.ts", "s\n");
        // The first says in its log where it was made, and the second does not.
        fixture.run(&["branch", "made"]);
        fixture.run(&["update-ref", "refs/heads/task-branch", &created_at]);
        fixture.run(&["checkout", "-q", "task-branch"]);
        let tip = fixture.commit("src/task.ts", "t\n");
        fixture.run(&["checkout", "-q", "made"]);
        let made_tip = fixture.commit("src/task.ts", "made\n");
        fixture.run(&["checkout", "-q", "main"]);
        fixture.run(&["reset", "-q", "--hard", &fixture.root]);
        let off_branch = fixture.commit("src/rewritten.ts", "r\n");

        let made = fixture
            .resolve(|input| input.branch_name = Some("made".to_owned()))
            .await;
        assert_eq!(made.range, range(&created_at, &made_tip));
        assert_eq!(fixture.branch().await.range, range(&fixture.root, &tip));
        for (fork_point, start) in [
            (&created_at, &created_at),
            (&off_branch, &fixture.root),
            (&"c".repeat(40), &fixture.root),
        ] {
            let changes = fixture.resolve(|input| {
                input.branch_name = Some("task-branch".to_owned());
                input.fork_point_sha = Some(fork_point.clone());
            });
            assert_eq!(changes.await.range, range(start, &tip));
        }
    }

    #[tokio::test]
    async fn a_fork_point_before_the_merge_base_is_not_the_start() {
        let fixture = Fixture::new();
        let merge_base = fixture.commit("src/main-only.ts", "m\n");
        fixture.run(&["update-ref", "refs/heads/task-branch", &merge_base]);
        fixture.run(&["checkout", "-q", "task-branch"]);
        let tip = fixture.commit("src/task.ts", "t\n");
        let changes = fixture.resolve(|input| {
            input.branch_name = Some("task-branch".to_owned());
            input.fork_point_sha = Some(fixture.root.clone());
        });
        assert_eq!(changes.await.range, range(&merge_base, &tip));
        // Against the base here when it is ahead of origin's.
        fixture.run(&["update-ref", "refs/remotes/origin/main", &fixture.root]);
        assert_eq!(fixture.branch().await.range, range(&merge_base, &tip));
    }

    #[tokio::test]
    async fn a_commit_on_either_form_of_the_base_has_landed() {
        let fixture = Fixture::new();
        fixture.run(&["update-ref", "refs/remotes/origin/main", &fixture.root]);
        let first = fixture.commit("src/first.ts", "1\n");
        let second = fixture.commit("src/second.ts", "2\n");
        let here = fixture.linked(&[&second, &first]).await;
        assert_eq!(here.range, range(&fixture.root, &second));
        // A head that is the base's own shows nobody else's work.
        let merged = fixture.resolve(|input| {
            input.head_sha = Some(second.clone());
            input.linked_commit_shas = None;
        });
        let merged = merged.await;
        assert_eq!((merged.range, merged.files.len()), (None, 0));
        assert_eq!(
            merged.empty_reason,
            Some(GitTaskChangesEmptyReason::IndexingOff)
        );
        fixture.run(&["update-ref", "refs/remotes/origin/main", &second]);
        fixture.run(&["reset", "-q", "--hard", &fixture.root]);
        let on_origin = fixture.linked(&[&second, &first]).await;
        assert_eq!(on_origin.range, range(&fixture.root, &second));
    }

    #[tokio::test]
    async fn says_why_there_is_nothing() {
        let fixture = Fixture::new();
        for (shas, reason) in [
            (None, GitTaskChangesEmptyReason::IndexingOff),
            (
                Some(vec!["a".repeat(40)]),
                GitTaskChangesEmptyReason::NotInClone,
            ),
            (Some(vec![]), GitTaskChangesEmptyReason::NoCommits),
            (
                Some(vec!["--all".to_owned(), "abc1234".to_owned()]),
                GitTaskChangesEmptyReason::NoCommits,
            ),
        ] {
            let changes = fixture
                .resolve(|input| input.linked_commit_shas = shas)
                .await;
            assert_eq!(
                (changes.empty_reason, changes.commits.len()),
                (Some(reason), 0)
            );
        }
    }

    /// Git on another computer that knows every commit and refuses the reads that end with a report.
    #[tokio::test]
    async fn reports_a_read_that_should_not_fail() {
        let (first, second, start) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let commit = format!(
            "{first}\u{1f}aaaaaaa\u{1f}{start}\u{1f}Dev\u{1f}2026-10-31T12:00:00Z\u{1f}Fix the login\n"
        );
        for (refused, stage) in [
            ("log --no-walk", "changes_commits_in_clone"),
            ("log --first-parent", "changes_branch_log"),
            ("diff", "changes_commit_files"),
        ] {
            let (tip, base, log) = (first.clone(), second.clone(), commit.clone());
            let start = start.clone();
            let host = ScriptedRemote::playing(move |line| {
                let has_branch = refused != "diff";
                if line.starts_with(refused) || line.contains(" --first-parent") {
                    Said::Refuses
                } else if line.contains("refs/heads/task-branch^") && has_branch {
                    Said::Prints(tip.clone())
                } else if line.contains("refs/heads/main^") {
                    Said::Prints(base.clone())
                } else if line.starts_with("merge-base") {
                    Said::Prints(start.clone())
                } else if line.starts_with("log --no-walk") && !has_branch {
                    Said::Prints(log.clone())
                } else {
                    Said::Refuses
                }
            });
            let fake = fake_worktrees_at_host(&host);
            let input = TaskChangesResolveInput {
                repo_path: fake.host_folder("Fix the login"),
                base_branch: "main".to_owned(),
                branch_name: (refused == "log --first-parent").then(|| "task-branch".to_owned()),
                head_sha: None,
                fork_point_sha: None,
                linked_commit_shas: Some(if refused == "log --first-parent" {
                    vec![]
                } else {
                    vec![first.clone()]
                }),
            };
            let changes = fake.worktrees.resolve_task_changes(&input).await.unwrap();
            assert!(changes.files.is_empty());
            let reports = fake.reports.all();
            assert_eq!(reports.len(), 1, "{refused}: {reports:?}");
            assert!(
                reports[0].contains(&format!("stage={stage}")),
                "{reports:?}"
            );
            assert!(!reports[0].contains("login"), "{reports:?}");
        }
    }

    #[tokio::test]
    async fn the_file_with_the_most_lines_is_the_first() {
        let fixture = Fixture::new();
        let small = fixture.commit("src/a.ts", "a\n");
        let big = fixture.commit("src/z.ts", "1\n2\n3\n");
        let ordered = |changes: &TaskChangesResolution| -> Vec<String> {
            changes.files.iter().map(|file| file.path.clone()).collect()
        };
        let run = fixture.linked(&[&big, &small]).await;
        assert!(run.range.is_some());
        assert_eq!(ordered(&run), ["src/z.ts", "src/a.ts"]);
        fixture.commit("src/other.ts", "x\n");
        let again = fixture.commit("src/z.ts", "1\n2\n");
        let apart = fixture.linked(&[&again, &big, &small]).await;
        assert!(apart.range.is_none());
        assert_eq!(ordered(&apart), ["src/z.ts", "src/a.ts"]);
    }

    #[tokio::test]
    async fn takes_only_whole_ids_and_the_branch_before_the_head() {
        let fixture = Fixture::new();
        fixture.run(&["checkout", "-q", "-b", "task-branch"]);
        let first = fixture.commit("src/first.ts", "1\n");
        let tip = fixture.commit("src/second.ts", "2\n");
        fixture.run(&["checkout", "-q", "main"]);
        // The branch went on after its head was written down.
        let went_on = fixture.resolve(|input| {
            input.branch_name = Some("task-branch".to_owned());
            input.head_sha = Some(first.clone());
        });
        assert_eq!(went_on.await.range, range(&fixture.root, &tip));
        let short_head = fixture.resolve(|input| input.head_sha = Some(tip[..12].to_owned()));
        assert_eq!(short_head.await.range, None);
        let short_fork = fixture.resolve(|input| {
            input.branch_name = Some("task-branch".to_owned());
            input.fork_point_sha = Some(first[..12].to_owned());
        });
        assert_eq!(short_fork.await.range, range(&fixture.root, &tip));
        // No linked commit is here, and the branch still has the work.
        let missing = fixture.resolve(|input| {
            input.branch_name = Some("task-branch".to_owned());
            input.linked_commit_shas = Some(missing(2));
        });
        let missing = missing.await;
        assert_eq!(
            (missing.range, missing.empty_reason),
            (range(&fixture.root, &tip), None)
        );
        // One that is named twice is one.
        let twice = fixture.linked(&[&first, &tip, &first]).await;
        assert_eq!(hashes(&twice), [&tip, &first]);
    }

    /// Git on another computer, with more commits than a list has.
    #[tokio::test]
    async fn lists_only_so_many_commits_and_reads_the_files_of_fewer() {
        let shas = missing(TASK_CHANGES_MAX_COMMITS + 1);
        let log: String = shas
            .iter()
            .map(|sha| {
                format!(
                    "{sha}\u{1f}ddddddd\u{1f}{}\u{1f}Dev\u{1f}2026-10-31T12:00:00Z\u{1f}x\n",
                    "c".repeat(40)
                )
            })
            .collect();
        for has_branch in [true, false] {
            let (log, tip) = (log.clone(), shas[0].clone());
            let host = ScriptedRemote::playing(move |line| {
                if line.contains("refs/heads/task-branch^") && has_branch {
                    Said::Prints(tip.clone())
                } else if line.contains("refs/heads/main^") {
                    Said::Prints("b".repeat(40))
                } else if line.starts_with("merge-base") && has_branch {
                    Said::Prints("c".repeat(40))
                } else if line.starts_with(if has_branch {
                    "log --first-parent"
                } else {
                    "log --no-walk"
                }) {
                    Said::Prints(log.clone())
                } else if line.contains("diff") {
                    Said::Prints(String::new())
                } else {
                    Said::Refuses
                }
            });
            let fake = fake_worktrees_at_host(&host);
            let input = TaskChangesResolveInput {
                repo_path: fake.host_folder("repo"),
                base_branch: "main".to_owned(),
                branch_name: has_branch.then(|| "task-branch".to_owned()),
                head_sha: None,
                fork_point_sha: None,
                linked_commit_shas: Some(if has_branch {
                    vec![]
                } else {
                    shas[..60].to_vec()
                }),
            };
            let changes = fake.worktrees.resolve_task_changes(&input).await.unwrap();
            if has_branch {
                assert_eq!((changes.commits.len(), changes.truncated), (300, true));
            } else {
                assert_eq!(changes.range, None);
                let asked = host.asked();
                let is_read = |sha: &String| {
                    asked
                        .iter()
                        .any(|line| line.contains("diff") && line.contains(sha))
                };
                assert_eq!(shas.iter().filter(|sha| is_read(sha)).count(), 50);
            }
        }
    }

    #[tokio::test]
    async fn the_start_is_the_later_of_the_fork_point_and_where_the_log_says() {
        let fixture = Fixture::new();
        let first = fixture.commit("src/first.ts", "1\n");
        let second = fixture.commit("src/second.ts", "2\n");
        fixture.run(&["branch", "task-branch"]);
        fixture.run(&["checkout", "-q", "task-branch"]);
        let third = fixture.commit("src/third.ts", "3\n");
        let tip = fixture.commit("src/fourth.ts", "4\n");
        fixture.run(&["checkout", "-q", "main"]);
        fixture.run(&["reset", "-q", "--hard", &fixture.root]);
        fixture.commit("src/rewritten.ts", "r\n");
        for (fork_point, start) in [(&first, &second), (&third, &third)] {
            let changes = fixture.resolve(|input| {
                input.branch_name = Some("task-branch".to_owned());
                input.fork_point_sha = Some(fork_point.clone());
            });
            assert_eq!(changes.await.range, range(start, &tip));
        }
    }

    #[tokio::test]
    async fn commits_that_come_from_nowhere_in_common_are_the_sum_of_their_files() {
        let fixture = Fixture::new();
        fixture.run(&["checkout", "-q", "--orphan", "apart"]);
        let apart = fixture.commit("src/apart.ts", "a\n");
        fixture.run(&["checkout", "-q", "main"]);
        fixture.run(&[
            "merge",
            "-q",
            "--allow-unrelated-histories",
            "-m",
            "merge",
            "apart",
        ]);
        let changes = fixture.linked(&[&fixture.root, &apart]).await;
        assert_eq!((&changes.range, changes.commits.len()), (&None, 2));
        assert_eq!(paths(&changes), ["src/apart.ts", "src/app.ts"]);
    }

    /// Git on another computer that knows the commit and the base, and will not list what is between.
    #[tokio::test]
    async fn a_run_git_will_not_list_is_the_sum_of_its_files() {
        let (sha, parent) = ("a".repeat(40), "c".repeat(40));
        let commit = format!(
            "{sha}\u{1f}aaaaaaa\u{1f}{parent}\u{1f}Dev\u{1f}2026-10-31T12:00:00Z\u{1f}Fix the login\n"
        );
        let only = sha.clone();
        let host = ScriptedRemote::playing(move |line| {
            if line.starts_with("log --no-walk") {
                Said::Prints(commit.clone())
            } else if line.starts_with("merge-base") || line.contains("refs/heads/main^") {
                Said::Prints(only.clone())
            } else if line.contains("diff") {
                Said::Prints(String::new())
            } else {
                Said::Refuses
            }
        });
        let fake = fake_worktrees_at_host(&host);
        let input = TaskChangesResolveInput {
            repo_path: fake.host_folder("repo"),
            base_branch: "main".to_owned(),
            branch_name: None,
            head_sha: None,
            fork_point_sha: None,
            linked_commit_shas: Some(vec![sha.clone()]),
        };
        let changes = fake.worktrees.resolve_task_changes(&input).await.unwrap();
        assert_eq!(
            (&changes.range, hashes(&changes)),
            (&None, vec![sha.as_str()])
        );
        let asked = host.asked();
        assert!(
            asked
                .iter()
                .any(|line| line.starts_with("log --first-parent")),
            "{asked:?}"
        );
        assert!(fake.reports.all().is_empty());
    }

    /// Its base was moved back, so git finds an older commit in common than the one it was cut at.
    #[tokio::test]
    async fn a_branch_without_work_of_its_own_has_nothing_though_its_base_was_rewritten() {
        let fixture = Fixture::new();
        let cut_at = fixture.commit("src/first.ts", "1\n");
        fixture.run(&["branch", "task-branch"]);
        fixture.run(&["reset", "-q", "--hard", &fixture.root]);
        fixture.commit("src/rewritten.ts", "r\n");
        let changes = fixture.resolve(|input| {
            input.branch_name = Some("task-branch".to_owned());
            input.fork_point_sha = Some(cut_at.clone());
        });
        let changes = changes.await;
        assert_eq!((changes.range, changes.commits.len()), (None, 0));
        assert_eq!(
            changes.empty_reason,
            Some(GitTaskChangesEmptyReason::NoCommits)
        );
    }

    #[tokio::test]
    async fn commits_without_a_base_are_the_sum_of_their_files() {
        let fixture = Fixture::new();
        let first = fixture.commit("src/first.ts", "1\n");
        let changes = fixture.resolve(|input| {
            input.base_branch = "no-such-base".to_owned();
            input.linked_commit_shas = Some(vec![first.clone()]);
        });
        let changes = changes.await;
        assert_eq!((&changes.range, hashes(&changes)), (&None, vec![&*first]));
        assert_eq!(paths(&changes), ["src/first.ts"]);
    }

    /// Git on another computer, which finds the commits and then will not put them in order.
    #[tokio::test]
    async fn commits_git_will_not_order_keep_the_order_they_came_in() {
        let shas = missing(2);
        let log: String = shas
            .iter()
            .map(|sha| {
                format!(
                    "{sha}\u{1f}ddddddd\u{1f}{}\u{1f}Dev\u{1f}2026-10-31T12:00:00Z\u{1f}x\n",
                    "c".repeat(40)
                )
            })
            .collect();
        for is_ordered in [false, true] {
            let (log, order) = (log.clone(), format!("{}\n{}\n", shas[1], shas[0]));
            let host = ScriptedRemote::playing(move |line| {
                if line.starts_with("log --no-walk") {
                    Said::Prints(log.clone())
                } else if line.starts_with("merge-base --octopus") {
                    Said::Prints("c".repeat(40))
                } else if line.starts_with("rev-list --topo-order") && is_ordered {
                    Said::Prints(order.clone())
                } else if line.contains("diff") {
                    Said::Prints(String::new())
                } else {
                    Said::Refuses
                }
            });
            let fake = fake_worktrees_at_host(&host);
            let input = TaskChangesResolveInput {
                repo_path: fake.host_folder("repo"),
                base_branch: "main".to_owned(),
                branch_name: None,
                head_sha: None,
                fork_point_sha: None,
                linked_commit_shas: Some(shas.clone()),
            };
            let changes = fake.worktrees.resolve_task_changes(&input).await.unwrap();
            let mut expected: Vec<&str> = shas.iter().map(String::as_str).collect();
            if is_ordered {
                expected.reverse();
            }
            assert_eq!(hashes(&changes), expected);
        }
    }

    /// Git on another computer, which names a start and then lists no commit after it.
    #[tokio::test]
    async fn a_range_without_a_commit_is_nothing() {
        let host = ScriptedRemote::playing(|line| {
            if line.contains("refs/heads/task-branch^") {
                Said::Prints("a".repeat(40))
            } else if line.contains("refs/heads/main^") {
                Said::Prints("b".repeat(40))
            } else if line.starts_with("merge-base") && !line.contains("--is-ancestor") {
                Said::Prints("c".repeat(40))
            } else if line.starts_with("log --first-parent") {
                Said::Prints(String::new())
            } else {
                Said::Refuses
            }
        });
        let fake = fake_worktrees_at_host(&host);
        let input = TaskChangesResolveInput {
            repo_path: fake.host_folder("repo"),
            base_branch: "main".to_owned(),
            branch_name: Some("task-branch".to_owned()),
            head_sha: None,
            fork_point_sha: None,
            linked_commit_shas: None,
        };
        let changes = fake.worktrees.resolve_task_changes(&input).await.unwrap();
        let asked = host.asked();
        assert!(
            asked
                .iter()
                .any(|line| line.starts_with("log --first-parent"))
        );
        assert_eq!((changes.range, changes.commits.len()), (None, 0));
        assert_eq!(
            changes.empty_reason,
            Some(GitTaskChangesEmptyReason::IndexingOff)
        );
    }
}
