//! The app's worktrees and git, behind the traits of `outside.rs`.

use std::future::poll_fn;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_git_core::history::base_ref::{BaseRef, KnownTips};
use kangentic_git_core::process::fetch_throttle::{
    FetchIfStaleOutcome, FetchOptions, FetchedBranch,
};
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_worktrees::create::spare_worktree::{
    SpareClaim, SpareProjectHooks, SpareWorktreePool,
};
use kangentic_git_worktrees::git::git_queue::{
    GitLockOptions, GitQueueClearedError, GitWaitProgress,
};
use kangentic_git_worktrees::worktree_manager::{
    CreationOptions, EnsureWorktreeResult, WorktreeGitConfig, WorktreeManager, WorktreeSetup,
    WorktreeSkip,
};
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_shared_types::Task;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::outside::{
    BranchPlace, Creation, EarlyStart, Held, LockRequest, OnProgress, ProjectWorktrees,
    SpareClaims, SpareRequest, TakenSpare, TaskWorktrees, Told, Work, place_one_by_one,
};

/// How long the count of the commits between a branch and its base may take.
pub(crate) const BRIEF: Duration = Duration::from_secs(5);

enum Telling {
    Progress(String),
    Fetch(FetchIfStaleOutcome),
    OwnFolder,
}

impl Told {
    fn tell(&self, telling: &Telling) {
        match telling {
            Telling::Progress(phase) => {
                if let Some(on_progress) = &self.on_progress {
                    on_progress(phase);
                }
            }
            Telling::Fetch(outcome) => {
                if let Some(on_fetch_outcome) = &self.on_fetch_outcome {
                    on_fetch_outcome(outcome);
                }
            }
            Telling::OwnFolder => {
                if let Some(on_own_folder) = &self.on_own_folder {
                    on_own_folder();
                }
            }
        }
    }

    /// Runs `work`, and tells here what it tells on its own thread.
    async fn while_told<Answer>(
        &self,
        work: impl AsyncFnOnce(CreationOptions<'_>) -> Answer,
    ) -> Answer {
        let (sender, messages) = unbounded_channel();
        let progress = |phase: &str| send(&sender, Telling::Progress(phase.to_owned()));
        let fetched =
            |outcome: &FetchIfStaleOutcome| send(&sender, Telling::Fetch(outcome.clone()));
        let own_folder = || send(&sender, Telling::OwnFolder);
        let options = CreationOptions {
            on_progress: Some(&progress),
            signal: self.signal.as_ref(),
            on_fetch_outcome: Some(&fetched),
            on_own_folder: Some(&own_folder),
            ..CreationOptions::default()
        };
        relayed(messages, |telling| self.tell(&telling), work(options)).await
    }
}

/// Nobody may listen any more.
fn send<Message>(sender: &UnboundedSender<Message>, message: Message) {
    let _ = sender.send(message);
}

/// Waits for `work`. Every message is heard in its order, and before the answer.
async fn relayed<Message, Answer>(
    mut messages: UnboundedReceiver<Message>,
    hear: impl Fn(Message),
    work: impl Future<Output = Answer>,
) -> Answer {
    let mut work = pin!(work);
    poll_fn(|context| {
        let mut hear_all = |context: &mut Context<'_>| {
            while let Poll::Ready(Some(message)) = messages.poll_recv(context) {
                hear(message);
            }
        };
        hear_all(context);
        let answer = work.as_mut().poll(context);
        hear_all(context);
        answer
    })
    .await
}

impl TaskWorktrees for Worktrees {
    fn is_on_host(&self, project_path: &str) -> bool {
        self.remote_worktree_backend_for(project_path).is_some()
    }

    fn is_creation_in_flight(&self, worktree_path: &str) -> bool {
        self.is_worktree_creation_in_flight(worktree_path)
    }

