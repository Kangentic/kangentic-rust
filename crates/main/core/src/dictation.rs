//! Dictation: the worker that turns speech into text, the models on this computer, and the windows that hear the text.
//!
//! The speech library runs in a process of its own, which is this program again with another word. It starts when a page
//! first warms it, so never before the board. A model is downloaded when a person picks one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::commit_ceiling::{
    HEAVY_IDLE_SHUTDOWN_MS, WORKER_COMMIT_CEILING_BYTES, read_process_commit_bytes,
};
use kangentic_agent_common::utility_process::event_loop_watchdog::{
    EventLoopWatchdogOptions, SpanLabelSink, SpanLabels, start_event_loop_watchdog,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_agent_common::utility_process::restart_policy::{
    UtilityCrashCause, UtilityCrashDetail, UtilityRestartPolicy, UtilityRestartPolicyOptions,
};
use kangentic_agent_common::utility_process::stderr_tail::{StderrTail, capture_worker_stderr};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, is_network_failure,
};
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_helpers::task_write_announce::SenderPage;
use kangentic_ipc_session_handlers::transcription::{
    DictatedInput, DictationText, MicrophoneAccess, TranscriptionMessages, TranscriptionParts,
};
use kangentic_program::ProgramError;
#[cfg(not(test))]
use kangentic_program::words::DICTATION_WORKER;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::ipc;
use kangentic_transcription::client::{
    ClientParts, DictationClient, RestartPolicy, WorkerLauncher, WorkerMemory, WorkerRun,
    WorkerStderr,
};
use kangentic_transcription::engines::{EngineParts, HttpCloud};
use kangentic_transcription::hardware::{HardwareDetector, RunProgram, SystemComputer};
#[cfg(not(test))]
use kangentic_transcription::models::NodeHttp;
use kangentic_transcription::models::{DownloadHttp, Downloader, ModelStore, SystemDisk};
use kangentic_transcription::owners::DictationWindow;
use kangentic_transcription::service::{
    FailureReport, ServiceParts, ServiceReports, Tags, TranscriptionService,
};
use kangentic_transcription::speech::SherpaOnnx;
use kangentic_transcription::worker::run_worker;
use serde_json::json;

use super::agent::starting::Starting;
use super::desk::Desk;
use super::outside::{LogUntilQuit, SilentTelemetry};
use super::pty::live::LiveAgents;
use super::pushes::Pushes;
use super::shared::{OnTheDesk, Shared};
use super::window::desktop::Desktop;
use crate::messages::MAIN_PAGE;
use crate::shipped::{SPEECH_FOLDER, libraries};
use crate::window_messages::{BrowserProcess, Happened};

const SERVICE_NAME: &str = "kangentic-dictation";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Made once for the whole app.
pub struct DictationSide {
    pub messages: Rc<TranscriptionMessages<PageOfDictation>>,
    service: TranscriptionService,
    pages: PagesOfDictation,
}

