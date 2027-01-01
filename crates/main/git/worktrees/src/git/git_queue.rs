//! The git queue of `worktree-manager.ts`: one job of git at a time in each project, so none meets the lock of
//! another.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio::time::{Instant, interval_at};

use crate::error::WorktreeError;
use crate::worktrees::{Worktrees, lock};

const HEARTBEAT: Duration = Duration::from_secs(15);
const SLOW_WARNING_MS: i64 = 60_000;
const WAIT_PROGRESS_INTERVAL: Duration = Duration::from_secs(5);
const BACKGROUND_PRUNE_COOLDOWN_MS: i64 = 10 * 60 * 1000;
/// `GIT_REMOVAL_TIMEOUT_MS`
pub(crate) const GIT_REMOVAL_TIMEOUT: Duration = Duration::from_secs(15);

/// The jobs that change no file in the project's own folder, by how their labels begin. They make, prepare and remove
/// worktrees, which are folders of their own, or bring what origin has. A job that is not here may switch the
/// project's branch.
const LEAVES_PROJECT_FOLDER: [&str; 11] = [
    "create-worktree:",
    "claim-spare:",
    "build-spare:",
    "discard-spare:",
    "sweep-spare:",
    "cleanup-worktree:",
    "remove-worktree:",
    "project-delete-worktree",
    "drift-probe:",
    "auto-fetch",
    "background-prune",
];

/// A job that waited when its project closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Git queue cleared (project closed)")]
pub struct GitQueueClearedError;

/// `GitQueuePriority`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitQueuePriority {
    /// Somebody waits for it.
    #[default]
    User,
    /// Nobody does.
    Background,
}

/// `GitWaitProgress`: what a job waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitWaitProgress {
    /// How many go first, the one that runs included.
    pub jobs_ahead: usize,
    /// What runs now.
    pub running_label: Option<String>,
    /// How long it has.
    pub running_elapsed_ms: i64,
}

/// Told when a job gets in line, and every 5 seconds until it runs.
pub type OnWaitProgress = Arc<dyn Fn(GitWaitProgress) + Send + Sync>;

/// `GitLockOptions`
#[derive(Clone, Default)]
pub struct GitLockOptions {
    /// Which goes first.
    pub priority: GitQueuePriority,
    /// What the log calls it. `git-op` when it is missing.
    pub label: Option<String>,
    /// See [`OnWaitProgress`].
    pub on_wait_progress: Option<OnWaitProgress>,
}

impl GitLockOptions {
    /// A job with a name, which somebody waits for.
    #[must_use]
    pub fn labeled(label: impl Into<String>) -> Self {
        Self {
            label: Some(label.into()),
            ..Self::default()
        }
    }

    /// A job with a name, which nobody waits for.
    #[must_use]
    pub fn background(label: impl Into<String>) -> Self {
        Self {
            priority: GitQueuePriority::Background,
            ..Self::labeled(label)
        }
    }
}

/// Tells the caller of a job how it ended.
type Tell = Box<dyn FnOnce() + Send>;
/// Starts a job, which goes on to its end.
type Run = Box<dyn FnOnce() -> BoxFuture<'static, Tell> + Send>;

/// `GitJob`. One that is dropped before it ran tells its caller that the queue was cleared.
struct Job {
    id: u64,
    priority: GitQueuePriority,
    label: String,
    enqueued_at: i64,
    run: Run,
    wait_timer: Option<AbortHandle>,
    /// Whether it started, for one that tells what it waits for. Held while it tells, so that no word of
    /// waiting comes after the first of the job itself.
    started: Option<Arc<Mutex<bool>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(timer) = &self.wait_timer {
            timer.abort();
        }
    }
}

struct Running {
    label: String,
    started_at: i64,
}

#[derive(Default)]
struct ProjectQueue {
    id: u64,
    is_running: bool,
    running: Option<Running>,
    waiting: VecDeque<Job>,
}

impl ProjectQueue {
    /// `waitProgressFor(queue, job)`
    fn progress_of(&self, job_id: u64, priority: GitQueuePriority, now: i64) -> GitWaitProgress {
        let ahead = self
            .waiting
            .iter()
            .filter(|other| other.id != job_id && other.priority <= priority);
        GitWaitProgress {
            jobs_ahead: usize::from(self.is_running) + ahead.count(),
            running_label: self.running.as_ref().map(|running| running.label.clone()),
            running_elapsed_ms: self
                .running
                .as_ref()
                .map_or(0, |running| now - running.started_at),
        }
    }
}

#[derive(Default)]
struct Queues {
    projects: HashMap<String, ProjectQueue>,
    pruned_at: HashMap<String, i64>,
    ids: u64,
}

