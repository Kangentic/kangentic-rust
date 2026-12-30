//! The cases of `tests/unit/dictation-client.test.ts`, and the client's half of
//! `dictation-finalize-timeout.test.ts`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_types::{
    DictationConfig, DictationHardwareProfile, DictationHardwareProfileGpu,
};
use kangentic_transcription::client::{
    ClientEvent, DictationClient, DictationError, FinalizeError, FinalizeTimeout, LateFinalize,
    LateOutcome, RecycleReason,
};
use kangentic_transcription::engines::FinalizeStep;
use kangentic_transcription::messages::{EnsureEngine, WorkerReply, WorkerRequest};
use kangentic_transcription::selection::select_engine;
use tokio::task::JoinHandle;

use super::fake_worker::{CEILING, FakeWorker, HEAVY_IDLE, World, pass, settle};

const IDLE: Duration = Duration::from_secs(30 * 60);
const FINALIZE: Duration = Duration::from_secs(30);
const LATE: Duration = Duration::from_secs(90);
const MOMENT: Duration = Duration::from_millis(1);
const SESSION: &str = "dictation-1";

fn engine(key: &str) -> EnsureEngine {
    let profile = DictationHardwareProfile {
        cpu_model: "Test CPU".to_owned(),
        cpu_cores: 8.0.into(),
        total_ram_gb: 16.0.into(),
        has_avx2: true,
        gpu: DictationHardwareProfileGpu::None,
        gpu_description: None,
        platform: "linux".to_owned(),
        arch: "x64".to_owned(),
    };
    EnsureEngine {
        engine_key: key.to_owned(),
        selection: select_engine(&profile, &DictationConfig::default()),
        models: Vec::new(),
        remote: None,
        warm_cap: 2,
    }
}

struct Setup {
    world: Arc<World>,
    client: DictationClient,
    events: Arc<Mutex<Vec<ClientEvent>>>,
}

impl Setup {
    fn new() -> Self {
        let world = Arc::new(World::default());
        world.answers_loads.store(true, Ordering::SeqCst);
        let client = world.client();
        let events: Arc<Mutex<Vec<ClientEvent>>> = Arc::default();
        let heard = Arc::clone(&events);
        client.listen(move |event| heard.lock().unwrap().push(event));
        Self {
            world,
            client,
            events,
        }
    }

    /// The test answers each load itself.
    fn answering_by_hand() -> Self {
        let setup = Self::new();
        setup.answer_loads(false);
        setup
    }

    fn answer_loads(&self, by_itself: bool) {
        self.world.answers_loads.store(by_itself, Ordering::SeqCst);
    }

    fn commit(&self, bytes: u64) {
        *self.world.committed_bytes.lock().unwrap() = Some(bytes);
    }

    async fn warm(&self, key: &str) -> Arc<FakeWorker> {
        self.client.ensure_warm(engine(key)).await.unwrap();
        self.world.worker()
    }

    /// Starts a warm, and leaves it waiting for its answer.
    async fn warming(&self, key: &str) -> JoinHandle<Result<(), DictationError>> {
        let (client, engine) = (self.client.clone(), engine(key));
        let warm = tokio::spawn(async move { client.ensure_warm(engine).await });
        settle().await;
        warm
    }

    async fn create(&self) -> Arc<FakeWorker> {
        self.client
            .create_session(SESSION, engine("en"))
            .await
            .unwrap();
        self.world.worker()
    }

    async fn finalizing(&self) -> JoinHandle<Result<String, FinalizeError>> {
        let client = self.client.clone();
        let finalize = tokio::spawn(async move { client.finalize(SESSION).await });
        settle().await;
        finalize
    }

    async fn serve_session(&self) -> Arc<FakeWorker> {
        let worker = self.create().await;
        let finalize = self.finalizing().await;
        worker.answers(Some("done")).await;
        assert_eq!(finalize.await.unwrap().unwrap(), "done");
        worker
    }

    fn events(&self) -> Vec<ClientEvent> {
        std::mem::take(&mut self.events.lock().unwrap())
    }

    fn crashes(&self) -> Vec<Option<i64>> {
        self.world.crashes.lock().unwrap().clone()
    }
}

