//! Stand-ins for the rest of the app, shared by this crate's tests.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::outside::{ErrorReports, HandledReport, ReportLevel, ReportTags, ShutdownState};

/// Keeps every report.
#[derive(Default)]
pub(crate) struct Reports {
    caught: Mutex<Vec<String>>,
    pub sent: Mutex<Vec<HandledReport>>,
}

impl Reports {
    /// Each caught failure: its source, its class and its tags. A warning says so.
    pub(crate) fn caught(&self) -> Vec<String> {
        self.caught.lock().unwrap().clone()
    }
}

impl ErrorReports for Reports {
    fn report(
        &self,
        source: &'static str,
        error: &CaughtError,
        tags: ReportTags,
        level: ReportLevel,
    ) {
        let mut line = format!("{source} {}", error.name.as_deref().unwrap_or_default());
        for (tag, value) in tags {
            line.push_str(&format!(" {tag}={value}"));
        }
        if level == ReportLevel::Warning {
            line.push_str(" warning");
        }
        self.caught.lock().unwrap().push(line);
    }

    fn send(&self, report: HandledReport) {
        self.sent.lock().unwrap().push(report);
    }
}

#[derive(Default)]
pub(crate) struct Quitting(pub AtomicBool);

impl ShutdownState for Quitting {
    fn is_shutting_down(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Keeps every write waiting while a test holds it, as a slow disk does.
#[derive(Default)]
pub(crate) struct SlowDisk(AtomicBool);

/// The disk is fast again when this is dropped, also by a test that fails.
pub(crate) struct Held<'disk>(&'disk SlowDisk);

impl SlowDisk {
    pub fn hold(&self) -> Held<'_> {
        self.0.store(true, Ordering::SeqCst);
        Held(self)
    }

    pub fn wait(&self) {
        while self.0.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::SeqCst);
    }
}
