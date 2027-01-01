//! `open-path.ts`: opens a file or a folder in the program the system has for it.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_activity_tracking::Timers;
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::oneshot;

use crate::app::{Failure, HANDLER_STEP, Reports};

/// `OPEN_PATH_TIMEOUT_MS`
pub const OPEN_PATH_TIMEOUT: Duration = Duration::from_millis(5000);

/// `shell` of the system.
pub trait SystemShell {
    /// `openPath`: an empty text when it opened, and otherwise why it did not. It may take as long as the program
    /// it starts.
    fn open_path(&self, path: &str) -> LocalBoxFuture<'static, Result<String, Failure>>;

    /// `showItemInFolder`
    fn show_item_in_folder(&self, path: &str);
}

/// Hears how it ended when that took longer than the wait.
pub type OnLateOutcome = Box<dyn FnOnce(String)>;

#[derive(Clone)]
pub struct PathOpener {
    pub shell: Rc<dyn SystemShell>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
}

fn report_refusal(reports: &dyn Reports, error: &Failure) {
    let tags = [("area", "system"), ("step", "open_path_rejected")];
    reports.report(HANDLER_STEP, &**error, &tags, &[]);
}

impl PathOpener {
    /// `openPathBounded`: an empty text when it opened, or did not say so in time.
    pub async fn open(
        &self,
        path: &str,
        timeout: Option<Duration>,
        on_late_outcome: Option<OnLateOutcome>,
    ) -> String {
        let opening = self.shell.open_path(path);
        let (over, wait) = oneshot::channel::<()>();
        let timer = self
            .timers
            .after(timeout.unwrap_or(OPEN_PATH_TIMEOUT), move || {
                // Nobody waits any more when it opened first.
                let _ = over.send(());
            });
        match select(opening, wait.fuse()).await {
            Either::Left((opened, _)) => {
                self.timers.clear(timer);
                opened.unwrap_or_else(|error| {
                    report_refusal(&*self.reports, &error);
                    let message = error.to_string();
                    if message.is_empty() {
                        "The file could not be opened.".to_owned()
                    } else {
                        message
                    }
                })
            }
            Either::Right((_, opening)) => {
                let reports = self.reports.clone();
                self.background.spawn(Box::pin(async move {
                    match (opening.await, on_late_outcome) {
                        (Ok(late), Some(on_late_outcome)) => on_late_outcome(late),
                        (Ok(_), None) => {}
                        (Err(error), _) => report_refusal(&*reports, &error),
                    }
                }));
                String::new()
            }
        }
    }
}

impl fmt::Debug for PathOpener {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("PathOpener").finish_non_exhaustive()
    }
}
