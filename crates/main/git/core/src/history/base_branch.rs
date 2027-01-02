//! `base-branch.ts`: the base a new worktree is cut from.

use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_shared_domain::js;
use tokio_util::sync::CancellationToken;

use crate::error::GitError;
use crate::git::Git;
use crate::history::base_ref::{BaseRef, KnownTips, revisions_of_base};
use crate::history::ref_reader::RefReader;
use crate::process::fetch_throttle::{FetchFailureReason, FetchIfStaleOutcome, FetchOptions};

const MAX_LISTED_BRANCHES: usize = 10;

/// `WorktreeBaseResolution`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeBaseResolution {
    /// The repository has none to cut from.
    NoCommits,
    /// The base is there.
    Resolved {
        /// Its name.
        base_branch: String,
        /// What to cut from.
        start_point: String,
    },
    /// No base is there.
    Unresolvable(UnresolvableBase),
}

/// The `unresolvable` case of `WorktreeBaseResolution`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvableBase {
    /// The names it tried.
    pub attempted: Vec<String>,
    /// The task names its base itself.
    pub explicit: bool,
    /// Branches the repository has, ten at most.
    pub available_branches: Vec<String>,
}

/// `ORIGIN_UNREACHABLE.has(reason)`
const fn is_origin_unreachable(reason: FetchFailureReason) -> bool {
    use FetchFailureReason::{Abort, Auth, Network, NoRemote, Timeout};
    matches!(reason, NoRemote | Network | Timeout | Auth | Abort)
}

/// `dedupe(values)`
fn dedupe(values: &[&str]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for value in values.iter().map(|value| js::trim(value)) {
        if !value.is_empty() && !kept.iter().any(|known| known == value) {
            kept.push(value.to_owned());
        }
    }
    kept
}

impl Git {
    /// `refResolvesLocally(projectPath, ref)`
    pub async fn ref_resolves_locally(&self, project_path: &str, reference: &str) -> bool {
        self.peel_to_commit(project_path, reference).await.is_some()
    }

    async fn list_branches(&self, project_path: &str) -> Vec<String> {
        let args = ["branch", "--format=%(refname:short)"];
        let output = self.exec_git(project_path, &args).await.unwrap_or_default();
        output
            .split('\n')
            .map(js::trim)
            .filter(|line| !line.is_empty())
            .take(MAX_LISTED_BRANCHES)
            .map(str::to_owned)
            .collect()
    }

    /// [`RefReader::resolve_worktree_base`], for a caller that asks nothing else.
    pub async fn resolve_worktree_base(
        &self,
        project_path: &str,
        task_base_branch: Option<&str>,
        default_base_branch: &str,
        signal: Option<&CancellationToken>,
    ) -> Result<WorktreeBaseResolution, GitError> {
        let refs = self.ref_reader(project_path);
        refs.resolve_worktree_base(task_base_branch, default_base_branch, signal)
            .await
    }
}

