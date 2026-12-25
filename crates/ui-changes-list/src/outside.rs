//! What these parts need of crates that come after this one, and of the window they are in.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{PRChecks, Task};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores::Subscription;

pub trait Outside {
    /// `prFixCount`: how many things of the task's pull request an agent could fix.
    fn pr_fix_count(&self, task: &Task, checks: Option<&PRChecks>) -> usize;

    /// `git.onDiffChanged`: calls `run` after a change in any folder that is watched, until what comes back is
    /// dropped. No screen runs around the call.
    fn on_diff_changed(&self, run: Box<dyn Fn()>) -> Subscription;

    fn local_time(&self) -> LocalTime {
        LocalTime::now()
    }
}

/// Hands it to every component below.
pub fn use_outside_provider(outside: impl FnOnce() -> Rc<dyn Outside>) {
    use_context_provider(outside);
}

#[must_use]
pub fn use_outside() -> Rc<dyn Outside> {
    use_context::<Rc<dyn Outside>>()
}
