//! The service with the real client, model store and detection, over fakes of what is outside. The cases
//! are the original's own.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_shared_types::{
    DictationConfig, DictationEngineMode, DictationMode, DictationModelProgress,
    DictationModelProgressStatus as Status, DictationRemoteEndpoint, DictationStartOptions,
    DictationStartResult, Number,
};
use kangentic_transcription::client::DictationError;
use kangentic_transcription::engines::FinalizeStep;
use kangentic_transcription::hardware::HardwareDetector;
use kangentic_transcription::messages::{EnsureEngine, WorkerReply, WorkerRequest};
use kangentic_transcription::models::{Downloader, ModelStore};
use kangentic_transcription::service::{
    ServiceEvent, ServiceParts, StartError, StopError, Tags, TranscriptionService, held_for_bucket,
    late_by_bucket,
};
use tokio::task::JoinHandle;

use super::fake_worker::{World, pass, settle};
use super::hardware::Made;
use super::outside::{FakeDisk, FakeHost, FakeReports, PIECE, Shared, folder_of, model};

const NEMOTRON: &str = "nemotron-streaming-0.6b-en";
const PARAKEET: &str = "parakeet-tdt-0.6b-v3";
const ZIPFORMER: &str = "streaming-zipformer-en";
const WHISPER: &str = "whisper-tiny-en";
const MOONSHINE: &str = "moonshine-base-en";

const HALF_AN_HOUR: Duration = Duration::from_secs(30 * 60);
const FINALIZE_LIMIT: Duration = Duration::from_secs(30);
const LATE_LIMIT: Duration = Duration::from_secs(90);

struct App {
    world: Arc<World>,
    disk: Arc<FakeDisk>,
    host: Arc<FakeHost>,
    reports: Arc<FakeReports>,
    service: TranscriptionService,
    events: Shared<ServiceEvent>,
}

/// An app with these models on its disk, and a worker that loads an engine at once.
fn app(installed: &[&str]) -> App {
    let world = Arc::new(World::default());
    world.answers_loads.store(true, Ordering::SeqCst);
    let disk = Arc::new(FakeDisk::default());
    for id in installed {
        disk.install(id);
    }
    let host = Arc::new(FakeHost::default());
    let reports = Arc::new(FakeReports::default());
    let downloader = Downloader::new(Arc::<FakeDisk>::clone(&disk), Arc::<FakeHost>::clone(&host));
    let service = TranscriptionService::new(ServiceParts {
        client: world.client(),
        models: ModelStore::new(downloader, Arc::new(folder_of)),
        hardware: HardwareDetector::new(Arc::new(Made::new("linux"))),
        reports: Arc::<FakeReports>::clone(&reports),
    });
    let events = Shared::default();
    let heard = Arc::clone(&events);
    service.listen(move |event| heard.lock().unwrap().push(event));
    App {
        world,
        disk,
        host,
        reports,
        service,
        events,
    }
}

/// Lets all that can go on do so, work on other threads included: the test's clock stands still for that.
async fn wait() {
    pass(Duration::from_millis(1)).await;
}

/// The worker is let go of at the last moment of this. The warm that follows looks at the disk on another
/// thread, which only `wait` waits for.
async fn idle_for_half_an_hour() {
    pass(HALF_AN_HOUR).await;
    wait().await;
}

fn options(mode: Option<DictationMode>) -> DictationStartOptions {
    DictationStartOptions {
        engine_mode: DictationEngineMode::Auto.into(),
        model_id: Some(None),
        live_model_id: Some(None),
        mode: mode.map(Into::into),
        language: "en".to_owned(),
    }
}

fn config(mode: DictationMode) -> DictationConfig {
    DictationConfig {
        enabled: Some(true),
        engine_mode: Some(DictationEngineMode::Auto.into()),
        mode: Some(mode.into()),
        language: Some("en".to_owned()),
        ..DictationConfig::default()
    }
}

/// The Zipformer live, and this final model.
fn with_final(id: &str) -> DictationConfig {
    DictationConfig {
        live_model_id: Some(Some(ZIPFORMER.to_owned())),
        model_id: Some(Some(id.to_owned())),
        ..config(DictationMode::Custom)
    }
}

fn mebibytes(ids: &[&str]) -> u64 {
    ids.iter()
        .map(|id| u64::from(model(id).approx_size_mb) * 1024 * 1024)
        .sum()
}

impl App {
    /// A press on the Zipformer alone.
    async fn press(&self) -> String {
        let started = self.service.start(options(Some(DictationMode::Fast))).await;
        started.unwrap().dictation_session_id
    }

    fn start(
        &self,
        options: DictationStartOptions,
    ) -> JoinHandle<Result<DictationStartResult, StartError>> {
        let service = self.service.clone();
        tokio::spawn(async move { service.start(options).await })
    }

    fn stop(
        &self,
        session: &str,
        expected_frames: Option<u64>,
    ) -> JoinHandle<Result<String, StopError>> {
        let (service, session) = (self.service.clone(), session.to_owned());
        tokio::spawn(async move { service.finalize(&session, expected_frames).await })
    }

    async fn stop_with(&self, session: &str, text: &str) -> String {
        let stop = self.stop(session, None);
        settle().await;
        self.world.worker().answers(Some(text)).await;
        stop.await.unwrap().unwrap()
    }

    fn sent(&self) -> Vec<WorkerRequest> {
        self.world.worker().sent()
    }

