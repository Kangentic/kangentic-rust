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
use kangentic_analytics_push::analytics::caught::{Caught, Facts};
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, is_network_failure,
};
use kangentic_app_messages_sessions::transcription::{
    DictatedInput, DictationText, MicrophoneAccess, TranscriptionMessages, TranscriptionParts,
};
use kangentic_app_services::app::Failure;
use kangentic_app_services::task_write_announce::SenderPage;
use kangentic_dictation::client::{
    ClientParts, DictationClient, RestartPolicy, WorkerLauncher, WorkerMemory, WorkerRun, WorkerStderr,
};
use kangentic_dictation::engines::{EngineParts, HttpCloud};
use kangentic_dictation::hardware::{HardwareDetector, RunProgram, SystemComputer};
use kangentic_dictation::models::{Downloader, ModelStore, NodeHttp, SystemDisk};
use kangentic_dictation::owners::DictationWindow;
use kangentic_dictation::service::{FailureReport, ServiceParts, ServiceReports, Tags, TranscriptionService};
use kangentic_dictation::speech::SherpaOnnx;
use kangentic_dictation::worker::run_worker;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::ipc;
use serde_json::json;

use super::desk::Desk;
use super::desktop::Desktop;
use super::live::LiveAgents;
use super::outside::{LogUntilQuit, SilentTelemetry};
use super::pushes::Pushes;
use super::shared::{OnTheDesk, Shared};
use super::starting::Starting;
use crate::error::AppError;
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
                Downloader::new(Arc::new(SystemDisk), Arc::new(NodeHttp::default())),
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
        move |page| pages.of(page.id)
    }

    pub fn page_left(&self) -> impl Fn(u32) + use<> {
        let pages = self.pages.clone();
        move |page| pages.left(page)
    }

    pub fn ending(&self) -> impl FnOnce() + use<> {
        let service = self.service.clone();
        move || service.dispose()
    }
}

#[cfg(not(test))]
fn launcher(starting: &Starting) -> io::Result<Arc<dyn WorkerLauncher>> {
    Ok(Arc::new(kangentic_dictation::client::WorkerProgram {
        program: std::env::current_exe()?,
        arguments: vec![crate::command::DICTATION_WORKER.into()],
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
    fn launch(&self) -> io::Result<kangentic_dictation::client::StartedWorker> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Becomes the worker with the speech library. It comes back only when it could not begin.
pub fn become_dictation_worker() -> Result<std::process::ExitCode, AppError> {
    // One thread, as the watchdog needs: a decode that holds it is what the watchdog is there to see.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(AppError::io("dictation cannot start its thread"))?;
    // Without the library a load fails, and the person reads why.
    let library = libraries(SPEECH_FOLDER)
        .map_err(AppError::io("dictation cannot find its library"))?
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

/// `execFileAsync`, with no window. Outside the test container the core may not start the program that knows the name of the
/// graphics card, so there it is not known.
fn run_with(off_main: Arc<OffMain>) -> RunProgram {
    Arc::new(move |program, arguments, limit| {
        let off_main = Arc::clone(&off_main);
        Box::pin(async move {
            let arguments: Vec<String> = arguments.iter().map(|&argument| argument.to_owned()).collect();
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

/// `createChokepointReporter('dictation')`. The port sends nothing, so a report is a line of the log.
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

type OnLeft = Box<dyn Fn() + Send + Sync>;

/// A page of one of the app's windows, from its first press until it closes, crashes or loads again. Then it is a new one,
/// though its number stays.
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

    fn on_left(&self, left: OnLeft) {
        lock(&self.0.on_left).push(left);
    }
}

/// The pages that pressed so far, by their numbers. A copy is the same ones.
#[derive(Clone)]
struct PagesOfDictation {
    desktop: Desktop,
    open: Rc<RefCell<HashMap<u32, PageOfDictation>>>,
}

impl PagesOfDictation {
    fn new(desktop: &Desktop) -> Self {
        let pages = Self {
            desktop: desktop.clone(),
            open: Rc::default(),
        };
        let number_of = |desktop: &Desktop, page: Option<u32>| page.unwrap_or_else(|| desktop.main_page_id());
        let heard = pages.clone();
        desktop.on_happened(Rc::new(move |page, what| {
            if matches!(what, Happened::StartedLoading | Happened::Closed) {
                heard.left(number_of(&heard.desktop, page));
            }
        }));
        let heard = pages.clone();
        desktop.on_crashed(Rc::new(move |gone| {
            if gone.what == BrowserProcess::Page {
                heard.left(number_of(&heard.desktop, gone.page));
            }
        }));
        pages
    }

    fn of(&self, page: u32) -> PageOfDictation {
        let mut open = self.open.borrow_mut();
        let made = open.entry(page).or_insert_with(|| {
            let is_main = page == self.desktop.main_page_id();
            PageOfDictation(Arc::new(OnePage {
                pushes: self.desktop.pushes.clone(),
                to: if is_main { MAIN_PAGE } else { page },
                is_gone: AtomicBool::new(false),
                on_left: Mutex::default(),
            }))
        });
        made.clone()
    }

    fn left(&self, page: u32) {
        let Some(gone) = self.open.borrow_mut().remove(&page) else {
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

    use kangentic_dictation::owners::{DictationSessions, SessionOwners};
    use kangentic_shared_types::{DictationEngineId, DictationStartResult};

    use super::super::desktop::PageNumbers;
    use super::super::window_link::WindowLink;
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

    /// Whether the page got the session.
    async fn press(owners: &SessionOwners<PageOfDictation>, page: &PageOfDictation, session: &str) -> bool {
        let begin = async || {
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

        assert!(press(&owners, &pages.of(1), "one").await);
        assert_eq!(pages.of(1).0.to, MAIN_PAGE);
        assert!(
            !press(&owners, &pages.of(5), "two").await,
            "another window has a session"
        );

        // The main window loads again and keeps its number.
        desktop.happened(None, Happened::StartedLoading);
        assert_eq!(*lock(&sessions.0), ["one"]);
        assert!(press(&owners, &pages.of(5), "two").await);
        assert_eq!(pages.of(5).0.to, 5);
        assert!(!press(&owners, &pages.of(1), "three").await);
        desktop.happened(Some(5), Happened::Moved);
        assert_eq!(lock(&sessions.0).len(), 1, "a window that moves stays");

        desktop.happened(Some(5), Happened::Closed);
        assert_eq!(*lock(&sessions.0), ["one", "two"]);
        assert!(
            press(&owners, &pages.of(5), "three").await,
            "a page that comes back can press"
        );
        pages.left(5);
        assert_eq!(*lock(&sessions.0), ["one", "two", "three"]);
    }
}