    fn run_creation(
        &self,
        worktree_path: &str,
        signal: Option<CancellationToken>,
        creation: Creation,
    ) -> Work<'static, EarlyStart> {
        let (worktrees, worktree_path) = (self.clone(), worktree_path.to_owned());
        Box::pin(async move {
            worktrees
                .run_worktree_creation(&worktree_path, signal.as_ref(), creation)
                .await
        })
    }

    fn register_background_setup(
        &self,
        worktree_path: &str,
        controller: CancellationToken,
    ) -> Held {
        Box::new(Self::register_background_setup(
            self,
            worktree_path,
            controller,
        ))
    }

    fn avoid_folder_of_another_task<'a>(
        &'a self,
        task: &'a mut Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::avoid_folder_of_another_task(self, task, project_path))
    }

    fn prepare_stale_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
        on_progress: Option<OnProgress>,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(async move {
            let told = Told {
                on_progress,
                ..Told::default()
            };
            let preparing = async |options: CreationOptions<'_>| {
                self.prepare_stale_worktree_for_creation(
                    task,
                    project_path,
                    worktrees_enabled,
                    options.on_progress,
                )
                .await
            };
            told.while_told(preparing).await;
        })
    }

    fn manager<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn ProjectWorktrees>> {
        Box::pin(async move {
            let manager = Self::manager(self, project_path).await?;
            Ok(Rc::new(manager) as Rc<dyn ProjectWorktrees>)
        })
    }

    fn lock(&self, project_path: &str, request: LockRequest) -> Work<'static, Held> {
        let (sender, messages) = unbounded_channel::<GitWaitProgress>();
        let on_wait_progress = request.on_wait_progress;
        let options = GitLockOptions {
            priority: request.priority,
            label: Some(request.label),
            on_wait_progress: on_wait_progress
                .is_some()
                .then(|| Arc::new(move |progress| send(&sender, progress)) as Arc<_>),
        };
        let (start, started) = oneshot::channel::<()>();
        let (end, ended) = oneshot::channel::<()>();
        // The job runs whether or not its answer is waited for, and its place in line is taken now.
        drop(
            self.with_git_lock(project_path, options, move || async move {
                if start.send(()).is_ok() {
                    // An answer that is dropped ends it too.
                    let _ = ended.await;
                }
                Ok::<(), WorktreeError>(())
            }),
        );
        let hear = move |progress| {
            if let Some(on_wait_progress) = &on_wait_progress {
                on_wait_progress(progress);
            }
        };
        Box::pin(async move {
            // A line that is cleared drops the job, and `start` with it.
            relayed(messages, hear, started)
                .await
                .map_err(|_| GitQueueClearedError)?;
            Ok(Box::new(end) as Held)
        })
    }

    fn is_git_repo<'a>(&'a self, project_path: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.git().is_git_repo(project_path))
    }

    fn has_commits<'a>(&'a self, project_path: &'a str) -> Work<'a, bool> {
        Box::pin(async move { Ok(self.git().has_commits(project_path).await?) })
    }

    fn classify_base_ref<'a>(
        &'a self,
        project_path: &'a str,
        base: &'a str,
    ) -> LocalBoxFuture<'a, BaseRef> {
        Box::pin(self.git().classify_base_ref(project_path, base))
    }

    fn fetch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
        signal: Option<CancellationToken>,
    ) -> LocalBoxFuture<'a, FetchedBranch> {
        let options = FetchOptions {
            signal,
            non_interactive: false,
        };
        Box::pin(self.git().fetch_if_stale(project_path, branch, options))
    }

    fn place_of_branch<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, BranchPlace> {
        Box::pin(async move {
            if self.is_on_host(project_path) {
                return place_one_by_one(self, project_path, branch).await;
            }
            let on_origin = format!("origin/{branch}");
            let refs = Self::git(self).ref_reader(project_path);
            refs.read_ahead(vec![branch.to_owned(), on_origin.clone()])
                .await;
            if refs.id_of(branch).await.is_some() {
                BranchPlace::Here
            } else if refs.id_of(&on_origin).await.is_some() {
                BranchPlace::OnOrigin
            } else {
                BranchPlace::Nowhere
            }
        })
    }

    fn ref_resolves_locally<'a>(
        &'a self,
        project_path: &'a str,
        reference: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.git().ref_resolves_locally(project_path, reference))
    }

    fn preferred_start_point<'a>(
        &'a self,
        project_path: &'a str,
        name: &'a str,
        local_sha: Option<String>,
    ) -> LocalBoxFuture<'a, Option<String>> {
        let known = KnownTips {
            local_sha: Some(local_sha),
            remote_sha: None,
        };
        Box::pin(
            self.git()
                .preferred_branch_start_point(project_path, name, known),
        )
    }

    fn git<'a>(&'a self, project_path: &'a str, args: &'a [&'a str]) -> Work<'a, String> {
        Box::pin(async move {
            let git = Self::git(self).git_at(project_path).await?;
            Ok(git.raw(args).await?)
        })
    }

    fn git_briefly<'a>(
        &'a self,
        worktree_path: &'a str,
        args: &'a [&'a str],
        signal: Option<CancellationToken>,
    ) -> Work<'a, String> {
        Box::pin(async move {
            let options = GitSpawnOptions {
                signal,
                ..GitSpawnOptions::within(BRIEF)
            };
            let run = Self::git(self).run_git_with_timeout(worktree_path, args, options);
            Ok(run.await?.stdout)
        })
    }
}