impl DictationSide {
    /// Starts nothing.
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        starting: &Starting,
        live: Option<&LiveAgents>,
    ) -> io::Result<Self> {
        // The client and the service keep the runtime they are made in.
        let _inside = desk.runtime.enter();
        let client = DictationClient::new(ClientParts {
            launcher: launcher(starting)?,
            policy: Arc::new(Policy {
                policy: UtilityRestartPolicy::new(
                    UtilityRestartPolicyOptions::new(SERVICE_NAME),
                    Arc::new(SilentTelemetry),
                    Arc::clone(&desk.crashes),
                ),
                home_directory: starting.agents.home.clone(),
            }),
            memory: WorkerMemory {
                committed_bytes: Box::new(|pid| read_process_commit_bytes(&SystemProcesses, pid)),
                ceiling_bytes: WORKER_COMMIT_CEILING_BYTES,
                heavy_idle_limit: Duration::from_millis(HEAVY_IDLE_SHUTDOWN_MS),
            },
        });
        let paths = desk.databases.paths().clone();
        let service = TranscriptionService::new(ServiceParts {
            client,
            models: ModelStore::new(
                Downloader::new(Arc::new(SystemDisk), network()),
                Arc::new(move |model| paths.model_dir(model)),
            ),
            hardware: HardwareDetector::new(Arc::new(SystemComputer {
                run_program: run_with(Arc::clone(&starting.off_main)),
            })),
            reports: Arc::new(Reports(ChokepointReporter::new(
                "dictation",
                Arc::new(LogUntilQuit(Arc::clone(&desk.quitting))),
            ))),
        });
        let progress = desk.pushes.clone();
        let messages = TranscriptionMessages::new(TranscriptionParts {
            service: Arc::new(service.clone()),
            input: live.map_or_else(
                || Rc::new(NoTerminals) as Rc<dyn DictatedInput>,
                |live| live.side.manager.clone(),
            ),
            terminal: Rc::clone(&shared.agents.paste),
            microphone: Rc::new(AskedByTheWebView),
            model_progress: Arc::new(move |news| {
                progress.send_on(ipc::TRANSCRIBE_MODEL_PROGRESS, &[json!(news)]);
            }),
            background: Rc::new(OnTheDesk),
            platform: Platform::current(),
        });
        Ok(Self {
            messages: Rc::new(messages),
            service,
            pages: PagesOfDictation::new(&shared.desktop),
        })
    }

    /// `event.sender`
    pub fn window_of(&self) -> impl Fn(SenderPage) -> PageOfDictation + use<> {
        let pages = self.pages.clone();
        move |page| pages.of(pages.window_with(page.id))
    }

    pub fn page_left(&self) -> impl Fn(u32) + use<> {
        let pages = self.pages.clone();
        move |page| pages.left(pages.window_with(page))
    }

    pub fn ending(&self) -> impl FnOnce() + use<> {
        let service = self.service.clone();
        move || service.dispose()
    }
}

#[cfg(not(test))]
fn launcher(starting: &Starting) -> io::Result<Arc<dyn WorkerLauncher>> {
    Ok(Arc::new(kangentic_transcription::client::WorkerProgram {
        program: std::env::current_exe()?,
        arguments: vec![DICTATION_WORKER.into()],
        kills: starting.may_start.is_some(),
    }))
}

/// The program of a test is not the app.
#[cfg(test)]
#[expect(clippy::unnecessary_wraps, reason = "the app's own can fail")]
fn launcher(_: &Starting) -> io::Result<Arc<dyn WorkerLauncher>> {
    Ok(Arc::new(NoWorker))
}

#[cfg(test)]
struct NoWorker;

#[cfg(test)]
impl WorkerLauncher for NoWorker {
    fn launch(&self) -> io::Result<kangentic_transcription::client::StartedWorker> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(not(test))]
fn network() -> Arc<dyn DownloadHttp> {
    Arc::new(NodeHttp::default())
}

/// A test asks nobody, and every model is empty files.
#[cfg(test)]
fn network() -> Arc<dyn DownloadHttp> {
    Arc::new(no_network::EmptyFiles)
}

#[cfg(test)]
mod no_network {
    use kangentic_transcription::engines::BoxFuture;
    use kangentic_transcription::models::{DownloadHttp, HttpAnswer, HttpBody, NextBytes};
    use kangentic_transcription::node_error::NodeError;

    pub struct EmptyFiles;

    impl DownloadHttp for EmptyFiles {
        fn get(&self, _url: &str) -> BoxFuture<Result<HttpAnswer, NodeError>> {
            let (status, location, body) = (200, None, Box::new(Nothing));
            Box::pin(async move {
                Ok(HttpAnswer {
                    status,
                    location,
                    body,
                })
            })
        }
    }

    struct Nothing;

    impl HttpBody for Nothing {
        fn chunk(&mut self) -> NextBytes<'_> {
            Box::pin(async { Ok(None) })
        }
    }
}

