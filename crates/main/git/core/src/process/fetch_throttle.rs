//! `fetch-throttle.ts`: a fetch at most every 30 seconds, and why one failed.

use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_shared_domain::js;
use tokio_util::sync::CancellationToken;

use crate::git::Git;
use crate::process::git_spawn::{GitSpawnOptions, is_git_timeout_error};
use kangentic_shared_types::text_enum;

const FETCH_THROTTLE_MS: i64 = 30 * 1000;
pub(crate) const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const ALL_REMOTES_SENTINEL: &str = "*all-remotes*";
const PROBE_FETCH_TIMEOUT: Duration = Duration::from_secs(5);

text_enum! {
    /// `FetchFailureReason`
    pub enum FetchFailureReason {
        Timeout = "timeout",
        Auth = "auth",
        Network = "network",
        Other = "other",
        Abort = "abort",
        NoRemote = "no-remote",
        BranchMissing = "branch-missing",
    }
}

/// `FetchIfStaleOutcome`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchIfStaleOutcome {
    /// Git asked origin.
    Fetched,
    /// It had, less than 30 seconds ago.
    Throttled,
    /// It could not.
    Failed {
        /// Why.
        reason: FetchFailureReason,
        /// What the run said.
        message: String,
    },
}

/// What [`Git::fetch_if_stale`] answers. The original gives the outcome to a callback, `onOutcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedBranch {
    /// `origin/<branch>`, or the branch itself after a failure.
    pub start_point: String,
    /// What happened.
    pub outcome: FetchIfStaleOutcome,
}

/// The options of `fetchIfStale`
#[derive(Debug, Clone, Default)]
pub struct FetchOptions {
    /// Calls it off.
    pub signal: Option<CancellationToken>,
    /// Never asks the user for a password.
    pub non_interactive: bool,
}

/// When what was fetched last, and which fetches run.
#[derive(Default)]
pub(crate) struct Fetches(Mutex<FetchState>);

#[derive(Default)]
struct FetchState {
    fetched_at: HashMap<String, i64>,
    in_flight: HashMap<String, Shared<BoxFuture<'static, ()>>>,
    /// The fetches of [`Git::fetch_ahead`] that run, by branch.
    ahead: HashMap<String, FetchAhead>,
    /// When the last of them began, by project.
    ahead_at: HashMap<String, i64>,
    /// How many starts ask origin for a branch themselves.
    asking: HashMap<String, usize>,
    /// How many fetches worked. What was read before the last of them can be old.
    worked: u64,
}

/// A fetch that began before a start asked for it.
struct FetchAhead {
    /// Tells it from a later one of the same branch.
    mark: Arc<()>,
    /// Whether it worked.
    fetch: Shared<BoxFuture<'static, bool>>,
}

impl Fetches {
    fn lock(&self) -> MutexGuard<'_, FetchState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn asks(&self, key: &str) -> Asking<'_> {
        *self.lock().asking.entry(key.to_owned()).or_default() += 1;
        Asking {
            fetches: self,
            key: key.to_owned(),
        }
    }
}

/// Lasts as long as a start asks origin for a branch. Two fetches of one branch at a time can refuse each other.
struct Asking<'a> {
    fetches: &'a Fetches,
    key: String,
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut state = self.fetches.lock();
        if let Some(count) = state.asking.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                state.asking.remove(&self.key);
            }
        }
    }
}

impl FetchState {
    fn note_fetched(&mut self, key: String, now: i64) {
        self.fetched_at.insert(key, now);
        self.worked += 1;
    }

    fn is_fresh(&self, key: &str, now: i64) -> bool {
        self.fetched_at
            .get(key)
            .is_some_and(|fetched_at| now - fetched_at < FETCH_THROTTLE_MS)
    }
}

/// The reasons in the order they are looked for. An ssh refusal ends in the words of a network failure.
static REASONS: LazyLock<[(JsRegex, FetchFailureReason); 6]> = LazyLock::new(|| {
    [
        (
            JsRegex::new(r"aborted \(external abort\)|aborted before spawn", ""),
            FetchFailureReason::Abort,
        ),
        (
            JsRegex::new(r"killed by signal .+ after \d+ms timeout", ""),
            FetchFailureReason::Timeout,
        ),
        (
            JsRegex::new("couldn't find remote ref", "i"),
            FetchFailureReason::BranchMissing,
        ),
        (
            JsRegex::new("does not appear to be a git repository|No such remote", "i"),
            FetchFailureReason::NoRemote,
        ),
        (
            JsRegex::new(
                concat!(
                    r"authentication failed|could not read Username|Permission denied \(|publickey|",
                    "Invalid username or password|terminal prompts disabled|HTTP 40[13]|returned error: 40[13]",
                ),
                "i",
            ),
            FetchFailureReason::Auth,
        ),
        (
            JsRegex::new(
                concat!(
                    "Could not resolve host|unable to access|Failed to connect|",
                    "Connection (refused|timed out|reset)|Network is unreachable|",
                    "Could not read from remote repository",
                ),
                "i",
            ),
            FetchFailureReason::Network,
        ),
    ]
});

