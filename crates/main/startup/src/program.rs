//! The whole program (`index.ts`): what the app does, in which order, from its first line to its last.
//!
//! [`Program`] decides, and [`ProgramApp`] does. The app makes its parts and the program once, calls
//! [`Program::prepare`], and [`Program::start`] when the window library is ready. From then on it tells the program what
//! happens: to the window through [`WindowEvents`], and else by the methods here. All of it is on the main thread, and
//! so is the loop that runs the [`Timers`]. That loop goes on while the app quits, for the failsafe.
//!
//! `kangentic-run-guard` is asked before any of this: the paths that the parts are made with come from it.

mod app;
mod boot;
mod end;
mod failures;
mod graphics;
mod launch;
mod window;

use std::cell::{Cell, OnceCell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use jiff::Timestamp;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::client::should_emit_heartbeat;
use kangentic_analytics::analytics::handled_report::{ChokepointReporter, ErrorReports};
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::config::{Values, app_config};
use kangentic_diagnostics::crashes::renderer_recovery::RendererReloadGate;
use kangentic_diagnostics::gpu::webgl_availability::{
    WebglAvailabilityGate, read_gpu_graphics_status,
};
use kangentic_i18n::language;
use kangentic_ipc_handlers::i18n::{read_language_info, save_language_for_restart};
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_sessions::manager::PtyKillReport;
use kangentic_shared_domain::i18n::SHIPPED_LOCALES;
use kangentic_shared_types::{
    CrashNotice, GpuGraphicsStatus, HostMemorySample, LanguageInfo, Number, ipc,
};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::oneshot;

pub use app::{
    Later, MainWindow, NewMainWindow, PopOutHooks, ProgramApp, SessionTotals, Step,
    ToolServerAddress, WindowStep, Work, serves_tools,
};
pub use boot::Prepared;
pub use failures::{CrashRecords, DatabaseFailures, UncaughtErrors, UncaughtSource};
pub use graphics::{GraphicsMode, resolve_graphics_mode};
pub use launch::{LaunchArguments, ProgramFacts};
pub use window::{WindowEvent, WindowEvents, renderer_gone_message};

use crate::quit::clean_up::StepError;
use crate::quit::routes::BeforeQuit;
use crate::quit::{QuitCause, ShutdownFlag};
use crate::relaunch::RelaunchContext;
use crate::start::{
    ActivateState, BootSettle, BootWork, DeveloperFlagKey, SecondInstanceAction,
    SecondInstanceState, StartupGate, StartupTimer, decide_second_instance_action,
    should_create_window_on_activate,
};

/// What the program works with. The app shares the same ones with its other parts.
pub struct ProgramParts {
    pub app: Rc<dyn ProgramApp>,
    pub facts: ProgramFacts,
    pub timers: Rc<Timers>,
    pub tasks: Rc<dyn Tasks>,
    pub usage: Arc<dyn UsageEvents>,
    pub reports: Arc<dyn ErrorReports>,
    pub shutdown: Arc<ShutdownFlag>,
    /// `installCrashCapture`
    pub crashes: CrashRecords,
    pub quit_cause: Arc<QuitCause>,
    pub gate: Arc<StartupGate>,
    pub startup_timer: Arc<StartupTimer>,
    pub boot_settle: Rc<BootSettle>,
    pub webgl: Rc<WebglAvailabilityGate>,
    /// `prReporter`
    pub pull_request_reports: Rc<ChokepointReporter>,
}

/// Why the app refuses what a page asks.
#[derive(Debug, Error)]
pub enum ProgramError {
    #[error("setAccelerationAndRestart expects a boolean")]
    NotABoolean,
    #[error("Graphics acceleration could not be saved")]
    AccelerationNotSaved,
    #[error("{0}")]
    Language(kangentic_ipc_helpers::app::Failure),
    #[error("{0}")]
    Restart(StepError),
}

/// What the operating system tells of its power.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PowerEvent {
    Suspend,
    Resume,
    UnlockScreen,
    /// The share of its full speed the processor may run at.
    SpeedLimit(f64),
}

/// The running program. There is one.
pub struct Program {
    this: Weak<Self>,
    app: Rc<dyn ProgramApp>,
    facts: ProgramFacts,
    timers: Rc<Timers>,
    tasks: Rc<dyn Tasks>,
    usage: Arc<dyn UsageEvents>,
    reports: Arc<dyn ErrorReports>,
    shutdown: Arc<ShutdownFlag>,
    quit_cause: Arc<QuitCause>,
    gate: Arc<StartupGate>,
    startup_timer: Arc<StartupTimer>,
    boot_settle: Rc<BootSettle>,
    webgl: Rc<WebglAvailabilityGate>,
    pull_request_reports: Rc<ChokepointReporter>,
    uncaught: UncaughtErrors,
    reload_gate: RendererReloadGate,
    before_quit: BeforeQuit,