impl Queues {
    const fn next_id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }
}

/// The queues of every project.
#[derive(Default)]
pub(crate) struct GitQueues(Mutex<Queues>);

/// `queueKey(projectPath)`
fn queue_key(platform: Platform, project_path: &str) -> String {
    if platform.is_windows() {
        project_path.to_lowercase()
    } else {
        project_path.to_owned()
    }
}

fn tell_unless_started(
    started: Option<&Mutex<bool>>,
    on_progress: &OnWaitProgress,
    progress: GitWaitProgress,
) {
    let has_started = started.map(lock);
    if has_started.as_deref() != Some(&true) {
        on_progress(progress);
    }
}

type Outcome<Answer, Failure> = Result<Result<Answer, Failure>, Box<dyn Any + Send>>;

impl Worktrees {
    /// `WorktreeManager.withGitLock(projectPath, operation, options)`: runs it when no other job of the project
    /// does. It has its place in line when this returns, and runs to its end though nobody waits for it.
    ///
    /// # Errors
    /// With the error of `operation`, or a [`GitQueueClearedError`].
    pub fn with_git_lock<Answer, Failure, Operation, Work>(
        &self,
        project_path: &str,
        options: GitLockOptions,
        operation: Operation,
    ) -> impl Future<Output = Result<Answer, Failure>> + Send + use<Answer, Failure, Operation, Work>
    where
        Answer: Send + 'static,
        Failure: From<GitQueueClearedError> + Send + 'static,
        Operation: FnOnce() -> Work + Send + 'static,
        Work: Future<Output = Result<Answer, Failure>> + Send + 'static,
    {
        let (sender, outcome) = oneshot::channel::<Outcome<Answer, Failure>>();
        let run: Run = Box::new(move || {
            let work = async move {
                // A panic ends the job, never the queue.
                let outcome = AssertUnwindSafe(async move { operation().await })
                    .catch_unwind()
                    .await;
                let tell: Tell = Box::new(move || {
                    // Nobody may wait for the answer any more.
                    let _ = sender.send(outcome);
                });
                tell
            };
            work.boxed()
        });
        self.enqueue(project_path, options, run);
        async move {
            match outcome.await {
                Ok(Ok(answer)) => answer,
                Ok(Err(panic)) => std::panic::resume_unwind(panic),
                Err(_) => Err(GitQueueClearedError.into()),
            }
        }
    }

    fn enqueue(&self, project_path: &str, options: GitLockOptions, run: Run) {
        let key = queue_key(self.platform(), project_path);
        let now = self.now_ms();
        let priority = options.priority;
        let started = options
            .on_wait_progress
            .is_some()
            .then(|| Arc::new(Mutex::new(false)));
        // The first word of waiting comes before the job starts, however soon that is.
        let telling = started.as_deref().map(lock);
        let (job_id, progress) = {
            let mut queues = lock(&self.git_queues().0);
            let job_id = queues.next_id();
            let queue_id = queues.next_id();
            let queue = queues
                .projects
                .entry(key.clone())
                .or_insert_with(|| ProjectQueue {
                    id: queue_id,
                    ..ProjectQueue::default()
                });
            let job = Job {
                id: job_id,
                priority,
                label: options.label.unwrap_or_else(|| "git-op".to_owned()),
                enqueued_at: now,
                run,
                wait_timer: None,
                started: started.clone(),
            };
            if !queue.is_running && queue.waiting.is_empty() {
                self.run_job(&key, queue, job, now);
                return;
            }
            let place = queue
                .waiting
                .iter()
                .position(|other| priority < other.priority);
            queue
                .waiting
                .insert(place.unwrap_or(queue.waiting.len()), job);
            (job_id, queue.progress_of(job_id, priority, now))
        };
        if let Some(on_progress) = options.on_wait_progress {
            on_progress(progress);
            drop(telling);
            self.tell_while_it_waits(key, job_id, priority, on_progress);
        }
    }

    fn tell_while_it_waits(
        &self,
        key: String,
        job_id: u64,
        priority: GitQueuePriority,
        on_progress: OnWaitProgress,
    ) {
        let worktrees = self.clone();
        let mut queues = lock(&self.git_queues().0);
        let queue = queues.projects.get_mut(&key);
        // It may run already.
        let Some(job) =
            queue.and_then(|queue| queue.waiting.iter_mut().find(|job| job.id == job_id))
        else {
            return;
        };
        let started = job.started.clone();
        let timer = tokio::spawn(carry_project_log(async move {
            let mut ticks = interval_at(
                Instant::now() + WAIT_PROGRESS_INTERVAL,
                WAIT_PROGRESS_INTERVAL,
            );
            loop {
                ticks.tick().await;
                if let Some(progress) = worktrees.progress_of_waiting(&key, job_id, priority) {
                    tell_unless_started(started.as_deref(), &on_progress, progress);
                }
            }
        }));
        // It ends with the job's time in line, see the drop of a job.
        job.wait_timer = Some(timer.abort_handle());
    }

