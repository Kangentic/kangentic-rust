//! `git-fetch-scheduler.ts`: fetches the remotes of the project the user is in, when it opens, and with
//! `git.autoFetch` on again 5 minutes after its last full fetch.
//!
//! Whoever made that fetch, it counts. One that failed leaves no mark, so the scheduler's own last try counts
//! too, or a repository with no network would be asked on every tick. It only fetches, and never merges.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_diagnostics::logs::project_log::{ProjectLogTarget, with_project_log};
use kangentic_git_core::error::Cause;
use kangentic_shared_types::Project;
use tokio::task::AbortHandle;

use crate::git::git_queue::{GitLockOptions, GitQueueClearedError};
use crate::worktrees::{Worktrees, lock};

const AUTO_FETCH_INTERVAL_MS: i64 =
    kangentic_shared_domain::git::AUTO_FETCH_INTERVAL_MS.cast_signed();

/// What the scheduler asks of the app.
pub trait AutoFetchApp: Send + Sync {
    /// `context.currentProjectId`
    fn current_project_id(&self) -> Option<String>;

    /// `git.autoFetch` of the settings that hold for this project.
    ///
    /// # Errors
    /// When the settings cannot be read, which is a defect.
    fn is_auto_fetch_on(&self, project_path: &str) -> Result<bool, Cause>;
}

#[derive(Default)]
struct State {
    /// The one that waits, or that asks when the last fetch was.
    timer: Option<AbortHandle>,
    active_project_id: Option<String>,
    /// When it last began a sweep.
    last_attempt_at: i64,
    /// One more with every stop, so that a tick from before one knows.
    generation: u64,
}

impl State {
    fn stop(&mut self) {
        self.generation += 1;
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
        self.active_project_id = None;
    }
}

struct Inner {
    worktrees: Worktrees,
    app: Arc<dyn AutoFetchApp>,
    state: Mutex<State>,
}

/// `gitFetchScheduler`. A clone is the same one.
#[derive(Clone)]
pub struct GitFetchScheduler(Arc<Inner>);

impl GitFetchScheduler {
    /// One for the whole app.
    #[must_use]
    pub fn new(worktrees: Worktrees, app: Arc<dyn AutoFetchApp>) -> Self {
        Self(Arc::new(Inner {
            worktrees,
            app,
            state: Mutex::default(),
        }))
    }

    /// `startForProject(context, project)`: called when a project opens, and when its settings change.
    pub fn start_for_project(&self, project: &Project) {
        let project = Arc::new(project.clone());
        let generation = {
            let mut state = lock(&self.0.state);
            state.stop();
            state.active_project_id = Some(project.id.clone());
            state.generation
        };
        let (scheduler, swept) = (self.clone(), Arc::clone(&project));
        tokio::spawn(async move { scheduler.sweep(&swept, None) });
        if self.is_auto_fetch_on(&project.path) {
            self.arm(project, generation, AUTO_FETCH_INTERVAL_MS);
        }
    }

    /// `stop(projectId)`: of any project, or only when it is this one's turn.
    pub fn stop(&self, project_id: Option<&str>) {
        let mut state = lock(&self.0.state);
        if project_id.is_some() && project_id != state.active_project_id.as_deref() {
            return;
        }
        state.stop();
    }

    fn is_auto_fetch_on(&self, project_path: &str) -> bool {
        self.0
            .app
            .is_auto_fetch_on(project_path)
            .unwrap_or_else(|error| {
                let reporter = self.0.worktrees.git().worktree_reporter();
                let tags = [("stage", "auto_fetch_config")];
                crate::error::report(reporter, &*error, &tags, &[], ReportLevel::Error);
                false
            })
    }

    /// `sweep(context, project)`. The one of a tick gives its generation, and stays out after a stop.
    fn sweep(&self, project: &Project, generation: Option<u64>) {
        let inner = &self.0;
        if inner.app.current_project_id().as_ref() != Some(&project.id) {
            return;
        }
        let now = inner.worktrees.now_ms();
        {
            let mut state = lock(&inner.state);
            if generation.is_some_and(|generation| generation != state.generation) {
                return;
            }
            state.last_attempt_at = now;
        }
        let (worktrees, path) = (inner.worktrees.clone(), project.path.clone());
        let work = async move {
            let git = worktrees.git().clone();
            let checked = path.clone();
            // Nobody asked for this fetch, so it may never ask for a password.
            let fetch = move || async move {
                git.fetch_all_remotes_if_stale(&checked, true).await;
                Ok::<_, GitQueueClearedError>(())
            };
            let options = GitLockOptions::background("auto-fetch");
            if let Err(error) = worktrees.with_git_lock(&path, options, fetch).await {
                tracing::error!("[auto-fetch] sweep failed: {error}");
            }
        };
        tokio::spawn(with_project_log(
            ProjectLogTarget::new(&project.name, None),
            work,
        ));
    }

