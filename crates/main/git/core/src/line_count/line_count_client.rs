//! `line-count-client.ts`: the app's side of the worker that counts lines.
//!
//! No answer is an answer here: `None` means the caller counts the files itself. The worker starts with the
//! first request, and ends after a minute without one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_agent_common::utility_process::restart_policy::{
    UtilityCrashCause, UtilityCrashDetail, UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::StderrSource;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::Number;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::error::PlainError;
use crate::line_count::line_count_worker::{
    LineCountEntry, LineCountHandledError, LineCountReply, LineCountRequest,
};

/// `DEFAULT_TIMEOUT_MS`
pub const LINE_COUNT_TIMEOUT: Duration = Duration::from_millis(15_000);

/// `IDLE_SHUTDOWN_MS`
const IDLE_SHUTDOWN: Duration = Duration::from_millis(60_000);

/// `MAX_CRASHES`
const MAX_CRASHES: usize = 3;

/// `SERVICE_NAME`
pub const LINE_COUNT_SERVICE: &str = "kangentic-line-count";

/// What the client's own restart policy is made with.
#[must_use]
pub fn line_count_policy_options() -> UtilityRestartPolicyOptions {
    UtilityRestartPolicyOptions {
        max_crashes: MAX_CRASHES,
        ..UtilityRestartPolicyOptions::new(LINE_COUNT_SERVICE)
    }
}

/// A worker that runs.
pub trait LineCountChild: Send + Sync {
    /// `child.postMessage(message)`. One that is gone takes no message, which is no error.
    fn post(&self, request: LineCountRequest);

    /// `child.kill()`
    fn kill(&self);
}

/// What a worker tells its client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineCountEvent {
    /// `message`
    Message(LineCountReply),
    /// `exit`, with the code when there is one.
    Exit(Option<i64>),
}

/// A worker that was just started.
pub struct StartedLineCountWorker {
    /// The worker.
    pub child: Arc<dyn LineCountChild>,
    /// What it says.
    pub events: mpsc::UnboundedReceiver<LineCountEvent>,
    /// What it prints as errors, which explains a crash.
    pub stderr: Option<Arc<dyn StderrSource>>,
}

/// `utilityProcess.fork`: starts a worker, a [`super::line_count_worker::LineCountWorker`] somewhere else.
pub type StartLineCountWorker =
    Arc<dyn Fn() -> Result<StartedLineCountWorker, PlainError> + Send + Sync>;

/// `LineCountClient`. A clone is the same client. It has to be used inside a tokio runtime.
#[derive(Clone)]
pub struct LineCountClient {
    inner: Arc<Inner>,
}

struct Inner {
    start: StartLineCountWorker,
    restart_policy: UtilityRestartPolicy,
    reporter: Arc<ChokepointReporter>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    child: Option<Arc<dyn LineCountChild>>,
    last_request_id: u64,
    /// A sender that is dropped answers `None`.
    pending: HashMap<u64, oneshot::Sender<Vec<LineCountEntry>>>,
    disposed: bool,
    idle_timer: Option<AbortHandle>,
}

impl State {
    fn clear_idle_timer(&mut self) {
        if let Some(timer) = self.idle_timer.take() {
            timer.abort();
        }
    }

    fn kill_child(&mut self) {
        if let Some(child) = self.child.take() {
            child.post(LineCountRequest::Shutdown);
            child.kill();
        }
    }
}

/// The end of a request, however it ends: also when its caller stops waiting.
struct Waiting<'a> {
    client: &'a LineCountClient,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.client.state().pending.remove(&self.id);
        self.client.arm_idle_shutdown();
    }
}

