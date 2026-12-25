//! Where the core's log goes. It has no terminal, so a line that is in no file is lost.
//!
//! The file is the original's: `<project>/.kangentic/logs/<date>.log` of the open project, or `<configDir>/logs` while
//! none is open. The terminal host sends its lines to the core, which writes them here too.

use std::panic::{set_hook, take_hook};
use std::sync::{Arc, OnceLock};

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_app_services::app::OpenProject as _;
use kangentic_diagnostics::append_queue::AppendQueue;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_diagnostics::log_mirror::{LogMirror, LogMirrorOptions, print_to_terminal};
use kangentic_run_guard::{RunGuard, TestBox};
use tokio::runtime::Handle;
use tracing_subscriber::layer::SubscriberExt as _;

use super::shared::OpenNow;
use super::thread::DeskThread;

/// The log of this process.
pub struct CoreLog {
    queue: AppendQueue,
    open: Arc<OnceLock<OpenNow>>,
}

impl CoreLog {
    /// Hears every line from now on. Call it once, in the process that has the claim on the folder.
    pub fn start(guard: &RunGuard, runtime: Handle) -> Self {
        let queue = AppendQueue::new(Arc::new(SystemFiles), runtime);
        let open = Arc::<OnceLock<OpenNow>>::default();
        let shown = Arc::clone(&open);
        // The setting `developer.persistConsoleLogs` is not asked yet. It is off unless a person turns it on. The test
        // container keeps every line, because its folder is gone after the run.
        let keeps_all = TestBox::here().is_ok();
        let mirror = LogMirror::new(
            queue.clone(),
            Platform::current(),
            Arc::new(SystemMeasuringClock::default()),
            Arc::clone(LagMonitor::global()),
            LogMirrorOptions {
                project_root: Box::new(move || shown.get()?.path()),
                persists_info_and_debug: Box::new(move || keeps_all),
                config_directory: guard.data_dir().display().to_string(),
                time_zone: TimeZone::system(),
                echo: Box::new(print_to_terminal),
            },
        );
        // Fails when this process logs somewhere already, and then that goes on.
        let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(mirror));
        let previous = take_hook();
        set_hook(Box::new(move |panic| {
            tracing::error!("[core] {panic}");
            previous(panic);
        }));
        Self { queue, open }
    }

    /// The lines go to the project that is open from now on.
    pub fn follow(&self, desk: &DeskThread) {
        let open = Arc::clone(&self.open);
        // The work is queued already, and nobody waits for it.
        drop(desk.ask(move |desk| {
            let _ = open.set(desk.open_now.clone());
            Ok(())
        }));
    }

    /// Writes what still waits. For a process that ends now.
    pub fn end(&self) {
        self.queue.drain();
    }
}