    fn arm(&self, project: Arc<Project>, generation: u64, delay_ms: i64) {
        let mut state = lock(&self.0.state);
        if state.generation != generation {
            return;
        }
        let scheduler = self.clone();
        let delay = Duration::from_millis(u64::try_from(delay_ms).unwrap_or_default());
        let timer = tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            scheduler.tick(project, generation).await;
        });
        state.timer = Some(timer.abort_handle());
    }

    /// `tick(context, project)`: fetches, or sleeps on when another did.
    async fn tick(&self, project: Arc<Project>, generation: u64) {
        {
            let mut state = lock(&self.0.state);
            if state.generation != generation {
                return;
            }
            // From here a stop is seen by its generation.
            state.timer = None;
        }
        let git = self.0.worktrees.git();
        let last_fetch_at = git.last_all_remotes_fetch_at(&project.path).await;
        let last_attempt_at = {
            let state = lock(&self.0.state);
            if state.generation != generation {
                return;
            }
            state.last_attempt_at
        };
        let due_at = last_fetch_at.unwrap_or(0).max(last_attempt_at) + AUTO_FETCH_INTERVAL_MS;
        let wait = due_at - self.0.worktrees.now_ms();
        if wait > 0 {
            self.arm(project, generation, wait);
            return;
        }
        self.sweep(&project, Some(generation));
        self.arm(project, generation, AUTO_FETCH_INTERVAL_MS);
    }
}