/// Becomes the worker with the speech library. It comes back only when it could not begin.
pub fn become_dictation_worker() -> Result<std::process::ExitCode, ProgramError> {
    // One thread, as the watchdog needs: a decode that holds it is what the watchdog is there to see.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ProgramError::io("dictation cannot start its thread"))?;
    // Without the library a load fails, and the person reads why.
    let library = libraries(SPEECH_FOLDER)
        .map_err(ProgramError::io("dictation cannot find its library"))?
        .unwrap_or_default();
    let worker = async {
        let options = EventLoopWatchdogOptions {
            prefix: "[dictation-worker]".to_owned(),
            ..EventLoopWatchdogOptions::default()
        };
        // It goes on without the value.
        let _ = start_event_loop_watchdog(options, Arc::new(NoSteps));
        run_worker(EngineParts {
            library: Arc::new(SherpaOnnx::new(library)),
            cloud: Arc::new(HttpCloud),
        })
        .await
    };
    #[expect(unreachable_code, reason = "it never comes back")]
    match runtime.block_on(worker) {}
}

/// This worker names no steps, as in the original.
struct NoSteps;

impl SpanLabels for NoSteps {
    fn set_sync_span_label_sink(&self, _sink: Option<SpanLabelSink>) {}
}

/// `execFileAsync`, with no window. Where no agent may start, neither may the program that knows the name of the graphics
/// card, and the name is not known. That is so outside the test container and a preview.
fn run_with(off_main: Arc<OffMain>) -> RunProgram {
    Arc::new(move |program, arguments, limit| {
        let off_main = Arc::clone(&off_main);
        Box::pin(async move {
            let arguments: Vec<String> = arguments
                .iter()
                .map(|&argument| argument.to_owned())
                .collect();
            let options = ExecOptions {
                timeout: Some(limit),
                windows_hide: true,
                ..ExecOptions::default()
            };
            let ran = off_main.exec_file_async(program, &arguments, options).await;
            ran.ok().map(|output| output.stdout)
        })
    })
}

struct Policy {
    policy: UtilityRestartPolicy,
    home_directory: String,
}

impl RestartPolicy for Policy {
    fn is_exhausted(&self) -> bool {
        self.policy.exhausted()
    }

    fn may_start(&self) -> bool {
        self.policy.may_spawn()
    }

    fn last_crash(&self) -> Option<String> {
        self.policy.last_crash_description()
    }

    fn start_failed(&self) {
        let detail = UtilityCrashDetail::new(UtilityCrashCause::ForkFailed);
        self.policy.record_crash(None, None, Some(detail));
    }

    fn begin_run(&self) -> Arc<dyn WorkerRun> {
        Arc::new(Run {
            policy: self.policy.clone(),
            tail: StderrTail::new(&self.home_directory, Platform::current()),
        })
    }
}

struct Run {
    policy: UtilityRestartPolicy,
    tail: StderrTail,
}

impl WorkerRun for Run {
    fn capture_stderr(&self, stderr: WorkerStderr) {
        // An installed app has nobody to read it.
        capture_worker_stderr(Some(stderr), &self.tail, cfg!(debug_assertions));
    }

    fn held_lines(&self) -> usize {
        self.tail.watchdog_lines_seen()
    }

    fn not_scheduled_lines(&self) -> usize {
        self.tail.not_scheduled_lines_seen()
    }

    fn crashed(&self, exit_code: Option<i64>) {
        let stderr = Arc::new(self.tail.clone());
        self.policy.record_crash(exit_code, Some(stderr), None);
    }
}

/// `createChokepointReporter('dictation')`
struct Reports(ChokepointReporter);

fn caught(error: &CaughtError) -> Caught {
    let facts = Facts {
        error: error.clone(),
        ..Facts::default()
    };
    Caught::new(facts, None)
}

impl ServiceReports for Reports {
    fn report(&self, report: FailureReport) {
        let texts = |tags: Tags| {
            let tags = tags.into_iter();
            tags.map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect()
        };
        let details = ChokepointDetails {
            tags: texts(report.tags),
            detail_tags: texts(report.detail_tags),
            ..ChokepointDetails::default()
        };
        self.0.report(&caught(&report.error), details);
    }