impl LineCountClient {
    /// `new LineCountClient(restartPolicy)`
    #[must_use]
    pub fn new(
        start: StartLineCountWorker,
        restart_policy: UtilityRestartPolicy,
        reporter: Arc<ChokepointReporter>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                start,
                restart_policy,
                reporter,
                state: Mutex::default(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `crashed`: whether it gave up on the worker.
    #[must_use]
    pub fn crashed(&self) -> bool {
        self.inner.restart_policy.exhausted()
    }

    /// `countFiles(absolutePaths, timeoutMs)`: a count for each path, or `None` when the worker gave none.
    pub async fn count_files(
        &self,
        paths: &[String],
        timeout: Duration,
    ) -> Option<Vec<LineCountEntry>> {
        if paths.is_empty() {
            return Some(Vec::new());
        }
        if self.crashed() {
            return None;
        }
        let (child, waiting, answer) = {
            let mut state = self.state();
            let child = self.ensure_started(&mut state)?;
            state.clear_idle_timer();
            state.last_request_id += 1;
            let id = state.last_request_id;
            let (sender, answer) = oneshot::channel();
            state.pending.insert(id, sender);
            (child, Waiting { client: self, id }, answer)
        };
        child.post(LineCountRequest::Count {
            id: waiting.id,
            paths: paths.to_vec(),
        });
        if let Ok(answer) = tokio::time::timeout(timeout, answer).await {
            return answer.ok();
        }
        let mut state = self.state();
        state.pending.remove(&waiting.id);
        let is_current = state
            .child
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &child));
        if is_current && state.pending.is_empty() {
            state.kill_child();
        }
        None
    }

    fn ensure_started(&self, state: &mut State) -> Option<Arc<dyn LineCountChild>> {
        if state.disposed {
            return None;
        }
        if let Some(child) = &state.child {
            return Some(Arc::clone(child));
        }
        let policy = &self.inner.restart_policy;
        if !policy.may_spawn() {
            return None;
        }
        let started = match (self.inner.start)() {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!("[git] line-count worker fork failed: {error}");
                let detail = UtilityCrashDetail::new(UtilityCrashCause::ForkFailed);
                policy.record_crash(None, None, Some(detail));
                return None;
            }
        };
        let StartedLineCountWorker {
            child,
            mut events,
            stderr,
        } = started;
        state.child = Some(Arc::clone(&child));
        let (client, listened) = (self.clone(), Arc::clone(&child));
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                match event {
                    LineCountEvent::Message(reply) => client.on_worker_message(reply),
                    LineCountEvent::Exit(code) => {
                        client.on_worker_exit(&listened, code, stderr.as_ref())
                    }
                }
            }
        });
        Some(child)
    }

    fn on_worker_message(&self, reply: LineCountReply) {
        match reply {
            LineCountReply::HandledError(relayed) => self.report_worker_count_failure(relayed),
            LineCountReply::Result { id, entries } => {
                if let Some(waiting) = self.state().pending.remove(&id) {
                    // A caller that stopped waiting wants no answer.
                    let _ = waiting.send(entries);
                }
            }
            LineCountReply::Error { id, .. } => {
                self.state().pending.remove(&id);
            }
        }
    }

    fn on_worker_exit(
        &self,
        child: &Arc<dyn LineCountChild>,
        code: Option<i64>,
        stderr: Option<&Arc<dyn StderrSource>>,
    ) {
        let mut state = self.state();
        // One that was ended on purpose is no longer the current one.
        if !state
            .child
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, child))
        {
            return;
        }
        state.child = None;
        // Counted before anyone hears of it, so that nobody asks again too soon.
        if !state.disposed {
            self.inner
                .restart_policy
                .record_crash(code, stderr.cloned(), None);
        }
        state.pending.clear();
    }

    fn arm_idle_shutdown(&self) {
        // Outside a runtime the app is ending.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut state = self.state();
        if state.disposed || state.idle_timer.is_some() || !state.pending.is_empty() {
            return;
        }
        let client = self.clone();
        let timer = runtime.spawn(async move {
            tokio::time::sleep(IDLE_SHUTDOWN).await;
            let mut state = client.state();
            // A request that came at this moment has a worker to wait for.
            if state.pending.is_empty() {
                state.idle_timer = None;
                state.kill_child();
            }
        });
        state.idle_timer = Some(timer.abort_handle());
    }

    /// `dispose()`: ends the worker, and answers whoever waits. For the end of the app.
    pub fn dispose(&self) {
        let mut state = self.state();
        state.disposed = true;
        state.clear_idle_timer();
        state.pending.clear();
        state.kill_child();
    }

    /// `reportWorkerCountFailure(relay)`: the worker cannot report, so it relays fixed words.
    fn report_worker_count_failure(&self, relayed: LineCountHandledError) {
        let error = CaughtError {
            name: Some(relayed.error_name.unwrap_or_else(|| "Error".to_owned())),
            message: "The line-count worker could not count a file".to_owned(),
            code: relayed.error_code.map(ErrorCode::Text),
            errno: relayed.errno.map(Number::from),
            syscall: relayed.syscall,
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        let tags = [("stage".to_owned(), "untracked_count_worker".to_owned())];
        let details = ChokepointDetails {
            tags: tags.into_iter().collect(),
            level: ReportLevel::Warning,
            ..ChokepointDetails::default()
        };
        self.inner
            .reporter
            .report(&Caught::new(facts, None), details);
    }
}