impl RefReader<'_> {
    async fn local_start_point(&self, base: &str) -> Option<String> {
        let base_ref = self.classify_base_ref(base).await;
        if let BaseRef::Branch {
            local_sha,
            remote_sha,
        } = base_ref
        {
            let known = KnownTips {
                local_sha: Some(local_sha),
                remote_sha: Some(remote_sha),
            };
            return self.preferred_branch_start_point(base, known).await;
        }
        base_ref.fixed_start_point().map(str::to_owned)
    }

    /// `resolveWorktreeBase(projectPath, taskBaseBranch, defaultBaseBranch, { signal })`. A base the task names
    /// is the only one tried. Otherwise it is the project's, then `main`, then `master`.
    pub async fn resolve_worktree_base(
        &self,
        task_base_branch: Option<&str>,
        default_base_branch: &str,
        signal: Option<&CancellationToken>,
    ) -> Result<WorktreeBaseResolution, GitError> {
        let (git, project_path) = (self.git(), self.repository());
        let task_base = task_base_branch
            .map(js::trim)
            .filter(|base| !base.is_empty());
        let explicit = task_base.is_some();
        let candidates = match task_base {
            Some(base) => vec![base.to_owned()],
            None => dedupe(&[default_base_branch, "main", "master"]),
        };
        let mut first = vec!["HEAD".to_owned()];
        first.extend(
            candidates
                .iter()
                .take(1)
                .flat_map(|base| revisions_of_base(base)),
        );
        self.read_ahead(first).await;
        // Without the commit's object the original still sees a commit, so git is asked its way before it is given up.
        if self.id_of("HEAD").await.is_none() && !git.has_commits(project_path).await? {
            return Ok(WorktreeBaseResolution::NoCommits);
        }
        let resolved = |candidate: &str, start_point: String| {
            Ok(WorktreeBaseResolution::Resolved {
                base_branch: candidate.to_owned(),
                start_point,
            })
        };
        for candidate in &candidates {
            if let Some(start_point) = self.local_start_point(candidate).await {
                return resolved(candidate, start_point);
            }
        }
        git.git_at(project_path).await?;
        for candidate in &candidates {
            if signal.is_some_and(CancellationToken::is_cancelled) {
                return Err(AbortError.into());
            }
            let options = FetchOptions {
                signal: signal.cloned(),
                non_interactive: false,
            };
            let fetched = git.fetch_if_stale(project_path, candidate, options).await;
            self.forget();
            if fetched.start_point == format!("origin/{candidate}")
                && self.peel(&fetched.start_point).await.is_some()
            {
                return resolved(candidate, fetched.start_point);
            }
            let is_origin_reachable = !matches!(
                fetched.outcome,
                FetchIfStaleOutcome::Failed { reason, .. } if is_origin_unreachable(reason)
            );
            if explicit && is_origin_reachable {
                let has_tag = git
                    .fetch_tag_from_origin(project_path, candidate, signal)
                    .await;
                // Whoever goes on with this reader has to see the tag.
                self.forget();
                if has_tag {
                    return resolved(candidate, format!("refs/tags/{candidate}"));
                }
            }
            if let Some(start_point) = self.local_start_point(candidate).await {
                return resolved(candidate, start_point);
            }
        }
        Ok(WorktreeBaseResolution::Unresolvable(UnresolvableBase {
            attempted: candidates,
            explicit,
            available_branches: git.list_branches(project_path).await,
        }))
    }
}

fn format_branch_list(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("'{name}'")).collect();
    match quoted.as_slice() {
        [] => ", or undefined".to_owned(),
        [only] => only.clone(),
        [first, second] => format!("{first} or {second}"),
        [before @ .., last] => format!("{}, or {last}", before.join(", ")),
    }
}

/// `describeUnresolvableBase(failure)`
#[must_use]
pub fn describe_unresolvable_base(failure: &UnresolvableBase) -> String {
    let branches = if failure.available_branches.is_empty() {
        String::new()
    } else {
        format!(
            " Branches found: {}.",
            failure.available_branches.join(", ")
        )
    };
    if failure.explicit {
        let base = failure
            .attempted
            .first()
            .map_or("undefined", String::as_str);
        return format!(
            "Cannot create worktree: this task's base '{base}' is not a branch, tag or commit, locally or on \
             origin. Pick a different base for the task, or create the branch.{branches}"
        );
    }
    format!(
        "Cannot create worktree: this repository has no branch named {}. Set Default Base Branch in Settings > \
         Git to a branch this repository has.{branches}",
        format_branch_list(&failure.attempted)
    )
}