    graphics: Cell<GraphicsMode>,
    /// The user has to hear that the app turned the graphics card off.
    gpu_notice_waits: Cell<bool>,
    window: RefCell<Option<Rc<window::OpenWindow>>>,
    preview_title: OnceCell<Option<String>>,
    app_nap_attached: Cell<bool>,
    previous_run_logged: Cell<bool>,
    activation_scheduled: Cell<bool>,
    activation_timer: Cell<Option<TimerId>>,
    /// The start is not over before the other projects are open.
    activation_work: Cell<Option<BootWork>>,
    has_tool_server: Cell<bool>,
    /// It runs, or it failed to.
    tool_server_settled: Cell<bool>,
    heartbeat_timer: Cell<Option<TimerId>>,
    checkpoint_timer: Cell<Option<TimerId>>,
    samples_memory: Cell<bool>,
    probes_descriptors: Cell<bool>,
    /// The start got far enough to listen to [`PowerEvent`]s.
    hears_power: Cell<bool>,
    /// Windows logs off or shuts down, and waits for nobody.
    os_cannot_wait: Cell<bool>,
    pty_kill_report: RefCell<PtyKillReport>,
}

impl Program {
    #[must_use]
    pub fn new(parts: ProgramParts) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            uncaught: UncaughtErrors::new(
                parts.usage.clone(),
                parts.shutdown.clone(),
                parts.crashes,
            ),
            before_quit: BeforeQuit::new(parts.tasks.clone()),
            app: parts.app,
            facts: parts.facts,
            timers: parts.timers,
            tasks: parts.tasks,
            usage: parts.usage,
            reports: parts.reports,
            shutdown: parts.shutdown,
            quit_cause: parts.quit_cause,
            gate: parts.gate,
            startup_timer: parts.startup_timer,
            boot_settle: parts.boot_settle,
            webgl: parts.webgl,
            pull_request_reports: parts.pull_request_reports,
            reload_gate: RendererReloadGate::default(),
            graphics: Cell::default(),
            gpu_notice_waits: Cell::default(),
            window: RefCell::default(),
            preview_title: OnceCell::new(),
            app_nap_attached: Cell::default(),
            previous_run_logged: Cell::default(),
            activation_scheduled: Cell::default(),
            activation_timer: Cell::default(),
            activation_work: Cell::default(),
            has_tool_server: Cell::default(),
            tool_server_settled: Cell::default(),
            heartbeat_timer: Cell::default(),
            checkpoint_timer: Cell::default(),
            samples_memory: Cell::default(),
            probes_descriptors: Cell::default(),
            hears_power: Cell::default(),
            os_cannot_wait: Cell::default(),
            pty_kill_report: RefCell::default(),
        })
    }

    #[expect(
        clippy::expect_used,
        reason = "a method runs only while its value is there"
    )]
    fn this(&self) -> Rc<Self> {
        self.this.upgrade().expect("the program is there")
    }

    /// What does not change while the app runs.
    #[must_use]
    pub const fn facts(&self) -> &ProgramFacts {
        &self.facts
    }

    /// For a panic hook, and for work that fails with nobody waiting for it.
    #[must_use]
    pub const fn uncaught_errors(&self) -> &UncaughtErrors {
        &self.uncaught
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is far below the limit"
    )]
    fn now(&self) -> i64 {
        self.timers.now_ms() as i64
    }

    fn run(&self, step: Step) -> Result<(), StepError> {
        self.app.run(&self.this(), step)
    }

    /// Runs a step where nobody catches its failure.
    fn run_in_event(&self, step: Step) {
        if let Err(error) = self.run(step) {
            self.uncaught
                .report(UncaughtSource::Exception, &*error, false);
        }
    }

    /// Begins work that nobody waits for.
    fn begin_unwatched(&self, work: Work) {
        let begun = self.app.begin(&self.this(), work);
        let uncaught = self.uncaught.clone();
        self.tasks.spawn(Box::pin(async move {
            if let Err(error) = begun.await {
                uncaught.report(UncaughtSource::Rejection, &error, false);
            }
        }));
    }

    fn every(&self, period: Duration, work: impl Fn(&Self) + 'static) -> TimerId {
        let program = self.this.clone();
        self.timers.every(period, move || {
            if let Some(program) = program.upgrade() {
                work(&program);
            }
        })
    }

    /// The answer of `work`, or none when it takes longer than `limit`.
    async fn within<T>(&self, limit: Duration, work: impl Future<Output = T>) -> Option<T> {
        let (ring, rang) = oneshot::channel();
        let timer = self.timers.after(limit, move || {
            // Nobody waits any more when the work was faster.
            let _ = ring.send(());
        });
        let answer = match select(pin!(work), rang).await {
            Either::Left((answer, _)) => Some(answer),
            Either::Right(_) => None,
        };
        self.timers.clear(timer);
        answer
    }

    fn save_settings<const COUNT: usize>(&self, changes: [(&str, Value); COUNT]) -> bool {
        let changes: Values = changes
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        self.app.save_settings(&changes)
    }

    /// `safeReadDeveloperFlag(key)`
    #[must_use]
    pub fn developer_flag(&self, key: DeveloperFlagKey) -> bool {
        self.facts.developer_flag(&self.app.settings(), key)
    }

    // What the window library tells of the app.

    /// The app was started a second time, and that start has ended itself.
    pub fn second_instance(&self) {
        let window = self.main_window();
        let action = decide_second_instance_action(SecondInstanceState {
            has_live_window: window.is_some(),
            shutting_down: self.shutdown.is_set(),
            startup_complete: self.gate.is_complete(),
        });
        match (action, window) {
            (SecondInstanceAction::Focus, Some(window)) => {
                if window.is_minimized() {
                    window.restore();
                }
                if !window.is_visible() {
                    window.show();
                }
                window.focus();
            }
            (SecondInstanceAction::Rebuild, _) => {
                if self.facts.platform != Platform::MacOs {
                    self.track_app_error(
                        "secondInstanceNoWindow",
                        "second-instance arrived with no live main window; rebuilding",
                    );
                }
                self.rebuild_in_event();
            }
            _ => {}
        }
    }

    /// macOS activates the app, as a click in the dock does.
    pub fn activate(&self) {
        let should_create = should_create_window_on_activate(ActivateState {
            shutting_down: self.shutdown.is_set(),
            startup_complete: self.gate.is_complete(),
            open_window_count: self.app.open_window_count(),
        });
        if should_create {
            self.rebuild_in_event();
        }
    }

    fn rebuild_in_event(&self) {
        if let Err(error) = self.rebuild_main_window() {
            self.uncaught
                .report(UncaughtSource::Exception, &*error, false);
        }
    }

    pub fn window_all_closed(&self) {
        if self.facts.platform != Platform::MacOs {
            self.app.quit();
        }
    }

    /// A window of the app has the keyboard, or has lost it.
    pub fn focus_changed(&self, has_focus: bool) {
        self.run_in_event(if has_focus {
            Step::NoteAppFocus
        } else {
            Step::NoteAppBlur
        });
    }

    /// Nothing happens before the start has made a window.
    pub fn power_event(&self, event: PowerEvent) {
        if !self.hears_power.get() {
            return;
        }
        let app = &self.app;
        match event {
            PowerEvent::Suspend => {
                self.track_heartbeat();
                self.run_in_event(Step::CheckpointRunUptime);
            }
            PowerEvent::Resume => {
                self.run_in_event(Step::NoteWake);
                if app.is_registered() {
                    app.resume_phone_sessions("system resumed from sleep");
                }
                self.run_in_event(Step::CheckForUpdatesAfterWake);
            }
            PowerEvent::UnlockScreen => {
                self.run_in_event(Step::NoteWake);
                if app.is_registered() {
                    app.probe_phones("screen unlocked");
                }
                self.run_in_event(Step::CheckForUpdatesAfterWake);
            }
            PowerEvent::SpeedLimit(limit) => app.note_cpu_speed_limit(limit),
        }
    }

    /// `trackHeartbeat()`
    fn track_heartbeat(&self) {
        let sessions = self.app.session_totals();
        if !should_emit_heartbeat(sessions.active) {
            return;
        }
        let count =
            |name: &str, count: usize| (name.to_owned(), PropValue::from(Number::from(count)));
        let props = UmamiProps::from([
            count("activeSessions", sessions.active),
            count("suspendedSessions", sessions.suspended),
            count("queuedSessions", sessions.queued),
            count("totalSessions", sessions.total),
        ]);
        self.usage.track_event("app_heartbeat", Some(props));
    }

    // What the app's parts tell.

    /// The memory of the computer was measured. The sampler has a thread of its own, so its last word can arrive after
    /// the quit has stopped it.
    pub fn memory_sampled(&self, sample: &HostMemorySample) {
        if self.shutdown.is_set() {
            return;
        }
        self.app.keep_memory_context(sample);
        if self.app.is_registered()
            && let Err(error) = self.run(Step::TickHeldOffStops)
        {
            tracing::error!("[stop-script] Tick failed: {error}");
        }
        if let Err(error) = self.app.tell_workflow_memory_gate(sample) {
            tracing::error!("[workflow-memory-gate] Tick failed: {error}");
        }
    }

    /// A time of little memory begins.
    pub fn memory_is_low(&self) {
        if self.shutdown.is_set() {
            return;
        }
        self.begin_unwatched(Work::TakeMemoryCensus);
    }

    /// A worktree is about to be removed.
    pub fn worktree_removing(&self, path: &str) {
        if self.app.is_registered() {
            self.app.release_worktree(path);
        }
    }

    /// A report of a crash has arrived, and the page can say so.
    pub fn crash_notice_waits(&self) {
        if self.shutdown.is_set() {
            return;
        }
        if let Some(window) = self.main_window() {
            window.send(ipc::CRASH_NOTICE_READY, &[]);
        }
    }

    // What a page asks. `sender` is the page's own number.

    fn is_main_page(&self, sender: u32) -> bool {
        let window = self.window.borrow();
        let window = window.as_ref().and_then(|open| open.window());
        window.is_some_and(|window| window.web_contents_id() == sender)
    }

    /// `IPC.GPU_HEALTH_STATUS`. Only the main window gets the notice, and only once.
    #[must_use]
    pub fn gpu_status(&self, sender: u32) -> LocalBoxFuture<'static, GpuGraphicsStatus> {
        let program = self.this();
        Box::pin(async move {
            let take_notice =
                || program.is_main_page(sender) && program.gpu_notice_waits.replace(false);
            read_gpu_graphics_status(program.graphics.get().software, &program.webgl, take_notice)
                .await
        })
    }

    /// `IPC.CRASH_NOTICE_TAKE`
    #[must_use]
    pub fn take_crash_notice(&self, sender: u32) -> Option<CrashNotice> {
        self.is_main_page(sender)
            .then(|| self.app.take_crash_notice())
            .flatten()
    }

    /// `IPC.GPU_HEALTH_SET_ACCELERATION`
    ///
    /// # Errors
    /// When `enabled` is no boolean, or the settings are not saved. The app then does not restart.
    pub fn set_acceleration_and_restart(&self, enabled: &Value) -> Result<(), ProgramError> {
        let enabled = enabled.as_bool().ok_or(ProgramError::NotABoolean)?;
        let off_by = if enabled { Value::Null } else { json!("user") };
        let is_saved = self.save_settings([
            ("graphicsAccelerationEnabled", json!(enabled)),
            ("graphicsAccelerationOffBy", off_by),
        ]);
        if !is_saved {
            return Err(ProgramError::AccelerationNotSaved);
        }
        self.restart()
    }

    /// `IPC.LANGUAGE_GET_INFO`
    #[must_use]
    pub fn language_info(&self) -> LanguageInfo {
        read_language_info(
            language(),
            &app_config(&self.app.settings()),
            &self.app.system_languages(),
            &SHIPPED_LOCALES,
        )
    }

    /// `IPC.LANGUAGE_SET_AND_RESTART`
    ///
    /// # Errors
    /// When it is no language of the app, or the settings are not saved. The app then does not restart.
    pub fn set_language_and_restart(&self, locale: Option<&Value>) -> Result<(), ProgramError> {
        let save = |changes: &Values| self.app.save_settings(changes);
        save_language_for_restart(save, locale, &SHIPPED_LOCALES)
            .map_err(ProgramError::Language)?;
        self.restart()
    }

    /// `restartApp()`, which is also `IPC.APP_RESTART` of a build for developers.
    ///
    /// # Errors
    /// When the file cannot be written that asks for the restart of a build for developers.
    pub fn restart(&self) -> Result<(), ProgramError> {
        let facts = &self.facts;
        let context = RelaunchContext {
            is_test: facts.is_test,
            dev_restart_file: facts
                .launch
                .dev_restart_file
                .as_deref()
                .filter(|_| facts.is_dev),
            dev_restart_in_background: facts.is_dev && self.is_window_minimized(),
            now: Timestamp::from_millisecond(self.now()).unwrap_or_default(),
        };
        self.app.relaunch(context).map_err(ProgramError::Restart)
    }
}

#[cfg(test)]
#[path = "program/tests.rs"]
pub(crate) mod tests;