/// The cases of `tests/unit/line-count-client.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{NoTelemetry, Reports, TokioClock};
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::utility_process::stderr_tail::StderrTail;
    use serde_json::{Value, json};
    use tokio::sync::mpsc::UnboundedSender;
    use tokio::task::JoinHandle;

    struct FakeWorker {
        asked: Mutex<Vec<String>>,
        events: Mutex<Option<UnboundedSender<LineCountEvent>>>,
    }

    impl LineCountChild for FakeWorker {
        fn post(&self, request: LineCountRequest) {
            let request = serde_json::to_string(&request).unwrap();
            self.asked.lock().unwrap().push(request);
        }

        fn kill(&self) {
            self.asked.lock().unwrap().push("kill".to_owned());
        }
    }

    impl FakeWorker {
        async fn says(&self, message: Value) {
            let reply = serde_json::from_value(message).unwrap();
            self.tells(LineCountEvent::Message(reply)).await;
        }

        async fn answers(&self, id: u64, insertions: u64) {
            let entries = json!([{ "insertions": insertions, "binary": false }]);
            self.says(json!({ "type": "result", "id": id, "entries": entries }))
                .await;
        }

        async fn exits(&self, code: Option<i64>) {
            self.tells(LineCountEvent::Exit(code)).await;
        }

        async fn tells(&self, event: LineCountEvent) {
            let events = self.events.lock().unwrap().clone();
            events.unwrap().send(event).unwrap();
            settle().await;
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }

        fn was_killed(&self) -> bool {
            self.asked()
                .ends_with(&[r#"{"type":"shutdown"}"#.to_owned(), "kill".to_owned()])
        }
    }

    /// Lets every task that can go on do so.
    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    struct Setup {
        client: LineCountClient,
        workers: Arc<Mutex<Vec<Arc<FakeWorker>>>>,
        policy: UtilityRestartPolicy,
        reports: Arc<Reports>,
        stderr: StderrTail,
    }

    fn setup() -> Setup {
        let workers: Arc<Mutex<Vec<Arc<FakeWorker>>>> = Arc::default();
        let stderr = StderrTail::new("/home/dev", Platform::Linux);
        let start: StartLineCountWorker = {
            let (workers, stderr) = (Arc::clone(&workers), stderr.clone());
            Arc::new(move || {
                let (events, receiver) = mpsc::unbounded_channel();
                let worker = Arc::new(FakeWorker {
                    asked: Mutex::default(),
                    events: Mutex::new(Some(events)),
                });
                workers.lock().unwrap().push(Arc::clone(&worker));
                Ok(StartedLineCountWorker {
                    child: worker,
                    events: receiver,
                    stderr: Some(Arc::new(stderr.clone())),
                })
            })
        };
        let (client, policy, reports) = client_starting(start);
        Setup {
            client,
            workers,
            policy,
            reports,
            stderr,
        }
    }

    fn client_starting(
        start: StartLineCountWorker,
    ) -> (LineCountClient, UtilityRestartPolicy, Arc<Reports>) {
        let options = UtilityRestartPolicyOptions {
            clock: Arc::new(TokioClock::new()),
            ..line_count_policy_options()
        };
        let policy = UtilityRestartPolicy::new(options, Arc::new(NoTelemetry), Arc::default());
        let reports = Arc::new(Reports::default());
        let reporter = ChokepointReporter::new("git_worktree", Arc::clone(&reports) as _);
        let client = LineCountClient::new(start, policy.clone(), Arc::new(reporter));
        (client, policy, reports)
    }

    type Answer = JoinHandle<Option<Vec<LineCountEntry>>>;

    impl Setup {
        /// Asks for one file, and gives the client time to pass it on.
        async fn count(&self, path: &str) -> Answer {
            self.count_within(path, LINE_COUNT_TIMEOUT).await
        }

        async fn count_within(&self, path: &str, timeout: Duration) -> Answer {
            let (client, paths) = (self.client.clone(), [path.to_owned()]);
            let answer = tokio::spawn(async move { client.count_files(&paths, timeout).await });
            settle().await;
            answer
        }

        fn started(&self) -> usize {
            self.workers.lock().unwrap().len()
        }

        fn worker(&self) -> Arc<FakeWorker> {
            Arc::clone(self.workers.lock().unwrap().last().unwrap())
        }

        async fn crash(&self) {
            let answer = self.count("a.txt").await;
            self.worker().exits(Some(1)).await;
            assert_eq!(answer.await.unwrap(), None);
        }
    }

    fn lines(insertions: u64) -> Option<Vec<LineCountEntry>> {
        Some(vec![LineCountEntry {
            insertions,
            binary: false,
        }])
    }

    async fn advance(milliseconds: u64) {
        settle().await;
        tokio::time::advance(Duration::from_millis(milliseconds)).await;
        settle().await;
    }

    const BACKOFF_CLEAR_MS: u64 = 20_000;
    const IDLE_SHUTDOWN_MS: u64 = 60_000;

    #[tokio::test(start_paused = true)]
    async fn asks_one_worker_and_gives_its_answer() {
        let setup = setup();
        let none = setup.client.count_files(&[], LINE_COUNT_TIMEOUT).await;
        assert_eq!(none, Some(Vec::new()));
        assert_eq!(setup.started(), 0);

        let answer = setup.count("a.txt").await;
        let worker = setup.worker();
        assert_eq!(
            worker.asked(),
            [r#"{"type":"count","id":1,"paths":["a.txt"]}"#]
        );
        worker.answers(1, 3).await;
        assert_eq!(answer.await.unwrap(), lines(3));

        let answer = setup.count("b.txt").await;
        worker
            .says(json!({ "type": "error", "id": 2, "message": "boom" }))
            .await;
        assert_eq!(answer.await.unwrap(), None);
        assert_eq!(setup.started(), 1);
        setup.client.dispose();
    }

    #[tokio::test(start_paused = true)]
    async fn waits_after_a_crash_and_gives_up_after_three() {
        let setup = setup();
        setup.crash().await;
        // At once is too soon, and no worker starts.
        assert_eq!(setup.count("b.txt").await.await.unwrap(), None);
        assert_eq!((setup.started(), setup.client.crashed()), (1, false));
        advance(BACKOFF_CLEAR_MS).await;
        setup.crash().await;
        advance(BACKOFF_CLEAR_MS).await;
        setup.crash().await;
        advance(BACKOFF_CLEAR_MS).await;
        assert!(setup.client.crashed());
        assert_eq!(setup.count("c.txt").await.await.unwrap(), None);
        assert_eq!(setup.started(), 3);

        // Five quiet minutes, and it starts anew.
        advance(5 * 60_000).await;
        assert!(!setup.client.crashed());
        let answer = setup.count("d.txt").await;
        setup.worker().answers(4, 1).await;
        assert_eq!(answer.await.unwrap(), lines(1));
        assert_eq!(setup.started(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn ends_for_good() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        setup.client.dispose();
        assert_eq!(answer.await.unwrap(), None);
        assert!(setup.worker().was_killed());
        assert_eq!(setup.count("b.txt").await.await.unwrap(), None);
        assert_eq!(setup.started(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn ends_an_idle_worker_which_is_no_crash() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        let first = setup.worker();
        first.answers(1, 0).await;
        answer.await.unwrap();
        advance(IDLE_SHUTDOWN_MS).await;
        assert!(first.was_killed());

        // Its exit comes late, when another works already.
        let answer = setup.count("b.txt").await;
        assert_eq!(setup.started(), 2);
        first.exits(Some(0)).await;
        setup.worker().answers(2, 5).await;
        assert_eq!(answer.await.unwrap(), lines(5));
        assert_eq!(setup.policy.last_crash_description(), None);
        let answer = setup.count("c.txt").await;
        assert_eq!(setup.started(), 2);
        setup.worker().answers(3, 1).await;
        assert_eq!(answer.await.unwrap(), lines(1));
    }

    #[tokio::test(start_paused = true)]
    async fn counts_the_crash_of_the_next_worker_and_not_the_exit_of_the_last() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        let first = setup.worker();
        first.answers(1, 0).await;
        answer.await.unwrap();
        advance(IDLE_SHUTDOWN_MS).await;
        let answer = setup.count("b.txt").await;
        setup.stderr.append(b"Error: worker blew up\n");
        setup.worker().exits(Some(1)).await;
        assert_eq!(answer.await.unwrap(), None);
        first.exits(Some(0)).await;
        let last = setup.policy.last_crash_description();
        assert_eq!(
            last.as_deref(),
            Some("exited with code 1: Error: worker blew up")
        );
    }

    /// The idle time of a worker that crashed runs out with nothing to end.
    #[tokio::test(start_paused = true)]
    async fn counts_a_crash_after_the_idle_time_of_a_crashed_worker() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        setup.worker().answers(1, 0).await;
        answer.await.unwrap();
        setup.worker().exits(Some(1)).await;
        advance(IDLE_SHUTDOWN_MS).await;
        setup.crash().await;
        advance(BACKOFF_CLEAR_MS).await;
        assert!(!setup.client.crashed());
        setup.crash().await;
        assert!(setup.client.crashed());
        assert_eq!(setup.started(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ends_a_worker_that_does_not_answer_in_time() {
        let setup = setup();
        let second = Duration::from_secs(1);
        let answer = setup.count_within("a.txt", second).await;
        let first = setup.worker();
        advance(1_000).await;
        assert_eq!(answer.await.unwrap(), None);
        assert!(first.was_killed());
        first.exits(Some(1)).await;
        assert_eq!(setup.policy.last_crash_description(), None);

        // The next has a worker of its own. One request that runs out leaves it to the other.
        let late = setup.count_within("b.txt", second).await;
        let patient = setup.count_within("c.txt", second * 60).await;
        assert_eq!(setup.started(), 2);
        advance(1_000).await;
        assert_eq!(late.await.unwrap(), None);
        assert!(!setup.worker().was_killed());
        setup.worker().answers(3, 7).await;
        assert_eq!(patient.await.unwrap(), lines(7));
        assert!(!setup.worker().was_killed());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_the_whole_time_for_an_answer_and_for_the_next_request() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        advance(14_999).await;
        assert!(!answer.is_finished());
        setup.worker().answers(1, 0).await;
        assert_eq!(answer.await.unwrap(), lines(0));

        // A request starts the idle time over.
        advance(IDLE_SHUTDOWN_MS - 1).await;
        let answer = setup.count("b.txt").await;
        advance(2).await;
        setup.worker().answers(2, 0).await;
        answer.await.unwrap();
        advance(IDLE_SHUTDOWN_MS - 1).await;
        assert!(!setup.worker().was_killed());
        advance(1).await;
        assert!(setup.worker().was_killed());

        let answer = setup.count("c.txt").await;
        advance(15_000).await;
        assert!(answer.is_finished());
        assert_eq!(answer.await.unwrap(), None);
    }

    /// The original cannot stop waiting. Here a caller can, and the worker still ends when it is idle.
    #[tokio::test(start_paused = true)]
    async fn ends_an_idle_worker_whose_caller_left() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        answer.abort();
        advance(IDLE_SHUTDOWN_MS).await;
        assert!(setup.worker().was_killed());
    }

    #[tokio::test(start_paused = true)]
    async fn counts_a_worker_that_cannot_start_as_a_crash() {
        let (client, policy, _) =
            client_starting(Arc::new(|| Err(PlainError::new("spawn ENOENT"))));
        let answer = client
            .count_files(&["a.txt".to_owned()], LINE_COUNT_TIMEOUT)
            .await;
        assert_eq!(answer, None);
        assert_eq!(
            policy.last_crash_description().as_deref(),
            Some("failed to start")
        );
        assert!(!client.crashed());
    }

    #[tokio::test(start_paused = true)]
    async fn reports_what_the_worker_could_not_count_in_fixed_words() {
        let named = "stage=untracked_count_worker source=git_worktree error_name=Error";
        for (relayed, report) in [
            (
                json!({ "errorName": "Error", "errorCode": "EMFILE", "syscall": "open" }),
                format!("{named} errno=EMFILE syscall=open warning"),
            ),
            (
                json!({ "errorName": "Error", "errno": -102, "syscall": "open" }),
                format!("{named} errno=-102 syscall=open warning"),
            ),
            (
                json!({ "errorName": "not a class name", "errorCode": "EMFILE: too many, open 'payroll.txt'",
                        "syscall": "/mock/payroll.txt" }),
                format!("{named} warning"),
            ),
            (
                json!({ "errorName": 42, "errorCode": {}, "errno": "payroll.txt", "syscall": ["open"] }),
                format!("{named} warning"),
            ),
        ] {
            let setup = setup();
            let answer = setup.count("a.txt").await;
            let mut message = json!({ "type": "handledError" });
            for (name, value) in relayed.as_object().unwrap() {
                message[name] = value.clone();
            }
            setup.worker().says(message).await;
            assert_eq!(setup.reports.all(), [report]);
            // The request goes on.
            setup.worker().answers(1, 0).await;
            assert_eq!(answer.await.unwrap(), lines(0));
        }
    }

    /// Its end was never told, so whoever asked waits only as long as for a worker that hangs.
    #[tokio::test(start_paused = true)]
    async fn a_worker_that_falls_silent_holds_nobody_for_ever() {
        let setup = setup();
        let answer = setup.count("a.txt").await;
        setup.worker().events.lock().unwrap().take();
        assert_eq!(answer.await.unwrap(), None);
        let answer = setup.count("b.txt").await;
        assert_eq!(setup.started(), 2);
        setup.worker().answers(2, 1).await;
        assert_eq!(answer.await.unwrap(), lines(1));
    }

    #[test]
    fn sets_no_timer_when_the_app_has_ended_its_threads() {
        let setup = setup();
        setup.client.arm_idle_shutdown();
        assert!(setup.client.state().idle_timer.is_none());
    }
}