    fn was_cancelled(&self, session: &str) -> bool {
        self.sent().contains(&WorkerRequest::Cancel {
            dictation_session_id: session.to_owned(),
        })
    }

    /// The engines the last worker was told to warm.
    fn warmed(&self) -> Vec<EnsureEngine> {
        if self.world.started() == 0 {
            return Vec::new();
        }
        let warms = self.sent().into_iter().filter_map(|request| match request {
            WorkerRequest::Prewarm { engine, .. } => Some(*engine),
            _ => None,
        });
        warms.collect()
    }

    /// The engines of the sessions the last worker was told to create.
    fn created(&self) -> Vec<EnsureEngine> {
        let creates = self.sent().into_iter().filter_map(|request| match request {
            WorkerRequest::CreateSession { engine, .. } => Some(*engine),
            _ => None,
        });
        creates.collect()
    }

    fn heard(&self) -> Vec<ServiceEvent> {
        self.events.lock().unwrap().clone()
    }

    fn progress(&self) -> Vec<DictationModelProgress> {
        let events = self.heard().into_iter().filter_map(|event| match event {
            ServiceEvent::ModelProgress(progress) => Some(progress),
            _ => None,
        });
        events.collect()
    }

    fn statuses(&self) -> Vec<Status> {
        self.progress()
            .iter()
            .map(|progress| progress.status)
            .collect()
    }

    /// The tags of each report, with the error's name.
    fn reported(&self) -> Vec<(String, Tags, Tags)> {
        let reports = self.reports.reports.lock().unwrap();
        let reports = reports.iter().map(|report| {
            let name = report.error.name.clone().unwrap();
            (name, report.tags.clone(), report.detail_tags.clone())
        });
        reports.collect()
    }

    fn used(&self) -> usize {
        self.reports.used.load(Ordering::SeqCst)
    }

    async fn refuses_model(&self, id: &str) {
        let model_id = id.to_owned();
        self.world
            .worker()
            .says(WorkerReply::ModelLoadFailed { model_id })
            .await;
        wait().await;
    }
}

fn failed(id: &str, error: &str) -> DictationModelProgress {
    DictationModelProgress {
        model_id: id.to_owned(),
        status: Status::Error,
        downloaded_bytes: Number::ZERO,
        total_bytes: Number::ZERO,
        model_downloaded_bytes: None,
        model_total_bytes: None,
        error: Some(error.to_owned()),
    }
}

fn done(id: &str, bytes: u64) -> DictationModelProgress {
    DictationModelProgress {
        status: Status::Done,
        downloaded_bytes: bytes.into(),
        total_bytes: bytes.into(),
        error: None,
        ..failed(id, "")
    }
}

// A press and its text.

#[tokio::test(start_paused = true)]
async fn a_finished_press_gives_its_text_and_counts_once() {
    let app = app(&[ZIPFORMER]);
    assert_eq!(
        app.service.finalize("never-started", None).await.unwrap(),
        ""
    );

    let session = app.press().await;
    assert!(app.service.is_active(&session));
    app.world.worker().hears(&session, "hel").await;
    assert_eq!(app.stop_with(&session, "hello").await, "hello");
    app.world.worker().hears(&session, "a late one").await;

    assert!(!app.service.is_active(&session));
    assert_eq!(app.used(), 1);
    assert_eq!(app.service.finalize(&session, None).await.unwrap(), "");
    assert_eq!(app.used(), 1);
    assert_eq!(
        app.heard(),
        [
            ServiceEvent::Partial {
                dictation_session_id: session.clone(),
                text: "hel".to_owned()
            },
            ServiceEvent::Final {
                dictation_session_id: session,
                text: "hello".to_owned()
            },
        ]
    );
}

/// The app forgets a session's window as soon as it has the answer. Here a download on another thread is
/// in the middle of an event.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_comes_after_the_final_event() {
    const LONG_ENOUGH: Duration = Duration::from_millis(100);
    let app = app(&[ZIPFORMER]);
    let session = app.press().await;
    let (let_go, held) = std::sync::mpsc::channel::<()>();
    let events = Arc::clone(&app.events);
    // The listener waits for this lock.
    let holding = std::thread::spawn(move || {
        let _events = events.lock().unwrap();
        let _ = held.recv();
    });
    tokio::time::sleep(LONG_ENOUGH).await;
    app.host.hold(PARAKEET);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Balanced))));
    tokio::time::sleep(LONG_ENOUGH).await;

    let stop = app.stop(&session, None);
    tokio::time::sleep(LONG_ENOUGH).await;
    app.world.worker().answers(Some("hello")).await;
    tokio::time::sleep(LONG_ENOUGH).await;
    assert!(!stop.is_finished());

    let_go.send(()).unwrap();
    assert_eq!(stop.await.unwrap().unwrap(), "hello");
    let last = ServiceEvent::Final {
        dictation_session_id: session,
        text: "hello".to_owned(),
    };
    assert!(app.heard().contains(&last));
    holding.join().unwrap();
    app.host.let_go();
    warm.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_text_waits_for_the_last_frames_but_not_for_long() {
    let app = app(&[ZIPFORMER]);
    let session = app.press().await;
    let asked = |app: &App| matches!(app.sent().last(), Some(WorkerRequest::Finalize { .. }));

    app.service.ingest(&session, vec![1]);
    let stop = app.stop(&session, Some(2));
    pass(Duration::from_millis(400)).await;
    assert!(!asked(&app));
    app.service.ingest(&session, vec![2]);
    settle().await;
    assert!(asked(&app));
    app.world.worker().answers(Some("both")).await;
    assert_eq!(stop.await.unwrap().unwrap(), "both");

    let session = app.press().await;
    let stop = app.stop(&session, Some(2));
    pass(Duration::from_millis(499)).await;
    assert!(!asked(&app));
    pass(Duration::from_millis(1)).await;
    assert!(asked(&app));
    app.world.worker().answers(None).await;
    assert_eq!(stop.await.unwrap().unwrap(), "");
}