    /// `None` when it runs already, or was called off.
    fn progress_of_waiting(
        &self,
        key: &str,
        job_id: u64,
        priority: GitQueuePriority,
    ) -> Option<GitWaitProgress> {
        let now = self.now_ms();
        let queues = lock(&self.git_queues().0);
        let queue = queues.projects.get(key)?;
        let is_waiting = queue.waiting.iter().any(|job| job.id == job_id);
        is_waiting.then(|| queue.progress_of(job_id, priority, now))
    }

    /// `runJob(key, queue, job)`
    fn run_job(&self, key: &str, queue: &mut ProjectQueue, mut job: Job, now: i64) {
        let label = std::mem::take(&mut job.label);
        queue.is_running = true;
        queue.running = Some(Running {
            label: label.clone(),
            started_at: now,
        });
        tracing::info!(
            "[GIT_QUEUE] start {label} (waited {}ms, {} waiting)",
            now - job.enqueued_at,
            queue.waiting.len()
        );
        let nothing: Run = Box::new(|| Box::pin(async { Box::new(|| {}) as Tell }));
        let run = std::mem::replace(&mut job.run, nothing);
        let started = job.started.take();
        drop(job);
        let (worktrees, key, queue_id) = (self.clone(), key.to_owned(), queue.id);
        // As in the original, a job that waited logs as the project of the job before it.
        tokio::spawn(carry_project_log(async move {
            if let Some(started) = started {
                *lock(&started) = true;
            }
            let mut work = run();
            let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
            let tell = loop {
                tokio::select! {
                    biased;
                    tell = &mut work => break tell,
                    _ = heartbeat.tick() => worktrees.log_running_job(&key, queue_id, &label, now),
                }
            };
            tracing::info!("[GIT_QUEUE] done {label} in {}ms", worktrees.now_ms() - now);
            worktrees.run_next(&key, queue_id);
            // After that, so that what the caller asks for next finds the queue as this job leaves it.
            tell();
        }));
    }

    /// Counts those that wait in the job's own queue, which is gone once its project closed.
    fn log_running_job(&self, key: &str, queue_id: u64, label: &str, started_at: i64) {
        let elapsed = self.now_ms() - started_at;
        let waiting = {
            let queues = lock(&self.git_queues().0);
            queues
                .projects
                .get(key)
                .filter(|queue| queue.id == queue_id)
                .map_or(0, |queue| queue.waiting.len())
        };
        let seconds = (elapsed + 500) / 1000;
        if elapsed >= SLOW_WARNING_MS {
            tracing::warn!("[GIT_QUEUE] {label} still running ({seconds}s, {waiting} waiting)");
        } else {
            tracing::info!("[GIT_QUEUE] {label} still running ({seconds}s, {waiting} waiting)");
        }
    }

    /// `runNext(key)`
    ///
    /// A bug of the original's, kept: it finds the queue by its project. When the project closed and opened
    /// again while the job ran, that is the new queue, and its next job starts beside the one that runs there.
    fn run_next(&self, key: &str, queue_id: u64) {
        let now = self.now_ms();
        let mut queues = lock(&self.git_queues().0);
        let Some(queue) = queues.projects.get_mut(key) else {
            return;
        };
        if queue.id == queue_id {
            queue.running = None;
        }
        queue.is_running = false;
        if let Some(next) = queue.waiting.pop_front() {
            self.run_job(key, queue, next, now);
        }
    }

    /// `WorktreeManager.clearQueue(projectPath)`: calls off what waits. What runs goes on.
    pub fn clear_git_queue(&self, project_path: &str) {
        let key = queue_key(self.platform(), project_path);
        let queue = lock(&self.git_queues().0).projects.remove(&key);
        // Outside the lock, because each caller hears of it when its job goes away.
        drop(queue);
    }

    /// No job that runs or waits can change a file in the project's own folder. An agent may start there beside them.
    pub(crate) fn queue_leaves_project_folder(&self, project_path: &str) -> bool {
        let leaves_it = |label: &str| {
            LEAVES_PROJECT_FOLDER
                .iter()
                .any(|start| label.starts_with(start))
        };
        let key = queue_key(self.platform(), project_path);
        let queues = lock(&self.git_queues().0);
        queues.projects.get(&key).is_none_or(|queue| {
            // Not `is_running`: a job of the project from before it was closed can end and clear that, see `run_next`.
            queue
                .running
                .as_ref()
                .is_none_or(|running| leaves_it(&running.label))
                && queue.waiting.iter().all(|job| leaves_it(&job.label))
        })
    }

