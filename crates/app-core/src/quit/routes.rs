//! The two ways the app ends (`before-quit-handler.ts`, `signal-exit.ts`). Both clean up within the call, and then wait
//! a moment for the exits of the terminals they ended.

use std::cell::Cell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_sessions::manager::PtyKillReport;

/// What a quit asks of the app.
pub trait QuitApp {
    /// `performShutdown({ allowGrace })`: does its work on the first call only, and says whether this was it. With
    /// `allow_grace` a young agent gets its time to exit, which only a quit that waits for it may give.
    fn perform_shutdown(&self, allow_grace: bool) -> bool;

    /// What the clean-up ended.
    fn pty_kill_report(&self) -> PtyKillReport;

    /// [`drain_pty_exits`](super::exit_drain::drain_pty_exits)
    fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()>;

    /// The app looks closed while it waits. A window that cannot be hidden stops nothing.
    fn hide_all_windows(&self);

    /// A line that also goes along with a crash report.
    fn log(&self, line: &str) {
        tracing::info!("{line}");
    }
}

fn killed_nothing(report: &PtyKillReport) -> bool {
    report.killed_count == 0 && report.pids.is_empty()
}

/// What only the quit of the app's own window system asks.
pub trait WindowQuitApp: QuitApp {
    /// Windows logs off or shuts down, and waits for nobody.
    fn is_os_initiated_shutdown(&self) -> bool;

    /// `app.quit()`. The quit comes back to [`BeforeQuit::before_quit`].
    fn request_quit(&self);
}

/// What the window system does with a quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitAnswer {
    GoOn,
    /// `event.preventDefault()`. The app asks for the quit again.
    Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drain {
    Idle,
    Runs,
    Complete,
}

/// `createBeforeQuitHandler(dependencies)`
pub struct BeforeQuit {
    app: Rc<dyn WindowQuitApp>,
    tasks: Rc<dyn Tasks>,
    drain: Rc<Cell<Drain>>,
}

impl BeforeQuit {
    #[must_use]
    pub fn new(app: Rc<dyn WindowQuitApp>, tasks: Rc<dyn Tasks>) -> Self {
        Self {
            app,
            tasks,
            drain: Rc::new(Cell::new(Drain::Idle)),
        }
    }

    /// The app is about to quit.
    pub fn before_quit(&self) -> QuitAnswer {
        let app = &self.app;
        let cleaned_up_now = app.perform_shutdown(!app.is_os_initiated_shutdown());
        match self.drain.get() {
            Drain::Complete => return QuitAnswer::GoOn,
            Drain::Runs => return QuitAnswer::Hold,
            Drain::Idle => {}
        }
        if !cleaned_up_now {
            app.log("[SHUTDOWN] pty-drain:note cleanup-ran-earlier");
        }
        if app.is_os_initiated_shutdown() {
            app.log("[SHUTDOWN] pty-drain:skip reason=os-initiated-shutdown");
            self.drain.set(Drain::Complete);
            return QuitAnswer::GoOn;
        }
        let report = app.pty_kill_report();
        if killed_nothing(&report) {
            app.log("[SHUTDOWN] pty-drain:skip reason=no-pty-killed");
            self.drain.set(Drain::Complete);
            return QuitAnswer::GoOn;
        }
        self.drain.set(Drain::Runs);
        app.hide_all_windows();
        let drained = app.drain_pty_exits(report);
        let (app, drain) = (app.clone(), self.drain.clone());
        self.tasks.spawn(Box::pin(async move {
            drained.await;
            drain.set(Drain::Complete);
            app.request_quit();
        }));
        QuitAnswer::Hold
    }
}

/// What only a signal asks.
pub trait SignalApp: QuitApp {
    /// Log lines wait for a moment that a process that exits does not have.
    fn write_queued_logs(&self);

    /// `process.exit(0)`
    fn exit(&self);
}