#[tokio::test(start_paused = true)]
async fn a_press_cancelled_while_it_waits_for_frames_has_no_text() {
    let app = app(&[ZIPFORMER]);
    let session = app.press().await;
    let stop = app.stop(&session, Some(5));
    settle().await;
    app.service.cancel(&session);

    assert_eq!(stop.await.unwrap().unwrap(), "");
    assert_eq!(app.used(), 0);
    assert_eq!(app.heard(), []);
    assert!(matches!(
        app.sent().last(),
        Some(WorkerRequest::Cancel { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn a_failed_request_ends_the_workers_session_too() {
    let app = app(&[ZIPFORMER]);
    let session = app.press().await;
    let stop = app.stop(&session, None);
    settle().await;
    app.world.worker().refuses("decode failed").await;
    let failure = stop.await.unwrap().unwrap_err();
    assert!(
        matches!(failure, StopError::Failed(DictationError::Worker(text)) if text == "decode failed")
    );
    assert!(app.was_cancelled(&session));
    assert!(!app.service.is_active(&session));
    assert_eq!(app.used(), 0);

    app.world.answers_loads.store(false, Ordering::SeqCst);
    let start = app.start(options(Some(DictationMode::Fast)));
    wait().await;
    app.world.worker().refuses("no such engine").await;
    assert_eq!(
        start.await.unwrap().unwrap_err().to_string(),
        "no such engine"
    );
    assert!(app.was_cancelled("dictation-2"));
    assert!(!app.service.is_active("dictation-2"));
    // The model is fine, so nothing shows against it.
    assert_eq!(app.progress(), []);
}

// The settings.

#[tokio::test(start_paused = true)]
async fn the_mode_decides_the_models() {
    let cases = [
        (
            Some(DictationMode::Balanced),
            vec![PARAKEET],
            PARAKEET,
            false,
        ),
        (Some(DictationMode::Fast), vec![ZIPFORMER], ZIPFORMER, true),
        (None, vec![NEMOTRON, PARAKEET], PARAKEET, false),
    ];
    for (mode, models, named, sentence_case) in cases {
        let app = app(&[NEMOTRON, PARAKEET, ZIPFORMER]);
        let started = app.service.start(options(mode)).await.unwrap();
        assert_eq!(started.model_id.as_deref(), Some(named));
        assert_eq!(started.sentence_case_final, sentence_case);
        assert!(!started.needs_download);
        let engine = &app.created()[0];
        let sent: Vec<&str> = engine
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect();
        assert_eq!(sent, models);
        assert_eq!(engine.selection.live_model_id.as_deref(), Some(models[0]));
        assert_eq!(
            engine.selection.final_model_id.as_deref(),
            models.get(1).copied()
        );
        assert_eq!(engine.warm_cap, 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_press_finds_the_engine_that_was_warmed() {
    let app = app(&[PARAKEET]);
    app.service
        .prewarm(Some(config(DictationMode::Balanced)))
        .await;
    let start = app.service.start(options(Some(DictationMode::Balanced)));
    start.await.unwrap();
    assert_eq!(app.warmed()[0].engine_key, app.created()[0].engine_key);
}

#[tokio::test(start_paused = true)]
async fn the_settings_say_when_the_worker_gave_up() {
    let app = app(&[ZIPFORMER]);
    let info = app.service.info(&config(DictationMode::Fast)).await;
    assert_eq!((info.worker_unavailable, info.worker_error), (false, None));
    assert_eq!(info.installed_models, [ZIPFORMER]);

    app.world
        .crashes
        .lock()
        .unwrap()
        .extend([Some(1), Some(1), Some(9)]);
    let info = app.service.info(&config(DictationMode::Fast)).await;
    assert!(info.worker_unavailable);
    assert_eq!(info.worker_error.as_deref(), Some("exited with code 9"));
}

// Warming.

#[tokio::test(start_paused = true)]
async fn turning_dictation_off_ends_the_sessions_and_the_worker() {
    let app = app(&[ZIPFORMER]);
    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    assert_eq!(app.warmed().len(), 1);
    let session = app.press().await;

    app.service.prewarm(None).await;

    assert!(app.was_cancelled(&session));
    assert_eq!(app.world.worker().kills(), 1);
    assert_eq!(app.service.finalize(&session, None).await.unwrap(), "");
}

#[tokio::test(start_paused = true)]
async fn sessions_end_in_the_order_they_started() {
    let app = app(&[ZIPFORMER]);
    let mut sessions = Vec::new();
    for _ in 0..11 {
        sessions.push(app.press().await);
    }
    app.service.prewarm(None).await;
    let cancelled: Vec<String> = app
        .sent()
        .into_iter()
        .filter_map(|request| match request {
            WorkerRequest::Cancel {
                dictation_session_id,
            } => Some(dictation_session_id),
            _ => None,
        })
        .collect();
    assert_eq!(cancelled, sessions);
}

#[tokio::test(start_paused = true)]
async fn an_idle_worker_is_replaced_by_a_warm_one_while_dictation_is_on() {
    let app = app(&[ZIPFORMER]);
    // Nothing named any settings to warm yet.
    let session = app.press().await;
    app.stop_with(&session, "one").await;
    idle_for_half_an_hour().await;
    assert_eq!(app.world.worker().kills(), 1);
    assert_eq!(app.world.started(), 1);

    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    let session = app.press().await;
    app.stop_with(&session, "two").await;
    assert_eq!(app.world.started(), 2);
    idle_for_half_an_hour().await;
    assert_eq!(app.world.started(), 3);
    assert_eq!(app.warmed().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_warm_nobody_asked_for_fails_in_silence() {
    let app = app(&[ZIPFORMER]);
    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    let session = app.press().await;
    app.stop_with(&session, "one").await;
    app.disk.lose_everything();
    app.host.fail(ZIPFORMER, None, "network unreachable");

    idle_for_half_an_hour().await;
    assert_eq!(app.host.requests_for(ZIPFORMER), 1);
    assert_eq!(app.progress(), []);
    assert_eq!(app.reported(), []);

    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    assert_eq!(app.progress(), [failed(ZIPFORMER, "network unreachable")]);
    assert_eq!(app.world.started(), 1);
}

#[tokio::test(start_paused = true)]
async fn turning_dictation_off_stops_a_warm_that_is_under_way() {
    let app = app(&[]);
    app.host.hold(ZIPFORMER);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    wait().await;
    app.service.prewarm(None).await;
    app.host.let_go();
    warm.await.unwrap();
    assert_eq!(app.world.started(), 0);
    assert!(!app.statuses().contains(&Status::Error));

    // Now while the worker loads.
    app.world.answers_loads.store(false, Ordering::SeqCst);
    let shown = app.progress().len();
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    wait().await;
    assert_eq!(app.warmed().len(), 1);
    app.service.prewarm(None).await;
    warm.await.unwrap();
    assert_eq!(app.progress().len(), shown);
    assert_eq!(app.reported(), []);
}

#[tokio::test(start_paused = true)]
async fn a_download_that_fails_after_dictation_is_off_is_nobodys_failure() {
    let app = app(&[]);
    app.host.hold(ZIPFORMER);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    wait().await;
    app.service.prewarm(None).await;
    app.host.fail(ZIPFORMER, None, "disk full");
    app.host.let_go();
    warm.await.unwrap();
    assert_eq!(app.host.requests_for(ZIPFORMER), 2);
    assert!(!app.statuses().contains(&Status::Error));
    assert_eq!(app.reported(), []);
}

#[tokio::test(start_paused = true)]
async fn only_the_newest_settings_reach_the_worker() {
    let app = app(&[PARAKEET]);
    app.host.hold(ZIPFORMER);
    let old = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    wait().await;
    app.service
        .prewarm(Some(config(DictationMode::Balanced)))
        .await;
    app.host.let_go();
    old.await.unwrap();
    assert_eq!(app.warmed().len(), 1);
    assert_eq!(app.warmed()[0].models[0].id, PARAKEET);
}

#[tokio::test(start_paused = true)]
async fn a_warm_the_worker_refuses_shows_nothing_on_the_bar() {
    let app = app(&[ZIPFORMER]);
    app.world.answers_loads.store(false, Ordering::SeqCst);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    wait().await;
    app.world.worker().refuses("load failed").await;
    warm.await.unwrap();
    assert_eq!(app.progress(), []);
}

#[tokio::test(start_paused = true)]
async fn quitting_ends_the_sessions_and_the_worker_for_good() {
    let app = app(&[ZIPFORMER]);
    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    let session = app.press().await;
    app.service.dispose();
    assert!(app.was_cancelled(&session));
    assert_eq!(app.world.worker().kills(), 1);
    idle_for_half_an_hour().await;
    assert_eq!(app.world.started(), 1);
}

// Downloads and their bar.

#[tokio::test(start_paused = true)]
async fn the_bar_counts_the_whole_set_and_each_model_beside_it() {
    let app = app(&[]);
    *app.host.pace.lock().unwrap() = Duration::from_millis(200);
    app.service
        .download_model(&config(DictationMode::Accurate))
        .await
        .unwrap();

    let progress = app.progress();
    let total = mebibytes(&[NEMOTRON, PARAKEET]);
    let piece = PIECE as u64;
    let downloading = |id: &str, prior: u64, bytes: u64| DictationModelProgress {
        model_id: id.to_owned(),
        status: Status::Downloading,
        downloaded_bytes: (prior + bytes).into(),
        total_bytes: total.into(),
        model_downloaded_bytes: Some(bytes.into()),
        model_total_bytes: Some(mebibytes(&[id]).into()),
        error: None,
    };
    let first_of = |id: &str| {
        progress
            .iter()
            .position(|progress| progress.model_id == id)
            .unwrap()
    };
    let prior = mebibytes(&[NEMOTRON]);
    let second = first_of(PARAKEET);
    assert_eq!(progress[0], downloading(NEMOTRON, 0, piece));
    assert_eq!(progress[1], downloading(NEMOTRON, 0, 2 * piece));
    assert_eq!(progress[second], downloading(PARAKEET, prior, piece));
    let end = progress.len();
    assert_eq!(
        progress[end - 2],
        downloading(PARAKEET, prior, mebibytes(&[PARAKEET]))
    );
    assert_eq!(progress[end - 1], done(NEMOTRON, total));
}

#[tokio::test(start_paused = true)]
async fn the_bar_moves_at_most_every_150_ms_and_gets_to_its_end() {
    let app = app(&[]);
    *app.host.pace.lock().unwrap() = Duration::from_millis(40);
    app.service.prewarm(Some(config(DictationMode::Fast))).await;

    let total = mebibytes(&[ZIPFORMER]);
    let shown: Vec<Number> = app
        .progress()
        .iter()
        .map(|progress| progress.downloaded_bytes)
        .collect();
    // Eight pieces came. The first shows, and the fifth is the next one 150 ms later.
    assert_eq!(
        shown,
        [PIECE as u64, 5 * PIECE as u64, total, total].map(Number::from)
    );
    assert_eq!(app.statuses()[2..], [Status::Downloading, Status::Done]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_download_names_its_model() {
    for (failing, fetched_second) in [(PARAKEET, true), (NEMOTRON, false)] {
        let app = app(&[]);
        app.host.fail(failing, None, "disk full");
        let expected = failed(failing, "disk full");

        let failure = app
            .service
            .download_model(&config(DictationMode::Accurate))
            .await
            .unwrap_err();
        assert_eq!(
            (failure.model_id, failure.to_string().as_str()),
            (failing, "disk full")
        );
        assert_eq!(app.progress().last(), Some(&expected));
        assert_eq!(app.host.requests_for(PARAKEET) > 0, fetched_second);
        // The caller has the error, and reports what is worth it.
        assert_eq!(app.reported(), []);

        let failure = app.service.start(options(None)).await.unwrap_err();
        assert_eq!(failure.to_string(), "disk full");
        app.service
            .prewarm(Some(config(DictationMode::Accurate)))
            .await;
        let errors: Vec<_> = app
            .progress()
            .into_iter()
            .filter(|shown| shown.status == Status::Error)
            .collect();
        assert_eq!(errors, [expected.clone(), expected.clone(), expected]);
        assert_eq!(app.world.started(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_press_downloads_what_is_missing_and_says_so() {
    let app = app(&[]);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Fast))));
    let started = app
        .service
        .start(options(Some(DictationMode::Fast)))
        .await
        .unwrap();
    warm.await.unwrap();
    assert!(started.needs_download);
    // The warm and the press shared one preparation.
    assert_eq!(
        app.host.requests_for(ZIPFORMER),
        model(ZIPFORMER).files.list.len()
    );
    let statuses = app.statuses();
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == Status::Done)
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn changed_settings_take_the_bar_and_share_the_download() {
    let app = app(&[]);
    app.host.hold(ZIPFORMER);
    let old = tokio::spawn(app.service.prewarm(Some(with_final(WHISPER))));
    wait().await;
    assert_eq!(app.progress().len(), 1);
    let new = tokio::spawn(app.service.prewarm(Some(with_final(MOONSHINE))));
    wait().await;
    assert_eq!(app.progress().len(), 2);
    app.host.let_go();
    old.await.unwrap();
    new.await.unwrap();

    let progress = app.progress();
    let total: Number = mebibytes(&[ZIPFORMER, MOONSHINE]).into();
    assert!(
        progress[1..]
            .iter()
            .all(|progress| progress.total_bytes == total)
    );
    assert_eq!(
        app.statuses()
            .iter()
            .filter(|status| **status == Status::Done)
            .count(),
        1
    );
    assert_eq!(app.statuses().last(), Some(&Status::Done));
    for id in [ZIPFORMER, WHISPER, MOONSHINE] {
        assert_eq!(
            app.host.requests_for(id),
            model(id).files.list.len(),
            "{id}"
        );
    }
    assert_eq!(app.warmed().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_bar_ends_when_the_new_choice_is_installed_and_comes_back_with_the_old_one() {
    let app = app(&[PARAKEET]);
    app.host.hold(ZIPFORMER);
    let old = tokio::spawn(app.service.prewarm(Some(with_final(WHISPER))));
    wait().await;
    app.service
        .prewarm(Some(config(DictationMode::Balanced)))
        .await;
    let progress = app.progress();
    assert_eq!(progress.len(), 2);
    // The bar as it was, with its end.
    let ended = DictationModelProgress {
        status: Status::Done,
        ..progress[0].clone()
    };
    assert_eq!(progress[1], ended);

    *app.host.pace.lock().unwrap() = Duration::from_millis(200);
    let back = tokio::spawn(app.service.prewarm(Some(with_final(WHISPER))));
    wait().await;
    app.host.let_go();
    old.await.unwrap();
    back.await.unwrap();
    let progress = app.progress();
    let shows_whisper = |shown: &DictationModelProgress| {
        shown.model_id == WHISPER && shown.status == Status::Downloading
    };
    assert!(progress[2..].iter().any(shows_whisper));
    assert_eq!(
        progress.last(),
        Some(&done(ZIPFORMER, mebibytes(&[ZIPFORMER, WHISPER])))
    );
}

// A model the speech library refused.

#[tokio::test(start_paused = true)]
async fn a_refused_model_is_deleted_downloaded_and_warmed_once_in_a_run() {
    let app = app(&[ZIPFORMER]);
    app.service.prewarm(Some(config(DictationMode::Fast))).await;
    let files = model(ZIPFORMER).files.list.len();

    app.refuses_model("not-a-model").await;
    assert_eq!(app.disk.deletes(), 0);

    app.refuses_model(ZIPFORMER).await;
    assert_eq!(*app.disk.deleted.lock().unwrap(), [ZIPFORMER]);
    assert_eq!(app.host.requests_for(ZIPFORMER), files);
    assert_eq!(
        app.progress().last(),
        Some(&done(ZIPFORMER, mebibytes(&[ZIPFORMER])))
    );
    assert_eq!(app.warmed().len(), 2);

    app.refuses_model(ZIPFORMER).await;
    assert_eq!(
        (app.disk.deletes(), app.host.requests_for(ZIPFORMER)),
        (1, files)
    );
}

#[tokio::test(start_paused = true)]
async fn a_replaced_model_warms_nothing_while_dictation_is_off() {
    let app = app(&[ZIPFORMER]);
    app.press().await;
    app.refuses_model(ZIPFORMER).await;
    assert_eq!(app.disk.deletes(), 1);
    assert_eq!(app.warmed().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_model_that_cannot_be_deleted_is_tried_again() {
    let app = app(&[ZIPFORMER]);
    app.press().await;
    app.disk.refuses_delete.store(true, Ordering::SeqCst);
    app.refuses_model(ZIPFORMER).await;
    assert_eq!(app.host.requests_for(ZIPFORMER), 0);

    app.disk.refuses_delete.store(false, Ordering::SeqCst);
    app.host.fail(ZIPFORMER, None, "Download failed (503)");
    app.refuses_model(ZIPFORMER).await;
    assert_eq!(
        (app.disk.deletes(), app.host.requests_for(ZIPFORMER)),
        (1, 1)
    );
    assert_eq!(app.progress(), [failed(ZIPFORMER, "Download failed (503)")]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_model_waits_for_a_preparation_that_runs() {
    let app = app(&[ZIPFORMER]);
    app.press().await;
    app.host.hold(PARAKEET);
    let warm = tokio::spawn(app.service.prewarm(Some(config(DictationMode::Balanced))));
    wait().await;
    app.refuses_model(PARAKEET).await;
    assert_eq!(app.disk.deletes(), 0);

    app.host.let_go();
    warm.await.unwrap();
    wait().await;
    assert_eq!(app.disk.deletes(), 1);
    assert_eq!(
        app.host.requests_for(PARAKEET),
        2 * model(PARAKEET).files.list.len()
    );
    assert_eq!(app.warmed().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_press_waits_for_the_model_that_is_being_replaced() {
    let app = app(&[ZIPFORMER, PARAKEET]);
    app.press().await;
    app.host.hold(ZIPFORMER);
    app.refuses_model(ZIPFORMER).await;
    let press = app.start(options(Some(DictationMode::Fast)));
    wait().await;
    assert_eq!(
        (app.host.requests_for(ZIPFORMER), app.created().len()),
        (1, 1)
    );

    // Another engine goes ahead, and leaves the bar to the replacement.
    app.service
        .prewarm(Some(config(DictationMode::Balanced)))
        .await;
    assert_eq!(app.statuses(), [Status::Downloading]);

    app.host.let_go();
    let started = press.await.unwrap().unwrap();
    assert!(!started.needs_download);
    assert_eq!(app.created().len(), 2);
    assert_eq!(
        app.host.requests_for(ZIPFORMER),
        model(ZIPFORMER).files.list.len()
    );
    assert_eq!(app.statuses().last(), Some(&Status::Done));
}

// What is reported.

/// Starts a press whose engine fails in this way, and gives what was reported.
async fn reported_after(
    options: DictationStartOptions,
    fail: impl AsyncFnOnce(&App),
) -> Vec<(String, Tags, Tags)> {
    let app = app(&[ZIPFORMER, NEMOTRON]);
    app.world.answers_loads.store(false, Ordering::SeqCst);
    let start = app.start(options);
    wait().await;
    fail(&app).await;
    start.await.unwrap().unwrap_err();
    app.reported()
}

fn prepare_report(name: &str) -> (String, Tags, Tags) {
    (
        name.to_owned(),
        Tags::from([("stage", "prepare")]),
        Tags::new(),
    )
}

#[tokio::test(start_paused = true)]
async fn only_a_defect_is_reported() {
    let local = || options(Some(DictationMode::Fast));
    let remote = || DictationStartOptions {
        engine_mode: DictationEngineMode::Remote.into(),
        ..local()
    };
    let refuse = async |app: &App| {
        app.world
            .worker()
            .refuses("could not reach the server")
            .await
    };
    let hang = async |_: &App| pass(Duration::from_secs(120)).await;
    let exit = async |app: &App| app.world.worker().exits(Some(1)).await;
    let turn_off = async |app: &App| app.service.prewarm(None).await;

    assert_eq!(
        reported_after(local(), refuse).await,
        [prepare_report("DictationWorkerError")]
    );
    assert_eq!(reported_after(remote(), refuse).await, []);
    assert_eq!(
        reported_after(local(), hang).await,
        [prepare_report("DictationTimeoutError")]
    );
    assert_eq!(reported_after(local(), exit).await, []);
    assert_eq!(reported_after(local(), turn_off).await, []);

    let app = app(&[ZIPFORMER]);
    app.world.refuses_start.store(true, Ordering::SeqCst);
    let failure = app.service.start(local()).await.unwrap_err();
    assert_eq!(failure.to_string(), "Dictation is unavailable right now");
    assert_eq!(app.reported(), []);
}

#[tokio::test(start_paused = true)]
async fn a_download_is_reported_unless_the_network_failed() {
    for (code, reports) in [("ECONNRESET", 0), ("ENOSPC", 1)] {
        let app = app(&[]);
        app.host.fail(ZIPFORMER, Some(code), "no");
        app.service
            .start(options(Some(DictationMode::Fast)))
            .await
            .unwrap_err();
        let expected = (
            "Error".to_owned(),
            Tags::from([("stage", "download")]),
            Tags::new(),
        );
        assert_eq!(app.reported(), vec![expected; reports]);
    }
}

// A worker that takes too long over the text.

/// A press on the default models, with this text on the screen.
async fn slow_press(app: &App, partial: &str) -> (String, JoinHandle<Result<String, StopError>>) {
    let started = app.service.start(options(None)).await.unwrap();
    let session = started.dictation_session_id;
    app.world.worker().hears(&session, partial).await;
    for _ in 0..600 {
        app.service.ingest(&session, Vec::new());
    }
    let stop = app.stop(&session, None);
    settle().await;
    (session, stop)
}

fn finalize_tags(outcome: &'static str) -> Tags {
    Tags::from([("stage", "finalize"), ("outcome", outcome)])
}

#[tokio::test(start_paused = true)]
async fn a_late_text_leaves_the_words_the_user_saw_and_one_report() {
    let app = app(&[NEMOTRON, PARAKEET]);
    let (session, stop) = slow_press(&app, "ship the release notes").await;
    for step in [FinalizeStep::Decode, FinalizeStep::FinalLoadWait] {
        let dictation_session_id = session.clone();
        let reply = WorkerReply::FinalizeStep {
            dictation_session_id,
            step,
        };
        app.world.worker().says(reply).await;
    }
    app.world.watchdog.held_lines.fetch_add(1, Ordering::SeqCst);
    pass(FINALIZE_LIMIT).await;
    assert_eq!(stop.await.unwrap().unwrap(), "ship the release notes");
    assert_eq!(app.used(), 1);
    assert_eq!(app.reported(), []);

    pass(Duration::from_secs(10)).await;
    app.world
        .worker()
        .answers(Some("Ship the release notes."))
        .await;
    let details = Tags::from([
        ("late_by", "<15s"),
        ("finalize_step", "final_load_wait"),
        ("engine", "hybrid"),
        ("live_model_kind", "online-transducer"),
        ("final_model_kind", "offline-nemo-transducer"),
        ("held_for", "10-60s"),
        ("committed", "partial"),
        ("worker_held", "yes"),
        ("worker_not_scheduled", "no"),
    ]);
    let expected = (
        "DictationTimeoutError".to_owned(),
        finalize_tags("late_answer"),
        details,
    );
    assert_eq!(app.reported(), [expected]);
    // The worker ended the session itself.
    assert!(!app.was_cancelled(&session));
    let last = app.heard().pop();
    assert!(
        matches!(last, Some(ServiceEvent::Final { text, .. }) if text == "ship the release notes")
    );
}

#[tokio::test(start_paused = true)]
async fn with_no_words_to_keep_a_late_text_is_a_refusal() {
    for partial in ["", "   "] {
        let app = app(&[NEMOTRON, PARAKEET]);
        let (session, stop) = slow_press(&app, partial).await;
        pass(FINALIZE_LIMIT).await;
        let failure = stop.await.unwrap().unwrap_err();
        assert!(matches!(failure, StopError::Refused(_)));
        assert_eq!(
            failure.to_string(),
            "The dictation worker did not respond in time"
        );
        assert_eq!(app.used(), 0);
        assert!(!app.was_cancelled(&session));

        pass(LATE_LIMIT).await;
        assert!(app.was_cancelled(&session));
        let (_, tags, details) = &app.reported()[0];
        assert_eq!(*tags, finalize_tags("no_answer"));
        assert_eq!(details["finalize_step"], "not_started");
        assert_eq!(details["committed"], "none");
        assert!(!details.contains_key("late_by"));
    }
}

#[tokio::test(start_paused = true)]
async fn the_report_says_how_the_wait_ended() {
    let app = app(&[NEMOTRON, PARAKEET]);
    let (_, stop) = slow_press(&app, "hello").await;
    pass(FINALIZE_LIMIT + Duration::from_secs(50)).await;
    stop.await.unwrap().unwrap();
    app.world.worker().refuses("decode failed").await;
    let (_, stop) = slow_press(&app, "hello").await;
    pass(FINALIZE_LIMIT).await;
    stop.await.unwrap().unwrap();
    app.world.worker().exits(Some(1)).await;

    let reported = app.reported();
    assert_eq!(reported[0].1, finalize_tags("late_error"));
    assert_eq!(reported[0].2["late_by"], "45-90s");
    assert_eq!(reported[1].1, finalize_tags("worker_exit"));

    // Turned off, or a quit: no defect.
    for quits in [false, true] {
        let (_, stop) = slow_press(&app, "hello").await;
        pass(FINALIZE_LIMIT).await;
        stop.await.unwrap().unwrap();
        if quits {
            app.service.dispose();
        } else {
            app.service.prewarm(None).await;
        }
        pass(LATE_LIMIT).await;
        assert_eq!(app.reported().len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_slow_server_of_the_user_is_not_reported() {
    let app = app(&[NEMOTRON]);
    let remote = DictationStartOptions {
        engine_mode: DictationEngineMode::Remote.into(),
        ..options(None)
    };
    let session = app
        .service
        .start(remote)
        .await
        .unwrap()
        .dictation_session_id;
    app.world.worker().hears(&session, "hello").await;
    let stop = app.stop(&session, None);
    pass(FINALIZE_LIMIT + LATE_LIMIT).await;
    assert_eq!(stop.await.unwrap().unwrap(), "hello");
    assert_eq!(app.reported(), []);
}

/// `config_of` keeps this from the original: only the settings know the address, and a press does not pass it on.
#[tokio::test(start_paused = true)]
async fn a_press_on_a_cloud_service_names_no_server_and_ends_with_its_error() {
    let app = app(&[NEMOTRON]);
    let endpoint = DictationRemoteEndpoint {
        url: Some("https://speech.test/v1".to_owned()),
        api_key: None,
        model: None,
    };
    let cloud = DictationConfig {
        engine_mode: Some(DictationEngineMode::Remote.into()),
        remote: Some(endpoint.clone()),
        ..config(DictationMode::Custom)
    };
    app.service.prewarm(Some(cloud)).await;
    assert_eq!(app.warmed()[0].remote, Some(endpoint));

    let press = DictationStartOptions {
        engine_mode: DictationEngineMode::Remote.into(),
        ..options(Some(DictationMode::Custom))
    };
    let session = app.service.start(press).await.unwrap();
    let session = session.dictation_session_id;
    assert_eq!(app.created()[0].remote, None);

    let stop = app.stop(&session, None);
    settle().await;
    let refusal = "No cloud endpoint configured. Set it under Settings > Dictation > Cloud.";
    app.world.worker().refuses(refusal).await;
    assert_eq!(stop.await.unwrap().unwrap_err().to_string(), refusal);
    assert!(!app.service.is_active(&session));
}

#[test]
fn times_fall_into_the_originals_buckets() {
    let late =
        [0, 14_999, 15_000, 44_999, 45_000].map(|ms| late_by_bucket(Duration::from_millis(ms)));
    assert_eq!(late, ["<15s", "<15s", "15-45s", "15-45s", "45-90s"]);
    let held = [499, 500, 2_999, 3_000, 14_999, 15_000].map(held_for_bucket);
    assert_eq!(held, ["<10s", "10-60s", "10-60s", "1-5m", "1-5m", "5m+"]);
}

#[tokio::test]
async fn deleting_a_model_nobody_knows_removes_nothing() {
    let disk = Arc::new(FakeDisk::default());
    disk.install(ZIPFORMER);
    let downloader = Downloader::new(disk.clone(), Arc::new(FakeHost::default()));
    let store = ModelStore::new(downloader, Arc::new(folder_of));
    store.delete("no-such-model").await.unwrap();
    assert_eq!(disk.deletes(), 0);
    assert!(store.is_installed(model(ZIPFORMER)).await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn sound_for_a_session_that_is_not_there_goes_nowhere() {
    let app = app(&[ZIPFORMER]);
    app.press().await;
    let before = app.sent().len();
    app.service.ingest("dictation-99", vec![1, 2]);
    assert_eq!(app.sent().len(), before);
}

/// The owners of the sessions reach the service through this.
#[tokio::test(start_paused = true)]
async fn a_window_can_ask_after_its_session_and_drop_it() {
    let app = app(&[ZIPFORMER]);
    let session = app.press().await;
    let sessions: &dyn kangentic_transcription::owners::DictationSessions = &app.service;
    assert!(sessions.is_active(&session));
    sessions.cancel(&session);
    assert!(!sessions.is_active(&session));
    assert!(app.was_cancelled(&session));
}

/// A cloud engine with no live model has nothing to download.
#[tokio::test(start_paused = true)]
async fn a_download_of_settings_that_need_no_model_shows_no_bar() {
    let app = app(&[]);
    let remote = DictationConfig {
        engine_mode: Some(DictationEngineMode::Remote.into()),
        live_model_id: Some(Some("none".to_owned())),
        ..config(DictationMode::Custom)
    };
    app.service.download_model(&remote).await.unwrap();
    assert!(app.host.requests.lock().unwrap().is_empty());
    assert!(app.heard().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_preparation_that_breaks_down_is_an_error_and_not_a_wait_for_ever() {
    let world = Arc::new(World::default());
    let downloader = Downloader::new(Arc::new(FakeDisk::default()), Arc::new(FakeHost::default()));
    let service = TranscriptionService::new(ServiceParts {
        client: world.client(),
        models: ModelStore::new(downloader, Arc::new(folder_of)),
        hardware: HardwareDetector::new(Arc::new(Made::new("linux"))),
        reports: Arc::new(FakeReports::default()),
    });
    service.listen(|_| unreachable!("a listener that breaks down on purpose"));
    let error = service
        .start(options(Some(DictationMode::Fast)))
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "The dictation worker was shut down");
}
