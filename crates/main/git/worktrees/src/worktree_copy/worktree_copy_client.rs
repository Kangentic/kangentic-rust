//! `worktree-copy-client.ts`: the app's side of the worker that copies into a worktree.
//!
//! Each copy has a worker of its own, because calling one off ends its worker. A worker that cannot start, or
//! ends without an answer, leaves the copy to the app itself. A copy that was called off fails only once its
//! worker is gone, so no removal starts while it still writes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_agent_common::utility_process::restart_policy::{
    UtilityCrashCause, UtilityCrashDetail, UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::StderrSource;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::worktree::worktree_errors::WorktreeCopyLimitError;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::copy_entries::{COPY_LIMITS, CopyEntriesRequest, CopyEntriesResult, copy_entries};
use super::worktree_copy_worker::{WorktreeCopyAnswer, WorktreeCopyMessage};
use crate::disk::WorktreeDisk;
use crate::error::{WorktreeError, throw_if_aborted};
use crate::worktrees::{blocking, lock};

/// `SERVICE_NAME`
pub const WORKTREE_COPY_SERVICE: &str = "kangentic-worktree-copy";
/// `COPY_TIMEOUT_MS`: for a disk that no longer answers.
const COPY_TIMEOUT: Duration = Duration::from_mins(2);
/// `EXIT_WAIT_MS`: how long a worker that was ended may take to be gone.
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// `MAX_CRASHES`
const MAX_CRASHES: usize = 3;
/// `STOPPED_FOR_QUIT`
const STOPPED_FOR_QUIT: &str = "The worktree copy stopped for the quit";

/// What the client's restart policy is made with.
#[must_use]
pub fn worktree_copy_policy_options() -> UtilityRestartPolicyOptions {
    UtilityRestartPolicyOptions {
        max_crashes: MAX_CRASHES,
        ..UtilityRestartPolicyOptions::new(WORKTREE_COPY_SERVICE)
    }
}

/// A worker that runs.
pub trait WorktreeCopyChild: Send + Sync {
    /// `child.postMessage(message)`. One that is gone takes no message, which is no error.
    fn post(&self, message: WorktreeCopyMessage);

    /// `child.kill()`
    fn kill(&self);
}

/// What a worker tells its client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeCopyEvent {
    /// `message`
    Message(WorktreeCopyAnswer),
    /// `exit`, with the code when there is one.
    Exit(Option<i64>),
}

/// A worker that was just started.
pub struct StartedWorktreeCopyWorker {
    /// The worker.
    pub child: Arc<dyn WorktreeCopyChild>,
    /// What it says. The end of it is the worker's end.
    pub events: mpsc::UnboundedReceiver<WorktreeCopyEvent>,
    /// What it prints as errors, which explains a crash.
    pub stderr: Option<Arc<dyn StderrSource>>,
}

/// `utilityProcess.fork`: starts a worker, which answers with
/// [`answer_copy_message`](super::worktree_copy_worker::answer_copy_message).
pub type StartWorktreeCopyWorker =
    Arc<dyn Fn() -> Result<StartedWorktreeCopyWorker, PlainError> + Send + Sync>;

#[derive(Default)]
struct State {
    disposed: bool,
    children: Vec<Arc<dyn WorktreeCopyChild>>,
}

/// `WorktreeCopyClient`
pub struct WorktreeCopyClient {
    start: StartWorktreeCopyWorker,
    restart_policy: UtilityRestartPolicy,
    disk: Arc<dyn WorktreeDisk>,
    platform: Platform,
    state: Mutex<State>,
}

/// A worker among the ones a quit ends. One whose copy nobody waits for any more is ended too.
struct Running<'a> {
    client: &'a WorktreeCopyClient,
    child: Arc<dyn WorktreeCopyChild>,
    is_over: bool,
}

impl Running<'_> {
    fn end(&mut self) {
        self.is_over = true;
        self.child.kill();
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let children = &mut lock(&self.client.state).children;
        children.retain(|child| !Arc::ptr_eq(child, &self.child));
        if !self.is_over {
            self.child.kill();
        }
    }
}

/// Until the copy is called off, which one without a signal never is.
async fn aborted(signal: Option<&CancellationToken>) {
    match signal {
        Some(signal) => signal.cancelled().await,
        None => std::future::pending().await,
    }
}