    /// How many jobs of the project wait.
    #[cfg(test)]
    pub(crate) fn waiting_git_jobs(&self, project_path: &str) -> usize {
        let key = queue_key(self.platform(), project_path);
        let queues = lock(&self.git_queues().0);
        queues
            .projects
            .get(&key)
            .map_or(0, |queue| queue.waiting.len())
    }

    /// `WorktreeManager.scheduleBackgroundPrune(projectPath)`: at most once in ten minutes.
    pub fn schedule_background_prune(&self, project_path: &str) {
        let key = queue_key(self.platform(), project_path);
        let now = self.now_ms();
        {
            let mut queues = lock(&self.git_queues().0);
            let last = queues.pruned_at.get(&key);
            if last.is_some_and(|last| now - last < BACKGROUND_PRUNE_COOLDOWN_MS) {
                return;
            }
            queues.pruned_at.insert(key, now);
        }
        let (worktrees, project) = (self.clone(), project_path.to_owned());
        let options = GitLockOptions::background("background-prune");
        let pruned = self.with_git_lock(project_path, options, move || async move {
            worktrees.prune(&project, GIT_REMOVAL_TIMEOUT).await?;
            tracing::info!("[WORKTREE] Background prune completed for {project}");
            Ok::<_, WorktreeError>(())
        });
        tokio::spawn(carry_project_log(async move {
            if let Err(error) = pruned.await {
                tracing::warn!("[WORKTREE] Background prune failed (non-fatal): {error}");
            }
        }));
    }

    /// `git worktree prune`: git forgets the worktrees whose folder is gone.
    pub(crate) async fn prune(
        &self,
        project_path: &str,
        timeout: Duration,
    ) -> Result<(), WorktreeError> {
        let options = GitSpawnOptions::within(timeout);
        self.git()
            .run_git_with_timeout(project_path, &["worktree", "prune"], options)
            .await?;
        Ok(())
    }
}