impl ProjectWorktrees for WorktreeManager {
    fn skip_out_of_turn<'a>(
        &'a self,
        task: &'a Task,
        worktrees_enabled: bool,
    ) -> LocalBoxFuture<'a, Option<WorktreeSkip>> {
        Box::pin(Self::skip_out_of_turn(self, task, worktrees_enabled))
    }

    fn ensure<'a>(
        &'a self,
        task: &'a Task,
        config: &'a WorktreeGitConfig,
        told: Told,
    ) -> Work<'a, EnsureWorktreeResult> {
        Box::pin(async move {
            told.while_told(async |options: CreationOptions<'_>| {
                self.ensure_worktree(task, config, options).await
            })
            .await
        })
    }

    fn set_up<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            told.while_told(async |options: CreationOptions<'_>| {
                self.set_up_worktree(worktree_path, setup, options).await
            })
            .await
        })
    }

    fn prepare_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            self.prepare_worktree_files(worktree_path, setup, signal.as_ref())
                .await
        })
    }

    fn copy_files<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        signal: Option<CancellationToken>,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            self.copy_worktree_files(worktree_path, setup, signal.as_ref())
                .await
        })
    }

    fn link_folders<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::link_folders(self, worktree_path, &setup.link_folders))
    }

    fn run_init_script<'a>(
        &'a self,
        worktree_path: &'a str,
        setup: &'a WorktreeSetup,
        told: Told,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            told.while_told(async |options: CreationOptions<'_>| {
                self.run_worktree_init_script(worktree_path, setup.init_script.as_deref(), options)
                    .await
            })
            .await
        })
    }

    fn checkout_branch<'a>(&'a self, branch_name: &'a str) -> Work<'a, ()> {
        Box::pin(Self::checkout_branch(self, branch_name))
    }
}

impl SpareClaims for SpareWorktreePool {
    fn claim(&self, request: SpareRequest) -> Work<'static, Option<TakenSpare>> {
        let (pool, told) = (self.clone(), request.told);
        let (sender, messages) = unbounded_channel();
        let fetched = sender.clone();
        let hooks = request.hooks;
        let claim = SpareClaim {
            project_path: request.project_path,
            task_id: request.task_id,
            task_title: request.task_title,
            worktree_path: request.worktree_path,
            inputs: request.inputs,
            referenced_folders: Arc::new(move || hooks.referenced_folders()),
            signal: told.signal.clone(),
            on_progress: Some(Arc::new(move |phase: &str| {
                send(&sender, Telling::Progress(phase.to_owned()));
            })),
            on_fetch_outcome: Some(Arc::new(move |outcome: &FetchIfStaleOutcome| {
                send(&fetched, Telling::Fetch(outcome.clone()));
            })),
        };
        Box::pin(async move {
            let claiming = async { Self::claim(&pool, claim).await };
            let claimed = relayed(messages, |telling| told.tell(&telling), claiming).await?;
            Ok(claimed.map(|claimed| TakenSpare {
                result: claimed.result,
                hold: Box::new(claimed.hold),
                build_install_ms: claimed.build_install_ms,
            }))
        })
    }

    fn discard<'a>(&'a self, project_path: &'a str, worktree_path: &'a str) -> Work<'a, ()> {
        Box::pin(Self::discard(self, project_path, worktree_path))
    }

    fn yield_builds(&self) {
        Self::yield_builds(self);
    }

    fn note_catch_up<'a>(
        &'a self,
        project_path: &'a str,
        init_script: &'a str,
        catch_up_ms: f64,
        build_install_ms: Option<f64>,
    ) -> LocalBoxFuture<'a, ()> {
        Box::pin(Self::note_catch_up(
            self,
            project_path,
            init_script,
            catch_up_ms,
            build_install_ms,
        ))
    }

    fn request(&self, project_path: &str, hooks: Arc<dyn SpareProjectHooks>) {
        Self::request(self, project_path, hooks);
    }
}