    fn is_network_failure(&self, error: &CaughtError) -> bool {
        is_network_failure(&caught(error))
    }

    /// The port counts nothing.
    fn dictation_used(&self) {}
}

/// Without agents there is no terminal to type into.
struct NoTerminals;

impl DictatedInput for NoTerminals {
    fn write(&self, _session_id: &str, _data: &str) {}

    fn prompt_end_keys(&self, _session_id: &str) -> String {
        String::new()
    }
}

/// Only macOS is asked. The core has no window there that could ask, and the web view asks the person itself when the page
/// opens the microphone. A refusal then shows as one of the page's own.
struct AskedByTheWebView;

impl MicrophoneAccess for AskedByTheWebView {
    fn status(&self) -> String {
        "granted".to_owned()
    }

    fn ask(&self) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        Box::pin(async { Ok(true) })
    }
}

type OnLeft = Arc<dyn Fn() + Send + Sync>;

/// `event.sender`: what one of the app's windows shows, from its first press until the window closes. It stays the same one
/// when it loads again or crashes, as in the original.
#[derive(Clone)]
pub struct PageOfDictation(Arc<OnePage>);

struct OnePage {
    pushes: Pushes,
    /// Its number for the pushes.
    to: u32,
    is_gone: AtomicBool,
    on_left: Mutex<Vec<OnLeft>>,
}

impl PartialEq for PageOfDictation {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl DictationWindow for PageOfDictation {
    type Message = DictationText;

    fn is_gone(&self) -> bool {
        self.0.is_gone.load(Ordering::Acquire)
    }

    fn send(&self, message: DictationText) {
        let (channel, dictation_session_id, text) = match message {
            DictationText::Partial {
                dictation_session_id,
                text,
            } => (ipc::TRANSCRIBE_PARTIAL, dictation_session_id, text),
            DictationText::Final {
                dictation_session_id,
                text,
            } => (ipc::TRANSCRIBE_FINAL, dictation_session_id, text),
        };
        let values = [json!(dictation_session_id), json!(text)];
        self.0.pushes.send_to(self.0.to, channel, &values);
    }

    fn on_left(&self, left: Box<dyn Fn() + Send + Sync>) {
        lock(&self.0.on_left).push(Arc::from(left));
    }
}

/// The windows that pressed so far, by the numbers of their pages. The main one is under none, because its page has a new
/// number after each load. A copy is the same ones.
#[derive(Clone)]
pub struct PagesOfDictation {
    desktop: Desktop,
    open: Rc<RefCell<HashMap<Option<u32>, PageOfDictation>>>,
}

impl PagesOfDictation {
    pub fn new(desktop: &Desktop) -> Self {
        let pages = Self {
            desktop: desktop.clone(),
            open: Rc::default(),
        };
        let heard = pages.clone();
        desktop.on_happened(Rc::new(move |window, what| match what {
            Happened::StartedLoading => heard.left(window),
            Happened::Closed => heard.closed(window),
            _ => {}
        }));
        let heard = pages.clone();
        desktop.on_crashed(Rc::new(move |gone| {
            if gone.what == BrowserProcess::Page {
                heard.left(gone.page);
            }
        }));
        pages
    }

    fn window_with(&self, page: u32) -> Option<u32> {
        (page != self.desktop.main_page_id()).then_some(page)
    }

    pub fn of(&self, window: Option<u32>) -> PageOfDictation {
        let mut open = self.open.borrow_mut();
        let made = open.entry(window).or_insert_with(|| {
            PageOfDictation(Arc::new(OnePage {
                pushes: self.desktop.pushes.clone(),
                to: window.unwrap_or(MAIN_PAGE),
                is_gone: AtomicBool::new(false),
                on_left: Mutex::default(),
            }))
        });
        made.clone()
    }