/// The cases of `tests/unit/git-fetch-scheduler.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWorktrees, Log, Said, ScriptedRemote, fake_worktrees_at_host};
    use kangentic_diagnostics::logs::project_log::current_project_log;
    use kangentic_git_core::error::PlainError;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MINUTE: i64 = 60_000;

    #[derive(Default)]
    struct App {
        current: Mutex<String>,
        is_on: AtomicBool,
        is_broken: AtomicBool,
    }

    impl AutoFetchApp for App {
        fn current_project_id(&self) -> Option<String> {
            Some(self.current.lock().unwrap().clone())
        }

        fn is_auto_fetch_on(&self, _project_path: &str) -> Result<bool, Cause> {
            if self.is_broken.load(Ordering::SeqCst) {
                return Err(Arc::new(PlainError::new("broken")));
            }
            Ok(self.is_on.load(Ordering::SeqCst))
        }
    }

    type Hook = Box<dyn FnOnce() + Send>;

    struct Fixture {
        fake: FakeWorktrees,
        remote: Arc<ScriptedRemote>,
        app: Arc<App>,
        scheduler: GitFetchScheduler,
        seen: Mutex<usize>,
        /// Runs once, while git is asked which repository this is.
        while_asked: Arc<Mutex<Option<Hook>>>,
    }

    impl Fixture {
        /// The project `p1` is the current one. Its fetches work, or never do.
        fn new(is_on: bool, works: bool) -> Self {
            let while_asked: Arc<Mutex<Option<Hook>>> = Arc::default();
            let hook = Arc::clone(&while_asked);
            let remote = ScriptedRemote::playing(move |line| {
                if line.contains("rev-parse") {
                    let hook = hook.lock().unwrap().take();
                    if let Some(hook) = hook {
                        hook();
                    }
                    Said::Prints(".git\n".to_owned())
                } else if works {
                    Said::Prints(String::new())
                } else {
                    Said::Refuses
                }
            });
            let fake = fake_worktrees_at_host(&remote);
            fake.clock.advance(1_000 * MINUTE);
            let app = Arc::new(App::default());
            "p1".clone_into(&mut app.current.lock().unwrap());
            app.is_on.store(is_on, Ordering::SeqCst);
            let scheduler = GitFetchScheduler::new(fake.worktrees.clone(), Arc::clone(&app) as _);
            Self {
                fake,
                remote,
                app,
                scheduler,
                seen: Mutex::default(),
                while_asked,
            }
        }

        fn project(&self, id: &str) -> Project {
            let path = self.fake.host_folder(id);
            let project = serde_json::json!({
                "id": id, "name": id, "path": path, "github_url": null, "default_agent": "claude",
                "default_model": null, "default_effort": null, "group_id": null, "position": 0,
                "last_opened": "", "created_at": ""
            });
            serde_json::from_value(project).unwrap()
        }

        /// Starts, and lets the first sweep go.
        async fn start(&self, id: &str) {
            self.scheduler.start_for_project(&self.project(id));
            self.wait(0).await;
        }

        /// Lets time go by, a second at a time.
        async fn wait(&self, milliseconds: i64) {
            for _ in 0..milliseconds / 1_000 {
                self.fake.clock.advance(1_000);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        /// How many sweeps there were since the last look.
        fn sweeps(&self) -> usize {
            let asked = self.remote.asked();
            let all = asked
                .iter()
                .filter(|line| line.contains("fetch --all"))
                .count();
            let mut seen = self.seen.lock().unwrap();
            all - std::mem::replace(&mut *seen, all)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sweeps_at_once_and_every_five_minutes_after() {
        for works in [true, false] {
            let fixture = Fixture::new(true, works);
            fixture.start("p1").await;
            assert_eq!(fixture.sweeps(), 1);
            fixture.wait(5 * MINUTE - 1_000).await;
            assert_eq!(fixture.sweeps(), 0);
            fixture.wait(1_000).await;
            assert_eq!(fixture.sweeps(), 1);
            fixture.wait(5 * MINUTE).await;
            assert_eq!(fixture.sweeps(), 1);
        }
    }

    /// The count before a move that throws work away asks for this fetch, and a computer that is offline must not
    /// hold it up.
    #[tokio::test]
    async fn git_has_five_seconds_for_each_step_of_a_fetch() {
        let fixture = Fixture::new(false, true);
        let path = fixture.project("p1").path;
        let git = fixture.fake.worktrees.git();
        git.fetch_all_remotes_if_stale(&path, false).await;
        assert_eq!(fixture.sweeps(), 1);
        let limit = Some(Duration::from_secs(5));
        assert_eq!(fixture.remote.timeouts(), [limit; 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_sweep_logs_names_its_project() {
        let fixture = Fixture::new(false, true);
        let seen: Arc<Mutex<Option<ProjectLogTarget>>> = Arc::default();
        let noted = Arc::clone(&seen);
        // This runs where git does, inside the queue's own task.
        *fixture.while_asked.lock().unwrap() = Some(Box::new(move || {
            *noted.lock().unwrap() = current_project_log()
        }));
        fixture.start("p1").await;
        assert_eq!(
            *seen.lock().unwrap(),
            Some(ProjectLogTarget::new("p1", None))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn with_the_switch_off_it_sweeps_once() {
        let fixture = Fixture::new(false, true);
        fixture.start("p1").await;
        fixture.wait(20 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1);
        assert!(fixture.fake.reports.all().is_empty());

        fixture.app.is_broken.store(true, Ordering::SeqCst);
        fixture.start("p1").await;
        fixture.wait(20 * MINUTE).await;
        assert_eq!(
            fixture.sweeps(),
            1,
            "settings that cannot be read count as off"
        );
        let report = "stage=auto_fetch_config source=git_worktree error_name=Error error";
        assert_eq!(fixture.fake.reports.all(), [report]);
    }

    /// The user turns it off, and the settings start the project again.
    #[tokio::test(start_paused = true)]
    async fn turned_off_while_it_waits_it_fetches_no_more() {
        let fixture = Fixture::new(true, true);
        fixture.start("p1").await;
        fixture.wait(4 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1);
        fixture.app.is_on.store(false, Ordering::SeqCst);
        fixture.start("p1").await;
        fixture.wait(11 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1, "the one of the start");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_ends_only_the_project_it_names() {
        let fixture = Fixture::new(true, true);
        fixture.start("p1").await;
        fixture.wait(5 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 2);
        fixture.scheduler.stop(Some("other"));
        fixture.wait(5 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1);
        fixture.scheduler.stop(Some("p1"));
        fixture.wait(15 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 0);

        fixture.start("p1").await;
        fixture.scheduler.stop(None);
        fixture.sweeps();
        fixture.wait(15 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn another_project_takes_over_and_one_that_is_not_current_is_skipped() {
        let fixture = Fixture::new(true, true);
        fixture.start("p1").await;
        fixture.wait(5 * MINUTE).await;
        fixture.sweeps();
        "p2".clone_into(&mut fixture.app.current.lock().unwrap());
        fixture.start("p2").await;
        fixture.wait(5 * MINUTE).await;
        assert_eq!(
            fixture.sweeps(),
            2,
            "the one at once, and the first tick of p2 alone"
        );

        "elsewhere".clone_into(&mut fixture.app.current.lock().unwrap());
        fixture.wait(15 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn counts_from_the_last_fetch_whoever_made_it() {
        let fixture = Fixture::new(true, true);
        fixture.start("p1").await;
        fixture.wait(3 * MINUTE).await;
        let path = fixture.project("p1").path;
        fixture
            .fake
            .worktrees
            .git()
            .fetch_all_remotes_if_stale(&path, false)
            .await;
        assert_eq!(fixture.sweeps(), 2);
        fixture.wait(5 * MINUTE - 1_000).await;
        assert_eq!(fixture.sweeps(), 0);
        fixture.wait(1_000).await;
        assert_eq!(fixture.sweeps(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn wakes_short_of_the_interval_and_sleeps_on() {
        let fixture = Fixture::new(true, false);
        fixture.start("p1").await;
        fixture.fake.clock.advance(-1_000);
        fixture.wait(5 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1);
        fixture.wait(1_000).await;
        assert_eq!(fixture.sweeps(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tick_from_before_a_restart_does_nothing() {
        let fixture = Fixture::new(true, true);
        let project = Arc::new(fixture.project("p1"));
        fixture.start("p1").await;
        fixture.sweeps();
        fixture.app.is_on.store(false, Ordering::SeqCst);
        fixture.fake.clock.advance(50 * MINUTE);
        let (scheduler, restarted) = (fixture.scheduler.clone(), Arc::clone(&project));
        *fixture.while_asked.lock().unwrap() =
            Some(Box::new(move || scheduler.start_for_project(&restarted)));
        fixture.scheduler.tick(project, 1).await;
        assert!(
            fixture.while_asked.lock().unwrap().is_none(),
            "the restart was in the middle of the tick"
        );
        assert!(lock(&fixture.scheduler.0.state).timer.is_none());
        fixture.wait(15 * MINUTE).await;
        assert_eq!(fixture.sweeps(), 1, "the restart's own");
    }

    /// A sweep and a timer from before a stop, which come late.
    #[tokio::test(start_paused = true)]
    async fn what_comes_after_a_stop_neither_fetches_nor_starts_a_timer() {
        let fixture = Fixture::new(false, true);
        fixture.start("p1").await;
        fixture.sweeps();
        let generation = lock(&fixture.scheduler.0.state).generation;
        let project = fixture.project("p1");
        fixture.fake.clock.advance(50 * MINUTE);
        fixture.scheduler.sweep(&project, Some(generation - 1));
        fixture.wait(0).await;
        assert_eq!(fixture.sweeps(), 0);
        let project = Arc::new(project);
        let arm = |generation| fixture.scheduler.arm(Arc::clone(&project), generation, 1);
        arm(generation - 1);
        assert!(lock(&fixture.scheduler.0.state).timer.is_none());
        arm(generation);
        assert!(lock(&fixture.scheduler.0.state).timer.is_some());
        fixture.scheduler.sweep(&project, Some(generation));
        fixture.wait(0).await;
        assert_eq!(fixture.sweeps(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fetch_that_waits_when_its_project_closes_is_only_noted() {
        let fixture = Fixture::new(false, true);
        let log = Log::listen();
        let worktrees = &fixture.fake.worktrees;
        let path = fixture.project("p1").path;
        let (go, waits) = tokio::sync::oneshot::channel::<()>();
        let running = worktrees.with_git_lock(&path, GitLockOptions::default(), || async {
            let _ = waits.await;
            Ok::<_, GitQueueClearedError>(())
        });
        fixture.start("p1").await;
        worktrees.clear_git_queue(&path);
        fixture.wait(0).await;
        log.assert_has("ERROR [auto-fetch] sweep failed: Git queue cleared (project closed)");
        assert_eq!(fixture.sweeps(), 0);
        go.send(()).unwrap();
        running.await.unwrap();
    }
}