/// The cases of `tests/unit/base-branch-tag-fetch.test.ts`, and those of `worktree-base-branch.test.ts` that
/// need no worktree manager.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Asked, Repository, fake_git, real_git};
    use kangentic_port_fixtures::load;
    use serde_json::Value;

    #[test]
    fn says_what_was_tried() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "unresolvable-base") {
            let failure: Value = case.argument(0);
            let names = |key: &str| serde_json::from_value(failure[key].clone()).unwrap();
            case.assert_returns(&describe_unresolvable_base(&UnresolvableBase {
                attempted: names("attempted"),
                explicit: failure["explicit"].as_bool().unwrap(),
                available_branches: names("availableBranches"),
            }));
        }
    }

    fn cut(base_branch: &str, start_point: &str) -> WorktreeBaseResolution {
        WorktreeBaseResolution::Resolved {
            base_branch: base_branch.to_owned(),
            start_point: start_point.to_owned(),
        }
    }

    fn unresolvable(
        attempted: &[&str],
        explicit: bool,
        branches: &[&str],
    ) -> WorktreeBaseResolution {
        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        WorktreeBaseResolution::Unresolvable(UnresolvableBase {
            attempted: owned(attempted),
            explicit,
            available_branches: owned(branches),
        })
    }

    async fn resolve(
        repository: &Repository,
        task: Option<&str>,
        default: &str,
    ) -> WorktreeBaseResolution {
        real_git()
            .resolve_worktree_base(&repository.path(), task, default, None)
            .await
            .unwrap()
    }

    // runs-here: it starts only git, in a repository of its own that has no origin.
    #[tokio::test]
    async fn tries_only_the_tasks_own_base_or_else_the_usual_names() {
        let repository = Repository::new();
        assert_eq!(
            resolve(&repository, None, "main").await,
            WorktreeBaseResolution::NoCommits
        );
        let first = repository.commit_file("init");
        repository.git(&["branch", "-m", "master"]);
        repository.git(&["tag", "v1"]);
        assert_eq!(
            resolve(&repository, Some("main"), "main").await,
            unresolvable(&["main"], true, &["master"])
        );
        for no_base in [None, Some(" ")] {
            assert_eq!(
                resolve(&repository, no_base, "main").await,
                cut("master", "refs/heads/master")
            );
        }
        assert_eq!(
            resolve(&repository, Some(" v1 "), "main").await,
            cut("v1", "refs/tags/v1")
        );
        assert_eq!(
            resolve(&repository, Some(&first[..7]), "main").await,
            cut(&first[..7], &first)
        );

        repository.git(&["branch", "-m", "trunk"]);
        for index in 0..12 {
            let tip = format!("{first}\n");
            repository.write(
                &format!(".git/refs/heads/branch-{index:02}"),
                tip.as_bytes(),
            );
        }
        let WorktreeBaseResolution::Unresolvable(failure) =
            resolve(&repository, None, "master").await
        else {
            panic!("no such branch");
        };
        assert_eq!(failure.attempted, ["master", "main"]);
        assert!(!failure.explicit);
        assert_eq!(failure.available_branches.len(), 10);
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn fetches_a_base_that_only_origin_has() {
        let origin = Repository::new();
        origin.commit_file("init");
        origin.git(&["branch", "-m", "trunk"]);
        let clone = origin.clone_here();
        origin.git(&["checkout", "-q", "-b", "master"]);
        origin.commit_file("on master");
        origin.git(&["tag", "v2.4.0"]);
        assert_eq!(
            resolve(&clone, None, "main").await,
            cut("master", "origin/master")
        );
        assert_eq!(
            resolve(&clone, Some("v2.4.0"), "main").await,
            cut("v2.4.0", "refs/tags/v2.4.0")
        );

        // A fetch that works and brings no such branch here is not believed.
        origin.git(&["branch", "feature"]);
        let narrow = "+refs/heads/trunk:refs/remotes/origin/trunk";
        clone.git(&["config", "remote.origin.fetch", narrow]);
        assert_eq!(
            resolve(&clone, Some("feature"), "main").await,
            unresolvable(&["feature"], true, &["trunk"])
        );
        // One that brings it as a branch of its own is.
        let mirrored = "+refs/heads/feature:refs/heads/feature";
        clone.git(&["config", "remote.origin.fetch", mirrored]);
        assert_eq!(
            resolve(&clone, Some("feature"), "main").await,
            cut("feature", "refs/heads/feature")
        );
    }

    // runs-here: it starts only git, in a repository of its own that has no origin.
    #[tokio::test]
    async fn a_head_whose_commit_is_lost_is_still_a_commit() {
        let repository = Repository::new();
        repository.commit_file("init");
        let lost = format!("{}\n", "1".repeat(40));
        repository.write(".git/refs/heads/broken", lost.as_bytes());
        repository.write(".git/HEAD", b"ref: refs/heads/broken\n");
        assert_eq!(
            resolve(&repository, None, "main").await,
            cut("main", "refs/heads/main")
        );
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn takes_no_tag_of_origin_for_a_base_the_task_did_not_name() {
        let origin = Repository::new();
        origin.commit_file("init");
        origin.git(&["branch", "-m", "trunk"]);
        let clone = origin.clone_here();
        origin.commit_file("tagged");
        origin.git(&["tag", "main"]);
        assert_eq!(
            resolve(&clone, None, "main").await,
            unresolvable(&["main", "master"], false, &["trunk"])
        );
        assert_eq!(
            resolve(&clone, Some("main"), "main").await,
            cut("main", "refs/tags/main")
        );
    }

    #[tokio::test]
    async fn asks_for_a_tag_only_when_origin_answered() {
        for (said, fetches) in [
            ("fatal: unable to access 'x': Could not resolve host: x", 1),
            ("fatal: couldn't find remote ref v1", 2),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().to_str().unwrap().to_owned();
            let fake = fake_git();
            let git = fake.git.clone();
            let resolving = tokio::spawn(async move {
                git.resolve_worktree_base(&path, Some("v1"), "main", None)
                    .await
            });
            let mut played = 0;
            let playing = async {
                while !resolving.is_finished() {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                    if fake.processes.started().len() == played {
                        continue;
                    }
                    played += 1;
                    let git = fake.processes.last();
                    if let Some(Asked::Write(names)) = git.asked().first() {
                        // It has a commit, and no ref is known.
                        for name in names.lines() {
                            git.prints(&if name == "HEAD" {
                                format!("{} commit 200\n", "a".repeat(40))
                            } else {
                                format!("{name} missing\n")
                            });
                        }
                        git.exits(0);
                    } else {
                        git.complains(said);
                        git.exits(128);
                    }
                }
            };
            tokio::time::timeout(std::time::Duration::from_secs(20), playing)
                .await
                .unwrap();
            assert_eq!(
                resolving.await.unwrap().unwrap(),
                unresolvable(&["v1"], true, &[])
            );
            let lines = [
                "git fetch --no-auto-gc origin v1",
                "git fetch --no-auto-gc --no-tags origin refs/tags/v1:refs/tags/v1",
            ];
            let mut asked = fake.processes.lines();
            asked.retain(|line| line.starts_with("git fetch"));
            assert_eq!(asked, lines[..fetches]);
        }
    }

    // runs-here: it starts only git, in a repository of its own that has no origin.
    #[tokio::test]
    async fn stops_when_it_is_called_off() {
        let repository = Repository::new();
        repository.commit_file("init");
        let signal = CancellationToken::new();
        signal.cancel();
        let git = real_git();
        let stopped = git
            .resolve_worktree_base(&repository.path(), Some("nowhere"), "main", Some(&signal))
            .await;
        // An `AbortError`, which its callers and the reports tell from a failure.
        let stopped = stopped.unwrap_err();
        assert!(matches!(stopped, GitError::Aborted(AbortError)));
        assert_eq!(stopped.to_string(), "This operation was aborted");
    }

    #[test]
    fn knows_when_origin_could_not_be_asked() {
        for reason in FetchFailureReason::ALL {
            let is_answer = matches!(
                reason,
                FetchFailureReason::BranchMissing | FetchFailureReason::Other
            );
            assert_eq!(is_origin_unreachable(*reason), !is_answer, "{reason}");
        }
    }
}
