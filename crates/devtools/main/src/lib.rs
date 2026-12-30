//! The local server that lets an agent inspect the running app.
//!
//! Development builds only. The app takes this crate as an optional dependency that a packaged build leaves
//! out, and nothing here is behind a setting.
//!
//! - [`server`] answers the requests, and hands most of them to the rest.
//! - [`lag`] writes down what held the app up.
//! - [`scroll_latency`] times a wheel or a key in a terminal until its answer is on screen.
//! - [`preview`] finds and stops the previews that run, and makes the projects they open.
//! - [`seed`] fills a preview with something to look at.
//! - [`cookie_jars`], [`workflow_launch`] and [`artifact_picture`] answer questions of experiments and
//!   recordings.
//! - [`terminal`] reads how wide an agent draws, and keeps the trace of the terminals on disk.
//! - [`spawn_tracer`] times every start of a program.
//!
//! Three originals leave nothing here. `cdp.ts` and `screenshot.ts` hand a window's page to the driver, and
//! here `PageDriver` of `kangentic-browser-cdp` is the driver of one page. `simulate-low-memory.ts`
//! registers a message that calls one function, and here the message `SimulateLowMemory` is a type the app
//! answers.

pub mod app_data;
pub mod artifact_picture;
pub mod cookie_jars;
pub mod lag;
mod loose;
pub mod preview;
pub mod reply;
pub mod scroll_latency;
pub mod seed;
pub mod server;
pub mod spawn_tracer;
pub mod terminal;
#[cfg(test)]
mod testing;
pub mod workflow_launch;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use kangentic_browser_cdp::PageDriver;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

/// The page of the main window, while there is one.
pub type MainPage = Arc<dyn Fn() -> Option<PageDriver> + Send + Sync>;

/// The value behind a lock. A panic elsewhere leaves it whole, because nothing here panics halfway a change.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs work that waits for the disk or a database where it holds nobody up.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime is shutting down, so nothing waits for this any more.
            Err(_) => std::future::pending().await,
        },
    }
}

/// `Math.round(value * 10) / 10`
pub(crate) fn rounded_tenth(value: f64) -> Number {
    Number::new(js::round(value * 10.0) / 10.0)
}

/// `new Date(ms).toISOString()`
pub(crate) fn iso_string(now_ms: i64) -> String {
    js::to_iso_string(Timestamp::from_millisecond(now_ms).unwrap_or_default())
}

/// The time as part of a file name.
pub(crate) fn file_time(now_ms: i64) -> String {
    iso_string(now_ms).replace([':', '.'], "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[should_panic(expected = "the work went wrong")]
    async fn a_panic_of_the_work_reaches_whoever_waits_for_it() {
        blocking(|| panic!("the work went wrong")).await;
    }
}