/// The queue cases of `tests/unit/worktree-manager.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FaultyDisk, Log as AppLog, Programs, Repository, fake_worktrees, fake_worktrees_starting,
        real_worktrees,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn note(&self, line: &str) {
            self.0.lock().unwrap().push(line.to_owned());
        }

        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    type Answer = Result<(), WorktreeError>;

    /// A job that notes its start and its end, and ends when it is let go.
    fn job(
        log: &Log,
        name: &'static str,
        go: &Arc<Notify>,
    ) -> impl FnOnce() -> BoxFuture<'static, Answer> + use<> {
        let (log, go) = (log.clone(), Arc::clone(go));
        move || {
            Box::pin(async move {
                log.note(&format!("{name} starts"));
                go.notified().await;
                log.note(&format!("{name} ends"));
                Ok(())
            })
        }
    }

    /// Lets every task that can go on do so.
    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn runs_one_job_at_a_time_in_a_project_and_projects_side_by_side() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let options = GitLockOptions::default;
        let first = worktrees.with_git_lock("/dev/one", options(), job(&log, "first", &go));
        let second = worktrees.with_git_lock("/dev/one", options(), job(&log, "second", &go));
        let other = worktrees.with_git_lock("/dev/two", options(), job(&log, "other", &go));
        settle().await;
        assert_eq!(log.take(), ["first starts", "other starts"]);
        go.notify_waiters();
        first.await.unwrap();
        other.await.unwrap();
        settle().await;
        assert_eq!(log.take(), ["first ends", "other ends", "second starts"]);
        go.notify_waiters();
        second.await.unwrap();
    }

    #[tokio::test]
    async fn a_job_of_the_users_passes_the_ones_in_the_background_and_equals_keep_their_order() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let at = |priority| GitLockOptions {
            priority,
            ..GitLockOptions::default()
        };
        let (user, background) = (at(GitQueuePriority::User), at(GitQueuePriority::Background));
        let _running =
            worktrees.with_git_lock("/dev/one", background.clone(), job(&log, "running", &go));
        let mut waiting = Vec::new();
        for (name, options) in [
            ("background 1", &background),
            ("user 1", &user),
            ("background 2", &background),
            ("user 2", &user),
        ] {
            waiting.push(worktrees.with_git_lock(
                "/dev/one",
                options.clone(),
                job(&log, name, &go),
            ));
        }
        for _ in 0..5 {
            settle().await;
            go.notify_waiters();
        }
        for job in waiting {
            job.await.unwrap();
        }
        let starts: Vec<String> = log
            .take()
            .into_iter()
            .filter(|line| line.ends_with("starts"))
            .collect();
        let expected = [
            "running",
            "user 1",
            "user 2",
            "background 1",
            "background 2",
        ];
        assert_eq!(starts, expected.map(|name| format!("{name} starts")));
    }

    #[tokio::test]
    async fn goes_on_after_a_job_that_fails_and_one_whose_caller_left() {
        let worktrees = real_worktrees();
        let failing = worktrees.with_git_lock("/dev/one", GitLockOptions::default(), || async {
            Err::<(), _>(WorktreeError::plain("no"))
        });
        assert_eq!(failing.await.unwrap_err().to_string(), "no");

        let runs = Arc::new(AtomicUsize::new(0));
        for _ in 0..2 {
            let runs = Arc::clone(&runs);
            drop(worktrees.with_git_lock(
                "/dev/one",
                GitLockOptions::default(),
                move || async move {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, WorktreeError>(())
                },
            ));
        }
        let last = worktrees.with_git_lock("/dev/one", GitLockOptions::default(), || async {
            Ok::<_, WorktreeError>("last")
        });
        assert_eq!(last.await.unwrap(), "last");
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_panic_reaches_the_caller_and_the_queue_goes_on() {
        let worktrees = real_worktrees();
        let panics = worktrees.with_git_lock("/dev/one", GitLockOptions::default(), || async {
            assert!(std::env::args().count() > 1000, "the job panics");
            Ok::<_, WorktreeError>(())
        });
        assert!(AssertUnwindSafe(panics).catch_unwind().await.is_err());
        let next = worktrees.with_git_lock("/dev/one", GitLockOptions::default(), || async {
            Ok::<_, WorktreeError>(7)
        });
        assert_eq!(next.await.unwrap(), 7);
    }

    #[tokio::test(start_paused = true)]
    async fn says_what_a_job_waits_for_until_it_runs() {
        let fake = fake_worktrees(crate::test_support::FaultyDisk::default());
        let worktrees = &fake.worktrees;
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let told = Log::default();
        let options = |priority, label: &str| {
            let told = told.clone();
            GitLockOptions {
                priority,
                label: Some(label.to_owned()),
                on_wait_progress: Some(Arc::new(move |progress: GitWaitProgress| {
                    let running = progress.running_label.unwrap_or_default();
                    told.note(&format!(
                        "{} {running} {}",
                        progress.jobs_ahead, progress.running_elapsed_ms
                    ));
                })),
            }
        };
        let (user, background) = (GitQueuePriority::User, GitQueuePriority::Background);
        let first =
            worktrees.with_git_lock("/dev/one", options(user, "fetch"), job(&log, "first", &go));
        settle().await;
        assert!(told.take().is_empty(), "it never waited");

        fake.clock.advance(1_200);
        let _behind = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::background("prune"),
            job(&log, "behind", &go),
        );
        let second =
            worktrees.with_git_lock("/dev/one", options(user, "add"), job(&log, "second", &go));
        let _third = worktrees.with_git_lock(
            "/dev/one",
            options(background, "sweep"),
            job(&log, "third", &go),
        );
        assert_eq!(
            told.take(),
            ["1 fetch 1200", "3 fetch 1200"],
            "a job in the background does not count for the user's"
        );

        fake.clock.advance(5_000);
        tokio::time::sleep(Duration::from_millis(5_001)).await;
        assert_eq!(told.take(), ["1 fetch 6200", "3 fetch 6200"]);

        go.notify_waiters();
        first.await.unwrap();
        settle().await;
        tokio::time::sleep(Duration::from_millis(5_001)).await;
        assert_eq!(
            told.take(),
            ["2 add 0"],
            "only the last one waits and tells"
        );
        go.notify_waiters();
        second.await.unwrap();
        worktrees.clear_git_queue("/dev/one");
        settle().await;
        told.take();
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert!(
            told.take().is_empty(),
            "a job that was called off tells nothing"
        );
    }

    #[tokio::test]
    async fn knows_whether_a_job_may_change_the_projects_folder() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let leaves = || worktrees.queue_leaves_project_folder("/dev/one");
        assert!(leaves(), "nothing runs");
        let start = |options| worktrees.with_git_lock("/dev/one", options, job(&log, "a job", &go));
        for (label, leaves_it) in LEAVES_PROJECT_FOLDER
            .iter()
            .map(|label| (*label, true))
            .chain([
                ("checkout-branch:1", false),
                ("pull-pull-request:1", false),
                ("git-op", false),
            ])
        {
            let running = start(GitLockOptions::labeled(label));
            assert_eq!(leaves(), leaves_it, "{label} runs");
            let waiting = start(GitLockOptions::background("auto-fetch"));
            assert_eq!(leaves(), leaves_it, "{label} runs, and a fetch waits");
            for done in [running, waiting] {
                settle().await;
                go.notify_one();
                done.await.unwrap();
            }
            let running = start(GitLockOptions::labeled("auto-fetch"));
            let waiting = start(GitLockOptions::background(label));
            assert_eq!(leaves(), leaves_it, "{label} waits");
            for done in [running, waiting] {
                settle().await;
                go.notify_one();
                done.await.unwrap();
            }
        }
        assert!(leaves(), "all are over");
    }

    #[tokio::test]
    async fn a_job_from_before_the_project_was_closed_hides_no_switch_of_its_branch() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let old =
            worktrees.with_git_lock("/dev/one", GitLockOptions::default(), job(&log, "old", &go));
        settle().await;
        worktrees.clear_git_queue("/dev/one");
        let go_on = Arc::new(Notify::new());
        let switching = GitLockOptions::labeled("checkout-branch:1");
        let switching = worktrees.with_git_lock("/dev/one", switching, job(&log, "switch", &go_on));
        settle().await;
        go.notify_one();
        old.await.unwrap();
        settle().await;
        assert!(!worktrees.queue_leaves_project_folder("/dev/one"));
        go_on.notify_one();
        switching.await.unwrap();
        assert!(worktrees.queue_leaves_project_folder("/dev/one"));
    }

    #[tokio::test]
    async fn a_closed_project_calls_off_what_waits_and_starts_again() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let running = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::default(),
            job(&log, "running", &go),
        );
        let waiting = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::default(),
            job(&log, "waiting", &go),
        );
        worktrees.clear_git_queue("/dev/one");
        let error = waiting.await.unwrap_err();
        assert_eq!(error.to_string(), "Git queue cleared (project closed)");
        assert!(matches!(error, WorktreeError::QueueCleared(_)));

        let next = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::default(),
            job(&log, "next", &go),
        );
        let later = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::default(),
            job(&log, "later", &go),
        );
        settle().await;
        assert_eq!(log.take(), ["running starts", "next starts"]);

        // The kept bug: the job of the closed project ends, and lets the next one of the new queue go too.
        go.notify_one();
        running.await.unwrap();
        settle().await;
        assert_eq!(log.take(), ["running ends", "later starts"]);
        go.notify_waiters();
        next.await.unwrap();
        later.await.unwrap();
    }

    #[tokio::test]
    async fn prunes_once_in_ten_minutes_and_after_what_the_user_asked_for() {
        let repository = Repository::new();
        repository.commit_file("first");
        repository.git(&["worktree", "add", "-q", "gone", "-b", "gone"]);
        std::fs::remove_dir_all(repository.at("gone")).unwrap();
        let known = || repository.git(&["worktree", "list"]).lines().count();
        let fake = fake_worktrees(crate::test_support::FaultyDisk::default());
        let worktrees = &fake.worktrees;
        fake.clock.advance(1_000);
        let go = Arc::new(Notify::new());
        let running = worktrees.with_git_lock(
            &repository.path(),
            GitLockOptions::default(),
            job(&Log::default(), "running", &go),
        );
        worktrees.schedule_background_prune(&repository.path());
        let repository_path = repository.path();
        let user = worktrees.with_git_lock(
            &repository_path.clone(),
            GitLockOptions::default(),
            move || async move {
                let list = crate::test_support::git_in(&repository_path, &["worktree", "list"]);
                Ok::<_, WorktreeError>(list.lines().count())
            },
        );
        settle().await;
        go.notify_waiters();
        running.await.unwrap();
        assert_eq!(user.await.unwrap(), 2, "the user's job was first");
        let after_the_prune = GitLockOptions::background("wait");
        let wait = |options| {
            worktrees.with_git_lock(&repository.path(), options, || async {
                Ok::<_, WorktreeError>(())
            })
        };
        wait(after_the_prune.clone()).await.unwrap();
        assert_eq!(known(), 1);

        repository.git(&["worktree", "add", "-q", "gone", "gone"]);
        std::fs::remove_dir_all(repository.at("gone")).unwrap();
        fake.clock.advance(BACKGROUND_PRUNE_COOLDOWN_MS - 1);
        worktrees.schedule_background_prune(&repository.path());
        wait(after_the_prune.clone()).await.unwrap();
        assert_eq!(known(), 2);
        fake.clock.advance(1);
        worktrees.schedule_background_prune(&repository.path());
        wait(after_the_prune).await.unwrap();
        assert_eq!(known(), 1);
    }

    /// Notes who is running when it goes away.
    struct Watcher(Worktrees, Log);

    impl Drop for Watcher {
        fn drop(&mut self) {
            let queues = lock(&self.0.git_queues().0);
            let running = queues
                .projects
                .get("/dev/one")
                .and_then(|queue| queue.running.as_ref());
            self.1
                .note(running.map_or("nothing", |running| &running.label));
        }
    }

    /// So a caller that asks for the next job finds the queue as the last one left it.
    #[tokio::test]
    async fn the_next_job_has_its_turn_before_the_caller_hears() {
        let worktrees = real_worktrees();
        let log = Log::default();
        let watcher = Watcher(worktrees.clone(), log.clone());
        // Nobody waits for it, and so the answer goes away where the caller would have it.
        drop(
            worktrees.with_git_lock("/dev/one", GitLockOptions::labeled("first"), || async {
                Ok::<_, WorktreeError>(watcher)
            }),
        );
        let options = GitLockOptions::labeled("second");
        let second =
            worktrees.with_git_lock("/dev/one", options, || async { Ok::<_, WorktreeError>(()) });
        second.await.unwrap();
        assert_eq!(log.take(), ["second"]);
    }

    /// The job ahead ends while the first word of waiting is told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tells_of_waiting_only_before_the_job_starts() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let first = worktrees.with_git_lock(
            "/dev/one",
            GitLockOptions::default(),
            job(&log, "first", &go),
        );
        let (told, release) = (log.clone(), Arc::clone(&go));
        let options = GitLockOptions {
            on_wait_progress: Some(Arc::new(move |_| {
                release.notify_one();
                std::thread::sleep(Duration::from_millis(50));
                told.note("told");
            })),
            ..GitLockOptions::default()
        };
        let second = worktrees.with_git_lock("/dev/one", options, job(&log, "second", &go));
        first.await.unwrap();
        go.notify_one();
        second.await.unwrap();
        let log = log.take();
        let place = |line: &str| log.iter().position(|known| known == line).unwrap();
        assert!(place("told") < place("second starts"), "{log:?}");
    }

    #[test]
    fn only_windows_takes_two_cases_for_one_project() {
        assert_eq!(queue_key(Platform::Windows, r"C:\Dev\One"), r"c:\dev\one");
        assert_eq!(queue_key(Platform::Linux, "/Dev/One"), "/Dev/One");
    }

    #[tokio::test]
    async fn a_job_of_a_closed_project_leaves_the_name_of_the_one_that_runs_there_now() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let running = || {
            let queues = lock(&worktrees.git_queues().0);
            let running = queues
                .projects
                .get("/dev/one")
                .and_then(|queue| queue.running.as_ref());
            running.map(|running| running.label.clone())
        };
        let labeled = GitLockOptions::labeled;
        let old = worktrees.with_git_lock("/dev/one", labeled("old"), job(&log, "old", &go));
        settle().await;
        worktrees.clear_git_queue("/dev/one");
        let new = worktrees.with_git_lock("/dev/one", labeled("new"), job(&log, "new", &go));
        settle().await;
        go.notify_one();
        old.await.unwrap();
        assert_eq!(running().as_deref(), Some("new"));
        go.notify_one();
        new.await.unwrap();
        assert_eq!(running(), None);
    }

    /// Its timer rang while the job began, so what it would tell is over.
    #[test]
    fn a_job_that_began_tells_no_more_of_waiting() {
        let told = Log::default();
        let noted = told.clone();
        let on_progress: OnWaitProgress = Arc::new(move |_| noted.note("told"));
        let progress = GitWaitProgress {
            jobs_ahead: 1,
            running_label: None,
            running_elapsed_ms: 0,
        };
        let started = Mutex::new(false);
        let tell = || tell_unless_started(Some(&started), &on_progress, progress.clone());
        tell();
        *started.lock().unwrap() = true;
        tell();
        assert_eq!(told.take(), ["told"]);
    }

    #[tokio::test]
    async fn only_a_job_that_waits_has_something_ahead_of_it() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let options = GitLockOptions::default;
        let running = worktrees.with_git_lock("/dev/one", options(), job(&log, "one", &go));
        let waiting = worktrees.with_git_lock("/dev/one", options(), job(&log, "two", &go));
        let ahead = |key: &str, id| {
            let progress = worktrees.progress_of_waiting(key, id, GitQueuePriority::User);
            progress.map(|progress| progress.jobs_ahead)
        };
        let ids: Vec<u64> = {
            let queues = lock(&worktrees.git_queues().0);
            let jobs = &queues.projects["/dev/one"].waiting;
            jobs.iter().map(|job| job.id).collect()
        };
        assert_eq!(ids.len(), 1);
        assert_eq!(ahead("/dev/one", ids[0]), Some(1));
        assert_eq!(ahead("/dev/one", ids[0] + 100), None);
        assert_eq!(ahead("/dev/two", ids[0]), None);
        for done in [running, waiting] {
            settle().await;
            go.notify_one();
            done.await.unwrap();
        }
        assert_eq!(ahead("/dev/one", ids[0]), None);
    }

    #[tokio::test(start_paused = true)]
    async fn writes_what_runs_and_how_long_it_takes() {
        let fake = fake_worktrees(FaultyDisk::default());
        let worktrees = &fake.worktrees;
        let app_log = AppLog::listen();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let labeled = GitLockOptions::labeled;
        let slow = worktrees.with_git_lock("/dev/one", labeled("slow"), job(&log, "slow", &go));
        let next = worktrees.with_git_lock("/dev/one", labeled("next"), job(&log, "next", &go));
        settle().await;
        app_log.assert_has("INFO [GIT_QUEUE] start slow (waited 0ms, 0 waiting)");
        for (seconds, line) in [
            (15, "INFO [GIT_QUEUE] slow still running (15s, 1 waiting)"),
            (45, "WARN [GIT_QUEUE] slow still running (60s, 1 waiting)"),
        ] {
            app_log.take();
            fake.clock.advance(seconds * 1000);
            tokio::time::sleep(Duration::from_millis(15_001)).await;
            assert_eq!(app_log.take(), [line]);
        }
        // Its project closes, and what ran goes on.
        worktrees.clear_git_queue("/dev/one");
        assert!(next.await.is_err());
        app_log.take();
        // It opens again, and who waits there does not wait for the old job.
        for label in ["new", "behind"] {
            let work = || async { std::future::pending::<Result<(), WorktreeError>>().await };
            drop(worktrees.with_git_lock("/dev/one", labeled(label), work));
        }
        assert_eq!(worktrees.waiting_git_jobs("/dev/one"), 1);
        tokio::time::sleep(Duration::from_millis(15_001)).await;
        app_log.assert_has("WARN [GIT_QUEUE] slow still running (60s, 0 waiting)");
        go.notify_one();
        slow.await.unwrap();
        let lines = app_log.take_with_times();
        let done = "INFO [GIT_QUEUE] done slow in 60000ms";
        assert!(lines.iter().any(|line| line == done), "{lines:#?}");
    }

    /// Else each job that waited would leave a timer that rings for as long as the app runs.
    #[tokio::test]
    async fn the_timer_of_a_job_goes_with_its_time_in_line() {
        let worktrees = real_worktrees();
        let (log, go) = (Log::default(), Arc::new(Notify::new()));
        let on_progress: OnWaitProgress = Arc::new(|_| {});
        let options = || GitLockOptions {
            on_wait_progress: Some(Arc::clone(&on_progress)),
            ..GitLockOptions::default()
        };
        let lock =
            |label, options| worktrees.with_git_lock("/dev/one", options, job(&log, label, &go));
        let first = lock("first", GitLockOptions::default());
        let (second, third) = (lock("second", options()), lock("third", options()));
        assert_eq!(Arc::strong_count(&on_progress), 3);
        settle().await;
        go.notify_one();
        first.await.unwrap();
        settle().await;
        assert_eq!(Arc::strong_count(&on_progress), 2, "the second runs");
        worktrees.clear_git_queue("/dev/one");
        assert!(third.await.is_err());
        settle().await;
        assert_eq!(Arc::strong_count(&on_progress), 1, "nobody waits");
        go.notify_one();
        second.await.unwrap();
    }

    #[tokio::test]
    async fn a_prune_in_the_background_only_writes_how_it_went() {
        let repository = Repository::new();
        let project = repository.path();
        let wait = async |worktrees: &Worktrees| {
            let options = GitLockOptions::background("wait");
            let done =
                worktrees.with_git_lock(&project, options, || async { Ok::<_, WorktreeError>(()) });
            done.await.unwrap();
            settle().await;
        };
        let app_log = AppLog::listen();
        let worktrees = real_worktrees();
        worktrees.schedule_background_prune(&project);
        wait(&worktrees).await;
        app_log.assert_has(&format!(
            "INFO [WORKTREE] Background prune completed for {project}"
        ));

        let programs = Programs::without(|command| command.contains("worktree prune"));
        let disk = FaultyDisk::default();
        let nowhere = fake_worktrees_starting(programs, Platform::current(), disk).worktrees;
        nowhere.schedule_background_prune(&project);
        wait(&nowhere).await;
        app_log.assert_has("WARN [WORKTREE] Background prune failed (non-fatal): spawn git ENOENT");
    }
}