impl WorktreeCopyClient {
    /// `new WorktreeCopyClient(restartPolicy)`. The disk is for a copy the app does itself.
    #[must_use]
    pub fn new(
        start: StartWorktreeCopyWorker,
        restart_policy: UtilityRestartPolicy,
        disk: Arc<dyn WorktreeDisk>,
        platform: Platform,
    ) -> Self {
        Self {
            start,
            restart_policy,
            disk,
            platform,
            state: Mutex::default(),
        }
    }

    /// `copy(request, signal)`
    ///
    /// # Errors
    /// When the copy fails, is called off, takes longer than two minutes, or the app is ending.
    pub async fn copy(
        &self,
        request: CopyEntriesRequest,
        signal: Option<&CancellationToken>,
    ) -> Result<CopyEntriesResult, WorktreeError> {
        throw_if_aborted(signal)?;
        self.throw_if_disposed()?;
        if let Some(worker) = self.start_worker()? {
            match self.run(worker, &request, signal).await? {
                Some(WorktreeCopyAnswer::Result { result }) => return Ok(result),
                Some(WorktreeCopyAnswer::Failed {
                    message,
                    over_limit,
                }) => {
                    return Err(if over_limit {
                        WorktreeCopyLimitError::new(message, None).into()
                    } else {
                        WorktreeError::plain(message)
                    });
                }
                None => {}
            }
            throw_if_aborted(signal)?;
            self.throw_if_disposed()?;
            tracing::warn!(
                "[WORKTREE] The copy worker exited with no answer; copying in the main process"
            );
        }
        let (disk, platform, signal) = (Arc::clone(&self.disk), self.platform, signal.cloned());
        blocking(move || {
            let check_aborted = || Ok(throw_if_aborted(signal.as_ref())?);
            copy_entries(&*disk, platform, &request, COPY_LIMITS, &check_aborted)
        })
        .await
    }

    fn throw_if_disposed(&self) -> Result<(), WorktreeError> {
        if lock(&self.state).disposed {
            return Err(WorktreeError::plain(STOPPED_FOR_QUIT));
        }
        Ok(())
    }

    fn start_worker(&self) -> Result<Option<StartedWorktreeCopyWorker>, WorktreeError> {
        if !self.restart_policy.may_spawn() {
            return Ok(None);
        }
        match (self.start)() {
            Ok(worker) => {
                let mut state = lock(&self.state);
                if state.disposed {
                    drop(state);
                    // The quit came while it started, and so did not end this one.
                    worker.child.kill();
                    return Err(WorktreeError::plain(STOPPED_FOR_QUIT));
                }
                state.children.push(Arc::clone(&worker.child));
                Ok(Some(worker))
            }
            Err(error) => {
                tracing::warn!(
                    "[WORKTREE] Could not start the copy worker; copying in the main process: {error}"
                );
                let detail = UtilityCrashDetail::new(UtilityCrashCause::ForkFailed);
                self.restart_policy.record_crash(None, None, Some(detail));
                Ok(None)
            }
        }
    }

    /// The worker's answer, or nothing when it ended without one.
    async fn run(
        &self,
        worker: StartedWorktreeCopyWorker,
        request: &CopyEntriesRequest,
        signal: Option<&CancellationToken>,
    ) -> Result<Option<WorktreeCopyAnswer>, WorktreeError> {
        let StartedWorktreeCopyWorker {
            child,
            mut events,
            stderr,
        } = worker;
        let mut running = Running {
            client: self,
            child: Arc::clone(&child),
            is_over: false,
        };
        // It may have been called off while the worker started.
        let is_called_off = throw_if_aborted(signal).is_err();
        if !is_called_off {
            child.post(WorktreeCopyMessage::Copy {
                request: request.clone(),
            });
        }
        // What the worker said goes first. It was there before the copy was called off.
        let reason: WorktreeError = tokio::select! {
            biased;
            event = events.recv(), if !is_called_off => {
                return Ok(match event {
                    Some(WorktreeCopyEvent::Message(answer)) => {
                        // The work is done, so its end is no crash.
                        running.end();
                        Some(answer)
                    }
                    ended => {
                        running.is_over = true;
                        let code = match ended {
                            Some(WorktreeCopyEvent::Exit(code)) => code,
                            _ => None,
                        };
                        if !lock(&self.state).disposed {
                            self.restart_policy.record_crash(code, stderr, None);
                        }
                        None
                    }
                });
            }
            () = aborted(signal) => AbortError.into(),
            () = tokio::time::sleep(COPY_TIMEOUT) => WorktreeError::plain("The worktree copy timed out"),
        };
        running.end();
        let gone = async {
            // An answer that comes now is too late.
            while let Some(WorktreeCopyEvent::Message(_)) = events.recv().await {}
        };
        // A worker that does not end in time is left to itself.
        let _ = tokio::time::timeout(EXIT_WAIT, gone).await;
        Err(reason)
    }

