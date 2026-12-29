//! `pr-linking.ts`: finds the pull request of a task, and keeps what the task says of it up to date.
//!
//! [`PrLinks::link_pr`] is the way in for the app, and [`PrLinks::link_pr_for_task`] for a caller that has
//! settings of its own. Both hold the task's lock while they work, so a caller must not hold it.

mod entry;
mod head;
mod ladder;
mod repolls;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::future::BoxFuture;
use indexmap::IndexSet;
use kangentic_agent_common::clock::Clock;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics};
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::outside::{
    Announcements, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_git_core::Git;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::expose_hyperlink_targets;
use kangentic_shared_types::{
    Number, OrUnknown, PRHead, PRLinkStatus, PRMergeReadiness, PRState, Task, TaskUpdateInput,
};
use rusqlite::Connection;

pub use entry::{
    LinkPrOptions, pr_repoll_in_flight_from_git_config, pr_resolve_options_from_git_config,
};

use crate::readiness_note::pr_readiness_note;
use crate::registry::PullRequestRegistry;
use crate::report::{PrReporter, caught};
use crate::shared::connector::{PrResolveOptions, ResolvedPr};
use crate::shared::errors::PrError;
use crate::shared::remotes::Remotes;
use ladder::Ladder;
use repolls::Repolls;

/// The reasons for which the user was told that linking is degraded, so that each shows once.
const MAX_RESOLVER_HINTS: usize = 32;
/// A trigger inside this time of the last look at a task does not look again.
const RESOLVE_TTL_MS: i64 = 60_000;

/// `withTaskLock`: work on one task runs one after the other.
pub trait TaskLocks: Send + Sync {
    /// Waits for the task, and holds it until the answer is dropped.
    fn lock<'call>(&'call self, task_id: &'call str) -> BoxFuture<'call, TaskLock>;
}

/// A held lock.
pub type TaskLock = Box<dyn Send + Sync>;

/// `boardConfigManager.getDefaultBaseBranchForPath(projectPath)`
pub type BoardDefaultBaseBranch = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The project a call is about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectContext {
    /// Its id. `None` when no project is open.
    pub project_id: Option<String>,
    /// Its folder. `None` when nobody knows the project.
    pub project_path: Option<String>,
}

/// `resolveProjectContext(context, projectId)`: this project, or the open one with none given.
pub type ResolveProjectContext =
    Arc<dyn Fn(Option<&str>) -> Result<ProjectContext, ArtifactError> + Send + Sync>;

/// Told of a task whose link changed.
pub type OnLinked = Arc<dyn Fn(&Task) + Send + Sync>;

/// What linking needs of the rest of the app.
pub struct PrLinksParts {
    /// The platforms.
    pub registry: Arc<PullRequestRegistry>,
    /// The remotes of a repository.
    pub remotes: Arc<dyn Remotes>,
    /// Reads the checkouts.
    pub git: Git,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The boards.
    pub databases: Arc<dyn ProjectDatabases>,
    /// The projects, and which one is open.
    pub projects: Arc<dyn Projects>,
    /// The project a call is about.
    pub project_context: ResolveProjectContext,
    /// The settings.
    pub settings: Arc<dyn Settings>,
    /// The base branch in a project's board file.
    pub board_default_base_branch: BoardDefaultBaseBranch,
    /// The running sessions.
    pub sessions: Arc<dyn Sessions>,
    /// The windows and phones that show a board.
    pub announcements: Arc<dyn Announcements>,
    /// One piece of work on a task at a time.
    pub locks: Arc<dyn TaskLocks>,
    /// Counts that the feature is used.
    pub usage: Arc<UsageAnalytics>,
    /// Where a defect goes.
    pub reports: Arc<PrReporter>,
}

/// `PRLinkDeps`: how a task is looked at.
#[derive(Clone)]
pub struct PrLinkRequest {
    /// The project whose board holds the task.
    pub project_id: String,
    /// Its folder.
    pub project_path: Option<String>,
    /// The branch its work starts from, where the task does not say.
    pub default_base_branch: Option<String>,
    /// Who asks, and how to read the answer.
    pub resolve_options: PrResolveOptions,
    /// Told when the link changed.
    pub on_linked: OnLinked,
    /// What the terminal printed, to search when no platform can be asked.
    pub scrollback: Option<String>,
    /// Looks even at a pull request that is over, and at one looked at a moment ago.
    pub force: bool,
    /// Looks even at one looked at a moment ago.
    pub bypass_throttle: bool,
    /// Keeps the link when no pull request is found.
    pub preserve_link_on_not_found: bool,
    /// Looks again while its checks run.
    pub repoll_in_flight_verdict: bool,
    /// Told in place of `on_linked` when a later look of its own changed the link.
    pub on_repoll_linked: Option<OnLinked>,
}

impl PrLinkRequest {
    /// A request with every option off.
    #[must_use]
    pub fn new(project_id: &str, project_path: Option<&str>, on_linked: OnLinked) -> Self {
        Self {
            project_id: project_id.to_owned(),
            project_path: project_path.map(str::to_owned),
            default_base_branch: None,
            resolve_options: PrResolveOptions::default(),
            on_linked,
            scrollback: None,
            force: false,
            bypass_throttle: false,
            preserve_link_on_not_found: false,
            repoll_in_flight_verdict: false,
            on_repoll_linked: None,
        }
    }
}

/// `PRLinkResult`
#[derive(Debug, Clone, PartialEq)]
pub struct PrLinkResult {
    /// What came of it.
    pub status: PRLinkStatus,
    /// The task as it is now.
    pub task: Option<Task>,
    /// Why no platform could be asked.
    pub message: Option<String>,
}

impl PrLinkResult {
    const fn of(status: PRLinkStatus, task: Option<Task>) -> Self {
        Self {
            status,
            task,
            message: None,
        }
    }
}

/// Links tasks and pull requests. One for the whole app, because it remembers when it looked. A clone is the
/// same one.
#[derive(Clone)]
pub struct PrLinks {
    inner: Arc<Inner>,
}

struct Inner {
    parts: PrLinksParts,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    hints_shown: IndexSet<String>,
    /// When a task was last looked at, for the throttle.
    last_resolve_at: HashMap<String, i64>,
    /// The same for the queue of the refresh, which forgets it with its project.
    last_checked_at: HashMap<String, i64>,
    repolls: Repolls,
}

/// The pull request a look ended with.
struct LinkedPr {
    url: String,
    number: Number,
    state: Option<OrUnknown<PRState>>,
    merge_readiness: Option<PRMergeReadiness>,
    head: Option<PRHead>,
}

impl From<ResolvedPr> for LinkedPr {
    fn from(found: ResolvedPr) -> Self {
        Self {
            url: found.url,
            number: found.number,
            state: Some(found.state.into()),
            merge_readiness: found.merge_readiness,
            head: found.head,
        }
    }
}

/// Why a look did not end.
enum LookFailure {
    Lookup(PrError),
    Board(ArtifactError),
}

impl From<PrError> for LookFailure {
    fn from(error: PrError) -> Self {
        Self::Lookup(error)
    }
}

impl From<ArtifactError> for LookFailure {
    fn from(error: ArtifactError) -> Self {
        Self::Board(error)
    }
}

/// What a look found out.
#[derive(Default)]
struct Look {
    next: Option<LinkedPr>,
    /// No platform could answer, and why.
    degraded: Option<(PRLinkStatus, String)>,
    /// Something went wrong that says nothing about the pull request.
    failed: bool,
}

/// A text that is there and not empty, which is what counts in the original's conditions.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// The start of a task's id, for the log.
pub(crate) fn short(task_id: &str) -> &str {
    js::first_units(task_id, 8)
}

impl PrLinks {
    /// Links that remember nothing yet.
    #[must_use]
    pub fn new(parts: PrLinksParts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                state: Mutex::default(),
            }),
        }
    }

    pub(crate) fn parts(&self) -> &PrLinksParts {
        &self.inner.parts
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing here panics halfway a change.
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `lastPRCheckAt(taskId)`
    #[must_use]
    pub fn last_pr_check_at(&self, task_id: &str) -> Option<i64> {
        self.state().last_checked_at.get(task_id).copied()
    }

    /// `prunePRCheckStamps(keep)`
    pub fn prune_pr_check_stamps(&self, keep: &HashSet<&str>) {
        self.state()
            .last_checked_at
            .retain(|task_id, _| keep.contains(task_id.as_str()));
    }

    /// `clearPRCheckStamps()`
    pub fn clear_pr_check_stamps(&self) {
        self.state().last_checked_at.clear();
    }

    /// The id and the folder of this project, or of the open one, when both are there.
    pub(crate) fn project_of(
        &self,
        project_id: Option<&str>,
    ) -> Result<Option<(String, String)>, ArtifactError> {
        let ProjectContext {
            project_id,
            project_path,
        } = (self.parts().project_context)(project_id)?;
        let is_there = |text: &String| !text.is_empty();
        Ok(project_id
            .filter(is_there)
            .zip(project_path.filter(is_there)))
    }

    /// Does `work` on the board of a project that is there.
    pub(crate) fn on_board<T, Failure: Into<ArtifactError>>(
        &self,
        project_id: &str,
        work: impl Fn(&Connection) -> Result<T, Failure>,
    ) -> Result<T, ArtifactError> {
        let done = self.parts().databases.in_existing(project_id, work)?;
        // What a call on the database of a project that was closed throws.
        done.ok_or_else(|| Caught::named("TypeError", "The database connection is not open").into())
    }

    fn update(&self, project_id: &str, patch: &TaskUpdateInput) -> Result<Task, ArtifactError> {
        self.on_board(project_id, |connection| {
            TaskRepository::new(connection, &SystemStamps).update(patch.clone())
        })
    }

    /// `linkPRForTask`: looks up the pull request of a task, and writes down what changed.
    ///
    /// A look that no platform could answer never takes a link away.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    pub async fn link_pr_for_task(
        &self,
        task_id: &str,
        request: &PrLinkRequest,
    ) -> Result<PrLinkResult, ArtifactError> {
        let _held = self.parts().locks.lock(task_id).await;
        let read = |connection: &Connection| {
            TaskRepository::new(connection, &SystemStamps).get_by_id(task_id)
        };
        let Some(task) = self.on_board(&request.project_id, read)? else {
            self.cancel_verdict_repolls_for_task(task_id);
            return Ok(PrLinkResult::of(PRLinkStatus::NoAnchor, None));
        };
        if !request.force && self.is_not_due(&task, request) {
            return Ok(PrLinkResult::of(PRLinkStatus::Unchanged, Some(task)));
        }
        self.stamp(task_id);

        let checkout = filled(task.worktree_path.as_deref());
        let cwd = filled(
            task.worktree_path
                .as_deref()
                .or(request.project_path.as_deref()),
        );
        let (worktree_branch, fresh_sha) = match checkout {
            Some(checkout) => {
                let head = self.parts().git.read_worktree_head(checkout).await;
                (head.branch, head.sha)
            }
            None => (None, None),
        };
        let branch = worktree_branch.or_else(|| task.branch_name.clone());
        let effective_sha = fresh_sha.clone().or_else(|| task.head_sha.clone());
        let changed_sha = fresh_sha.filter(|sha| task.head_sha.as_ref() != Some(sha));

        let has_anchor = task.pr_number.is_some()
            || [&branch, &effective_sha, &task.pushed_branch]
                .into_iter()
                .any(|anchor| filled(anchor.as_deref()).is_some());
        let Some(cwd) = cwd.filter(|_| has_anchor) else {
            let task = match changed_sha {
                Some(sha) => {
                    let patch = TaskUpdateInput {
                        head_sha: Some(Some(sha)),
                        ..TaskUpdateInput::no_change(&task.id)
                    };
                    self.update(&request.project_id, &patch)?
                }
                None => task,
            };
            return Ok(PrLinkResult::of(PRLinkStatus::NoAnchor, Some(task)));
        };

        let remote_urls = self.parts().remotes.read_remote_urls(cwd).await;
        // A pull request in another repository is only ever read at its own address.
        let pinned_url = filled(task.pr_url.as_deref()).filter(|url| {
            let registry = &self.parts().registry;
            registry.is_foreign_pull_request(url, remote_urls.as_deref())
        });
        let mut discovered = None;
        let found = match pinned_url {
            Some(url) => {
                let registry = &self.parts().registry;
                let found = registry
                    .resolve_pr_by_url(url, cwd, request.resolve_options)
                    .await;
                found.map_err(LookFailure::from)
            }
            None => {
                let known_base = filled(task.base_branch.as_deref())
                    .or_else(|| filled(task.resolved_base_branch.as_deref()))
                    .or_else(|| filled(request.default_base_branch.as_deref()));
                let ladder = Ladder {
                    links: self,
                    request,
                    task: &task,
                    cwd,
                    branch: branch.as_deref(),
                    effective_sha: filled(effective_sha.as_deref()),
                    known_base,
                    remote_urls: remote_urls.as_deref(),
                };
                ladder.climb(&mut discovered).await
            }
        };
        let look = self.judge(found, &task, request, pinned_url.is_some());
        self.write_down(
            task.clone(),
            request,
            look,
            changed_sha,
            discovered,
            pinned_url.is_some(),
        )
        .await
    }

    /// Whether a trigger that nobody forced has nothing to do here now.
    fn is_not_due(&self, task: &Task, request: &PrLinkRequest) -> bool {
        let is_over =
            |state: &OrUnknown<PRState>| *state == PRState::Merged || *state == PRState::Closed;
        if task.pr_state.as_ref().is_some_and(is_over) {
            return true;
        }
        let last = self.state().last_resolve_at.get(&task.id).copied();
        let now = self.parts().clock.now_ms();
        let Some(last) =
            last.filter(|last| !request.bypass_throttle && now - last < RESOLVE_TTL_MS)
        else {
            return false;
        };
        if repolls::wants_in_flight(task, request) {
            self.schedule_in_flight(task, request);
        }
        self.state()
            .last_checked_at
            .entry(task.id.clone())
            .or_insert(last);
        true
    }

    fn stamp(&self, task_id: &str) {
        let now = self.parts().clock.now_ms();
        let mut state = self.state();
        state
            .last_resolve_at
            .retain(|_, stamped| now - *stamped < RESOLVE_TTL_MS);
        state.last_resolve_at.insert(task_id.to_owned(), now);
        state.last_checked_at.insert(task_id.to_owned(), now);
    }

    /// What a lookup means for the link.
    fn judge(
        &self,
        found: Result<Option<ResolvedPr>, LookFailure>,
        task: &Task,
        request: &PrLinkRequest,
        is_pinned: bool,
    ) -> Look {
        let error = match found {
            Ok(found) => {
                return Look {
                    next: found.map(LinkedPr::from),
                    ..Look::default()
                };
            }
            Err(LookFailure::Lookup(error)) if error.is_transient() || error.is_unavailable() => {
                error
            }
            Err(failure) => {
                let error = match failure {
                    LookFailure::Lookup(error) => caught(&error),
                    LookFailure::Board(error) => error.caught(),
                };
                tracing::error!(
                    "[pr-linking] resolve failed for task {}: {error}",
                    short(&task.id)
                );
                self.parts().reports.report_at("resolve", &error);
                return Look {
                    failed: true,
                    ..Look::default()
                };
            }
        };
        let scrollback = request.scrollback.as_deref().filter(|_| !is_pinned);
        let scraped = scrollback.and_then(|scrollback| {
            self.parts()
                .registry
                .detect_pr(&expose_hyperlink_targets(scrollback))
        });
        let next = scraped.map(|scraped| LinkedPr {
            state: task
                .pr_state
                .clone()
                .filter(|_| task.pr_url.as_ref() == Some(&scraped.url)),
            url: scraped.url,
            number: scraped.number,
            merge_readiness: None,
            head: None,
        });
        let message = error.to_string();
        let status = if error.is_transient() {
            PRLinkStatus::TransientError
        } else {
            self.show_hint(&message);
            PRLinkStatus::ResolverUnavailable
        };
        Look {
            next,
            degraded: Some((status, message)),
            failed: false,
        }
    }

    /// Says once for each reason that no platform can be asked.
    fn show_hint(&self, message: &str) {
        {
            let mut state = self.state();
            if state.hints_shown.contains(message) {
                return;
            }
            if state.hints_shown.len() >= MAX_RESOLVER_HINTS {
                state.hints_shown.shift_remove_index(0);
            }
            state.hints_shown.insert(message.to_owned());
        }
        tracing::warn!(
            "[pr-linking] {message}\nPR auto-linking is degraded to terminal scraping until a PR resolver is \
             available."
        );
    }

    /// Writes what changed, tells who has to know, and decides whether to look again soon.
    async fn write_down(
        &self,
        task: Task,
        request: &PrLinkRequest,
        look: Look,
        changed_sha: Option<String>,
        discovered: Option<String>,
        is_pinned: bool,
    ) -> Result<PrLinkResult, ArtifactError> {
        let next = look.next.as_ref();
        let is_same = next.is_some_and(|next| {
            task.pr_url.as_ref() == Some(&next.url) && task.pr_number == Some(next.number)
        });
        // Right after a push the platform has no verdict yet. The old one stays while it is asked again.
        let holds = next.is_some_and(|next| {
            let is_live =
                |state: &OrUnknown<PRState>| *state == PRState::Open || *state == PRState::Draft;
            let is_determined =
                |verdict: &OrUnknown<PRMergeReadiness>| *verdict != PRMergeReadiness::Unknown;
            next.merge_readiness == Some(PRMergeReadiness::Unknown)
                && is_same
                && next.state.as_ref().is_some_and(is_live)
                && task.pr_merge_readiness.as_ref().is_some_and(is_determined)
                && self.state().repolls.may_hold(&task.id)
        });
        let next_readiness = match next.map(|next| next.merge_readiness) {
            Some(Some(verdict)) if !holds => Some(verdict.into()),
            Some(_) if !is_same => None,
            _ => task.pr_merge_readiness.clone(),
        };

        let mut patch = TaskUpdateInput::no_change(&task.id);
        let changed = next.filter(|next| {
            !is_same || task.pr_state != next.state || task.pr_merge_readiness != next_readiness
        });
        if let Some(next) = changed {
            patch.pr_url = Some(Some(next.url.clone()));
            patch.pr_number = Some(Some(next.number));
            patch.pr_state = Some(next.state.clone());
            patch.pr_merge_readiness = Some(next_readiness.clone());
        }
        let had_link = task.pr_number.is_some()
            || task.pr_url.is_some()
            || task.pr_state.is_some()
            || task.pr_merge_readiness.is_some();
        let is_cleared = next.is_none()
            && look.degraded.is_none()
            && !look.failed
            && had_link
            && !request.preserve_link_on_not_found
            && !is_pinned;
        if is_cleared {
            patch.pr_url = Some(None);
            patch.pr_number = Some(None);
            patch.pr_state = Some(None);
            patch.pr_merge_readiness = Some(None);
        }
        let pushed_branch = discovered.filter(|branch| task.pushed_branch.as_ref() != Some(branch));
        let mut writes =
            changed.is_some() || is_cleared || changed_sha.is_some() || pushed_branch.is_some();
        patch.head_sha = changed_sha.map(Some);
        patch.pushed_branch = pushed_branch.map(Some);
        writes |= self
            .patch_head(&mut patch, &task, next, is_same, is_cleared)
            .await;

        let title = task.title.clone();
        let updated = if writes {
            self.update(&request.project_id, &patch)?
        } else {
            task
        };
        if holds {
            self.schedule_pending(&updated.id, request);
        } else {
            self.settle_pending(&updated.id);
            if repolls::wants_in_flight(&updated, request) {
                self.schedule_in_flight(&updated, request);
            } else {
                self.settle_in_flight(&updated.id);
            }
        }
        if let Some(next) = changed {
            let state = next.state.as_ref();
            tracing::info!(
                "[pr-linking] Linked PR #{} ({}{}) to \"{title}\": {}",
                next.number,
                state.map_or("unknown", OrUnknown::as_str),
                pr_readiness_note(state, next_readiness.as_ref()),
                next.url
            );
            self.parts()
                .usage
                .track_feature_used(AnalyticsFeature::PullRequest);
            (request.on_linked)(&updated);
        } else if is_cleared {
            tracing::info!(
                "[pr-linking] Cleared stale PR link from \"{title}\" (no PR resolves for its branch)"
            );
            (request.on_linked)(&updated);
        }
        let (status, message) = match (next, look.degraded) {
            (Some(_), _) if changed.is_some() => (PRLinkStatus::Linked, None),
            (Some(_), _) => (PRLinkStatus::Unchanged, None),
            (None, Some((status, message))) => (status, Some(message)),
            (None, None) => (PRLinkStatus::NotFound, None),
        };
        Ok(PrLinkResult {
            status,
            task: Some(updated),
            message,
        })
    }
}