fn recycled(reason: RecycleReason, committed_mebibytes: Option<u64>) -> Vec<ClientEvent> {
    vec![ClientEvent::Recycled {
        reason,
        committed_mebibytes,
    }]
}

fn partial(text: &str) -> ClientEvent {
    ClientEvent::Partial {
        dictation_session_id: SESSION.to_owned(),
        text: text.to_owned(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_goes_to_the_worker_and_its_text_comes_back() {
    let setup = Setup::answering_by_hand();
    let warm = setup.warming("en").await;
    let worker = setup.world.worker();
    assert!(
        matches!(&worker.sent()[..], [WorkerRequest::Prewarm { engine: sent, .. }] if **sent == engine("en"))
    );
    worker.answers(None).await;
    assert_eq!(warm.await.unwrap(), Ok(()));

    let client = setup.client.clone();
    let create = tokio::spawn(async move { client.create_session(SESSION, engine("en")).await });
    settle().await;
    // A text can come before the answer.
    worker.hears(SESSION, "hel").await;
    worker.answers(None).await;
    assert_eq!(create.await.unwrap(), Ok(()));
    worker.hears(SESSION, "hello").await;
    assert_eq!(setup.events(), [partial("hel"), partial("hello")]);

    setup.client.push(SESSION, vec![1, 2, 3]);
    let finalize = setup.finalizing().await;
    let sent = worker.sent();
    assert!(
        matches!(&sent[1], WorkerRequest::CreateSession { dictation_session_id, .. } if dictation_session_id == SESSION)
    );
    assert!(matches!(&sent[2], WorkerRequest::Push { pcm, .. } if *pcm == [1, 2, 3]));
    assert!(
        matches!(&sent[3], WorkerRequest::Finalize { dictation_session_id, .. } if dictation_session_id == SESSION)
    );
    worker.answers(Some("the finalized utterance")).await;
    assert_eq!(finalize.await.unwrap().unwrap(), "the finalized utterance");

    setup.client.cancel(SESSION);
    setup.client.dispose_warm();
    let cancel = WorkerRequest::Cancel {
        dictation_session_id: SESSION.to_owned(),
    };
    assert_eq!(worker.sent()[4..], [cancel, WorkerRequest::DisposeWarm]);
    assert_eq!(setup.world.started(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_workers_error_is_the_answer() {
    let setup = Setup::answering_by_hand();
    let warm = setup.warming("en").await;
    let worker = setup.world.worker();
    worker
        .says(WorkerReply::ModelLoadFailed {
            model_id: "parakeet-tdt-0.6b-v3".to_owned(),
        })
        .await;
    worker.refuses("Failed to create offline recognizer").await;
    let error = warm.await.unwrap().unwrap_err();
    assert_eq!(error.name(), "DictationWorkerError");
    assert_eq!(error.to_string(), "Failed to create offline recognizer");
    let model_id = "parakeet-tdt-0.6b-v3".to_owned();
    assert_eq!(setup.events(), [ClientEvent::ModelLoadFailed { model_id }]);

    let finalize = setup.finalizing().await;
    worker.refuses("The session is gone").await;
    assert_eq!(
        finalize.await.unwrap().unwrap_err().to_string(),
        "The session is gone"
    );
}

#[tokio::test(start_paused = true)]
async fn with_no_worker_only_a_load_starts_one() {
    let setup = Setup::new();
    setup.client.push(SESSION, vec![1]);
    setup.client.cancel(SESSION);
    setup.client.dispose_warm();
    let error = setup.client.finalize(SESSION).await.unwrap_err();
    assert_eq!(error.to_string(), "Dictation is unavailable right now");
    assert_eq!(setup.world.started(), 0);
    setup.warm("en").await;
    assert_eq!(setup.world.started(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_thread_outside_the_runtime_can_start_the_worker() {
    let setup = Setup::new();
    let client = setup.client.clone();
    let warm = std::thread::spawn(move || client.ensure_warm(engine("en")));
    assert_eq!(warm.join().unwrap().await, Ok(()));
    assert_eq!(setup.world.started(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_load_is_waited_for_two_minutes() {
    let setup = Setup::answering_by_hand();
    let warm = setup.warming("en").await;
    pass(Duration::from_secs(120) - MOMENT).await;
    assert!(!warm.is_finished());
    pass(MOMENT).await;
    let error = warm.await.unwrap().unwrap_err();
    assert_eq!(error, DictationError::TimedOut);
    assert_eq!(
        error.to_string(),
        "The dictation worker did not respond in time"
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_fails_what_waits_and_is_counted() {
    let setup = Setup::answering_by_hand();
    let warm = setup.warming("en").await;
    setup.world.worker().exits(Some(1)).await;
    let error = warm.await.unwrap().unwrap_err();
    assert_eq!(error.name(), "DictationWorkerLostError");
    assert_eq!(
        error.to_string(),
        "The dictation worker exited unexpectedly"
    );
    assert_eq!(setup.crashes(), [Some(1)]);

    // The policy says when the next may start.
    setup.world.refuses_start.store(true, Ordering::SeqCst);
    let error = setup.client.ensure_warm(engine("en")).await.unwrap_err();
    assert_eq!(error.name(), "DictationUnavailableError");
    assert_eq!(
        error.to_string(),
        "Dictation is unavailable (exited with code 1)"
    );
    assert_eq!(
        setup.client.crash_reason().as_deref(),
        Some("exited with code 1")
    );
    assert!(!setup.client.is_given_up());
    assert_eq!(setup.world.started(), 1);

    setup.world.refuses_start.store(false, Ordering::SeqCst);
    setup.answer_loads(true);
    setup.warm("en").await;
    assert_eq!(setup.world.started(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_cannot_be_started_counts_as_a_crash() {
    let setup = Setup::new();
    setup.world.cannot_launch.store(true, Ordering::SeqCst);
    let error = setup
        .client
        .create_session(SESSION, engine("en"))
        .await
        .unwrap_err();
    assert_eq!(error, DictationError::Unavailable(None));
    assert_eq!(setup.world.failed_starts.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_worker_ended_on_purpose_did_not_crash() {
    for first_exits_first in [true, false] {
        let setup = Setup::new();
        let first = setup.warm("en").await;
        setup.client.release();
        // A window that loads again turns it off twice.
        setup.client.release();
        let second = setup.warm("en").await;
        setup.client.release();
        assert_eq!((first.kills(), second.kills()), (1, 1));
        assert_eq!(first.sent().last(), Some(&WorkerRequest::Shutdown));
        let (one, other) = if first_exits_first {
            (&first, &second)
        } else {
            (&second, &first)
        };
        one.exits(Some(0)).await;
        other.exits(Some(0)).await;
        setup.warm("en").await;
        assert_eq!((setup.crashes(), setup.world.started()), (Vec::new(), 3));
        assert_eq!(setup.events(), []);
    }
}

#[tokio::test(start_paused = true)]
async fn the_exit_of_the_worker_before_does_not_touch_the_next() {
    let setup = Setup::new();
    let first = setup.serve_session().await;
    pass(IDLE).await;
    assert_eq!(first.kills(), 1);
    setup.answer_loads(false);
    let warm = setup.warming("en").await;
    first.exits(Some(0)).await;
    assert!(!warm.is_finished());
    setup.world.worker().exits(Some(7)).await;
    assert_eq!(warm.await.unwrap(), Err(DictationError::WorkerExited));
    assert_eq!(setup.crashes(), [Some(7)]);
}

#[tokio::test(start_paused = true)]
async fn turning_it_off_fails_what_waits_and_quitting_ends_it_for_good() {
    let setup = Setup::answering_by_hand();
    let warm = setup.warming("en").await;
    setup.client.release();
    let error = warm.await.unwrap().unwrap_err();
    assert_eq!(error.name(), "DictationTurnedOffError");
    assert_eq!(error.to_string(), "Dictation was turned off");
    pass(IDLE * 2).await;
    assert_eq!(setup.events(), []);

    let warm = setup.warming("en").await;
    let worker = setup.world.worker();
    setup.client.dispose();
    let error = warm.await.unwrap().unwrap_err();
    assert_eq!(error.name(), "DictationWorkerLostError");
    assert_eq!(error.to_string(), "The dictation worker was shut down");
    assert_eq!(worker.kills(), 1);
    worker.exits(Some(0)).await;
    assert!(setup.client.ensure_warm(engine("en")).await.is_err());
    assert_eq!((setup.crashes(), setup.world.started()), (Vec::new(), 2));
}

#[tokio::test(start_paused = true)]
async fn a_worker_with_only_the_live_model_stays() {
    let setup = Setup::new();
    setup.commit(CEILING);
    let worker = setup.warm("en").await;
    setup.warm("en").await;
    pass(IDLE * 3).await;
    assert_eq!((worker.kills(), setup.events()), (0, Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_served_a_session_goes_after_half_an_hour() {
    let setup = Setup::new();
    setup.commit(CEILING);
    let worker = setup.serve_session().await;
    // Each request starts the wait again.
    pass(IDLE - MOMENT).await;
    setup.serve_session().await;
    pass(IDLE - MOMENT).await;
    assert_eq!(worker.kills(), 0);
    pass(MOMENT).await;
    assert_eq!(worker.kills(), 1);
    assert_eq!(
        setup.events(),
        recycled(RecycleReason::ServedSession, Some(1536))
    );

    // The next one starts with a clean slate.
    let next = setup.warm("en").await;
    pass(IDLE * 2).await;
    assert_eq!((next.kills(), setup.world.started()), (0, 2));
}

#[tokio::test(start_paused = true)]
async fn an_open_session_keeps_its_worker() {
    let setup = Setup::new();
    let worker = setup.create().await;
    pass(IDLE * 3).await;
    assert_eq!(worker.kills(), 0);
    setup.client.cancel(SESSION);
    pass(IDLE).await;
    assert_eq!(worker.kills(), 1);
    assert_eq!(setup.events(), recycled(RecycleReason::ServedSession, None));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_was_never_created_keeps_nothing() {
    let setup = Setup::answering_by_hand();
    let client = setup.client.clone();
    let create =
        tokio::spawn(async move { client.create_session("dictation-fail", engine("en")).await });
    settle().await;
    let worker = setup.world.worker();
    worker.refuses("boom").await;
    assert_eq!(
        create.await.unwrap(),
        Err(DictationError::Worker("boom".to_owned()))
    );
    pass(IDLE).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_engine_is_let_go_of_after_half_an_hour() {
    // The second load works, fails or gets no answer. Each may hold its memory.
    for answer in [Some(true), Some(false), None] {
        let setup = Setup::new();
        let worker = setup.warm("en").await;
        setup.answer_loads(false);
        let second = setup.warming("fr").await;
        match answer {
            Some(true) => worker.answers(None).await,
            Some(false) => worker.refuses("load failed").await,
            None => pass(Duration::from_secs(120)).await,
        }
        assert_eq!(second.await.unwrap().is_ok(), answer == Some(true));
        pass(IDLE - MOMENT).await;
        assert_eq!(worker.kills(), 0);
        pass(MOMENT).await;
        assert_eq!(worker.kills(), 1);
        assert_eq!(setup.events(), recycled(RecycleReason::EngineSwitch, None));
    }
}

#[tokio::test(start_paused = true)]
async fn a_worker_above_the_ceiling_goes_after_two_minutes() {
    let bytes = CEILING + 700 * 1024 * 1024 + 700 * 1024;
    let setup = Setup::new();
    setup.commit(bytes);
    let worker = setup.warm("en").await;
    pass(HEAVY_IDLE - MOMENT).await;
    assert_eq!(worker.kills(), 0);
    pass(MOMENT).await;
    assert_eq!(worker.kills(), 1);
    assert_eq!(setup.events(), recycled(RecycleReason::Ceiling, Some(2237)));

    // One that grew after its last answer is caught at the same moment.
    setup.commit(CEILING);
    let worker = setup.warm("en").await;
    setup.commit(bytes);
    pass(HEAVY_IDLE - MOMENT).await;
    assert_eq!(worker.kills(), 0);
    pass(MOMENT).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_crash_forgets_what_the_worker_held() {
    let setup = Setup::new();
    setup.serve_session().await;
    let worker = setup.warm("fr").await;
    worker.exits(Some(1)).await;
    let next = setup.warm("en").await;
    pass(IDLE * 3).await;
    assert_eq!((next.kills(), setup.events()), (0, Vec::new()));
}

/// Finalizes until the press gives up.
async fn give_up(setup: &Setup) -> FinalizeTimeout {
    let finalize = setup.finalizing().await;
    pass(FINALIZE - MOMENT).await;
    assert!(!finalize.is_finished());
    pass(MOMENT).await;
    match finalize.await.unwrap() {
        Err(FinalizeError::Late(late)) => late,
        other => unreachable!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_finalize_says_how_it_ended() {
    let ended = |outcome, late_by: Option<u64>, step| LateFinalize {
        outcome,
        late_by: late_by.map(Duration::from_secs),
        step,
        worker_held: false,
        worker_not_scheduled: false,
    };

    let setup = Setup::new();
    let worker = setup.create().await;
    let late = give_up(&setup).await;
    for step in [FinalizeStep::Decode, FinalizeStep::FinalLoadWait] {
        let dictation_session_id = SESSION.to_owned();
        worker
            .says(WorkerReply::FinalizeStep {
                dictation_session_id,
                step,
            })
            .await;
    }
    pass(Duration::from_secs(10)).await;
    worker.answers(Some("Late.")).await;
    let step = Some(FinalizeStep::FinalLoadWait);
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::LateAnswer, Some(10), step))
    );

    let worker = setup.create().await;
    let late = give_up(&setup).await;
    pass(Duration::from_secs(50)).await;
    worker.refuses("decode failed").await;
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::LateError, Some(50), None))
    );
    let cancels = |worker: &FakeWorker| {
        let sent = worker.sent();
        let cancels = sent
            .iter()
            .filter(|request| matches!(request, WorkerRequest::Cancel { .. }));
        cancels.count()
    };
    assert_eq!(cancels(&worker), 0);

    let worker = setup.create().await;
    let late = give_up(&setup).await;
    pass(LATE - MOMENT).await;
    assert_eq!(cancels(&worker), 0);
    pass(MOMENT).await;
    assert_eq!(cancels(&worker), 1);
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::NoAnswer, None, None))
    );

    let worker = setup.create().await;
    let late = give_up(&setup).await;
    worker.exits(Some(1)).await;
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::WorkerExit, None, None))
    );

    setup.create().await;
    let late = give_up(&setup).await;
    setup.client.release();
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::TurnedOff, None, None))
    );

    setup.create().await;
    let late = give_up(&setup).await;
    setup.client.dispose();
    assert_eq!(
        late.outcome().await,
        Some(ended(LateOutcome::TurnedOff, None, None))
    );
}

/// The original keeps one step for each session. A second finalize sets it back, and the first answer
/// takes it.
#[tokio::test(start_paused = true)]
async fn two_finalizes_of_a_session_share_one_step() {
    let setup = Setup::new();
    let worker = setup.create().await;
    let reached = |step| WorkerReply::FinalizeStep {
        dictation_session_id: SESSION.to_owned(),
        step,
    };
    let mut late = Vec::new();
    let first = setup.finalizing().await;
    worker.says(reached(FinalizeStep::Decode)).await;
    let second = setup.finalizing().await;
    pass(FINALIZE).await;
    for finalize in [first, second] {
        match finalize.await.unwrap() {
            Err(FinalizeError::Late(timeout)) => late.push(timeout),
            other => unreachable!("{other:?}"),
        }
    }
    worker.says(reached(FinalizeStep::FinalDecode)).await;
    setup.client.release();
    let mut steps = Vec::new();
    for timeout in late {
        steps.push(timeout.outcome().await.unwrap().step);
    }
    assert_eq!(steps, [Some(FinalizeStep::FinalDecode), None]);
}

#[tokio::test(start_paused = true)]
async fn a_late_finalize_knows_what_the_watchdog_saw_since() {
    let setup = Setup::new();
    let watchdog = Arc::clone(&setup.world.watchdog);
    for (held, not_scheduled) in [(1, 0), (0, 1), (0, 0)] {
        let worker = setup.create().await;
        // These lines are older than the finalize.
        watchdog.held_lines.fetch_add(1, Ordering::SeqCst);
        watchdog.not_scheduled_lines.fetch_add(1, Ordering::SeqCst);
        let late = give_up(&setup).await;
        watchdog.held_lines.fetch_add(held, Ordering::SeqCst);
        watchdog
            .not_scheduled_lines
            .fetch_add(not_scheduled, Ordering::SeqCst);
        worker.answers(Some("Late.")).await;
        let outcome = late.outcome().await.unwrap();
        assert_eq!(
            (outcome.worker_held, outcome.worker_not_scheduled),
            (held == 1, not_scheduled == 1)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_worker_that_is_still_decoding_is_left_alone() {
    let setup = Setup::new();
    setup.commit(CEILING + 1);
    let worker = setup.create().await;
    let _late = give_up(&setup).await;
    pass(Duration::from_secs(85)).await;
    worker.answers(Some("Late.")).await;
    // From the late answer, not from the moment the press gave up.
    pass(HEAVY_IDLE - MOMENT).await;
    assert_eq!(worker.kills(), 0);
    pass(MOMENT).await;
    assert_eq!(worker.kills(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_error_output_of_a_worker_is_taken_to_be_read() {
    let setup = Setup::new();
    setup.world.has_stderr.store(true, Ordering::SeqCst);
    setup.warm("en").await;
    assert_eq!(setup.world.captured.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_is_gone_stops_listening_to_its_worker() {
    let setup = Setup::new();
    let worker = setup.warm("en").await;
    drop(setup.client);
    worker
        .says(WorkerReply::ModelLoadFailed {
            model_id: "m".to_owned(),
        })
        .await;
    assert!(!worker.is_listened_to());
}

/// The words of the original's `FinalizeLateOutcomeKind`, which a report is grouped by.
#[test]
fn each_end_of_a_late_finalize_has_the_word_a_report_takes() {
    for (outcome, word) in [
        (LateOutcome::LateAnswer, "late_answer"),
        (LateOutcome::LateError, "late_error"),
        (LateOutcome::WorkerExit, "worker_exit"),
        (LateOutcome::NoAnswer, "no_answer"),
        (LateOutcome::TurnedOff, "turned_off"),
    ] {
        assert_eq!(outcome.as_str(), word);
    }
}

/// Keeps the messages of the log, or none.
struct Lines(Option<Arc<Mutex<Vec<String>>>>);

struct Message(String);

impl tracing::field::Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        if let Some(lines) = &self.0 {
            let mut message = Message(String::new());
            event.record(&mut message);
            lines.lock().unwrap().push(message.0);
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test(start_paused = true)]
async fn the_log_says_why_a_worker_was_let_go_of() {
    static EVERY_THREAD_LISTENS: std::sync::Once = std::sync::Once::new();
    EVERY_THREAD_LISTENS.call_once(|| {
        // Another test of this program may have set one already, which serves as well.
        let _ = tracing::subscriber::set_global_default(Lines(None));
    });
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(Lines(Some(Arc::clone(&lines))));
    let setup = Setup::new();
    setup.commit(CEILING + 1024 * 1024);
    setup.warm("en").await;
    pass(HEAVY_IDLE).await;
    setup.commit(0);
    setup.serve_session().await;
    pass(IDLE).await;
    setup.warm("en").await;
    setup.warm("fr").await;
    pass(IDLE).await;
    let lines = lines.lock().unwrap();
    let told: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|line| line.contains("recycling the dictation worker"))
        .collect();
    let megabytes = (CEILING + 1024 * 1024) / (1024 * 1024);
    assert_eq!(
        told,
        [
            format!(
                "[transcription] recycling the dictation worker (ceiling, commit {megabytes} MB)"
            )
            .as_str(),
            "[transcription] recycling the dictation worker (served-session, commit 0 MB)",
            "[transcription] recycling the dictation worker (engine-switch, commit 0 MB)",
        ]
    );
}
