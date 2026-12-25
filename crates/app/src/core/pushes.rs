//! What the core tells every window by itself.

use std::sync::Arc;

use kangentic_app_config::config::BoardWindow;
use kangentic_artifact_viewer::bridge::messages::{Push, board_config, config};
use kangentic_core_link::SharedState;

use crate::messages::{AppPushes, AppStarted, SentPush};

/// The line to the windows. A copy is the same line.
#[derive(Clone)]
pub struct Pushes(Arc<SharedState<AppPushes>>);

impl Default for Pushes {
    fn default() -> Self {
        Self(Arc::new(SharedState::new(AppStarted::default())))
    }
}

impl Pushes {
    /// What the windows follow.
    pub fn state(&self) -> Arc<SharedState<AppPushes>> {
        Arc::clone(&self.0)
    }

    pub fn send(&self, push: &impl Push) {
        match SentPush::of(push) {
            Some(push) => self.0.change(|started| {
                started.sent += 1;
                (vec![push], ())
            }),
            None => eprintln!("[push] a message could not be written"),
        }
    }

    /// How many were sent so far. A window that follows hears this number as the state's revision.
    pub fn count(&self) -> u64 {
        self.0.read(|started| started.sent)
    }

    /// For a window that connects later. Only the start says it, before any window is there.
    pub fn no_project(&self, why: String) {
        self.0.change(|started| {
            started.trouble = Some(why);
            (Vec::new(), ())
        });
    }

    /// False when no window is there to hear it.
    pub fn write_failed(&self, message: &str) -> bool {
        let is_heard = self.0.is_followed();
        if is_heard {
            self.send(&config::OnWriteFailed {
                message: message.to_owned(),
            });
        }
        is_heard
    }
}

impl BoardWindow for Pushes {
    fn config_changed(&self, project_id: &str) {
        self.send(&board_config::OnChanged {
            project_id: project_id.to_owned(),
        });
    }

    fn local_config_applied(&self, project_id: &str) {
        self.send(&board_config::OnLocalApplied {
            project_id: project_id.to_owned(),
        });
    }

    fn config_warnings(&self, project_id: &str, warnings: &[String]) {
        self.send(&board_config::OnWarnings {
            project_id: project_id.to_owned(),
            warnings: warnings.to_vec(),
        });
    }
}