/// `createSignalExitHandler(dependencies)`: a signal came that ends the app. A second one changes nothing.
pub fn exit_on_signal(app: Rc<dyn SignalApp>, tasks: &dyn Tasks, platform: Platform) {
    fn leave(app: &dyn SignalApp) {
        app.write_queued_logs();
        app.exit();
    }

    if !app.perform_shutdown(false) {
        return;
    }
    if platform.is_windows() {
        app.log("[SHUTDOWN] pty-drain:skip reason=windows-signal");
        leave(&*app);
        return;
    }
    let report = app.pty_kill_report();
    if killed_nothing(&report) {
        app.log("[SHUTDOWN] pty-drain:skip reason=no-pty-killed");
        leave(&*app);
        return;
    }
    app.hide_all_windows();
    app.write_queued_logs();
    let drained = app.drain_pty_exits(report);
    tasks.spawn(Box::pin(async move {
        drained.await;
        leave(&*app);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::QueuedTasks;
    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::json;
    use std::cell::RefCell;
    use tokio::sync::oneshot;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    struct Settings {
        cleaned_up_earlier: bool,
        os_shutdown: bool,
        pids: Vec<u32>,
        killed_count: usize,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                cleaned_up_earlier: false,
                os_shutdown: false,
                pids: vec![11],
                killed_count: 1,
            }
        }
    }

    struct App {
        settings: Settings,
        cleaned_up: Cell<bool>,
        done: RefCell<Vec<String>>,
        ends_drain: RefCell<Option<oneshot::Sender<()>>>,
    }

    impl App {
        fn new(settings: Settings) -> Rc<Self> {
            Rc::new(Self {
                cleaned_up: Cell::new(settings.cleaned_up_earlier),
                settings,
                done: RefCell::default(),
                ends_drain: RefCell::default(),
            })
        }

        fn note(&self, what: impl Into<String>) {
            self.done.borrow_mut().push(what.into());
        }

        fn drained(&self, tasks: &QueuedTasks) {
            if let Some(end) = self.ends_drain.take() {
                end.send(()).unwrap();
            }
            tasks.run();
        }
    }

    impl QuitApp for App {
        fn perform_shutdown(&self, allow_grace: bool) -> bool {
            self.note(format!("shutdown {allow_grace}"));
            !self.cleaned_up.replace(true)
        }

        fn pty_kill_report(&self) -> PtyKillReport {
            self.note("report");
            PtyKillReport {
                pids: self.settings.pids.clone(),
                killed_count: self.settings.killed_count,
                deferred_count: 0,
            }
        }

        fn drain_pty_exits(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()> {
            self.note(format!("drain {}", report.killed_count));
            let (end, ended) = oneshot::channel();
            self.ends_drain.replace(Some(end));
            Box::pin(async { ended.await.unwrap() })
        }

        fn hide_all_windows(&self) {
            self.note("hide");
        }

        fn log(&self, line: &str) {
            self.note(line);
        }
    }

    impl WindowQuitApp for App {
        fn is_os_initiated_shutdown(&self) -> bool {
            self.settings.os_shutdown
        }

        fn request_quit(&self) {
            self.note("quit");
        }
    }

    impl SignalApp for App {
        fn write_queued_logs(&self) {
            self.note("write logs");
        }

        fn exit(&self) {
            self.note("exit");
        }
    }

    #[test]
    fn holds_a_quit_when_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "before-quit") {
            let app = App::new(case.argument(0));
            let tasks = Rc::new(QueuedTasks::default());
            let handler = BeforeQuit::new(app.clone(), tasks.clone());
            for step in case.argument::<Vec<String>>(1) {
                if step == "quit" {
                    if handler.before_quit() == QuitAnswer::Hold {
                        app.note("hold");
                    }
                } else {
                    app.drained(&tasks);
                }
            }
            tasks.run();
            case.assert_returns(&app.done.take());
        }
    }

    #[test]
    fn exits_on_a_signal_as_the_original() {
        for (platform, recording) in [
            (Platform::Windows, "signal-exit-win32"),
            (Platform::Linux, "signal-exit-linux"),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
                let app = App::new(case.argument(0));
                let tasks = QueuedTasks::default();
                for step in case.argument::<Vec<String>>(1) {
                    if step == "signal" {
                        exit_on_signal(app.clone(), &tasks, platform);
                    } else {
                        app.drained(&tasks);
                    }
                }
                case.assert_returns(&json!(app.done.take()));
            }
        }
    }
}
