//! The end of the program: a quit, a signal, and the system that shuts down.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::run_uptime::RecordedExit;
use kangentic_pty_sessions::manager::PtyKillReport;

use super::Program;
use super::app::Step;
use crate::quit::QuitBy;
use crate::quit::clean_up::StepError;
use crate::quit::routes::{QuitAnswer, QuitApp, SignalApp, WindowQuitApp, exit_on_signal};

impl Program {
    /// The window library is about to quit: `before-quit`.
    pub fn before_quit(&self) -> QuitAnswer {
        // They listen since they were installed, so they hear of it first, and of each attempt.
        if self.facts.is_dev {
            self.run_in_event(Step::QuitDevtools);
        }
        let app: Rc<dyn WindowQuitApp> = self.this();
        self.before_quit.before_quit(&app)
    }

    /// `SIGINT`, `SIGTERM` or `SIGHUP`.
    pub fn signal(&self) {
        exit_on_signal(self.this(), &*self.tasks, self.facts.platform);
    }

    /// The process is about to exit.
    pub fn process_exits(&self) {
        if self.facts.is_dev {
            self.run_in_event(Step::DrainQueuedLogs);
        }
    }

    /// `session-end` of the main window. Windows waits for nobody, so all of it is done within the call. A program that
    /// outlives its window hears it from Windows itself, and calls this.
    pub fn session_ends(&self) {
        if !self.facts.platform.is_windows() {
            return;
        }
        self.os_cannot_wait.set(true);
        self.quit_cause.note(QuitBy::Os);
        self.perform_shutdown(false);
    }

    /// macOS or Linux shuts down. With [`QuitAnswer::Hold`] it waits until the app has quit.
    pub fn system_shuts_down(&self) -> QuitAnswer {
        if self.facts.platform.is_windows() || !self.hears_power.get() {
            return QuitAnswer::GoOn;
        }
        self.quit_cause.note(QuitBy::Os);
        self.perform_shutdown(true);
        self.app.quit();
        QuitAnswer::Hold
    }

    /// `clearPendingTimers`, for the clean-up. What fails leaves the rest as it is.
    ///
    /// # Errors
    /// When a part does not stop.
    pub fn clear_pending_timers(&self) -> Result<(), StepError> {
        // First, so that the end of the work that a timer holds does not count as a calm start.
        self.boot_settle.dispose();
        for timer in [
            &self.activation_timer,
            &self.heartbeat_timer,
            &self.checkpoint_timer,
        ] {
            if let Some(timer) = timer.take() {
                self.timers.clear(timer);
            }
        }
        if self.samples_memory.replace(false) {
            self.run(Step::StopHostMemorySampler)?;
        }
        if self.probes_descriptors.replace(false) {
            self.run(Step::StopDescriptorTableProbe)?;
        }
        for step in [
            Step::StopPullRequestRefresh,
            Step::StopGitFetch,
            Step::StopSignInKeepAlive,
            Step::DisposeRetrieval,
            Step::DisposeRetrievalWorker,
            Step::DisposeLineCounts,
            Step::DisposeWorktreeCopies,
        ] {
            self.run(step)?;
        }
        let is_registered = self.app.is_registered();
        if is_registered {
            self.run(Step::DisposeTranscription)?;
        }
        if self.has_tool_server.replace(false) {
            self.run(Step::CloseToolServer)?;
        }
        self.run(Step::CloseArtifactServer)?;
        if is_registered {
            self.run(Step::DisposeMobileBridge)?;
            self.run(Step::DisposeDesktopNotifier)?;
            self.run(Step::DisposeAppBadge)?;
        }
        Ok(())
    }
}

impl QuitApp for Program {
    fn perform_shutdown(&self, allow_grace: bool) -> bool {
        if self.shutdown.is_set() {
            return false;
        }
        self.shutdown.set();
        let program = self.this.clone();
        self.app.start_failsafe(Box::new(move || {
            if let Some(program) = program.upgrade() {
                program.app.record_exit(RecordedExit::Failsafe);
                program.process_exits();
            }
        }));
        self.app.record_exit(RecordedExit::Clean);
        let report = self.app.clean_up(&self.this(), allow_grace);
        *self.pty_kill_report.borrow_mut() = report;
        true
    }

    fn pty_kill_report(&self) -> PtyKillReport {
        self.pty_kill_report.borrow().clone()
    }

    fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()> {
        self.app.drain_pty_exits(report)
    }

    fn hide_all_windows(&self) {
        self.app.hide_all_windows();
    }
}

impl WindowQuitApp for Program {
    fn is_os_initiated_shutdown(&self) -> bool {
        self.os_cannot_wait.get()
    }

    fn request_quit(&self) {
        self.app.quit();
    }
}

impl SignalApp for Program {
    fn write_queued_logs(&self) {
        self.process_exits();
    }

    fn exit(&self) {
        self.app.exit_process();
    }
}
