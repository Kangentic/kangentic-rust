//! The failed starts that were reported, so that none is reported twice.
//!
//! Whoever starts an agent reports a failure and hands the same error on. The next one up can report it too, and at the end the
//! message that asked for the start fails with it. An error has no place for a mark, so the marks are kept here.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::error::Error;
use std::ptr::from_ref;
use std::rc::Rc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_git_worktrees::WorktreeError;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::spawn_failure_of;
use kangentic_workflows::WorkflowError;

use crate::register_all::messages::caught;

/// How many are kept. One that nobody hands on to a message stays until so many others came after it.
const KEPT: usize = 16;

/// An error is known by where it lies in memory. Another one can lie there later, so its text counts too.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    place: usize,
    text: String,
}

impl Known {
    fn of(error: &(dyn Error + 'static)) -> Self {
        Self {
            place: from_ref(error).cast::<()>().addr(),
            text: error.to_string(),
        }
    }
}

/// What went wrong, without the errors that only say in which step or carry another one.
fn innermost<'a>(mut error: &'a (dyn Error + 'static)) -> &'a (dyn Error + 'static) {
    while let Some(of_workflow) = error.downcast_ref::<WorkflowError>() {
        error = match of_workflow {
            WorkflowError::Shared(shared) => &**shared,
            WorkflowError::App(carried) => &**carried,
            _ => return error,
        };
    }
    let (_, error) = spawn_failure_of(error);
    error.downcast_ref().map_or(error, WorktreeError::inner)
}

/// The ones of a core. A clone is the same memory.
#[derive(Clone, Default)]
pub struct ReportedStarts(Rc<RefCell<VecDeque<(Known, Caught)>>>);

impl ReportedStarts {
    /// The error for a report of a failed start. One that was here before comes with its marks.
    #[track_caller]
    pub fn report(&self, error: &(dyn Error + 'static)) -> Caught {
        let known = Known::of(innermost(error));
        let mut starts = self.0.borrow_mut();
        if let Some((_, first)) = starts.iter().find(|(other, _)| *other == known) {
            return first.clone();
        }
        let first = caught(error);
        starts.push_back((known, first.clone()));
        if starts.len() > KEPT {
            starts.pop_front();
        }
        first
    }

    /// The error a message failed with. It is dropped after that, so nobody asks for it again, unless another message
    /// waited for the same start.
    #[track_caller]
    pub fn end(&self, error: &(dyn Error + 'static)) -> Caught {
        let known = Known::of(innermost(error));
        let mut starts = self.0.borrow_mut();
        let place = starts.iter().position(|(other, _)| *other == known);
        let is_shared = matches!(error.downcast_ref(), Some(WorkflowError::Shared(_)));
        let first = place.and_then(|place| {
            if is_shared {
                starts.get(place).cloned()
            } else {
                starts.remove(place)
            }
        });
        let failed = caught(error);
        match first {
            None => failed,
            Some((_, first)) if first.error().message == failed.error().message => first,
            // The message says in which step it went wrong, and the report did not.
            Some((_, first)) => Caught::new(failed.facts().clone(), Some(first)),
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_ipc_task_handlers::task_move::workflow_error_of;
    use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;

    use super::*;
    use crate::app::Failure;

    #[test]
    fn an_error_that_is_handed_on_keeps_its_marks_until_its_message_has_failed() {
        let starts = ReportedStarts::default();
        let failure: Failure = "no terminal".into();
        assert!(!starts.report(&*failure).is_reported());
        starts.report(&*failure).mark_reported();
        let failure = Box::new(failure);
        assert!(starts.report(&**failure).is_reported(), "it only moved");

        let other: Failure = "no terminal".into();
        assert!(!starts.end(&*other).is_reported(), "another one like it");
        assert!(starts.end(&**failure).is_reported());
        assert!(!starts.end(&**failure).is_reported(), "it is forgotten");
    }

    #[test]
    fn a_folder_that_was_not_made_is_known_in_the_words_of_its_step() {
        let starts = ReportedStarts::default();
        let cause: Failure = "the disk is full".into();
        starts.report(&*cause).mark_reported();
        let failure: Failure = WorktreeSetupError::new(cause).into();
        let failed = starts.end(&*failure);
        assert!(failed.is_reported());
        let message = "Worktree setup failed: the disk is full";
        assert_eq!(failed.error().message, message);
    }

    #[test]
    fn a_workflows_start_is_known_to_each_message_that_waited_for_it() {
        let app = WorkflowError::App("no folder".into());
        for error in [app, WorkflowError::DatabaseClosed].map(Rc::new) {
            let starts = ReportedStarts::default();
            starts.report(&*error).mark_reported();
            for _ in 0..2 {
                let failure: Failure = WorkflowError::Shared(error.clone()).into();
                assert!(starts.end(&*failure).is_reported(), "{error}");
            }
        }
    }

    #[test]
    fn a_task_that_a_workflow_starts_is_known_in_the_workflows_error() {
        let starts = ReportedStarts::default();
        let failure: Failure = "no terminal".into();
        starts.report(&*failure).mark_reported();
        let failure: Failure = workflow_error_of(failure).into();
        assert!(starts.end(&*failure).is_reported());
    }

    #[test]
    fn only_the_newest_are_kept() {
        let starts = ReportedStarts::default();
        let failure = |index: usize| -> Failure { format!("failure {index}").into() };
        let failures: Vec<Failure> = (0..=KEPT).map(failure).collect();
        for failure in &failures {
            starts.report(&**failure).mark_reported();
        }
        let is_kept = |failure: &Failure| starts.end(&**failure).is_reported();
        let kept: Vec<bool> = failures.iter().map(is_kept).collect();
        assert_eq!(kept.iter().position(|is_kept| *is_kept), Some(1));
        assert_eq!(kept.iter().filter(|is_kept| **is_kept).count(), KEPT);
    }
}