    /// The page of this window is gone, and the window can show the next one.
    fn left(&self, window: Option<u32>) {
        let page = self.open.borrow().get(&window).cloned();
        let Some(page) = page else { return };
        // Not under the lock, because what they call can come back here.
        let heard = lock(&page.0.on_left).clone();
        for left in heard {
            left();
        }
    }

    fn closed(&self, window: Option<u32>) {
        let Some(gone) = self.open.borrow_mut().remove(&window) else {
            return;
        };
        gone.0.is_gone.store(true, Ordering::Release);
        // Each holds the page, so they go with this call.
        let heard = std::mem::take(&mut *lock(&gone.0.on_left));
        for left in heard {
            left();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use kangentic_agent_common::utility_process::stderr_tail::{
        EVENT_LOOP_HELD_PHRASE, PROCESS_NOT_SCHEDULED_PHRASE,
    };
    use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
    use kangentic_shared_content::error_reporting::handled_error_copy::ErrorCode;
    use kangentic_shared_types::{DictationEngineId, DictationStartResult};
    use kangentic_transcription::owners::{DictationSessions, SessionOwners};

    use super::super::window::desktop::PageNumbers;
    use super::super::window::window_link::WindowLink;
    use super::*;

    #[derive(Default)]
    struct Sessions(Mutex<Vec<String>>);

    impl DictationSessions for Sessions {
        fn is_active(&self, _dictation_session_id: &str) -> bool {
            true
        }

        fn cancel(&self, dictation_session_id: &str) {
            lock(&self.0).push(dictation_session_id.to_owned());
        }
    }

    /// Whether the page got the session. `meanwhile` happens while it starts.
    async fn press_and(
        owners: &SessionOwners<PageOfDictation>,
        page: &PageOfDictation,
        session: &str,
        meanwhile: impl FnOnce(),
    ) -> bool {
        let begin = async || {
            meanwhile();
            Ok::<_, Infallible>(DictationStartResult {
                dictation_session_id: session.to_owned(),
                engine_id: DictationEngineId::Stub,
                model_id: None,
                needs_download: false,
                sentence_case_final: false,
            })
        };
        let Ok(outcome) = owners.start(page, begin).await;
        json!(outcome).get("refused").is_none()
    }

    async fn press(
        owners: &SessionOwners<PageOfDictation>,
        page: &PageOfDictation,
        session: &str,
    ) -> bool {
        press_and(owners, page, session, || {}).await
    }

    #[derive(Default)]
    struct Told(Mutex<Vec<(String, HashMap<String, String>)>>);

    impl ErrorReports for Told {
        fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
            let tags = details.tags.into_iter().collect();
            lock(&self.0).push((error.error().message.clone(), tags));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_failure_is_reported_once_for_each_set_of_tags_and_a_lost_network_never() {
        let told = Arc::new(Told::default());
        let reports = Reports(ChokepointReporter::new("dictation", told.clone()));
        let broken = CaughtError {
            name: Some("Error".to_owned()),
            message: "the model broke".to_owned(),
            ..CaughtError::default()
        };
        let offline = CaughtError {
            code: Some(ErrorCode::Text("ECONNRESET".to_owned())),
            ..broken.clone()
        };
        assert!(reports.is_network_failure(&offline));
        assert!(!reports.is_network_failure(&broken));

        for (error, stage, engine) in [
            (&offline, "start", "local"),
            (&broken, "start", "local"),
            // What only describes the press makes no new failure of it.
            (&broken, "start", "cloud"),
            (&broken, "finalize", "cloud"),
        ] {
            reports.report(FailureReport {
                error: error.clone(),
                tags: Tags::from([("stage", stage)]),
                detail_tags: Tags::from([("engine", engine)]),
            });
        }
        let told = lock(&told.0);
        let said = |(message, tags): &(String, HashMap<String, String>)| {
            let tags = ["source", "stage", "engine"].map(|name| tags[name].as_str());
            format!("{message}: {}", tags.join(" "))
        };
        let expected = [
            "Handled dictation failure: Error: dictation start local",
            "Handled dictation failure: Error: dictation finalize cloud",
        ];
        assert_eq!(told.iter().map(said).collect::<Vec<_>>(), expected);
    }

    #[tokio::test]
    async fn a_worker_that_crashed_is_told_by_what_it_printed_and_starts_later() {
        let options = UtilityRestartPolicyOptions::new(SERVICE_NAME);
        let telemetry = Arc::new(SilentTelemetry);
        let policy = Policy {
            policy: UtilityRestartPolicy::new(options, telemetry, Arc::default()),
            home_directory: "/home/dev".to_owned(),
        };
        let run = policy.begin_run();
        let (held, late) = (EVENT_LOOP_HELD_PHRASE, PROCESS_NOT_SCHEDULED_PHRASE);
        let said = format!("{late} 9 ms\n{late} 9 ms\nError: no /home/dev/model\n{held} 9 ms\n");
        run.capture_stderr(Box::new(io::Cursor::new(said)));
        let is_read = async {
            while run.held_lines() == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let limit = Duration::from_secs(10);
        tokio::time::timeout(limit, is_read).await.unwrap();
        assert_eq!((run.held_lines(), run.not_scheduled_lines()), (1, 2));
        assert!(policy.may_start());
        run.crashed(Some(3));
        assert!(!policy.may_start() && !policy.is_exhausted());
        let why = policy.last_crash().unwrap();
        assert_eq!(why, "exited with code 3: Error: no ~/model");
    }

    #[tokio::test]
    async fn a_page_keeps_its_session_until_it_leaves() {
        let desktop = Desktop::new(
            WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes)).0,
            Pushes::default(),
            PageNumbers::default(),
        );
        desktop.numbers.main.store(1, Ordering::Relaxed);
        let pages = PagesOfDictation::new(&desktop);
        let sessions = Arc::new(Sessions::default());
        let owners = SessionOwners::new(sessions.clone());

        let of = |page| pages.of(pages.window_with(page));
        assert!(press(&owners, &of(1), "one").await);
        assert_eq!(of(1).0.to, MAIN_PAGE);
        assert!(
            !press(&owners, &of(5), "two").await,
            "another window has a session"
        );

        // The main window loads again, and its page has a new number.
        let before = of(1);
        desktop.happened(None, Happened::StartedLoading);
        desktop.numbers.main.store(2, Ordering::Relaxed);
        assert!(of(2) == before, "it is the same window");
        assert_eq!(*lock(&sessions.0), ["one"]);
        assert!(press(&owners, &of(5), "two").await);
        assert_eq!(of(5).0.to, 5);
        assert!(!press(&owners, &of(2), "three").await);
        desktop.happened(Some(5), Happened::Moved);
        assert_eq!(lock(&sessions.0).len(), 1, "a window that moves stays");

        desktop.happened(Some(5), Happened::Closed);
        assert_eq!(*lock(&sessions.0), ["one", "two"]);
        assert!(
            press(&owners, &of(5), "three").await,
            "a page that comes back can press"
        );
        pages.left(Some(5));
        assert_eq!(*lock(&sessions.0), ["one", "two", "three"]);

        // The original cancels what a page has when it loads again, and a session that is still starting is not among that.
        let loads_again = || desktop.happened(None, Happened::StartedLoading);
        assert!(press_and(&owners, &of(2), "four", loads_again).await);
        assert_eq!(lock(&sessions.0).len(), 3);
        assert!(!press(&owners, &of(5), "five").await);
        loads_again();
        assert_eq!(*lock(&sessions.0), ["one", "two", "three", "four"]);

        // Of a window that closed meanwhile it is cancelled.
        let closes = || desktop.happened(Some(5), Happened::Closed);
        assert!(press_and(&owners, &of(5), "five", closes).await);
        assert_eq!(lock(&sessions.0).last().unwrap(), "five");
    }
}