    /// `dispose()`: ends every worker, for the end of the app. A copy that runs fails, so its worktree is never
    /// recorded.
    pub fn dispose(&self) {
        let children = {
            let mut state = lock(&self.state);
            state.disposed = true;
            std::mem::take(&mut state.children)
        };
        for child in children {
            child.kill();
        }
    }
}

/// The cases of `tests/unit/worktree-copy-client.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, NoTelemetry, TempFolder, TokioClock};
    use tokio::sync::mpsc::UnboundedSender;
    use tokio::task::JoinHandle;

    struct FakeWorker {
        events: UnboundedSender<WorktreeCopyEvent>,
        posted: Mutex<Vec<WorktreeCopyMessage>>,
        kills: Mutex<usize>,
    }

    impl WorktreeCopyChild for FakeWorker {
        fn post(&self, message: WorktreeCopyMessage) {
            self.posted.lock().unwrap().push(message);
        }

        fn kill(&self) {
            *self.kills.lock().unwrap() += 1;
        }
    }

    impl FakeWorker {
        fn answers(&self, answer: WorktreeCopyAnswer) {
            // One whose copy is over has nobody to tell.
            let _ = self.events.send(WorktreeCopyEvent::Message(answer));
        }

        fn exits(&self, code: i64) {
            let _ = self.events.send(WorktreeCopyEvent::Exit(Some(code)));
        }

        fn kills(&self) -> usize {
            *self.kills.lock().unwrap()
        }
    }

    const RESULT: CopyEntriesResult = CopyEntriesResult {
        copied: 3,
        unchanged: 1,
        skipped_links: 0,
    };

    type OnStart = Mutex<Option<Box<dyn FnOnce() + Send>>>;
    type Copying = JoinHandle<Result<CopyEntriesResult, WorktreeError>>;

    struct Setup {
        client: Arc<WorktreeCopyClient>,
        workers: Arc<Mutex<Vec<Arc<FakeWorker>>>>,
        on_start: Arc<OnStart>,
        folder: TempFolder,
    }

    /// A client whose own copy would copy one file.
    fn setup() -> Setup {
        let workers: Arc<Mutex<Vec<Arc<FakeWorker>>>> = Arc::default();
        let on_start: Arc<OnStart> = Arc::default();
        let start: StartWorktreeCopyWorker = {
            let (workers, on_start) = (Arc::clone(&workers), Arc::clone(&on_start));
            Arc::new(move || {
                let (events, receiver) = mpsc::unbounded_channel();
                let worker = Arc::new(FakeWorker {
                    events,
                    posted: Mutex::default(),
                    kills: Mutex::default(),
                });
                workers.lock().unwrap().push(Arc::clone(&worker));
                if let Some(hook) = on_start.lock().unwrap().take() {
                    hook();
                }
                Ok(StartedWorktreeCopyWorker {
                    child: worker,
                    events: receiver,
                    stderr: None,
                })
            })
        };
        let folder = TempFolder::new();
        folder.write("project/a.txt", "a");
        folder.make_folder("worktree");
        Setup {
            client: Arc::new(client_starting(start)),
            workers,
            on_start,
            folder,
        }
    }

    fn client_starting(start: StartWorktreeCopyWorker) -> WorktreeCopyClient {
        let options = UtilityRestartPolicyOptions {
            clock: Arc::new(TokioClock::new()),
            ..worktree_copy_policy_options()
        };
        let policy = UtilityRestartPolicy::new(options, Arc::new(NoTelemetry), Arc::default());
        let disk = Arc::new(FaultyDisk::default());
        WorktreeCopyClient::new(start, policy, disk, Platform::current())
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    impl Setup {
        fn request(&self) -> CopyEntriesRequest {
            CopyEntriesRequest {
                project_path: self.folder.at("project"),
                worktree_path: self.folder.at("worktree"),
                entries: vec!["a.txt".to_owned()],
                linked_folders: Vec::new(),
            }
        }

        /// Starts a copy, and gives the client time to ask its worker.
        async fn copy(&self, signal: Option<&CancellationToken>) -> Copying {
            let (client, request, signal) =
                (Arc::clone(&self.client), self.request(), signal.cloned());
            let copying = tokio::spawn(async move { client.copy(request, signal.as_ref()).await });
            settle().await;
            copying
        }

        fn worker(&self) -> Arc<FakeWorker> {
            Arc::clone(self.workers.lock().unwrap().last().unwrap())
        }

        fn started(&self) -> usize {
            self.workers.lock().unwrap().len()
        }

        /// Whether the app copied the file itself.
        fn copied_here(&self) -> bool {
            self.folder.exists("worktree/a.txt")
        }
    }

    fn message_of(answer: Result<CopyEntriesResult, WorktreeError>) -> String {
        answer.unwrap_err().to_string()
    }

    #[tokio::test(start_paused = true)]
    async fn copies_in_a_worker_and_ends_it_on_the_answer() {
        let setup = setup();
        // More often than a worker may crash.
        for number in 1..=5 {
            let copying = setup.copy(None).await;
            let worker = setup.worker();
            let request = setup.request();
            assert_eq!(
                *worker.posted.lock().unwrap(),
                [WorktreeCopyMessage::Copy { request }]
            );
            if number % 2 == 0 {
                worker.answers(WorktreeCopyAnswer::Failed {
                    message: "EBUSY: locked".to_owned(),
                    over_limit: false,
                });
                worker.exits(0);
                assert_eq!(message_of(copying.await.unwrap()), "EBUSY: locked");
            } else {
                worker.answers(WorktreeCopyAnswer::Result { result: RESULT });
                worker.exits(0);
                assert_eq!(copying.await.unwrap().unwrap(), RESULT);
            }
            assert_eq!((worker.kills(), setup.started()), (1, number));
        }
        assert!(!setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_over_a_limit_is_the_users_to_fix() {
        let setup = setup();
        let copying = setup.copy(None).await;
        setup.worker().answers(WorktreeCopyAnswer::Failed {
            message: "data has over 20,000 files".to_owned(),
            over_limit: true,
        });
        let error = copying.await.unwrap().unwrap_err();
        assert!(matches!(&error, WorktreeError::CopyLimit(_)));
        assert_eq!(error.to_string(), "data has over 20,000 files");
        assert!(!setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn calling_one_off_reaches_only_its_own_and_waits_for_its_end() {
        let setup = setup();
        let first = setup.copy(None).await;
        let first_worker = setup.worker();
        let signal = CancellationToken::new();
        let second = setup.copy(Some(&signal)).await;
        signal.cancel();
        settle().await;
        assert_eq!((setup.worker().kills(), first_worker.kills()), (1, 0));
        // An answer now is too late.
        setup
            .worker()
            .answers(WorktreeCopyAnswer::Result { result: RESULT });
        settle().await;
        assert!(!second.is_finished());
        setup.worker().exits(0);
        assert!(matches!(
            second.await.unwrap(),
            Err(WorktreeError::Aborted(_))
        ));
        first_worker.answers(WorktreeCopyAnswer::Result { result: RESULT });
        assert_eq!(first.await.unwrap().unwrap(), RESULT);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_only_so_long_for_a_worker_or_a_disk_that_hangs() {
        let setup = setup();
        let signal = CancellationToken::new();
        let copying = setup.copy(Some(&signal)).await;
        signal.cancel();
        let started = tokio::time::Instant::now();
        assert!(matches!(
            copying.await.unwrap(),
            Err(WorktreeError::Aborted(_))
        ));
        assert_eq!(started.elapsed().as_secs(), 5);

        let copying = setup.copy(None).await;
        let started = tokio::time::Instant::now();
        assert_eq!(
            message_of(copying.await.unwrap()),
            "The worktree copy timed out"
        );
        assert_eq!(started.elapsed().as_secs(), 125);
        assert_eq!(setup.worker().kills(), 1);
        assert!(!setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn starts_nothing_for_a_copy_already_called_off() {
        let setup = setup();
        let signal = CancellationToken::new();
        // Called off while the worker starts.
        let cancel = signal.clone();
        *setup.on_start.lock().unwrap() = Some(Box::new(move || cancel.cancel()));
        let copying = setup.copy(Some(&signal)).await;
        assert_eq!(setup.worker().kills(), 1);
        assert!(setup.worker().posted.lock().unwrap().is_empty());
        setup.worker().exits(0);
        assert!(copying.await.unwrap().is_err());

        assert!(setup.copy(Some(&signal)).await.await.unwrap().is_err());
        assert_eq!(setup.started(), 1);
        assert!(!setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn the_app_copies_itself_when_no_worker_can() {
        let setup = setup();
        let refuses = client_starting(Arc::new(|| Err(PlainError::new("no fork"))));
        assert_eq!(refuses.copy(setup.request(), None).await.unwrap().copied, 1);

        for crash in 1..=3 {
            let copying = setup.copy(None).await;
            assert_eq!(setup.started(), crash);
            setup.worker().exits(1);
            assert_eq!(copying.await.unwrap().unwrap().unchanged, 1);
            tokio::time::advance(Duration::from_mins(1)).await;
        }
        assert_eq!(setup.copy(None).await.await.unwrap().unwrap().unchanged, 1);
        assert_eq!(setup.started(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn copies_nothing_once_the_app_ends() {
        let setup = setup();
        let copying = setup.copy(None).await;
        setup.client.dispose();
        assert_eq!(setup.worker().kills(), 1);
        setup.worker().exits(0);
        assert_eq!(message_of(copying.await.unwrap()), STOPPED_FOR_QUIT);
        assert_eq!(
            message_of(setup.copy(None).await.await.unwrap()),
            STOPPED_FOR_QUIT
        );
        assert_eq!(setup.started(), 1);
        assert!(!setup.copied_here());
    }

    /// It ends with no answer, and is called off at the same moment.
    #[tokio::test(start_paused = true)]
    async fn a_copy_called_off_as_its_worker_ends_is_not_done_here() {
        let setup = setup();
        let signal = CancellationToken::new();
        let copying = setup.copy(Some(&signal)).await;
        setup.worker().exits(1);
        signal.cancel();
        assert!(matches!(
            copying.await.unwrap(),
            Err(WorktreeError::Aborted(_))
        ));
        assert!(!setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn a_worker_that_starts_while_the_app_ends_is_ended_too() {
        let setup = setup();
        let client = Arc::clone(&setup.client);
        *setup.on_start.lock().unwrap() = Some(Box::new(move || client.dispose()));
        let copying = setup.copy(None).await;
        assert_eq!(message_of(copying.await.unwrap()), STOPPED_FOR_QUIT);
        assert_eq!(setup.worker().kills(), 1);
        assert!(setup.worker().posted.lock().unwrap().is_empty() && !setup.copied_here());
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_before_the_call_off_counts() {
        let setup = setup();
        let signal = CancellationToken::new();
        let copying = setup.copy(Some(&signal)).await;
        setup
            .worker()
            .answers(WorktreeCopyAnswer::Result { result: RESULT });
        signal.cancel();
        assert_eq!(copying.await.unwrap().unwrap(), RESULT);
    }

    /// The start was dropped, and with it the copy. Its worker would write into a worktree that goes.
    #[tokio::test(start_paused = true)]
    async fn a_copy_nobody_waits_for_ends_its_worker() {
        let setup = setup();
        let copying = setup.copy(None).await;
        assert_eq!(setup.worker().kills(), 0);
        copying.abort();
        assert!(copying.await.unwrap_err().is_cancelled());
        assert_eq!(setup.worker().kills(), 1);
        assert!(lock(&setup.client.state).children.is_empty());
    }

    // runs-here: its worker is made up, and `kill` only counts.
    #[tokio::test(start_paused = true)]
    async fn a_worker_that_is_gone_without_a_word_counts_as_ended() {
        let setup = setup();
        let kills: Arc<Mutex<usize>> = Arc::default();
        struct Silent(Arc<Mutex<usize>>);
        impl WorktreeCopyChild for Silent {
            fn post(&self, _message: WorktreeCopyMessage) {}
            fn kill(&self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let counted = Arc::clone(&kills);
        let client = client_starting(Arc::new(move || {
            Ok(StartedWorktreeCopyWorker {
                child: Arc::new(Silent(Arc::clone(&counted))),
                events: mpsc::unbounded_channel().1,
                stderr: None,
            })
        }));
        let copied = client.copy(setup.request(), None).await.unwrap();
        assert_eq!(copied.copied, 1);
        assert!(setup.copied_here());
        assert_eq!(*kills.lock().unwrap(), 0, "there is nothing left to end");
    }
}
