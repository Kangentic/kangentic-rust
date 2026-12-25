//! What these parts need of crates that come after this one.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{PRChecks, Task};

pub trait Outside {
    /// `prFixCount`: how many things of the task's pull request an agent could fix.
    fn pr_fix_count(&self, task: &Task, checks: Option<&PRChecks>) -> usize;
}

/// Hands it to every component below.
pub fn use_outside_provider(outside: impl FnOnce() -> Rc<dyn Outside>) {
    use_context_provider(outside);
}

#[must_use]
pub fn use_outside() -> Rc<dyn Outside> {
    use_context::<Rc<dyn Outside>>()
}