/// `classifyFetchFailure(error)`
#[must_use]
pub fn classify_fetch_failure(error: &(dyn Error + 'static)) -> FetchFailureReason {
    if is_git_timeout_error(error) {
        return FetchFailureReason::Timeout;
    }
    let message = error.to_string();
    REASONS
        .iter()
        .find(|(pattern, _)| pattern.is_match(&message))
        .map_or(FetchFailureReason::Other, |(_, reason)| *reason)
}

impl Git {
    /// `clearFetchCache()`
    pub fn clear_fetch_cache(&self) {
        *self.fetches().lock() = FetchState::default();
    }

    /// `forgetRecentFetches(projectPath)`: the next fetch there asks origin again.
    pub fn forget_recent_fetches(&self, project_path: &str) {
        let prefix = self.fetch_cache_key(project_path, "");
        let mut state = self.fetches().lock();
        state.fetched_at.retain(|key, _| !key.starts_with(&prefix));
        // One that runs may have asked before whatever makes the next one ask again.
        state.ahead.retain(|key, _| !key.starts_with(&prefix));
        state.ahead_at.remove(&prefix);
    }

    /// `nonInteractiveGitEnv()`
    #[must_use]
    pub fn non_interactive_git_env(&self) -> Environment {
        child_process_env_over(
            &(self.parts().environment)(),
            [
                ("GIT_TERMINAL_PROMPT", Some("0")),
                ("GCM_INTERACTIVE", Some("never")),
            ],
        )
    }

    fn fetch_cache_key(&self, project_path: &str, branch: &str) -> String {
        if self.platform().is_windows() {
            format!("{}:{branch}", project_path.to_lowercase())
        } else {
            format!("{project_path}:{branch}")
        }
    }

    /// How many fetches have worked so far, of any repository.
    pub(crate) fn fetches_that_worked(&self) -> u64 {
        self.fetches().lock().worked
    }

    /// Whether [`Git::fetch_if_stale`] would not ask origin now, because it just has.
    #[must_use]
    pub fn has_fetched_lately(&self, project_path: &str, branch: &str) -> bool {
        let key = self.fetch_cache_key(project_path, branch);
        self.fetches()
            .lock()
            .is_fresh(&key, self.parts().clock.now_ms())
    }

    /// Asks origin for a branch that a start will probably want, and returns at once. A start that comes while it
    /// runs waits for the rest of it. At most one in 30 seconds for a project. It never asks for a password, and a
    /// failure is only the start's to tell, because the start then asks again. 0.74.0 has no such fetch.
    pub fn fetch_ahead(&self, project_path: &str, branch: &str) {
        let key = self.fetch_cache_key(project_path, branch);
        let project = self.fetch_cache_key(project_path, "");
        let now = self.parts().clock.now_ms();
        let mut state = self.fetches().lock();
        let has_begun_lately = state
            .ahead_at
            .get(&project)
            .is_some_and(|begun_at| now - begun_at < FETCH_THROTTLE_MS);
        if has_begun_lately || state.is_fresh(&key, now) || state.asking.contains_key(&key) {
            return;
        }
        let mark = Arc::new(());
        let fetch = self
            .clone()
            .run_ahead(
                project_path.to_owned(),
                branch.to_owned(),
                key.clone(),
                Arc::clone(&mark),
            )
            .boxed()
            .shared();
        tokio::spawn(fetch.clone());
        state.ahead_at.insert(project, now);
        state.ahead.insert(key, FetchAhead { mark, fetch });
    }

    async fn run_ahead(
        self,
        project_path: String,
        branch: String,
        key: String,
        mark: Arc<()>,
    ) -> bool {
        let options = GitSpawnOptions {
            env: Some(self.non_interactive_git_env()),
            ..GitSpawnOptions::within(self.fetch_timeout())
        };
        let args = ["fetch", "--no-auto-gc", "origin", &branch];
        let result = self.run_fetch(&project_path, &args, options).await;
        if let Err(error) = &result {
            tracing::debug!("[FETCH] {branch} could not be fetched ahead of a start: {error}");
        }
        let now = self.parts().clock.now_ms();
        let mut state = self.fetches().lock();
        // Not when it was forgotten while it ran.
        if state
            .ahead
            .get(&key)
            .is_some_and(|ahead| Arc::ptr_eq(&ahead.mark, &mark))
        {
            state.ahead.remove(&key);
            if result.is_ok() {
                state.note_fetched(key, now);
            }
        }
        result.is_ok()
    }

    /// `fetchIfStale(git, projectPath, branch, options)`, without the client, which it never uses. It goes on with
    /// a fetch of [`Git::fetch_ahead`] that runs, and asks itself when that one fails.
    pub async fn fetch_if_stale(
        &self,
        project_path: &str,
        branch: &str,
        options: FetchOptions,
    ) -> FetchedBranch {
        let on_origin = |outcome| FetchedBranch {
            start_point: format!("origin/{branch}"),
            outcome,
        };
        let key = self.fetch_cache_key(project_path, branch);
        let clock = &self.parts().clock;
        let ahead = {
            let state = self.fetches().lock();
            if state.is_fresh(&key, clock.now_ms()) {
                return on_origin(FetchIfStaleOutcome::Throttled);
            }
            state.ahead.get(&key).map(|ahead| ahead.fetch.clone())
        };
        if let Some(ahead) = ahead {
            let has_fetched = match &options.signal {
                Some(signal) => signal.run_until_cancelled(ahead).await,
                None => Some(ahead.await),
            };
            match has_fetched {
                Some(true) => return on_origin(FetchIfStaleOutcome::Fetched),
                Some(false) => {}
                // The fetch itself goes on, for the next start.
                None => {
                    return FetchedBranch {
                        start_point: branch.to_owned(),
                        outcome: FetchIfStaleOutcome::Failed {
                            reason: FetchFailureReason::Abort,
                            message: "git fetch aborted (external abort)".to_owned(),
                        },
                    };
                }
            }
        }
        let _asking = self.fetches().asks(&key);
        let run_options = GitSpawnOptions {
            signal: options.signal,
            env: options
                .non_interactive
                .then(|| self.non_interactive_git_env()),
            ..GitSpawnOptions::within(self.fetch_timeout())
        };
        let args = ["fetch", "--no-auto-gc", "origin", branch];
        match self.run_fetch(project_path, &args, run_options).await {
            Ok(_) => {
                self.fetches().lock().note_fetched(key, clock.now_ms());
                on_origin(FetchIfStaleOutcome::Fetched)
            }
            Err(error) => {
                if is_git_timeout_error(&error) {
                    let limit = self.fetch_timeout().as_secs();
                    tracing::warn!(
                        "[FETCH] timed out after {limit}s, falling back to local branch {branch}"
                    );
                }
                FetchedBranch {
                    start_point: branch.to_owned(),
                    outcome: FetchIfStaleOutcome::Failed {
                        reason: classify_fetch_failure(&error),
                        message: error.to_string(),
                    },
                }
            }
        }
    }

    /// `fetchAllRemotesIfStale(checkPath, { nonInteractive })`. Never fails. Worktrees of one repository share
    /// a fetch, which goes on when nobody waits for it any more.
    pub async fn fetch_all_remotes_if_stale(&self, check_path: &str, non_interactive: bool) {
        let env = non_interactive.then(|| self.non_interactive_git_env());
        let identity = self.repo_identity(check_path, env.clone()).await;
        let key = self.fetch_cache_key(&identity, ALL_REMOTES_SENTINEL);
        let fetch = {
            let mut state = self.fetches().lock();
            if state.is_fresh(&key, self.parts().clock.now_ms()) {
                return;
            }
            if let Some(running) = state.in_flight.get(&key) {
                running.clone()
            } else {
                let fetch = self
                    .clone()
                    .fetch_all_remotes(check_path.to_owned(), key.clone(), env)
                    .boxed()
                    .shared();
                tokio::spawn(fetch.clone());
                state.in_flight.insert(key, fetch.clone());
                fetch
            }
        };
        fetch.await;
    }

    async fn fetch_all_remotes(self, check_path: String, key: String, env: Option<Environment>) {
        let args = ["fetch", "--all", "--prune", "--quiet", "--no-auto-gc"];
        let options = GitSpawnOptions {
            env,
            ..GitSpawnOptions::within(PROBE_FETCH_TIMEOUT)
        };
        let result = self.run_fetch(&check_path, &args, options).await;
        let now = self.parts().clock.now_ms();
        let mut state = self.fetches().lock();
        state.in_flight.remove(&key);
        match result {
            Ok(_) => state.note_fetched(key, now),
            Err(error) if is_git_timeout_error(&error) => {
                let limit = PROBE_FETCH_TIMEOUT.as_secs();
                tracing::warn!(
                    "[FETCH] all-remotes refresh timed out after {limit}s; using existing refs"
                );
            }
            // Offline or with no remote, the branches known from before do. The next ask fetches
            // again.
            Err(_) => {}
        }
    }

    /// `resolveRepoIdentity(checkPath, env)`: the folder every worktree of a repository shares.
    async fn repo_identity(&self, check_path: &str, env: Option<Environment>) -> String {
        let options = GitSpawnOptions {
            env,
            ..GitSpawnOptions::within(PROBE_FETCH_TIMEOUT)
        };
        let args = ["rev-parse", "--git-common-dir"];
        let output = self.run_git_with_timeout(check_path, &args, options).await;
        let output = output.map(|output| output.stdout).unwrap_or_default();
        match js::trim(&output) {
            "" => check_path.to_owned(),
            common => self.platform().resolve(&[check_path, common]),
        }
    }

    /// `lastAllRemotesFetchAt(checkPath)`, in milliseconds.
    pub async fn last_all_remotes_fetch_at(&self, check_path: &str) -> Option<i64> {
        let env = self.non_interactive_git_env();
        let identity = self.repo_identity(check_path, Some(env)).await;
        let key = self.fetch_cache_key(&identity, ALL_REMOTES_SENTINEL);
        self.fetches().lock().fetched_at.get(&key).copied()
    }
}

/// The cases of `tests/unit/fetch-throttle.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::PlainError;
    use crate::process::remote_git::RemoteGitResult;
    use crate::test_log::Log;
    use crate::test_support::{
        FakeClock, FakeGit, FakeRemote, Repository, fake_git, fake_git_on, git_in, real_git_at,
    };
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{ChildEvent, ExitStatus};
    use kangentic_port_fixtures::load;

    #[test]
    fn names_why_a_fetch_failed() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "fetch-failure") {
            let error = PlainError::new(case.argument::<String>(0));
            case.assert_returns(&classify_fetch_failure(&error));
        }
    }

    /// A git whose every folder is on another computer, so a test gives each answer.
    fn remote_git(platform: Platform) -> (FakeGit, Arc<FakeRemote>) {
        let fake = fake_git_on(platform);
        let remote = FakeRemote::answering_for(&fake.git, "");
        (fake, remote)
    }

    fn worked(stdout: &str) -> RemoteGitResult {
        RemoteGitResult {
            stdout: stdout.as_bytes().to_vec(),
            ..RemoteGitResult::default()
        }
    }

    fn refused(stderr: &str) -> RemoteGitResult {
        RemoteGitResult {
            code: 128,
            stderr: stderr.to_owned(),
            ..RemoteGitResult::default()
        }
    }

    #[tokio::test]
    async fn fetches_a_branch_once_in_thirty_seconds() {
        let (fake, remote) = remote_git(Platform::Windows);
        let fetch = async |project: &str| {
            let fetched = fake
                .git
                .fetch_if_stale(project, "main", FetchOptions::default())
                .await;
            (fetched.start_point, fetched.outcome)
        };
        let origin = "origin/main".to_owned();
        let is_fresh = |project: &str| fake.git.has_fetched_lately(project, "main");
        remote.answer(refused("fatal: couldn't find remote ref main"));
        assert_eq!(
            fetch("C:\\p").await,
            (
                "main".to_owned(),
                FetchIfStaleOutcome::Failed {
                    reason: FetchFailureReason::BranchMissing,
                    message: "git fetch --no-auto-gc origin main exited with code 128: fatal: couldn't find \
                              remote ref main"
                        .to_owned(),
                }
            )
        );
        assert!(!is_fresh("C:\\p"));
        for _ in 0..4 {
            remote.answer(worked(""));
        }
        assert_eq!(
            fetch("C:\\p").await,
            (origin.clone(), FetchIfStaleOutcome::Fetched)
        );
        fake.clock.advance(FETCH_THROTTLE_MS - 1);
        assert!(is_fresh("c:\\P") && !is_fresh("C:\\p-two"));
        assert!(!fake.git.has_fetched_lately("C:\\p", "other"));
        assert_eq!(
            fetch("c:\\P").await,
            (origin, FetchIfStaleOutcome::Throttled)
        );
        fake.clock.advance(1);
        assert!(!is_fresh("C:\\p"));
        assert_eq!(fetch("C:\\p").await.1, FetchIfStaleOutcome::Fetched);
        assert_eq!(fetch("C:\\p-two").await.1, FetchIfStaleOutcome::Fetched);

        fake.git.forget_recent_fetches("C:\\P");
        assert_eq!(fetch("C:\\p-two").await.1, FetchIfStaleOutcome::Throttled);
        assert_eq!(fetch("C:\\p").await.1, FetchIfStaleOutcome::Fetched);
        assert_eq!(remote.asked(), ["fetch --no-auto-gc origin main (15s)"; 5]);
    }

    #[tokio::test]
    async fn never_asks_for_a_password_when_told_not_to() {
        let fake = fake_git();
        fake.set_environment(&[("PROBE", "present"), ("CHROME_CRASHPAD_PIPE_NAME", "pipe")]);
        for (non_interactive, prompt) in [(true, Some("0")), (false, None)] {
            fake.git.clear_fetch_cache();
            let git = fake.git.clone();
            let options = FetchOptions {
                non_interactive,
                ..FetchOptions::default()
            };
            let running =
                tokio::spawn(async move { git.fetch_if_stale("/p", "main", options).await });
            tokio::task::yield_now().await;
            let child = fake.processes.last();
            child.exits(0);
            assert_eq!(running.await.unwrap().outcome, FetchIfStaleOutcome::Fetched);
            let env = &child.options.env;
            assert_eq!(env.get("GIT_TERMINAL_PROMPT").map(String::as_str), prompt);
            assert_eq!(env.get("GCM_INTERACTIVE").is_some(), non_interactive);
            assert_eq!(env.get("PROBE").map(String::as_str), Some("present"));
            assert!(!env.contains_key("CHROME_CRASHPAD_PIPE_NAME"));
        }
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    fn start_on(
        git: &Git,
        signal: Option<CancellationToken>,
    ) -> tokio::task::JoinHandle<FetchedBranch> {
        let git = git.clone();
        let options = FetchOptions {
            signal,
            ..FetchOptions::default()
        };
        tokio::spawn(async move { git.fetch_if_stale("/p", "main", options).await })
    }

    #[tokio::test]
    async fn a_start_waits_for_the_rest_of_a_fetch_that_began_ahead() {
        let fake = fake_git();
        fake.git.fetch_ahead("/p", "main");
        settle().await;
        let ahead = fake.processes.last();
        let prompt = ahead.options.env.get("GIT_TERMINAL_PROMPT");
        assert_eq!(prompt.map(String::as_str), Some("0"));

        let called_off = CancellationToken::new();
        let first = start_on(&fake.git, Some(called_off.clone()));
        let second = start_on(&fake.git, None);
        settle().await;
        assert!(!first.is_finished() && !second.is_finished());
        // One start that is called off ends neither the fetch nor the wait of the other.
        called_off.cancel();
        let fetched = first.await.unwrap();
        assert_eq!(fetched.start_point, "main");
        let is_called_off = matches!(
            fetched.outcome,
            FetchIfStaleOutcome::Failed {
                reason: FetchFailureReason::Abort,
                ..
            }
        );
        assert!(is_called_off, "{fetched:?}");
        settle().await;
        assert!(!second.is_finished());
        ahead.exits(0);
        let fetched = second.await.unwrap();
        assert_eq!(fetched.start_point, "origin/main");
        assert_eq!(fetched.outcome, FetchIfStaleOutcome::Fetched);
        // It counts for 30 seconds from its end, as every other one.
        fake.clock.advance(FETCH_THROTTLE_MS - 1);
        let third = start_on(&fake.git, None).await.unwrap();
        assert_eq!(third.outcome, FetchIfStaleOutcome::Throttled);
        assert_eq!(
            fake.processes.lines(),
            ["git fetch --no-auto-gc origin main"]
        );
    }

    #[tokio::test]
    async fn a_start_asks_itself_after_a_fetch_ahead_of_it_failed() {
        let fake = fake_git();
        fake.git.fetch_ahead("/p", "main");
        settle().await;
        let start = start_on(&fake.git, None);
        settle().await;
        fake.processes.last().exits(128);
        settle().await;
        assert!(!start.is_finished());
        let own = fake.processes.last();
        // Now the user can be asked for a password.
        assert!(!own.options.env.contains_key("GIT_TERMINAL_PROMPT"));
        // While a start asks, nothing else asks for its branch.
        fake.clock.advance(FETCH_THROTTLE_MS);
        fake.git.fetch_ahead("/p", "main");
        own.exits(0);
        assert_eq!(start.await.unwrap().outcome, FetchIfStaleOutcome::Fetched);
        assert_eq!(fake.processes.started().len(), 2);
        // That one does not count, because it never began.
        fake.git.fetch_ahead("/p", "other");
        settle().await;
        assert_eq!(fake.processes.started().len(), 3);
    }

    #[tokio::test]
    async fn fetches_ahead_once_in_thirty_seconds_for_a_project() {
        let fake = fake_git();
        let count_after = async |project: &str, branch: &str| {
            fake.git.fetch_ahead(project, branch);
            settle().await;
            fake.processes.started().len()
        };
        assert_eq!(count_after("/p", "main").await, 1);
        fake.processes.last().exits(128);
        settle().await;
        fake.clock.advance(FETCH_THROTTLE_MS - 1);
        assert_eq!(count_after("/p", "main").await, 1);
        assert_eq!(count_after("/p", "other").await, 1);
        assert_eq!(count_after("/p-two", "main").await, 2);
        fake.processes.last().exits(0);
        settle().await;
        // One that failed left no mark.
        assert!(!fake.git.has_fetched_lately("/p", "main"));
        assert!(fake.git.has_fetched_lately("/p-two", "main"));
        fake.clock.advance(1);
        assert_eq!(count_after("/p", "main").await, 3);
        // What was fetched just now is not fetched ahead.
        assert_eq!(count_after("/p-two", "main").await, 3);
    }

    #[tokio::test]
    async fn a_fetch_ahead_that_was_forgotten_no_longer_counts() {
        let fake = fake_git();
        fake.git.fetch_ahead("/p", "main");
        settle().await;
        let forgotten = fake.processes.last();
        fake.git.forget_recent_fetches("/p");
        fake.git.fetch_ahead("/p", "main");
        settle().await;
        let counted = fake.processes.last();
        assert_eq!(fake.processes.started().len(), 2);
        forgotten.exits(0);
        settle().await;
        assert!(!fake.git.has_fetched_lately("/p", "main"));
        counted.exits(0);
        settle().await;
        assert!(fake.git.has_fetched_lately("/p", "main"));
    }

    #[tokio::test]
    async fn a_start_that_asks_while_all_is_forgotten_ends_well() {
        let fake = fake_git();
        let start = start_on(&fake.git, None);
        settle().await;
        fake.git.clear_fetch_cache();
        // Nobody asks any more, as far as is known, so this one begins.
        fake.git.fetch_ahead("/p", "main");
        settle().await;
        let started = fake.processes.started();
        assert_eq!(started.len(), 2);
        for child in started {
            child.exits(0);
        }
        assert_eq!(start.await.unwrap().outcome, FetchIfStaleOutcome::Fetched);
    }

    /// The refresh of every remote, and the question which repository it is.
    #[tokio::test]
    async fn never_asks_for_a_password_when_it_refreshes_every_remote() {
        let fake = fake_git();
        let has_started = async |count: usize| {
            let started = async {
                while fake.processes.started().len() < count {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(20), started)
                .await
                .unwrap();
            fake.processes.last()
        };
        let git = fake.git.clone();
        let refresh =
            tokio::spawn(async move { git.fetch_all_remotes_if_stale("/repo/a", true).await });
        for count in 1..=2 {
            has_started(count).await.exits(0);
        }
        refresh.await.unwrap();
        let git = fake.git.clone();
        let asking = tokio::spawn(async move { git.last_all_remotes_fetch_at("/repo/a").await });
        has_started(3).await.exits(0);
        assert_eq!(asking.await.unwrap(), Some(0));
        for child in fake.processes.started() {
            let env = &child.options.env;
            assert_eq!(
                env.get("GIT_TERMINAL_PROMPT").map(String::as_str),
                Some("0")
            );
            assert_eq!(
                env.get("GCM_INTERACTIVE").map(String::as_str),
                Some("never")
            );
        }
    }

    #[tokio::test]
    async fn can_be_called_off() {
        let fake = fake_git();
        let signal = CancellationToken::new();
        let options = FetchOptions {
            signal: Some(signal.clone()),
            ..FetchOptions::default()
        };
        let git = fake.git.clone();
        let fetching = tokio::spawn(async move { git.fetch_if_stale("/p", "main", options).await });
        tokio::task::yield_now().await;
        signal.cancel();
        tokio::task::yield_now().await;
        let killed = ExitStatus {
            code: None,
            signal: Some("SIGKILL".to_owned()),
        };
        let child = fake.processes.last();
        child.tell(ChildEvent::Exit(killed.clone()));
        child.tell(ChildEvent::Close(killed));
        let fetched = fetching.await.unwrap();
        assert_eq!(fetched.start_point, "main");
        assert!(
            matches!(
                fetched.outcome,
                FetchIfStaleOutcome::Failed {
                    reason: FetchFailureReason::Abort,
                    ..
                }
            ),
            "{fetched:?}"
        );
    }

    #[tokio::test]
    async fn a_folder_git_cannot_name_goes_by_its_own_path() {
        let (fake, remote) = remote_git(Platform::Linux);
        let no_repository = || refused("fatal: not a git repository");
        for answer in [
            no_repository(),
            worked(""),
            no_repository(),
            no_repository(),
        ] {
            remote.answer(answer);
        }
        for _ in 0..2 {
            fake.git.fetch_all_remotes_if_stale("/other", false).await;
        }
        assert_eq!(remote.asked().len(), 3, "it was fresh the second time");
        assert_eq!(fake.git.last_all_remotes_fetch_at("/other").await, Some(0));
    }

    #[tokio::test]
    async fn worktrees_of_one_repository_share_a_fetch() {
        const FETCH: &str = "git fetch --all --prune --quiet --no-auto-gc";
        const COMMON_DIR: &str = "git rev-parse --git-common-dir";
        let fake = fake_git();
        let settle = async || {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        };
        let refresh = |folder: &'static str| {
            let git = fake.git.clone();
            tokio::spawn(async move { git.fetch_all_remotes_if_stale(folder, false).await })
        };
        // Tells the newest refresh which repository its worktree is of.
        let is_of = async |common_dir: &str| {
            settle().await;
            let question = fake.processes.last();
            question.prints(common_dir);
            question.exits(0);
            settle().await;
        };
        // One that failed is tried again.
        let failed = refresh("/repo/a");
        is_of("/repo/.git\n").await;
        fake.processes.last().exits(128);
        failed.await.unwrap();

        let first = refresh("/repo/a");
        is_of("/repo/.git\n").await;
        let fetch = fake.processes.last();
        let second = refresh("/repo/b");
        is_of("/repo/.git\n").await;
        assert!(!first.is_finished() && !second.is_finished());
        fake.clock.advance(7);
        fetch.exits(0);
        first.await.unwrap();
        second.await.unwrap();
        // Now it is fresh, for a worktree that names the repository from its own folder too.
        let third = refresh("/repo/c");
        is_of("../.git\n").await;
        third.await.unwrap();
        assert_eq!(
            fake.processes.lines(),
            [COMMON_DIR, FETCH, COMMON_DIR, FETCH, COMMON_DIR, COMMON_DIR]
        );
    }

    #[tokio::test]
    async fn tells_when_a_repository_was_last_fetched() {
        let (fake, remote) = remote_git(Platform::Linux);
        fake.clock.advance(7);
        for answer in ["/repo/.git\n", "", "/repo/.git"] {
            remote.answer(worked(answer));
        }
        fake.git.fetch_all_remotes_if_stale("/repo/a", false).await;
        assert_eq!(fake.git.last_all_remotes_fetch_at("/repo/b").await, Some(7));
        // A folder with no repository goes by its own name.
        remote.answer(refused("fatal: not a git repository"));
        assert_eq!(fake.git.last_all_remotes_fetch_at("/other").await, None);
    }

    /// The clock starts at 7.
    fn real_git_at_seven() -> crate::git::Git {
        let clock = FakeClock::default();
        clock.set(7);
        real_git_at(Arc::new(clock))
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn fetches_a_real_branch_and_says_why_it_cannot() {
        let origin = Repository::new();
        origin.commit_file("base");
        let clone = origin.clone_here();
        let newest = origin.commit_file("newest");
        let git = real_git_at_seven();
        let folder = clone.path();
        let fetch = async |branch: &str| {
            let options = FetchOptions::default();
            let fetched = git.fetch_if_stale(&folder, branch, options).await;
            let reason = match fetched.outcome {
                FetchIfStaleOutcome::Failed { reason, .. } => Some(reason),
                _ => None,
            };
            (fetched.start_point, reason)
        };
        assert_eq!(fetch("main").await, ("origin/main".to_owned(), None));
        assert_eq!(clone.git(&["rev-parse", "origin/main"]).trim(), newest);

        let gone = Some(FetchFailureReason::BranchMissing);
        assert_eq!(fetch("größe").await, ("größe".to_owned(), gone));
        clone.git(&["remote", "set-url", "origin", &clone.at("no such folder")]);
        git.clear_fetch_cache();
        let no_remote = Some(FetchFailureReason::NoRemote);
        assert_eq!(fetch("main").await, ("main".to_owned(), no_remote));
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn a_start_goes_on_with_a_real_fetch_ahead_and_mends_one_that_failed() {
        let origin = Repository::new();
        origin.commit_file("base");
        origin.git(&["branch", "größe"]);
        let clone = origin.clone_here();
        let newest = origin.commit_file("newest");
        let git = real_git_at_seven();
        let folder = clone.path();
        let start = async |branch: &str| {
            let options = FetchOptions::default();
            git.fetch_if_stale(&folder, branch, options).await.outcome
        };
        git.fetch_ahead(&folder, "main");
        assert_eq!(start("main").await, FetchIfStaleOutcome::Fetched);
        assert_eq!(clone.git(&["rev-parse", "origin/main"]).trim(), newest);
        assert_eq!(start("main").await, FetchIfStaleOutcome::Throttled);

        git.clear_fetch_cache();
        clone.git(&["remote", "set-url", "origin", &clone.at("no such folder")]);
        git.fetch_ahead(&folder, "größe");
        let key = git.fetch_cache_key(&folder, "größe");
        let has_failed = async {
            while git.fetches().lock().ahead.contains_key(&key) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), has_failed)
            .await
            .unwrap();
        clone.git(&["remote", "set-url", "origin", &origin.path()]);
        assert_eq!(start("größe").await, FetchIfStaleOutcome::Fetched);
    }

    // runs-here: it starts only git, in repositories of its own, one a clone of the other.
    #[tokio::test]
    async fn refreshes_every_real_remote_for_all_worktrees() {
        let origin = Repository::new();
        origin.commit_file("base");
        origin.git(&["branch", "over"]);
        let clone = origin.clone_here();
        clone.git(&["worktree", "add", "-q", "it's a größe", "-b", "task"]);
        let worktree = clone.at("it's a größe");
        origin.git(&["branch", "-D", "over"]);
        let newest = origin.commit_file("newest");

        let git = real_git_at_seven();
        // One that fails leaves no mark, so the next one asks again.
        clone.git(&["remote", "rename", "origin", "other"]);
        clone.git(&["remote", "set-url", "other", &clone.at("no such folder")]);
        git.fetch_all_remotes_if_stale(&worktree, true).await;
        assert_eq!(git.last_all_remotes_fetch_at(&clone.path()).await, None);

        clone.git(&["remote", "set-url", "other", &origin.path()]);
        git.fetch_all_remotes_if_stale(&worktree, true).await;
        assert_eq!(git.last_all_remotes_fetch_at(&clone.path()).await, Some(7));
        let here = std::path::Path::new(&worktree);
        assert_eq!(git_in(here, &["rev-parse", "other/main"]).trim(), newest);
        assert_eq!(git_in(here, &["branch", "-r", "--list", "other/over"]), "");
    }

    #[tokio::test(start_paused = true)]
    async fn says_when_origin_took_too_long() {
        let fake = fake_git();
        let log = Log::listen();
        let fetched = fake
            .git
            .fetch_if_stale("/p", "main", FetchOptions::default())
            .await;
        assert_eq!(fetched.start_point, "main");
        let reason = match fetched.outcome {
            FetchIfStaleOutcome::Failed { reason, .. } => reason,
            outcome => panic!("{outcome:?}"),
        };
        assert_eq!(reason, FetchFailureReason::Timeout);
        let late = "WARN [FETCH] timed out after 15s, falling back to local branch main";
        assert_eq!(log.take(), [late]);

        fake.git.fetch_all_remotes_if_stale("/p", false).await;
        let late = "WARN [FETCH] all-remotes refresh timed out after 5s; using existing refs";
        assert_eq!(log.take(), [late]);
        assert_eq!(fake.git.last_all_remotes_fetch_at("/p").await, None);
    }
}
